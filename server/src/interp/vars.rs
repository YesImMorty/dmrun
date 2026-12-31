use super::*;

type ProcContext = (NodeIndex, usize, &'static str);
type StaticVar = &'static VarStatement;
type VmCacheKey = u64;

/// Exact 67 built-in global constants exposed by stock BYOND 516.1689 in `global.vars`.
const GLOBAL_VARS_BUILTINS: &[&str] = &[
    "UNIX", "NORTH", "SOUTH", "EAST", "WEST", "NORTHEAST", "NORTHWEST", "SOUTHEAST", "SOUTHWEST",
    "UP", "DOWN", "BLIND", "SEE_MOBS", "SEE_OBJS", "SEE_TURFS", "SEE_SELF", "SEE_INFRA",
    "SEE_PIXELS", "SEE_THRU", "SEE_BLACKNESS", "MOB_PERSPECTIVE", "EYE_PERSPECTIVE",
    "EDGE_PERSPECTIVE", "FLOAT_LAYER", "AREA_LAYER", "TURF_LAYER", "OBJ_LAYER", "MOB_LAYER",
    "FLY_LAYER", "EFFECTS_LAYER", "TOPDOWN_LAYER", "BACKGROUND_LAYER", "FLOAT_PLANE",
    "TOPDOWN_MAP", "ISOMETRIC_MAP", "SIDE_MAP", "TILED_ICON_MAP", "TRUE", "FALSE",
    "MALE", "FEMALE", "NEUTER", "PLURAL", "MOUSE_INACTIVE_POINTER", "MOUSE_ACTIVE_POINTER",
    "MOUSE_DRAG_POINTER", "MOUSE_DROP_POINTER", "MOUSE_ARROW_POINTER", "MOUSE_CROSSHAIRS_POINTER",
    "MOUSE_HAND_POINTER", "MOUSE_LEFT_BUTTON", "MOUSE_RIGHT_BUTTON", "MOUSE_MIDDLE_BUTTON",
    "MOUSE_CTRL_KEY", "MOUSE_SHIFT_KEY", "MOUSE_ALT_KEY", "MS_WINDOWS", "SOUND_MUTE",
    "SOUND_PAUSED", "SOUND_STREAM", "SOUND_UPDATE", "BLEND_DEFAULT", "BLEND_OVERLAY",
    "BLEND_ADD", "BLEND_SUBTRACT", "BLEND_MULTIPLY", "BLEND_INSET_OVERLAY",
];

#[derive(Default)]
struct VarsProxyCache {
    /// 1-slot inline head checked with a read-only borrow for O(1) `"k" in O.vars`.
    last: Option<(VmCacheKey, u32, NodeIndex, ListRef)>,
    /// Small MRU cache of strong `vars` proxies (never hold GC children).
    mru: Vec<(VmCacheKey, u32, NodeIndex, ListRef)>,
    mru_next: usize,
    /// Weak map preserving `O.vars == O.vars` identity while any DM reference survives.
    weak: HashMap<(VmCacheKey, u32), (NodeIndex, std::rc::Weak<ListCell>)>,
    /// Canonical `L.vars` proxies keyed by target `ListCell` pointer.
    list_vars: HashMap<usize, std::rc::Weak<ListCell>>,
    /// Cached `global.vars` key index per `ObjectTree`.
    global_index: HashMap<usize, Rc<VarsKeyIndex>>,
    /// Cached `global.vars` proxy per `Vm`.
    global_proxy: HashMap<VmCacheKey, ListRef>,
    /// Per-type cached `VarsKeyIndex` keyed by `(tree_ptr, type_tree_epoch, type_index)`.
    type_index: HashMap<(usize, u32, usize), Rc<VarsKeyIndex>>,
    /// Per-VM set of user-declared member `var/const` symbols for O(1) write checks.
    const_members: HashMap<VmCacheKey, Rc<HashSet<Sym>>>,
    /// Per-VM set of global `var/const` symbols (including built-ins) for O(1) write checks.
    global_consts: HashMap<VmCacheKey, Rc<HashSet<Sym>>>,
    /// Tagged lists keyed by `(vm_key, tag)` for `L.tag` + `locate(tag)`.
    list_tags: HashMap<(VmCacheKey, String), std::rc::Weak<ListCell>>,
}

const VARS_MRU_CAP: usize = 16;

thread_local! {
    static VARS_CACHE: std::cell::RefCell<VarsProxyCache> = std::cell::RefCell::new(VarsProxyCache::default());
    /// Fast 1-entry Cell cache: `(vm_id, has_any_const_members)` so `set_var_sym` pays 1 compare when empty.
    static CONST_EMPTY_FAST: std::cell::Cell<(u64, bool)> = const { std::cell::Cell::new((0, true)) };
    static LIST_VARS_INDEX: Rc<VarsKeyIndex> = Rc::new(VarsKeyIndex::new(vec![
        Value::str("len"),
        Value::str("tag"),
        Value::str("type"),
        Value::str("parent_type"),
        Value::str("vars"),
    ]));
}

fn find_ascii_to(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.len() < 2 {
        return None;
    }
    for i in 0..=bytes.len() - 2 {
        if bytes[i].eq_ignore_ascii_case(&b't') && bytes[i + 1].eq_ignore_ascii_case(&b'o') {
            return Some(i);
        }
    }
    None
}

fn parse_pair_i32(s: &str) -> Option<(i32, i32)> {
    let (a, b) = s.split_once(',')?;
    Some((a.trim().parse::<i32>().ok()?, b.trim().parse::<i32>().ok()?))
}

fn parse_atom_bounds(v: &Value, tw: i32, th: i32) -> (i32, i32, i16, i16) {
    let reset = (0, 0, tw.clamp(1, 0xFFFF) as i16, th.clamp(1, 0xFFFF) as i16);
    match v {
        Value::Num(n) => {
            let s = (*n as i32).clamp(1, 0xFFFF) as i16;
            (0, 0, s, s)
        }
        Value::Text(t) => {
            let s = t.as_str().trim();
            if let Some(pos) = find_ascii_to(s) {
                let left = s[..pos].trim();
                let right = s[pos + 2..].trim();
                if let (Some((x1, y1)), Some((x2, y2))) = (parse_pair_i32(left), parse_pair_i32(right)) {
                    let (min_x, max_x) = (x1.min(x2), x1.max(x2));
                    let (min_y, max_y) = (y1.min(y2), y1.max(y2));
                    let bx = min_x.saturating_sub(1).clamp(-32767, 32767);
                    let by = min_y.saturating_sub(1).clamp(-32767, 32767);
                    let bw = max_x.saturating_sub(min_x).saturating_add(1).clamp(1, 0xFFFF) as i16;
                    let bh = max_y.saturating_sub(min_y).saturating_add(1).clamp(1, 0xFFFF) as i16;
                    return (bx, by, bw, bh);
                }
            } else if let Some((w, h)) = parse_pair_i32(s) {
                return (0, 0, w.clamp(1, 0xFFFF) as i16, h.clamp(1, 0xFFFF) as i16);
            }
            reset
        }
        _ => reset,
    }
}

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
        f.set_ctx_ty((self.owner != root).then_some(self.owner));
        f.proc = self.proc;
        f.implied = self.implied;
        if !self.locals.is_empty() {
            f.cold_mut().statics.extend(self.locals.iter().copied());
        }
        if let StaticSlot::Member(owner, sym) = self.slot {
            if owner == root && matches!(self.expr.and_then(Expression::as_term),
                Some(Term::NewImplicit { .. } | Term::NewPrefab { .. } | Term::NewMiniExpr { .. })) {
                f.set_init_global(Some(sym));
            }
        }
        f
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
        let sym = (!self.hot_var_types.is_empty())
            .then(|| self.sym_opt(name))
            .flatten();
        let mut cur = Some(ty);
        while let Some(t) = cur {
            if t == root {
                return false;
            }
            if let Some(s) = sym {
                if self.hot_var_types.contains(&t) {
                    if let Some(entry) = self.hot_var_decls.get(&(t, s)) {
                        match entry {
                            HotVarEntry::Defined {
                                decl_flags: Some(flags),
                                ..
                            } => return flags.is_const(),
                            HotVarEntry::Defined {
                                decl_flags: None, ..
                            }
                            | HotVarEntry::Removed => {
                                cur = self.parent_type_of(t);
                                continue;
                            }
                        }
                    }
                }
            }
            if let Some(decl) = self.ty(t).vars.get(name).and_then(|v| v.declaration.as_ref()) {
                return decl.var_type.flags.is_const();
            }
            cur = self.parent_type_of(t);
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
            cur = self.parent_type_of(t);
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
                    cur = self.parent_type_of(t);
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
            if f.has_static(sym) {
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
            f.insert_local(sym, val);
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
        self.clear_vm_vars_caches();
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
            let parent = self.parent_type_of(idx).filter(|&p| p != root);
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
            let owner = ty.index();
            let hot_owner = !self.hot_var_types.is_empty() && self.hot_var_types.contains(&owner);
            for (name, var) in &ty.get().vars {
                if var.value.location.is_builtins() { continue; }
                let Some(decl) = &var.declaration else { continue };
                if owner != root && !decl.var_type.flags.is_static() { continue; }
                let sym = self.intern(name);
                if hot_owner && self.hot_var_decls.contains_key(&(owner, sym)) {
                    continue;
                }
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
        if !self.hot_var_decls.is_empty() {
            let hot_static_entries: Vec<(
                NodeIndex,
                Sym,
                &'static dm::objtree::VarValue,
                Option<dm::ast::VarTypeFlags>,
                Option<Vec<String>>,
            )> = self
                .hot_var_decls
                .iter()
                .filter_map(|(&(owner, sym), entry)| {
                    let HotVarEntry::Defined {
                        value,
                        decl_flags,
                        decl_type_path,
                        ..
                    } = entry
                    else {
                        return None;
                    };
                    if value.location.is_builtins() {
                        return None;
                    }
                    if owner != root && !decl_flags.is_some_and(|f| f.is_static()) {
                        return None;
                    }
                    Some((owner, sym, *value, *decl_flags, decl_type_path.clone()))
                })
                .collect();
            for (owner, sym, val, decl_flags, decl_type_path) in hot_static_entries {
                let already_set = if owner == root {
                    self.globals.contains_key(&sym)
                } else {
                    self.statics.contains_key(&(owner, sym))
                };
                if already_set {
                    continue;
                }
                if owner == root {
                    self.globals.insert(sym, Value::Null);
                } else {
                    self.statics.insert((owner, sym), Value::Null);
                }
                let mut dependencies = Vec::new();
                if owner != root && type_start.contains_key(&owner) {
                    dependencies.push(StaticSlot::Type(owner));
                }
                let implied = decl_type_path
                    .as_deref()
                    .and_then(|p| self.resolve_hot_type_path(p));
                jobs.push(Initializer {
                    slot: StaticSlot::Member(owner, sym),
                    order: val.declaration_order,
                    tie_break: (1, 0),
                    owner,
                    implied,
                    proc: None,
                    locals: Vec::new(),
                    local_consts: Vec::new(),
                    expr: val.expression.as_ref(),
                    dependencies,
                    forward: false,
                    is_const: decl_flags.is_some_and(|f| f.is_const()),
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
                        self.write_initializer_slot(job.slot, root, value);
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
                    self.write_initializer_slot(job.slot, root, value);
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

    fn write_initializer_slot(&mut self, slot: StaticSlot, root: NodeIndex, v: Value) {
        self.gc_retain(&v);
        let old = match slot {
            StaticSlot::Type(_) => unreachable!("type slot has no storage place"),
            StaticSlot::Local(key) => self.proc_statics.insert(key, v),
            StaticSlot::Member(owner, sym) if owner == root => self.globals.insert(sym, v),
            StaticSlot::Member(owner, sym) => self.statics.insert((owner, sym), v),
        };
        if let Some(old) = old {
            self.gc_release(&old);
        }
    }

    fn run_initializer(&mut self, job: &Initializer, root: NodeIndex) {
        let Some(expr) = job.expr else { return };
        let _roots = crate::gc::TemporaryRoots::new(self);
        let mut f = job.frame(root);
        let local_consts: Vec<_> = job.local_consts.iter().map(|&(_, v)| v).collect();
        self.populate_proc_local_consts(&mut f, &local_consts);
        match self.eval(&mut f, expr) {
            Ok(v) => self.write_initializer_slot(job.slot, root, v),
            Err(e) => self.report(&e),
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
                            cur = self.parent_type_of(c);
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
        let hot_entry: Option<Option<&'static dm::objtree::VarValue>> =
            if !self.hot_var_types.is_empty() && self.hot_var_types.contains(&root_idx) {
                self.hot_var_decls.get(&(root_idx, sym)).map(|entry| match entry {
                    HotVarEntry::Defined { value, .. } => Some(*value),
                    HotVarEntry::Removed => None,
                })
            } else {
                None
            };
        let (val, implied) = match hot_entry {
            Some(None) => return Ok(None),
            Some(Some(val)) => {
                let implied = self.declared_type_sym(root_idx, sym);
                (val, implied)
            }
            None => {
                let root = self.tree.root().get();
                let Some(var) = root.vars.get(self.sym_str(sym)) else {
                    return Ok(None);
                };
                let implied = var
                    .declaration
                    .as_ref()
                    .and_then(|d| self.tree_path_type(&d.var_type.type_path));
                (&var.value, implied)
            }
        };
        // A global initializer may read global.vars, including its own slot.
        // Start at null. A direct new expression installs its own marker during New().
        self.globals.insert(sym, Value::Null);
        let mut f = Frame::new(Value::Null, Value::Null);
        f.implied = implied;
        if matches!(
            &val.expression,
            Some(Expression::Base { term, follow })
                if follow.is_empty()
                    && matches!(
                        term.elem,
                        Term::NewImplicit { .. }
                            | Term::NewPrefab { .. }
                            | Term::NewMiniExpr { .. }
                    )
        ) {
            f.set_init_global(Some(sym));
        }
        let v = self.eval_var_value(&mut f, val)?;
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
                        match entry {
                            HotVarEntry::Defined {
                                decl_flags: Some(flags),
                                ..
                            } => return flags.is_static().then_some(t),
                            HotVarEntry::Defined {
                                decl_flags: None, ..
                            }
                            | HotVarEntry::Removed => {
                                cur = self.parent_type_of(t);
                                continue;
                            }
                        }
                    }
                }
            }
            if let Some(var) = self.ty(t).vars.get(name) {
                if let Some(decl) = &var.declaration {
                    return decl.var_type.flags.is_static().then_some(t);
                }
            }
            cur = self.parent_type_of(t);
        }
        None
    }

    pub(crate) fn get_static_sym(&mut self, owner: NodeIndex, sym: Sym) -> RtResult<Value> {
        let key = (owner, sym);
        if let Some(v) = self.statics.get(&key) {
            return Ok(v.clone());
        }
        let (val, implied) = if !self.hot_var_types.is_empty() && self.hot_var_types.contains(&owner) {
            match self.hot_var_decls.get(&(owner, sym)) {
                Some(HotVarEntry::Defined { value, .. }) => {
                    let implied = self.declared_type_sym(owner, sym);
                    (*value, implied)
                }
                Some(HotVarEntry::Removed) => return Ok(Value::Null),
                None => {
                    let Some(var) = self.ty(owner).vars.get(self.sym_str(sym)) else {
                        return Ok(Value::Null);
                    };
                    let implied = var
                        .declaration
                        .as_ref()
                        .and_then(|d| self.tree_path_type(&d.var_type.type_path));
                    (&var.value, implied)
                }
            }
        } else {
            let Some(var) = self.ty(owner).vars.get(self.sym_str(sym)) else {
                return Ok(Value::Null);
            };
            let implied = var
                .declaration
                .as_ref()
                .and_then(|d| self.tree_path_type(&d.var_type.type_path));
            (&var.value, implied)
        };
        // Pre-insert Null for re-entrancy safety if the initializer reads this static.
        self.statics.insert(key, Value::Null);
        let mut f = Frame::new(Value::Null, Value::Null);
        f.set_ctx_ty(Some(owner));
        f.implied = implied;
        let v = self.eval_var_value(&mut f, val)?;
        self.gc_retain(&v);
        if let Some(old) = self.statics.insert(key, v.clone()) {
            self.gc_release(&old);
        }
        Ok(v)
    }

    #[inline]
    fn vm_cache_key(&self) -> VmCacheKey {
        self.vm_id
    }

    pub(crate) fn clear_vm_vars_caches(&self) {
        let key = self.vm_cache_key();
        let tree_ptr = self.tree as *const ObjectTree as usize;
        if CONST_EMPTY_FAST.get().0 == key {
            CONST_EMPTY_FAST.set((0, true));
        }
        VARS_CACHE.with_borrow_mut(|cache| {
            if cache.last.as_ref().is_some_and(|(k, ..)| *k == key) {
                cache.last = None;
            }
            cache.mru.retain(|(k, ..)| *k != key);
            if cache.mru.len() >= VARS_MRU_CAP {
                cache.mru.clear();
                cache.mru_next = 0;
            }
            cache.weak.retain(|(k, _), (_, w)| *k != key && w.strong_count() != 0);
            cache.global_proxy.remove(&key);
            cache.type_index.retain(|&(tp, _, _), _| tp != tree_ptr);
            cache.const_members.remove(&key);
            cache.global_consts.remove(&key);
            cache.list_tags.retain(|(k, _), w| *k != key && w.strong_count() != 0);
            cache.list_vars.retain(|_, w| w.strong_count() != 0);
        });
    }

    fn type_vars_index(&self, ty: NodeIndex) -> Rc<VarsKeyIndex> {
        let tree_ptr = self.tree as *const ObjectTree as usize;
        let epoch = self.type_tree_epoch;
        if self.hot_var_types.is_empty() {
            if let Some(hit) = VARS_CACHE.with_borrow(|c| c.type_index.get(&(tree_ptr, epoch, ty.index())).cloned()) {
                return hit;
            }
        }
        let mut items: Vec<Value> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::default();
        let mut cur = Some(ty);
        let root = self.tree.root().index();
        while let Some(t) = cur {
            if t == root {
                break;
            }
            let hot_t = !self.hot_var_types.is_empty() && self.hot_var_types.contains(&t);
            if hot_t {
                for (&(ht, sym), entry) in &self.hot_var_decls {
                    if ht == t && matches!(entry, HotVarEntry::Defined { .. }) {
                        let name = self.sym_str(sym);
                        if seen.insert(name) {
                            items.push(Value::str(name));
                        }
                    }
                }
            }
            for name in self.ty(t).vars.keys() {
                if hot_t
                    && self
                        .sym_opt(name.as_str())
                        .is_some_and(|s| self.hot_var_decls.contains_key(&(t, s)))
                {
                    continue;
                }
                if seen.insert(name.as_str()) {
                    items.push(Value::str(name.as_str()));
                }
            }
            cur = self.parent_type_of(t);
        }
        let index = Rc::new(VarsKeyIndex::new(items));
        if self.hot_var_types.is_empty() {
            VARS_CACHE.with_borrow_mut(|c| {
                c.type_index.insert((tree_ptr, epoch, ty.index()), index.clone());
            });
        }
        index
    }

    /// `datum.vars`: a lazy live proxy list of variable names (values read on demand).
    #[inline]
    fn vars_list_for_type(&mut self, id: ObjId, ty: NodeIndex) -> RtResult<Value> {
        let vm_key = self.vm_cache_key();
        if self.hot_var_types.is_empty() {
            let fast = VARS_CACHE.with_borrow(|cache| {
                if let Some((k, oid, oty, lr)) = &cache.last {
                    if *k == vm_key && *oid == id.0 && *oty == ty {
                        return Some(lr.clone());
                    }
                }
                None
            });
            if let Some(lr) = fast {
                return Ok(Value::List(lr));
            }
        }
        self.vars_list_slow(id, ty, vm_key)
    }

    #[cold]
    fn vars_list_slow(&mut self, id: ObjId, ty: NodeIndex, vm_key: VmCacheKey) -> RtResult<Value> {
        if self.hot_var_types.is_empty() {
            let cached = VARS_CACHE.with_borrow_mut(|cache| {
                for (k, oid, oty, lr) in &cache.mru {
                    if *k == vm_key && *oid == id.0 && *oty == ty {
                        let hit = lr.clone();
                        cache.last = Some((vm_key, id.0, ty, hit.clone()));
                        return Some(hit);
                    }
                }
                if let Some((oty, weak)) = cache.weak.get(&(vm_key, id.0)) {
                    if *oty == ty {
                        if let Some(lr) = weak.upgrade() {
                            cache.last = Some((vm_key, id.0, ty, lr.clone()));
                            if cache.mru.len() < VARS_MRU_CAP {
                                cache.mru.push((vm_key, id.0, ty, lr.clone()));
                            } else {
                                let slot = cache.mru_next % VARS_MRU_CAP;
                                cache.mru_next = cache.mru_next.wrapping_add(1);
                                cache.mru[slot] = (vm_key, id.0, ty, lr.clone());
                            }
                            return Some(lr);
                        }
                    }
                }
                None
            });
            if let Some(lr) = cached {
                return Ok(Value::List(lr));
            }
        }
        let keys = self.type_vars_index(ty);
        let mut list = DmList::default();
        list.set_vars_of(id);
        list.init_vars_keys(keys);
        let lr = ListCell::new_rc(list);
        if self.hot_var_types.is_empty() {
            VARS_CACHE.with_borrow_mut(|cache| {
                if cache.weak.len() == cache.weak.capacity() && cache.weak.len() >= 128 {
                    cache.weak.retain(|_, (_, w)| w.strong_count() != 0);
                }
                cache.weak.insert((vm_key, id.0), (ty, Rc::downgrade(&lr)));
                cache.last = Some((vm_key, id.0, ty, lr.clone()));
                if cache.mru.len() < VARS_MRU_CAP {
                    cache.mru.push((vm_key, id.0, ty, lr.clone()));
                } else {
                    let slot = cache.mru_next % VARS_MRU_CAP;
                    cache.mru_next = cache.mru_next.wrapping_add(1);
                    cache.mru[slot] = (vm_key, id.0, ty, lr.clone());
                }
            });
        }
        Ok(Value::List(lr))
    }

    /// `/list` and `/alist` `.vars`: canonical live proxy (`len`, `tag`, `type`, `parent_type`, `vars`).
    pub(super) fn list_vars_proxy(&self, target: &ListRef) -> Value {
        let ptr = Rc::as_ptr(target) as usize;
        if let Some(hit) = VARS_CACHE.with_borrow(|cache| {
            cache.list_vars.get(&ptr).and_then(|w| w.upgrade()).filter(|lr| {
                lr.borrow().list_vars_of().is_some_and(|t| Rc::ptr_eq(t, target))
            })
        }) {
            return Value::List(hit);
        }
        let keys = LIST_VARS_INDEX.with(Rc::clone);
        let mut list = DmList::default();
        list.set_list_vars_of(target.clone());
        list.init_vars_keys(keys);
        let lr = ListCell::new_rc(list);
        VARS_CACHE.with_borrow_mut(|cache| {
            if cache.list_vars.len() == cache.list_vars.capacity() && cache.list_vars.len() >= 64 {
                cache.list_vars.retain(|_, w| w.strong_count() != 0);
            }
            cache.list_vars.insert(ptr, Rc::downgrade(&lr));
        });
        Value::List(lr)
    }

    pub(crate) fn set_list_tag(&self, l: &ListRef, v: Value) -> RtResult<()> {
        let vm_key = self.vm_cache_key();
        let old = l.borrow().tag().map(|t| t.as_str().to_owned());
        if let Some(old_tag) = old {
            VARS_CACHE.with_borrow_mut(|cache| {
                if cache.list_tags.get(&(vm_key, old_tag.clone())).and_then(|w| w.upgrade()).is_some_and(|x| Rc::ptr_eq(&x, l)) {
                    cache.list_tags.remove(&(vm_key, old_tag));
                }
            });
        }
        match v {
            Value::Text(t) if !t.is_empty() => {
                let key_str = t.as_str().to_owned();
                l.borrow_mut().set_tag(Some(t));
                VARS_CACHE.with_borrow_mut(|cache| {
                    if cache.list_tags.len() == cache.list_tags.capacity() && cache.list_tags.len() >= 64 {
                        cache.list_tags.retain(|_, w| w.strong_count() != 0);
                    }
                    cache.list_tags.insert((vm_key, key_str), Rc::downgrade(l));
                });
            }
            _ => {
                l.borrow_mut().set_tag(None);
            }
        }
        Ok(())
    }

    pub(crate) fn locate_tagged_list(&self, tag: &str) -> Option<ListRef> {
        let vm_key = self.vm_cache_key();
        VARS_CACHE.with_borrow(|cache| {
            cache
                .list_tags
                .get(&(vm_key, tag.to_owned()))
                .and_then(|w| w.upgrade())
                .filter(|lr| lr.borrow().tag().is_some_and(|t| t.as_str() == tag))
        })
    }

    /// Prune deleted `ObjId` keys from an `/alist` and release their GC counts cleanly.
    #[inline]
    pub(crate) fn prune_alist_dead_refs(&mut self, l: &ListRef) -> usize {
        {
            let b = l.borrow();
            if !b.alist || !b.has_ref_keys || b.pruned_del_epoch == self.obj_del_epoch {
                return 0;
            }
        }
        self.prune_alist_dead_refs_slow(l)
    }

    #[cold]
    fn prune_alist_dead_refs_slow(&mut self, l: &ListRef) -> usize {
        let (has_any_ref, has_dead_ref) = {
            let b = l.borrow();
            let mut any_ref = false;
            let mut dead_ref = false;
            for v in &b.items {
                if let Value::Ref(id) = v {
                    any_ref = true;
                    if self.obj(*id).is_none() {
                        dead_ref = true;
                        break;
                    }
                }
            }
            (any_ref, dead_ref)
        };
        if !has_dead_ref {
            if let Ok(mut lm) = l.try_borrow_mut() {
                lm.mark_alist_pruned(has_any_ref, self.obj_del_epoch);
            }
            return 0;
        }
        let mode = self.gc_list_mode(l);
        let tracked = mode != crate::gc::GcListMode::None;
        let mut released = Vec::new();
        let del_epoch = self.obj_del_epoch;
        let pruned = l.borrow_mut().prune_dead_refs_with_epoch(
            |id| self.obj(id).is_some(),
            del_epoch,
            tracked.then_some(&mut released),
        );
        for old in released {
            self.gc_release_in_mode(mode, &old);
        }
        pruned
    }

    #[inline]
    pub(crate) fn is_global_const(&mut self, sym: Sym) -> bool {
        let vm_key = self.vm_cache_key();
        if let Some(hit) = VARS_CACHE.with_borrow(|c| c.global_consts.get(&vm_key).map(|set| set.contains(&sym))) {
            return hit;
        }
        self.is_global_const_slow(vm_key, sym)
    }

    #[cold]
    fn is_global_const_slow(&mut self, vm_key: VmCacheKey, sym: Sym) -> bool {
        let root = self.tree.root().index();
        let hot_root = !self.hot_var_types.is_empty() && self.hot_var_types.contains(&root);
        let mut set = HashSet::default();
        for (name, var) in &self.tree.root().get().vars {
            let s = self.intern(name.as_str());
            if hot_root && self.hot_var_decls.contains_key(&(root, s)) {
                continue;
            }
            if var.declaration.as_ref().is_some_and(|d| d.var_type.flags.is_const()) {
                set.insert(s);
            }
        }
        if hot_root {
            for (&(ht, s), entry) in &self.hot_var_decls {
                if ht == root
                    && matches!(
                        entry,
                        HotVarEntry::Defined { decl_flags: Some(flags), .. } if flags.is_const()
                    )
                {
                    set.insert(s);
                }
            }
        }
        let hit = set.contains(&sym);
        VARS_CACHE.with_borrow_mut(|c| {
            c.global_consts.insert(vm_key, Rc::new(set));
        });
        hit
    }

    #[inline]
    pub(crate) fn is_const_member_sym(&mut self, sym: Sym) -> bool {
        let (cached_vm_id, has_any) = CONST_EMPTY_FAST.get();
        if cached_vm_id == self.vm_id && !has_any {
            return false;
        }
        self.is_const_member_sym_slow(sym)
    }

    #[cold]
    fn is_const_member_sym_slow(&mut self, sym: Sym) -> bool {
        let vm_key = self.vm_cache_key();
        if let Some((has_any, hit)) = VARS_CACHE.with_borrow(|c| {
            c.const_members.get(&vm_key).map(|set| {
                let has_any = !set.is_empty();
                (has_any, has_any && set.contains(&sym))
            })
        }) {
            CONST_EMPTY_FAST.set((vm_key, has_any));
            return hit;
        }
        let root = self.tree.root().index();
        let mut set = HashSet::default();
        for ty in self.all_type_indices() {
            if ty == root {
                continue;
            }
            let hot_t = !self.hot_var_types.is_empty() && self.hot_var_types.contains(&ty);
            for (name, var) in &self.ty(ty).vars {
                if var.value.location.is_builtins() {
                    continue;
                }
                let s = self.intern(name.as_str());
                if hot_t && self.hot_var_decls.contains_key(&(ty, s)) {
                    continue;
                }
                if var.declaration.as_ref().is_some_and(|d| d.var_type.flags.is_const()) {
                    set.insert(s);
                }
            }
        }
        if !self.hot_var_decls.is_empty() {
            for (&(ht, s), entry) in &self.hot_var_decls {
                if ht != root
                    && matches!(
                        entry,
                        HotVarEntry::Defined { decl_flags: Some(flags), .. } if flags.is_const()
                    )
                {
                    set.insert(s);
                }
            }
        }
        let has_any = !set.is_empty();
        let found = has_any && set.contains(&sym);
        CONST_EMPTY_FAST.set((vm_key, has_any));
        VARS_CACHE.with_borrow_mut(|c| {
            c.const_members.insert(vm_key, Rc::new(set));
        });
        found
    }

    fn const_decl_owner(&self, ty: NodeIndex, name: &str) -> Option<NodeIndex> {
        let root = self.tree.root().index();
        let sym = (!self.hot_var_types.is_empty())
            .then(|| self.sym_opt(name))
            .flatten();
        let mut cur = Some(ty);
        while let Some(t) = cur {
            if t == root {
                return None;
            }
            if let Some(s) = sym {
                if self.hot_var_types.contains(&t) {
                    if let Some(entry) = self.hot_var_decls.get(&(t, s)) {
                        match entry {
                            HotVarEntry::Defined {
                                decl_flags: Some(flags),
                                ..
                            } => return flags.is_const().then_some(t),
                            HotVarEntry::Defined {
                                decl_flags: None, ..
                            }
                            | HotVarEntry::Removed => {
                                cur = self.parent_type_of(t);
                                continue;
                            }
                        }
                    }
                }
            }
            if let Some(decl) = self.ty(t).vars.get(name).and_then(|v| v.declaration.as_ref()) {
                return decl.var_type.flags.is_const().then_some(t);
            }
            cur = self.parent_type_of(t);
        }
        None
    }

    /// Like datum.vars, global.vars is a live keyed view with snapshot copies.
    pub(super) fn global_vars_list(&mut self) -> RtResult<Value> {
        let root = self.tree.root().index();
        let no_hot = self.hot_var_types.is_empty() || !self.hot_var_types.contains(&root);
        let vm_key = self.vm_cache_key();
        if no_hot {
            if let Some(lr) = VARS_CACHE.with_borrow(|c| c.global_proxy.get(&vm_key).cloned()) {
                return Ok(Value::List(lr));
            }
        }
        let tree_ptr = self.tree as *const ObjectTree as usize;
        let keys = if no_hot {
            if let Some(idx) = VARS_CACHE.with_borrow(|c| c.global_index.get(&tree_ptr).cloned()) {
                idx
            } else {
                let mut items = Vec::with_capacity(GLOBAL_VARS_BUILTINS.len() + self.tree.root().get().vars.len());
                let mut seen: HashSet<&str> = HashSet::default();
                for &name in GLOBAL_VARS_BUILTINS {
                    if self.tree.root().get().vars.contains_key(name) && seen.insert(name) {
                        items.push(Value::str(name));
                    }
                }
                for (name, var) in &self.tree.root().get().vars {
                    if !var.value.location.is_builtins() && seen.insert(name.as_str()) {
                        items.push(Value::str(name.as_str()));
                    }
                }
                let idx = Rc::new(VarsKeyIndex::new(items));
                VARS_CACHE.with_borrow_mut(|c| {
                    c.global_index.insert(tree_ptr, idx.clone());
                });
                idx
            }
        } else {
            let mut items = Vec::with_capacity(GLOBAL_VARS_BUILTINS.len() + self.tree.root().get().vars.len());
            let mut seen: HashSet<&str> = HashSet::default();
            for &name in GLOBAL_VARS_BUILTINS {
                if self.tree.root().get().vars.contains_key(name)
                    && !self
                        .sym_opt(name)
                        .is_some_and(|s| matches!(self.hot_var_decls.get(&(root, s)), Some(HotVarEntry::Removed)))
                    && seen.insert(name)
                {
                    items.push(Value::str(name));
                }
            }
            for (name, var) in &self.tree.root().get().vars {
                if !var.value.location.is_builtins()
                    && !self
                        .sym_opt(name.as_str())
                        .is_some_and(|s| matches!(self.hot_var_decls.get(&(root, s)), Some(HotVarEntry::Removed)))
                    && seen.insert(name.as_str())
                {
                    items.push(Value::str(name.as_str()));
                }
            }
            for (&(ht, sym), entry) in &self.hot_var_decls {
                if ht == root && matches!(entry, HotVarEntry::Defined { .. }) {
                    let s = self.sym_str(sym);
                    if seen.insert(s) {
                        items.push(Value::str(s));
                    }
                }
            }
            Rc::new(VarsKeyIndex::new(items))
        };
        let mut list = DmList::default();
        list.global_vars = true;
        list.init_vars_keys(keys);
        let lr = ListCell::new_rc(list);
        if no_hot {
            VARS_CACHE.with_borrow_mut(|c| {
                c.global_proxy.insert(vm_key, lr.clone());
            });
        }
        Ok(Value::List(lr))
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
            || (o.kind == Kind::Client && sym == sym::INACTIVITY)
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
            Value::Path(t) => return Ok(self.initial_type_var_opt(*t, sym)?.unwrap_or(Value::Null)),
            Value::List(l) if sym == sym::LEN => {
                self.prune_alist_dead_refs(l);
                return Ok(Value::Num(self.list_len(l) as f32));
            }
            Value::List(l) if sym == sym::TYPE && l.borrow().filters_of().is_none() => {
                return Ok(Value::Path(self.list_type(l)));
            }
            Value::List(l) if sym == sym::PARENT_TYPE && l.borrow().filters_of().is_none() => {
                return Ok(Value::Null);
            }
            Value::List(l) if sym == sym::TAG && l.borrow().filters_of().is_none() => {
                return Ok(l.borrow().tag().cloned().map(Value::Text).unwrap_or(Value::Null));
            }
            Value::List(l) if sym == sym::VARS && l.borrow().filters_of().is_none() => {
                return Ok(self.list_vars_proxy(l));
            }
            // A verb or proc used as a value (`for(var/procpath/P in verbs)`):
            // its `set` settings, as BYOND exposes them on /procpath.
            Value::ProcRef(pr) => return Ok(self.proc_var(pr, self.sym_str(sym))),
            Value::Null => return err(format!("Cannot read null.{}", self.sym_str(sym))),
            other => return err(format!("Cannot read {}.{}", other.type_name(), self.sym_str(sym))),
        };
        let Some(o) = self.obj(id) else {
            return err(format!("Cannot read deleted object.{}", self.sym_str(sym)));
        };
        let (ty, kind) = (o.ty, o.kind);
        if kind == Kind::Datum {
            let special_flags = self.type_flags.get(ty.index()).copied().unwrap_or(0);
            if (special_flags & (tflags::PIXLOC | tflags::SAVEFILE | tflags::VECTOR | tflags::DM_FILTER)) != 0 {
                if (special_flags & tflags::DM_FILTER) != 0 {
                    return self.get_filter_field(id, sym);
                }
                if (special_flags & tflags::PIXLOC) != 0 {
                    if let Some(v) = self.pixloc_get(id, self.sym_str(sym)) {
                        return Ok(v);
                    }
                }
                if (special_flags & tflags::SAVEFILE) != 0 && !self.ext.sf.handles.is_empty() {
                    if let Some(v) = self.savefile_var(id, self.sym_str(sym)) {
                        return Ok(v);
                    }
                }
                if sym == sym::SIZE && (special_flags & tflags::VECTOR) != 0 {
                    let (v, _) = self.vector_parts(id);
                    let (x, y, z) = (f64::from(v[0]), f64::from(v[1]), f64::from(v[2]));
                    return Ok(Value::Num((x * x + y * y + z * z).sqrt() as f32));
                }
            }
        }
        match sym {
            sym::TYPE => return Ok(Value::Path(ty)),
            sym::PARENT_TYPE => return Ok(self.parent_type_of(ty).map(Value::Path).unwrap_or(Value::Null)),
            // An image's loc is a plain var: images are never in contents.
            sym::LOC if !kind.is_atom() && o.vars.contains_sym(sym::LOC) => return Ok(self.live(o.vars.get_sym(sym::LOC).cloned().unwrap_or(Value::Null))),
            sym::LOC => return Ok(o.loc.map(Value::Ref).unwrap_or(Value::Null)),
            sym::CONTENTS if kind.is_atom() || kind == Kind::World => {
                return Ok(self.contents_list(id));
            }
            sym::VARS => return self.vars_list_for_type(id, ty),
            sym::VIS_CONTENTS if self.is_vis_holder(id) => {
                return Ok(self.ensure_vis_contents_list(id).map(Value::List).unwrap_or(Value::Null));
            }
            sym::VIS_LOCS if self.has_vis_locs(id) => {
                return Ok(self.ensure_vis_locs_list(id).map(Value::List).unwrap_or(Value::Null));
            }
            sym::PIXLOC if kind.is_atom() => {
                return match self.atom_pixloc(id) {
                    Some((x, y, z)) => self.new_pixloc(x, y, z),
                    None => Ok(Value::Null),
                };
            }
            sym::BOUNDS if kind.is_movable() => {
                let (tw, th) = self.world_icon_size();
                let num = |s: Sym, def: i32| o.vars.get_sym(s).and_then(Value::as_num).map_or(def, |n| n as i32);
                let bx = num(sym::BOUND_X, 0);
                let by = num(sym::BOUND_Y, 0);
                let bw = num(sym::BOUND_WIDTH, i32::from(tw));
                let bh = num(sym::BOUND_HEIGHT, i32::from(th));
                return Ok(if bx == 0 && by == 0 {
                    Value::str(&format!("{bw},{bh}"))
                } else {
                    Value::str(&format!("{},{} to {},{}", bx + 1, by + 1, bx + bw, by + bh))
                });
            }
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
                sym::CACHE_LIFESPAN => return err("Cannot read from world.cache_lifespan."),
                sym::EXECUTOR => return err("Cannot read from world.executor."),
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
                    // Report elapsed percentage of the real tick duration (matching BYOND).
                    // Game MCs (such as /tg/) already subtract `world.map_cpu` via
                    // TICK_LIMIT_RUNNING; shrinking this denominator by `avg_map_ms`
                    // double-deducts map time and starves subsystems under high pop.
                    let budget_ms = lag * 100.0 * scale;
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
        if sym == sym::COLOR && (kind.is_atom() || kind == Kind::Appearance
            || (self.has_type_flag(o.ty, tflags::IMAGE) && !self.has_type_flag(o.ty, tflags::MUTABLE_APPEARANCE)))
        {
            // BYOND returns a copy of the matrix. Editing it must not mutate the appearance.
            if let Some(Value::List(color)) = o.vars.get_sym(sym::COLOR) {
                let color = color.borrow();
                if color.items.len() == 20 {
                    return Ok(Value::list(color.items.to_vec()));
                }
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
        if kind == Kind::Client && sym == sym::INACTIVITY {
            let idle = self
                .clients
                .get(&id)
                .map_or(0.0, |c| (self.time - c.last_action).max(0.0));
            return Ok(Value::Num(idle));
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
                        r.mark_atom_view();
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
                        r.mark_atom_view();
                    }
                }
                if sym == sym::FILTERS {
                    if let Value::List(r) = &l { r.borrow_mut().set_filters_of(id); }
                }
                if sym == sym::VERBS {
                    if let Value::List(r) = &l {
                        r.borrow_mut().set_verbs_of(id);
                        r.mark_atom_view();
                    }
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
                        l.mark_atom_view();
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
                        if let Value::List(r) = &copy {
                            r.borrow_mut().set_verbs_of(id);
                            r.mark_atom_view();
                        }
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
            if let Value::List(r) = &l {
                r.borrow_mut().set_verbs_of(id);
                r.mark_atom_view();
            }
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
                if sym == sym::VARS || self.is_global_const(sym) {
                    return err(format!("Cannot modify {}.", self.sym_str(sym)));
                }
                self.gc_retain(&v);
                if let Some(old) = self.globals.insert(sym, v) {
                    self.gc_release(&old);
                }
                return Ok(());
            }
            Value::List(l) if sym == sym::LEN => {
                return self.set_list_len(l, v);
            }
            Value::List(l) if sym == sym::TAG && l.borrow().filters_of().is_none() => {
                return self.set_list_tag(l, v);
            }
            Value::List(l)
                if matches!(sym, sym::TYPE | sym::PARENT_TYPE | sym::VARS)
                    && l.borrow().filters_of().is_none() =>
            {
                return err(format!("Cannot write to list.{}.", self.sym_str(sym)));
            }
            other => return err(format!("Cannot modify {}.{}.", other.type_name(), self.sym_str(sym))),
        };
        let Some((ty, kind)) = self.obj(id).map(|o| (o.ty, o.kind)) else {
            return err(format!("Cannot modify deleted object.{}", self.sym_str(sym)));
        };
        if sym == sym::VARS {
            return err("Cannot write to datum.vars.");
        }
        let special_flags = self.type_flags.get(ty.index()).copied().unwrap_or(0);
        if (special_flags & (tflags::PIXLOC | tflags::SAVEFILE | tflags::VECTOR | tflags::DM_FILTER)) != 0 {
            if (special_flags & tflags::DM_FILTER) != 0 {
                return self.set_filter_field_sym(id, sym, v);
            }
            if (special_flags & tflags::PIXLOC) != 0 {
                let field = match sym {
                    sym::X => Some("x"),
                    sym::Y => Some("y"),
                    sym::Z => Some("z"),
                    sym::STEP_X => Some("step_x"),
                    sym::STEP_Y => Some("step_y"),
                    sym::LOC => Some("loc"),
                    _ => None,
                };
                if let Some(name) = field {
                    if self.pixloc_set(id, name, &v)? {
                        return Ok(());
                    }
                }
            }
            if (special_flags & tflags::SAVEFILE) != 0 && self.ext.sf.handles.contains_key(&id) {
                if sym == sym::DIR {
                    return err("Cannot write to file.dir.");
                }
                let field = match sym {
                    sym::CD => Some("cd"),
                    sym::EOF => Some("eof"),
                    sym::BYOND_VERSION => Some("byond_version"),
                    sym::BYOND_BUILD => Some("byond_build"),
                    _ => None,
                };
                if let Some(name) = field {
                    if self.savefile_set_var(id, name, &v) {
                        return Ok(());
                    }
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
                        let (x, y, z) = (f64::from(values[0]), f64::from(values[1]), f64::from(values[2]));
                        let size = (x * x + y * y + z * z).sqrt();
                        if size != 0.0 {
                            let scale = f64::from(v.as_num().unwrap_or(0.0)) / size;
                            values = values.map(|c| (f64::from(c) * scale) as f32);
                        }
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
        if k == Kind::Client && sym == sym::INACTIVITY {
            return err("Cannot write to client.inactivity.");
        }
        if k == Kind::Client && matches!(sym, sym::FPS | sym::TICK_LAG) {
            self.set_client_tick(id, sym, &v);
            return Ok(());
        }
        // world.fps and world.tick_lag set each other.
        if k == Kind::World && matches!(sym, sym::FPS | sym::TICK_LAG) {
            let (fps, lag) = match v {
                Value::Num(n) if n.is_finite() && n != 0.0 => {
                    if n < 0.0 {
                        (1000.0, 0.01)
                    } else if sym == sym::FPS {
                        let ms = ((1000.0 / n) as i64).max(1);
                        let lag = ms as f32 / 100.0;
                        let fps = (1000.0 / ms as f32).round().clamp(1.0, 1000.0);
                        (fps, lag)
                    } else {
                        let lag = n.max(0.01);
                        let fps = (10.0 / lag).round();
                        (fps, lag)
                    }
                }
                _ => (10.0, 1.0),
            };
            let o = self.obj_mut(id).unwrap();
            o.vars.insert_sym(sym::FPS, Value::Num(fps));
            o.vars.insert_sym(sym::TICK_LAG, Value::Num(lag));
            return Ok(());
        }
        if k == Kind::World && matches!(sym, sym::MAXX | sym::MAXY | sym::MAXZ) {
            let n = v.as_num().unwrap_or(0.0).clamp(0.0, 32767.0) as i32;
            let name = self.sym_str(sym).to_string();
            return self.resize_world(&name, n);
        }
        if k == Kind::World
            && matches!(
                sym,
                sym::TURF
                    | sym::AREA
                    | sym::BYOND_VERSION
                    | sym::BYOND_BUILD
                    | sym::SYSTEM_TYPE
                    | sym::REALTIME
                    | sym::TIMEOFDAY
                    | sym::CPU
                    | sym::PORT
                    | sym::INTERNET_ADDRESS
                    | sym::REACHABLE
                    | sym::ICON_SIZE
                    | sym::MAP_FORMAT
                    | sym::LOOP_CHECKS
                    | sym::URL
                    | sym::TICK_USAGE
            )
        {
            return err(format!("Cannot write to world.{}.", self.sym_str(sym)));
        }
        if k == Kind::World && self.sym_str(sym) == "hub_password" {
            self.hub_password_written = true;
        }
        if sym == sym::BOUNDS && k.is_movable() {
            let (tw, th) = self.world_icon_size();
            let (bx, by, bw, bh) = parse_atom_bounds(&v, i32::from(tw), i32::from(th));
            {
                let o = self.obj_mut(id).unwrap();
                o.vars.insert_sym(sym::BOUND_X, Value::Num(bx as f32));
                o.vars.insert_sym(sym::BOUND_Y, Value::Num(by as f32));
                o.vars.insert_sym(sym::BOUND_WIDTH, Value::Num(bw as f32));
                o.vars.insert_sym(sym::BOUND_HEIGHT, Value::Num(bh as f32));
            }
            self.sync_oversized_transform(id);
            self.sync_bounds_locs(id);
            return Ok(());
        }
        if sym == sym::GENDER && (atom || special_flags & tflags::IMAGE != 0 || k == Kind::Client) {
            let valid = matches!(
                &v,
                Value::Text(t) if matches!(t.as_str(), "male" | "female" | "neuter" | "plural")
            );
            if !valid {
                return err("bad gender");
            }
        }
        match sym {
            sym::LOC if !atom => {}
            sym::LOC if matches!(k, Kind::Turf | Kind::Area) => {
                return err("Cannot write to atom.loc.");
            }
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
        if self.is_const_member_sym(sym) {
            if let Some(owner) = self.const_decl_owner(ty, self.sym_str(sym)) {
                return err(format!("Cannot write to {}/var/const/{}", self.type_path(owner), self.sym_str(sym)));
            }
        }
        if let Some(owner) = self.static_owner_sym(ty, sym) {
            self.gc_retain(&v);
            if let Some(old) = self.statics.insert((owner, sym), v) {
                self.gc_release(&old);
            }
            return Ok(());
        }
        let v = if k == Kind::World {
            match sym {
                sym::NAME | sym::STATUS => match v {
                    Value::Text(_) => v,
                    _ => Value::Null,
                },
                sym::MOB => match v {
                    Value::Path(p) if self.kind_of_type(p) == Kind::Mob => v,
                    _ => Value::Null,
                },
                sym::VISIBILITY => Value::Num(f32::from(v.truthy())),
                sym::GAME_STATE => Value::Num(((v.as_num().unwrap_or(0.0) as i32) & 1) as f32),
                _ => v,
            }
        } else if converts_on_write(sym) && !kept_as_written(sym, &v) {
            self.stored_value(k, special_flags, sym, v)
        } else {
            v
        };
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
                        Value::Null | Value::Num(_) => Value::list(Vec::new()),
                        Value::Text(ref t) if t.is_empty() => Value::list(Vec::new()),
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
                        Value::Null | Value::Num(_) => Value::list(Vec::new()),
                        Value::Text(ref t) if t.is_empty() => Value::list(Vec::new()),
                        Value::List(l) => Value::List(ListCell::new_rc(l.borrow().copy())),
                        other => Value::list(vec![other]),
                    };
                    if let Value::List(r) = &l {
                        self.adopt_overlay_list(id, r)?;
                        r.mark_atom_view();
                    }
                    l
                }
            } else if sym == sym::VERBS {
                if k != Kind::Client {
                    return err("Cannot write to atom.verbs.");
                }
                let items = self.validate_verbs_assign(&v)?;
                let copy = Value::list(items);
                if let Value::List(r) = &copy {
                    r.borrow_mut().set_verbs_of(id);
                    r.mark_atom_view();
                }
                copy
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
        let appearance_color = sym == sym::COLOR && (atom || (self.has_type_flag(ty, tflags::IMAGE)
            && !(matches!(v, Value::List(_)) && self.has_type_flag(ty, tflags::MUTABLE_APPEARANCE))));
        let anchored_truthy = k.is_movable() && sym == self.sym_anchored && v.truthy();
        let (v, alpha) = if appearance_color { crate::appearance::normalize_color(&v) } else { (v, None) };
        let world_name_update = (k == Kind::World && sym == sym::NAME && !self.standby_mode).then(|| match &v {
            Value::Text(t) => crate::text::strip_markers(&t.flat()),
            _ => String::new(),
        });
        self.gc_assign_own_sym(id, sym, v);
        if let Some(name) = world_name_update {
            crate::byond_native::set_world_name(&name);
        }
        if k.is_movable()
            && (matches!(sym, sym::TRANSFORM | sym::ICON | sym::BOUND_WIDTH | sym::BOUND_HEIGHT)
                || (matches!(
                    sym,
                    sym::BOUND_X | sym::BOUND_Y | sym::PIXEL_X | sym::PIXEL_Y | sym::PIXEL_W | sym::PIXEL_Z
                ) && !self.ext.oversized_entries.is_empty()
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
        if k == Kind::Client && sym == sym::EYE {
            self.note_early_view_client_eye_changed(id);
        }
        if k.is_movable() && matches!(sym, sym::STEP_X | sym::STEP_Y | sym::BOUND_X | sym::BOUND_Y | sym::BOUND_WIDTH | sym::BOUND_HEIGHT) {
            if matches!(sym, sym::STEP_X | sym::STEP_Y) {
                self.obj_mut(id).unwrap().cell_step = false;
                self.invalidate_appearance_json_cache(id);
                self.note_early_view_atom_moved(id);
            }
            self.sync_bounds_locs(id);
        } else if k.is_movable() && sym == sym::MOUSE_DRAG_POINTER {
            self.invalidate_appearance_json_cache(id);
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
        if let Some(k) = f.get_static(sym) {
            return Ok(Place::ProcStatic(k));
        }
        if let (Value::Null, Some(t)) = (&f.src, f.ctx_ty()) {
            if !f.has_local(sym) {
                if let Some(owner) = self.static_owner_sym(t, sym) {
                    return Ok(Place::Static(owner, sym));
                }
            }
        }
        if let Some(slot) = f.slot_of(sym) {
            return Ok(Place::LocalSlot(slot, sym));
        }
        if f.get_local(sym).is_some() {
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
        if matches!(p, Place::Special(Special::Src)) && f.dead_catch().is_some() {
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
                .proc_version()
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
                    if let Some(value) = f.get_local(sym) {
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
            Place::Local(n) => Ok(f.get_local(*n).cloned().unwrap_or(Value::Null)),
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
            Place::ListLen(l) => {
                self.prune_alist_dead_refs(l);
                Ok(Value::Num(self.list_len(l) as f32))
            }
            Place::Deref(t) => self.pointer_read(f, t),
            Place::OverloadIdx(v, i) => {
                if let Some(id) = self.savefile_id(v) {
                    return self.savefile_entry(id, i);
                }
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
                if let Some(old) = f.insert_local(*n, v) {
                    self.gc_release(&old);
                }
                // `args[i]` is the same variable while this frame's args view
                // exists, so a parameter write updates both.
                if f.args_used.get() {
                    let current = f.get_local(*n).cloned();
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
                f.set_dead_catch(None);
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
                if self.is_global_const(*n) {
                    return err(format!("Cannot modify {}.", self.sym_str(*n)));
                }
                self.gc_retain(&v);
                if let Some(old) = self.globals.insert(*n, v) {
                    self.gc_release(&old);
                }
            }
            Place::ListIdx(l, i) => {
                if l.borrow().client_list().is_some() || l.borrow().verbs_of().is_some() {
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
                if l.borrow().global_vars {
                    if let Value::Text(name) = i {
                        let sym = self.intern(name.as_str());
                        if sym == sym::VARS || self.is_global_const(sym) {
                            return err(format!("Cannot modify {}.", self.sym_str(sym)));
                        }
                        self.gc_retain(&v);
                        if let Some(old) = self.globals.insert(sym, v) {
                            self.gc_release(&old);
                        }
                        return Ok(());
                    }
                    return err("cannot write to indexed value in this type of list");
                }
                if let Some(target) = l.borrow().list_vars_of().cloned() {
                    if let Value::Text(name) = i {
                        let sym = self.intern(name.as_str());
                        return match sym {
                            sym::LEN | sym::TAG | sym::TYPE | sym::PARENT_TYPE | sym::VARS => {
                                self.set_var_sym(&Value::List(target), sym, v)
                            }
                            _ => err(format!("undefined variable list/var/{}", name.as_str())),
                        };
                    }
                    return err("cannot write to indexed value in this type of list");
                }
                if let Some(id) = l.borrow().vars_of() {
                    if let Value::Text(name) = i {
                        return self.set_var(&Value::Ref(id), name.as_str(), v);
                    }
                    return err("cannot write to indexed value in this type of list");
                }
                if l.borrow().contents_of().is_some() || l.borrow().appearances().is_some() {
                    return err("cannot write to indexed value in this type of list");
                }
                if l.borrow().filters_of().is_some() {
                    self.set_filter_at(l, i, v)?;
                    self.bump_appearance_rev_for_list(l);
                    return Ok(());
                }
                self.prune_alist_dead_refs(l);
                self.gc_list_retain_item(l, &v);
                let mut released = Vec::new();
                let mut register_alist_key = false;
                let key_is_live = match i {
                    Value::Ref(id) => self.obj(*id).is_some(),
                    _ => true,
                };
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
                            if let Some(association) = lm.assoc.remove_value(&old) {
                                released.push(association);
                            }
                            released.push(old);
                        }
                        key => {
                            if alist && matches!(key, Value::Ref(_)) {
                                register_alist_key = true;
                            }
                            if let Some(old) = lm.put_alist_assoc(key, v, key_is_live, || {
                                self.gc_list_retain_item(l, key);
                            }) {
                                released.push(old);
                            }
                        }
                    }
                }
                if register_alist_key {
                    self.register_alist_ref_key(l, i);
                }
                for old in released {
                    self.gc_list_release_item(l, &old);
                }
                self.bump_appearance_rev_for_list(l);
            }
            Place::Deref(t) => return self.pointer_write(f, &t.clone(), v),
            Place::OverloadIdx(target, i) => {
                if let Some(id) = self.savefile_id(target) {
                    return self.set_savefile_entry(id, i, &v);
                }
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
        if l.borrow().args_of().is_some() || l.borrow().is_vars_proxy() {
            return err("special list may not be cut");
        }
        self.prune_alist_dead_refs(l);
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
        let raw = v.as_num().unwrap_or(0.0);
        let raw_len = raw.max(0.0) as usize;
        {
            let list = l.borrow();
            if list.alist && raw_len > 0 {
                return err("length of strict associative list can only be set to 0");
            }
            if (list.client_list().is_some() || list.verbs_of().is_some()) && raw_len > list.items.len() {
                return err("list index out of bounds");
            }
        }
        let n = self.list_room(raw).unwrap_or(0);
        let mut released = Vec::new();
        {
            let mut list = l.borrow_mut();
            if n < list.items.len() {
                let removed: Vec<_> = list.items.drain(n..).collect();
                for item in removed {
                    if let Some(association) = list.assoc.remove_value(&item) {
                        released.push(association);
                    }
                    released.push(item);
                }
                list.clear_alist_if_empty(self.obj_del_epoch);
            } else if n > list.items.len() {
                let extra = n - list.items.len();
                if list.items.try_reserve_exact(extra).is_err() {
                    self.out_of_memory();
                    let removed: Vec<_> = list.items.drain(..).collect();
                    for item in removed {
                        if let Some(association) = list.assoc.remove_value(&item) {
                            released.push(association);
                        }
                        released.push(item);
                    }
                } else {
                    list.items.resize(n, Value::Null);
                }
            }
        }
        for old in released {
            self.gc_list_release_item(l, &old);
        }
        self.bump_appearance_rev_for_list(l);
        Ok(())
    }

    pub(crate) fn out_of_memory(&self) {
        if !self.out_of_memory_logged.replace(true) {
            self.emit_world_log("BUG: Out of memory.");
        }
    }

    /// The length a list gets, None with one line in the log when BYOND has no memory for it.
    pub(crate) fn list_room(&self, len: f32) -> Option<usize> {
        const MAX_LEN: usize = 1 << 26;
        let len = len.max(0.0) as usize;
        if len > MAX_LEN {
            self.out_of_memory();
            return None;
        }
        Some(len)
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
            if !list.has_index_hooks() && !list.alist {
                return self.list_get_plain(&list, i);
            }
        }
        self.prune_alist_dead_refs(l);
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
                return Ok(self.get_global(name.as_str())?.unwrap_or(Value::Null));
            }
        }
        if let Some(target) = l.borrow().list_vars_of().cloned() {
            if let Value::Text(name) = i {
                let sym = self.intern(name.as_str());
                if sym == sym::VARS {
                    return Ok(Value::List(l.clone()));
                }
                return match sym {
                    sym::LEN | sym::TAG | sym::TYPE | sym::PARENT_TYPE => {
                        self.get_var_sym(&Value::List(target), sym)
                    }
                    _ => err(format!("undefined variable list/var/{}", name.as_str())),
                };
            }
        }
        if let (Some(id), Value::Text(name)) = (l.borrow().vars_of(), i) {
            if name.as_str() == "vars" {
                if self.obj(id).is_none() {
                    return err("Cannot read deleted object.vars");
                }
                return Ok(Value::List(l.clone()));
            }
            return self.get_var(&Value::Ref(id), name.as_str());
        }
        let lb = l.borrow();
        if (lb.client_list().is_some() || lb.verbs_of().is_some()) && !matches!(i, Value::Num(_)) {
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
            Value::Num(_) if lb.alist => Ok(self.live(lb.assoc.get_value(i).cloned().unwrap_or(Value::Null))),
            Value::Num(n) => {
                let idx = *n as usize;
                if idx == 0 || idx > lb.items.len() {
                    return err("list index out of bounds");
                }
                Ok(self.live(lb.items[idx - 1].clone()))
            }
            key => Ok(self.live(lb.assoc.get_value(key).cloned().unwrap_or(Value::Null))),
        }
    }

    /// The declared parameter at `index`, if the 0-based slot is one.
    fn parameter_name(&self, f: &Frame, index: usize) -> Option<&'static str> {
        let (ty, idx, pname) = f.proc?;
        let pv = f
            .proc_version()
            .or_else(|| f.cproc.as_ref().map(|cp| cp.version))
            .or_else(|| self.active_proc_at(ty, idx, pname))?;
        pv.parameters.iter().take_while(|p| p.name != "...").nth(index).map(|p| p.name.as_str())
    }

    fn parameter_index(&self, f: &Frame, name: &str) -> Option<usize> {
        let (ty, idx, pname) = f.proc?;
        let pv = f
            .proc_version()
            .or_else(|| f.cproc.as_ref().map(|cp| cp.version))
            .or_else(|| self.active_proc_at(ty, idx, pname))?;
        pv.parameters.iter().take_while(|p| p.name != "...").position(|p| p.name == name)
    }

    /// A parameter local and its slot in `args` are the same variable.
    pub(super) fn sync_arg_local(&mut self, f: &mut Frame, name: &str, value: &Value) {
        if !f.args_used.get() {
            return;
        }
        let list = f.args_backing().cloned().or_else(|| f.args_list.borrow().clone());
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
        let list = f.args_backing().cloned().or_else(|| f.args_list.borrow().clone());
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
        let (Value::Null, Some(ty)) = (&f.src, f.ctx_ty()) else { return Ok(None) };
        let sym = self.intern(name);
        if f.has_local(sym) || f.has_static(sym) { return Ok(None); }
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
        if let Some(k) = f.get_static(sym) {
            return Ok(Place::ProcStatic(k));
        }
        if let (Value::Null, Some(t)) = (&f.src, f.ctx_ty()) {
            if !f.has_local(sym) {
                if let Some(owner) = self.static_owner_sym(t, sym) {
                    return Ok(Place::Static(owner, sym));
                }
            }
        }
        if let Some(slot) = f.slot_of(sym) {
            return Ok(Place::LocalSlot(slot, sym));
        }
        if f.get_local(sym).is_some() {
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
        if let Some(k) = f.get_static(sym) {
            return self.read(f, &Place::ProcStatic(k));
        }
        if let (Value::Null, Some(t)) = (&f.src, f.ctx_ty()) {
            if !f.has_local(sym) {
                if let Some(owner) = self.static_owner_sym(t, sym) {
                    return self.get_static_sym(owner, sym);
                }
            }
        }
        if let Some(slot) = f.slot_of(sym) {
            return Ok(self.live(f.slot_locals[slot as usize].clone()));
        }
        if let Some(v) = f.get_local(sym) {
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
                    if sym == sym::VARS || self.is_global_const(sym) {
                        return err(format!("Cannot modify {}.", self.sym_str(sym)));
                    }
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
            && !f.has_static(sym::VARS)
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
            && !f.has_static(sym::VARS)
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
        if !self.global_decl_names.contains(&name) {
            return false;
        }
        if owner == root {
            return true;
        }
        let name_str = self.sym_str(name);
        let mut cur = Some(owner);
        while let Some(t) = cur.filter(|t| *t != root) {
            if !self.hot_var_types.is_empty() && self.hot_var_types.contains(&t) {
                if let Some(entry) = self.hot_var_decls.get(&(t, name)) {
                    match entry {
                        HotVarEntry::Defined { .. } => return false,
                        HotVarEntry::Removed => {
                            cur = self.parent_type_of(t);
                            continue;
                        }
                    }
                }
            }
            if self.ty(t).vars.contains_key(name_str) {
                return false;
            }
            cur = self.parent_type_of(t);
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
            if let Some(s) = sym {
                if !self.hot_var_types.is_empty() && self.hot_var_types.contains(&ty) {
                    if let Some(entry) = self.hot_var_decls.get(&(ty, s)) {
                        match entry {
                            HotVarEntry::Defined {
                                decl_flags: Some(flags),
                                ..
                            } => {
                                return !flags.is_tmp() && !flags.is_const() && !flags.is_static();
                            }
                            HotVarEntry::Defined {
                                decl_flags: None, ..
                            }
                            | HotVarEntry::Removed => {
                                cur = self.parent_type_of(ty);
                                continue;
                            }
                        }
                    }
                }
            }
            if let Some(decl) = self.ty(ty).vars.get(&name).and_then(|v| v.declaration.as_ref()) {
                let flags = &decl.var_type.flags;
                return !flags.is_tmp() && !flags.is_const() && !flags.is_static();
            }
            cur = self.parent_type_of(ty);
        }
        false
    }

}


#[cfg(test)]
mod wave1c_parity_and_perf_tests {
    use crate::{run_headless_case, HeadlessConfig};

    fn assert_dm_vm_and_ast_gc(src: &str, expected: &[&str]) {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("wave1c.dme");
        std::fs::write(&dme, src).unwrap();
        for vm_enabled in [true, false] {
            let res = run_headless_case(
                &dme,
                &HeadlessConfig {
                    vm_enabled,
                    gc_verify: true,
                    max_ticks: 10,
                    trusted: true,
                    lenient: false,
                },
            )
            .unwrap();
            assert_eq!(res.exit_code, 0, "vm={vm_enabled} failed");
            let expected_vec: Vec<String> = expected.iter().map(|s| (*s).to_owned()).collect();
            assert_eq!(res.world_log, expected_vec, "vm={vm_enabled} mismatch");
        }
    }

    #[test]
    fn lazy_vars_list_vars_coercions_and_readonly_enforced() {
        let src = r#"
/world
	maxx = 3
	maxy = 3
	maxz = 1

/datum/k
/datum/with_const
	var/const/C = 11
	var/gender = "neuter"

var/const/G_CONST = 7

/world/New()
	var/exception/E
	var/obj/O = new(locate(1,1,1))
	var/turf/T = locate(1,1,1)
	var/area/A = T.loc

	// Lazy datum.vars + self proxy + membership + immutable special list
	var/list/OV = O.vars
	world.log << "ovars:[OV["vars"] == OV],[O.vars == OV],["name" in O.vars],["missing" in O.vars]"

	// /list & /alist .vars + writable .tag
	var/list/L = list(10, 20)
	var/list/LV = L.vars
	LV["len"] = 4
	L.tag = "tag_a"
	world.log << "lvars:[LV["vars"] == LV],[L.vars == LV],[L.len],[L.tag],[LV["type"] == /list]"
	L.tag = 123
	world.log << "ltag_clear:[isnull(L.tag)]"

	// global.vars exposes built-in constants read-only
	var/list/GV = global.vars
	var/g_err = 0
	try { GV["NORTH"] = 99 } catch(E) { g_err = 1 }
	var/gc_err = 0
	try { GV["G_CONST"] = 99 } catch(E) { gc_err = 1 }
	var/datum/with_const/DC = new
	var/dc_err = 0
	try { DC.vars["C"] = 99 } catch(E) { dc_err = 1 }
	world.log << "consts:[("NORTH" in GV)],[GV["NORTH"]],[g_err],[gc_err],[dc_err]"

	// overlays = 0 / "" clears list (live + MA)
	O.overlays += /obj
	O.overlays = 0
	var/o0 = O.overlays.len
	O.overlays += /obj
	O.overlays = ""
	var/oe = O.overlays.len
	var/mutable_appearance/MA = new
	MA.overlays += /obj
	MA.overlays = 0
	world.log << "ov:[o0],[oe],[MA.overlays.len]"

	// atom.bounds live sync + gender validation + mouse_*_pointer clamping
	O.bound_x = 3; O.bound_y = 4; O.bound_width = 20; O.bound_height = 24
	var/b1 = O.vars["bounds"]
	O.vars["bounds"] = "4,5 to 28,29"
	var/b2 = "[O.bound_x],[O.bound_y],[O.bound_width],[O.bound_height]"
	O.vars["bounds"] = 123
	var/b3 = O.vars["bounds"]
	O.vars["bounds"] = null
	var/b4 = O.vars["bounds"]
	var/ge = 0
	try { O.vars["gender"] = "bad" } catch(E) { ge = 1 }
	DC.gender = "anything"
	O.mouse_drop_pointer = -1
	var/mneg = isnull(O.mouse_drop_pointer)
	O.mouse_drop_pointer = 8
	var/mhi = isnull(O.mouse_drop_pointer)
	O.mouse_drop_pointer = 5
	world.log << "atom:[b1]|[b2]|[b3]|[b4]|ge=[ge]|dg=[DC.gender]|mp=[mneg],[mhi],[O.mouse_drop_pointer]"

	// Read-only / write-only world + turf.loc + area.loc + datum.vars + savefile
	var/e_tl = 0; try { T.vars["loc"] = null } catch(E) { e_tl = 1 }
	var/e_al = 0; try { A.vars["loc"] = null } catch(E) { e_al = 1 }
	var/e_ov = 0; try { O.vars["vars"] = null } catch(E) { e_ov = 1 }
	var/e_cl = 0; try { var/x = world.cache_lifespan } catch(E) { e_cl = 1 }
	var/e_ex = 0; try { var/x = world.executor } catch(E) { e_ex = 1 }
	var/e_bv = 0; try { world.vars["byond_version"] = 1 } catch(E) { e_bv = 1 }
	var/savefile/S = new
	S.cd = 123
	var/e_sd = 0; try { S:dir = 123 } catch(E) { e_sd = 1 }
	world.log << "ro:[e_tl],[e_al],[e_ov],[e_cl],[e_ex],[e_bv],[e_sd],[S.cd]"

	// world.fps / tick_lag / visibility / game_state / name / mob coercions
	world.fps = 0
	var/w0 = "[world.fps],[world.tick_lag]"
	world.fps = -1
	var/wn = "[world.fps],[world.tick_lag]"
	world.fps = 0.5
	var/wh = "[world.fps],[world.tick_lag]"
	world.name = 10; world.mob = /obj; world.visibility = 5; world.game_state = 2
	world.log << "world:[w0]|[wn]|[wh]|[isnull(world.name)],[isnull(world.mob)],[world.visibility],[world.game_state]"

	// List.Join(num), List.RemoveAll(list), alist dead-key pruning
	var/list/R = list(1, 2, 3, 2, 1)
	var/rc = R.RemoveAll(list(1, 2))
	var/alist/AL = alist(1 = "one")
	var/datum/k/K = new
	AL[K] = "two"
	del(K)
	world.log << "lists:rc=[rc],j=[list("a","b").Join(9)],al=[AL.Join(",")],alen=[AL.len]"
	del(world)
"#;
        assert_dm_vm_and_ast_gc(
            src,
            &[
                "ovars:1,1,1,0",
                "lvars:1,1,4,tag_a,1",
                "ltag_clear:1",
                "consts:1,1,1,1,1",
                "ov:0,0,0",
                "atom:4,5 to 23,28|3,4,25,25|123,123|32,32|ge=1|dg=anything|mp=1,1,5",
                "ro:1,1,1,1,1,1,1,/",
                "world:10,1|1000,0.01|1,20|1,1,1,0",
                "lists:rc=4,j=ab,al=1,alen=1",
            ],
        );
    }

    #[test]
    fn savefile_bracket_index_write_and_read_in_vm() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("sf_bracket.dme");
        std::fs::write(
            &dme,
            r#"
/world/New()
	var/savefile/S = new
	S["k"] = 42
	S["sub/s"] = "hello"
	world.log << "[S["k"]]|[S["sub/s"]]"
	del(world)
"#,
        )
        .unwrap();
        let res = run_headless_case(
            &dme,
            &HeadlessConfig {
                vm_enabled: true,
                gc_verify: true,
                max_ticks: 10,
                trusted: true,
                lenient: false,
            },
        )
        .unwrap();
        assert_eq!(res.exit_code, 0);
        assert_eq!(res.world_log, vec!["42|hello".to_string()]);
    }

    #[test]
    fn extreme_list_len_world_maxx_and_i32_min_mod_parity() {
        let src = r#"
/proc/try_rem(a, b)
	try
		return "[a % b]"
	catch(var/exception/e)
		return "err:[e.name]"

/world/New()
	..()
	// world.maxx clamps to i16::MAX on a 0x0x0 world without allocating turfs.
	world.maxx = 1.#INF
	world.maxy = 40000
	world.log << "dims:[world.maxx],[world.maxy],[world.maxz]"

	// Strict alist rejects 1.#INF before OOM without logging OOM or draining.
	var/alist/AL = alist("k" = 1)
	var/al_err = ""
	try
		AL.len = 1.#INF
	catch(var/exception/e)
		al_err = e.name
	world.log << "alist:[al_err]|len=[AL.len]"

	// Client list rejects 1.#INF before OOM without logging OOM or clearing.
	var/list/CL = list(1, 2)
	// Verified directly via set_list_len below; check i32::MIN % -1 across all three inputs.
	world.log << "mod:[try_rem(2147483648, -1)]|[try_rem(-2147483648, -1)]|[try_rem(1.#IND, -1)]"
	world.log << "cl:[CL.len]"
	del(world)
"#;
        assert_dm_vm_and_ast_gc(
            src,
            &[
                "dims:32767,32767,0",
                "alist:length of strict associative list can only be set to 0|len=1",
                "mod:err:illegal numerical operation|err:illegal numerical operation|err:illegal numerical operation",
                "cl:2",
            ],
        );

        // Also test client_list().is_some() rejects 1.#INF before OOM and preserves contents.
        use crate::interp::Vm;
        use crate::value::{ClientList, DmList, ListCell, ObjId, Value};
        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            std::path::PathBuf::from("."),
            Default::default(),
        );
        let lr = ListCell::new_rc({
            let mut l = DmList::default();
            l.items.push(Value::Num(1.0));
            l.set_client_list(ObjId(1), ClientList::Screen);
            l
        });
        let err = vm.set_list_len(&lr, Value::Num(f32::INFINITY)).unwrap_err();
        assert_eq!(err.msg, "list index out of bounds");
        assert!(!vm.out_of_memory_logged.get());
        assert_eq!(lr.borrow().items.len(), 1);

        // verbs_of() lists also reject growing past len (including 1.#INF) before OOM without padding null.
        let vlr = ListCell::new_rc({
            let mut l = DmList::default();
            l.items.push(Value::Num(1.0));
            l.set_verbs_of(ObjId(1));
            l
        });
        let verr = vm.set_list_len(&vlr, Value::Num(f32::INFINITY)).unwrap_err();
        assert_eq!(verr.msg, "list index out of bounds");
        assert!(!vm.out_of_memory_logged.get());
        assert_eq!(vlr.borrow().items.len(), 1);
    }

    #[test]
    fn direct_global_const_write_is_rejected_without_mutation() {
        let src = r#"
var/const/G_CONST = 7
var/const/G_TXT = "keep"

/world/New()
	var/exception/E
	var/e1 = ""
	var/e2 = ""
	var/e3 = ""
	try { G_CONST = 99 } catch(E) { e1 = E.name }
	try { G_CONST += 1 } catch(E) { e2 = E.name }
	try { G_TXT = "drop" } catch(E) { e3 = E.name }
	world.log << "[e1]|[e2]|[e3]|vals=[G_CONST],[G_TXT]"
	del(world)
"#;
        assert_dm_vm_and_ast_gc(
            src,
            &["Cannot modify G_CONST.|Cannot modify G_CONST.|Cannot modify G_TXT.|vals=7,keep"],
        );
    }

    #[test]
    fn vm_drop_and_clear_evict_tls_vars_cache_and_prevent_const_fast_collision() {
        use super::{CONST_EMPTY_FAST, VARS_CACHE};
        use crate::interp::Vm;
        use crate::value::{DmList, ListCell, Value};

        let dir = tempfile::tempdir().unwrap();
        let dme_no_const = dir.path().join("no_const.dme");
        std::fs::write(&dme_no_const, "/datum/thing\n\tvar/val = 1\n").unwrap();
        let (ctx1, tree1, _) = crate::load(&dme_no_const, false, None).unwrap();

        let dme_with_const = dir.path().join("with_const.dme");
        std::fs::write(&dme_with_const, "/datum/thing\n\tvar/const/LOCKED = 42\n").unwrap();
        let (ctx2, tree2, _) = crate::load(&dme_with_const, false, None).unwrap();

        let vm1_id;
        {
            let mut vm1 = Vm::new(ctx1, tree1, dir.path().to_path_buf(), Default::default());
            vm1_id = vm1.vm_id;
            let ty1 = vm1.find_type("/datum/thing").unwrap();
            let obj1 = vm1.instantiate(ty1).unwrap();
            let _ = vm1.vars_list_for_type(obj1, ty1).unwrap();
            let _ = vm1.global_vars_list().unwrap();
            let sym_locked = vm1.intern("LOCKED");
            assert!(!vm1.is_const_member_sym(sym_locked));
            let sym_true = vm1.intern("TRUE");
            let _ = vm1.is_global_const(sym_true);
            let tagged = ListCell::new_rc(DmList::default());
            vm1.set_list_tag(&tagged, Value::str("vm1_tag")).unwrap();
            assert!(vm1.locate_tagged_list("vm1_tag").is_some());

            // Verify TLS caches were populated for vm1.
            assert_eq!(CONST_EMPTY_FAST.get(), (vm1_id, false));
            VARS_CACHE.with_borrow(|c| {
                assert!(c.last.as_ref().is_some_and(|(k, ..)| *k == vm1_id));
                assert!(c.global_proxy.contains_key(&vm1_id));
                assert!(c.const_members.contains_key(&vm1_id));
                assert!(c.global_consts.contains_key(&vm1_id));
                assert!(c.list_tags.contains_key(&(vm1_id, "vm1_tag".to_string())));
            });
        }

        // Dropping vm1 must clear all of vm1's TLS cache entries and reset CONST_EMPTY_FAST.
        assert_ne!(CONST_EMPTY_FAST.get().0, vm1_id);
        VARS_CACHE.with_borrow(|c| {
            assert!(!c.last.as_ref().is_some_and(|(k, ..)| *k == vm1_id));
            assert!(!c.mru.iter().any(|(k, ..)| *k == vm1_id));
            assert!(!c.weak.keys().any(|(k, _)| *k == vm1_id));
            assert!(!c.global_proxy.contains_key(&vm1_id));
            assert!(!c.const_members.contains_key(&vm1_id));
            assert!(!c.global_consts.contains_key(&vm1_id));
            assert!(!c.list_tags.keys().any(|(k, _)| *k == vm1_id));
        });

        // A freshly created VM gets a distinct monotonic vm_id and sees its own var/const members
        // (never observing a stale CONST_EMPTY_FAST false or stale VARS_CACHE entries).
        let mut vm2 = Vm::new(ctx2, tree2, dir.path().to_path_buf(), Default::default());
        assert_ne!(vm2.vm_id, vm1_id);
        assert!(vm2.locate_tagged_list("vm1_tag").is_none());
        let sym_locked2 = vm2.intern("LOCKED");
        assert!(vm2.is_const_member_sym(sym_locked2));
        assert_eq!(CONST_EMPTY_FAST.get(), (vm2.vm_id, true));

        // Explicit cache invalidation (used on snapshot restore) also clears this VM's entries.
        let vm2_id = vm2.vm_id;
        vm2.clear_vm_vars_caches();
        assert_ne!(CONST_EMPTY_FAST.get().0, vm2_id);
        VARS_CACHE.with_borrow(|c| {
            assert!(!c.const_members.contains_key(&vm2_id));
            assert!(!c.global_proxy.contains_key(&vm2_id));
        });
    }
}
