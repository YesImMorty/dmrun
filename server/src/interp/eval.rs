use super::*;
use crate::gc::TemporaryRoots;
use crate::savefile::savefile_key;
use crate::vm_comp::fold_const_bits;
use dm::bits;

#[inline]
fn is_safe_follow(f: &Follow) -> bool {
    matches!(
        f,
        Follow::Field(PropertyAccessKind::SafeDot | PropertyAccessKind::SafeColon, _)
            | Follow::Call(PropertyAccessKind::SafeDot | PropertyAccessKind::SafeColon, ..)
            | Follow::Index(ListAccessKind::Safe, _)
    )
}

// A successful DM/native call can resume after its caller's owner was
// deleted. Unwind this expression to its statement boundary. A real throw
// takes the ordinary error path first, including into a DM catch handler.
macro_rules! frame_call {
    ($vm:ident, $f:ident, $call:expr) => {{
        let before = $vm.deleted_count;
        let value = $call?;
        if $vm.returned_to_deleted_src($f, before) {
            return Err(Box::new(RtError { deleted_src_return: true, ..RtError::default() }));
        }
        value
    }};
}

impl Vm {
    pub(crate) fn eval_in(&mut self, l: Value, r: Value) -> RtResult<Value> {
        // An image counts as in the contents of its loc (BYOND), though
        // it is not one of the items.
        let image_in = |vm: &Vm, owner: ObjId| {
            l.as_ref()
                .and_then(|x| vm.obj(x))
                .is_some_and(|o| !o.kind.is_atom() && o.vars.get_sym(sym::LOC).and_then(|v| v.as_ref()) == Some(owner))
        };
        Ok(Value::bool(match r {
            Value::List(list) => {
                if let Some(owner) = list.borrow().contents_of() {
                    if owner == self.world {
                        self.kind(&l).is_some_and(|k| k.is_atom())
                    } else {
                        l.as_ref().is_some_and(|x| self.in_contents(x, owner)) || image_in(self, owner)
                    }
                } else {
                    let backing = self.resolve_args_list(&list);
                    let list = backing.as_ref().unwrap_or(&list).borrow();
                    if list.filters_of().is_some() {
                        false
                    } else {
                        list.contains(&l) || list.contents_of().is_some_and(|o| image_in(self, o))
                    }
                }
            }
            Value::Ref(id) if id == self.world => self.kind(&l).is_some_and(|k| k.is_atom()),
            Value::Ref(id) => l.as_ref().is_some_and(|x| self.in_contents(x, id)) || image_in(self, id),
            _ => false,
        }))
    }

    /// `initial(x)`, `initial(a.b)`: the compile-time default, also for type paths.
    pub(crate) fn initial(&mut self, f: &mut Frame, e: &'static Expression) -> RtResult<Value> {
        let Expression::Base { term, follow } = e else { return self.eval(f, e) };
        match follow.last().map(|x| &x.elem) {
            None if matches!(term.elem, Term::Expr(_)) => {
                let Term::Expr(inner) = &term.elem else { unreachable!() };
                self.initial(f, inner)
            }
            None if matches!(&term.elem, Term::Call(name, args) if name == "arglist" && args.len() == 1) => {
                let Term::Call(_, args) = &term.elem else { unreachable!() };
                let inner = match args[0].as_term() {
                    Some(Term::List(items)) if items.len() == 1 => &items[0],
                    _ => &args[0],
                };
                self.initial(f, inner)
            }
            Some(Follow::Field(_, name)) => {
                let (base, _) = self.eval_base(f, &term.elem, &follow[..follow.len() - 1])?;
                if matches!(base, Value::Path(_)) { return self.get_var(&base, name); }
                if let Value::List(l) = &base { return self.initial_list_var(l, name); }
                // BYOND: initial() through null or any non-object value is null.
                match self.type_of_value(&base) {
                    Some(t) => self.initial_type_var(t, name),
                    None => Ok(Value::Null),
                }
            }
            Some(Follow::Index(_, idx_expr)) => {
                let (base, _) = self.eval_base(f, &term.elem, &follow[..follow.len() - 1])?;
                let idx = self.eval(f, idx_expr)?;
                self.initial_index(&base, &idx)
            }
            None => {
                if let Term::Ident(name) = &term.elem {
                    let sym = self.intern(name.as_str());
                    if let Some(value) = self.initial_src_var(f, sym)? {
                        return Ok(value);
                    }
                }
                self.eval(f, e)
            }
            _ => self.eval(f, e),
        }
    }

    /// `initial(name)` when the name means a var of src.
    pub(crate) fn initial_src_var(&mut self, f: &Frame, sym: Sym) -> RtResult<Option<Value>> {
        let Some(ty) = f.src.as_ref().and_then(|id| self.obj(id)).map(|o| o.ty) else { return Ok(None) };
        if f.has_local(sym) || f.has_static(sym) || self.global_before_subtype_field(f, sym) {
            return Ok(None);
        }
        self.initial_type_var_opt(ty, sym)
    }

    /// `initial(base[idx])`: a text index names a var of the object, even when `base` is an ordinary list.
    pub(crate) fn initial_index(&mut self, base: &Value, idx: &Value) -> RtResult<Value> {
        let Value::Text(name) = idx else { return self.index_value(base, idx) };
        let ty = match base {
            Value::List(list) => list.borrow().vars_of().and_then(|id| self.obj(id)).map(|o| o.ty),
            _ => self.type_of_value(base),
        };
        let Some(ty) = ty else { return Ok(Value::Null) };
        let sym = self.intern(&name.flat());
        Ok(self.initial_type_var_opt(ty, sym)?.unwrap_or(Value::Null))
    }

    /// `nameof(x)`: the name written in the source (var, proc or type).
    pub(crate) fn nameof(&mut self, f: &mut Frame, e: &'static Expression) -> RtResult<Value> {
        let inner = match e {
            Expression::Base { term, follow } if follow.is_empty() => match &term.elem {
                Term::Expr(x) => return self.nameof(f, x),
                t => t,
            },
            Expression::Base { follow, .. } => {
                if let Some(Follow::Field(_, n) | Follow::StaticField(n) | Follow::ProcReference(n) | Follow::Call(PropertyAccessKind::Scope, n, _)) = follow.last().map(|x| &x.elem) {
                    return Ok(Value::str(n));
                }
                return self.eval(f, e);
            }
            _ => return self.eval(f, e),
        };
        Ok(match inner {
            Term::Ident(n) => Value::str(n),
            Term::Prefab(pf) => Value::str(pf.path.last().map(|(_, n)| n.as_str()).unwrap_or("")),
            _ => return self.eval(f, e),
        })
    }

    // -----------------------------------------------------------------------
    // Expressions
    pub fn eval(&mut self, f: &mut Frame, e: &'static Expression) -> RtResult<Value> {
        if let Some(n) = fold_const_bits(e) {
            return Ok(Value::Num(n));
        }
        match e {
            Expression::Base { term, follow } => Ok(self.eval_base(f, &term.elem, follow)?.0),
            Expression::BinaryOp { op, lhs, rhs } => match op {
                // `savefile["key"] << value` stores into the savefile.
                BinaryOp::LShift if matches!(&**lhs, Expression::Base { follow, .. } if matches!(follow.last().map(|x| &x.elem), Some(Follow::Index(..)))) => {
                    let Expression::Base { term, follow } = &**lhs else { unreachable!() };
                    let Some(Follow::Index(_, idx)) = follow.last().map(|x| &x.elem) else { unreachable!() };
                    let (base, _) = self.eval_base(f, &term.elem, &follow[..follow.len() - 1])?;
                    let i = self.eval_holding(f, &[&base], idx)?;
                    if let Some(sf) = self.savefile_id(&base) {
                        let v = self.eval_holding(f, &[&base, &i], rhs)?;
                        if let Some(key) = savefile_key(&i) {
                            self.savefile_write(sf, Some(&key), &v)?;
                        }
                        return Ok(Value::Null);
                    }
                    let l = self.index_value(&base, &i)?;
                    let r = self.eval_holding(f, &[&l], rhs)?;
                    self.binop(BinaryOp::LShift, l, r)
                }
                // `F >> var` / `F["key"] >> var` read a savefile into a place.
                BinaryOp::RShift => self.eval_rshift_or_savefile(f, lhs, rhs),
                BinaryOp::And => {
                    let l = self.eval(f, lhs)?;
                    if !l.truthy() {
                        return Ok(l);
                    }
                    self.eval(f, rhs)
                }
                BinaryOp::Or => {
                    let l = self.eval(f, lhs)?;
                    if l.truthy() {
                        return Ok(l);
                    }
                    self.eval(f, rhs)
                }
                BinaryOp::In => {
                    let l = self.eval(f, lhs)?;
                    if let Expression::BinaryOp { op: BinaryOp::To, lhs: a, rhs: b } = &**rhs {
                        let a = self.eval_holding(f, &[&l], a)?;
                        let b = self.eval_holding(f, &[&l, &a], b)?;
                        return Ok(match (&l, &a, &b) {
                            (Value::Num(v), Value::Num(lo), Value::Num(hi)) => Value::bool(*v >= *lo && *v <= *hi),
                            (Value::Null, Value::Num(lo), Value::Num(hi)) => Value::bool(0.0 >= *lo && 0.0 <= *hi),
                            _ => {
                                let _roots = self.hold_values(&[&l, &b]);
                                let ok = self.binop(BinaryOp::LessEq, a, l.clone())?.truthy()
                                    && self.binop(BinaryOp::LessEq, l, b)?.truthy();
                                Value::bool(ok)
                            }
                        });
                    }
                    let r = self.eval_holding(f, &[&l], rhs)?;
                    self.eval_in(l, r)
                }
                _ => {
                    let l = self.eval(f, lhs)?;
                    let r = self.eval_holding(f, &[&l], rhs)?;
                    if matches!((&l, &r), (Value::Num(_), Value::Num(_))) {
                        self.binop(*op, l, r)
                    } else {
                        Ok(frame_call!(self, f, self.binop(*op, l, r)))
                    }
                }
            },
            Expression::AssignOp { op, lhs, rhs } => Ok(frame_call!(self, f, self.assign(f, *op, lhs, rhs))),
            Expression::TernaryOp { cond, if_, else_ } => {
                if self.eval(f, cond)?.truthy() {
                    self.eval(f, if_)
                } else {
                    self.eval(f, else_)
                }
            }
        }
    }

    /// Evaluates `e` while the already evaluated `held` values stay alive.
    pub(super) fn eval_holding(&mut self, f: &mut Frame, held: &[&Value], e: &'static Expression) -> RtResult<Value> {
        let constant = matches!(e.as_term(), Some(Term::Null | Term::Int(_) | Term::Float(_) | Term::String(_)));
        if constant || !held.iter().any(|v| v.is_gc()) {
            return self.eval(f, e);
        }
        let _roots = self.hold_values(held);
        self.eval(f, e)
    }

    pub(super) fn hold_values(&mut self, held: &[&Value]) -> TemporaryRoots {
        let roots = TemporaryRoots::new(self);
        for v in held {
            self.gc_push_expression_root((*v).clone());
        }
        roots
    }

    fn hold_place(&mut self, place: &Place) -> Option<TemporaryRoots> {
        match place {
            Place::Var(base, _) if base.is_gc() => Some(self.hold_values(&[base])),
            Place::ListIdx(list, key) => Some(self.hold_values(&[&Value::List(list.clone()), key])),
            Place::ListLen(list) => Some(self.hold_values(&[&Value::List(list.clone())])),
            Place::OverloadIdx(base, key) if base.is_gc() || key.is_gc() => Some(self.hold_values(&[base, key])),
            Place::Deref(target) => Some(self.hold_values(&[&Value::Pointer(target.clone())])),
            _ => None,
        }
    }

    /// A user-defined `operatorX` proc on a datum, if any (BYOND operator overloading).
    pub(crate) fn overload(&self, v: &Value, name: &str) -> bool {
        match v {
            Value::Ref(id) => self.obj(*id).is_some_and(|o| self.find_proc(o.ty, name).is_some()),
            _ => false,
        }
    }

    pub(crate) fn call_overload(&mut self, v: &Value, name: &str, args: Vec<Value>) -> RtResult<Value> {
        // BYOND 516.1690+: operator overloads propagate thrown exceptions to the
        // calling proc / enclosing try block (only `operator""` still suppresses them
        // via `call_operator_text`).
        self.call_proc(v.clone(), name, args.into_iter().map(|a| (None, a)).collect(), Value::Null)
    }

    /// BYOND never prints an error in here, not even outside of any `try`
    pub(crate) fn call_operator_text(&mut self, ty: NodeIndex, idx: usize, src: Value, usr: Value) -> RtResult<Value> {
        let result = self.outside_try(|vm| {
            vm.error_reach = ErrorReach::BareHandler;
            vm.invoke(ty, idx, "operator\"\"", src, usr, Vec::new())
        });
        self.callback_value(result)
    }

    pub fn binop(&mut self, op: BinaryOp, l: Value, r: Value) -> RtResult<Value> {
        use BinaryOp::*;
        if let Value::Ref(_) = &l {
            let name = match op {
                Add => Some("operator+"), Sub => Some("operator-"), Mul => Some("operator*"), Div => Some("operator/"),
                Mod => Some("operator%"), FloatMod => Some("operator%%"), Pow => Some("operator**"), BitOr => Some("operator|"),
                BitAnd => Some("operator&"), BitXor => Some("operator^"), LShift => Some("operator<<"), RShift => Some("operator>>"),
                _ => None,
            };
            if let Some(name) = name.filter(|n| self.overload(&l, n)) {
                return self.call_overload(&l, name, vec![r]);
            }
            if op == LessOrGreater && self.overload(&l, "operator<=>") {
                return self.call_overload(&l, "operator<=>", vec![r]);
            }
            // Comparisons: an opposing operator stands in for a missing one,
            // and all six comparisons fall back to operator<=> when defined.
            let pair = match op {
                Less => Some(("operator<", "operator>=")), GreaterEq => Some(("operator>=", "operator<")),
                Greater => Some(("operator>", "operator<=")), LessEq => Some(("operator<=", "operator>")),
                _ => None,
            };
            if matches!(op, Equiv | NotEquiv) {
                let (own, opposite) = if op == Equiv { ("operator~=", "operator~!") } else { ("operator~!", "operator~=") };
                if self.overload(&l, own) {
                    return Ok(Value::bool(self.call_overload(&l, own, vec![r])?.truthy()));
                }
                if self.overload(&l, opposite) {
                    return Ok(Value::bool(!self.call_overload(&l, opposite, vec![r])?.truthy()));
                }
                if self.overload(&l, "operator<=>") {
                    let cmp = self.call_overload(&l, "operator<=>", vec![r])?.as_num().unwrap_or(0.0);
                    let eq = cmp == 0.0;
                    return Ok(Value::bool(if op == Equiv { eq } else { !eq }));
                }
            }
            if let Some((own, opposite)) = pair {
                if self.overload(&l, own) {
                    return self.call_overload(&l, own, vec![r]);
                }
                if self.overload(&l, opposite) {
                    let v = self.call_overload(&l, opposite, vec![r])?;
                    return Ok(Value::bool(!v.truthy()));
                }
                if self.overload(&l, "operator<=>") {
                    let cmp = self.call_overload(&l, "operator<=>", vec![r])?.as_num().unwrap_or(0.0);
                    let ok = match op {
                        Less => cmp < 0.0,
                        Greater => cmp > 0.0,
                        LessEq => cmp <= 0.0,
                        GreaterEq => cmp >= 0.0,
                        _ => unreachable!(),
                    };
                    return Ok(Value::bool(ok));
                }
            }
        }
        // BYOND 516 quirk (see docs/byond-quirks.md): with a `null` left operand,
        // binary `+`, `|`, and `^` return `r` verbatim by reference (no list copy,
        // no contents/args proxy materialization, no 24-bit int truncation, and no
        // matrix/pixloc/vector error), while `&` returns numeric `0`. Compound
        // `|=` / `^=` on `null` diverge from binary `|` / `^` and are handled in
        // `apply_compound_place`.
        if matches!(l, Value::Null) {
            match op {
                Add | BitOr | BitXor => return Ok(r),
                BitAnd => return Ok(Value::Num(0.0)),
                _ => {}
            }
        }
        if matches!(op, Add | Mul) {
            if let Some(result) = self.icon_arithmetic(&l, &r, op) { return result; }
        }
        if matches!(op, Mul | Div | Add | Sub | Mod | FloatMod) && (matches!(l, Value::Ref(_)) || matches!(r, Value::Ref(_))) {
            if let Some(res) = self.pixloc_binop(op, &l, &r) { return res; }
            if let Some(res) = self.generator_binop(op, &l, &r) { return res; }
        }
        if matches!(op, Mul | Div | Add | Sub) && (matches!(l, Value::Ref(_)) || matches!(r, Value::Ref(_))) {
            if let Some(res) = self.vector_binop(op, &l, &r) { return res; }
            if let Some(res) = self.matrix_binop(op, &l, &r) {
                return res;
            }
        }
        if op == Pow && (matches!(l, Value::Ref(_)) || matches!(r, Value::Ref(_))) {
            if let Some(res) = self.matrix_binop(op, &l, &r) { return res; }
        }
        // List algebra reads contents, unlike identity comparison; use the
        // current immediate-spawn view while leaving stored identities intact.
        let (l, r) = if matches!(op, Add | Sub | BitAnd | BitOr | BitXor) {
            let resolve = |value: Value| match value {
                Value::List(list) => {
                    let owner = list.borrow().contents_of();
                    if let Some(owner) = owner {
                        Value::list(self.atom_contents(owner).into_iter().map(Value::Ref).collect())
                    } else {
                        Value::List(self.resolve_args_list(&list).unwrap_or(list))
                    }
                }
                other => other,
            };
            (resolve(l), resolve(r))
        } else {
            (l, r)
        };
        let nums = |l: &Value, r: &Value| -> Option<(f32, f32)> { Some((l.as_num()?, r.as_num()?)) };
        Ok(match op {
            Add => match (&l, &r) {
                (Value::List(a), _) => {
                    let mut c = a.borrow().copy();
                    c.add_all(&r);
                    let is_alist = c.alist;
                    let lr = ListCell::new_rc(c);
                    if is_alist {
                        let keys: Vec<Value> = lr.borrow().items.iter().filter(|v| matches!(v, Value::Ref(_))).cloned().collect();
                        for k in &keys {
                            self.register_alist_ref_key(&lr, k);
                        }
                    }
                    Value::List(lr)
                }
                (Value::Text(a), Value::Null) => Value::Text(a.clone()),
                (Value::Text(a), Value::Text(b)) => Value::Text(Text::concat(a, b)),
                (Value::Text(_), b) => return err(format!("type mismatch: {} + {}", self.mismatch_operand(&l), self.mismatch_operand(b))),
                _ => match nums(&l, &r) {
                    Some((a, b)) => Value::Num(a + b),
                    None => return err(format!("type mismatch: {} + {}", self.mismatch_operand(&l), self.mismatch_operand(&r))),
                },
            },
            Sub => match &l {
                Value::List(a) => {
                    let mut c = a.borrow().copy();
                    c.remove_all(&r);
                    Value::List(ListCell::new_rc(c))
                }
                _ => match nums(&l, &r) {
                    Some((a, b)) => Value::Num(a - b),
                    None => return err(format!("type mismatch: {} - {}", self.mismatch_operand(&l), self.mismatch_operand(&r))),
                },
            },
            Mul => match (&l, &r) {
                (Value::Num(a), Value::Num(b)) => Value::Num(*a * *b),
                (Value::Null | Value::Num(_), _) => Value::Num(0.0),
                _ => return err(format!("Undefined operation: {} * {}", self.mismatch_operand(&l), self.mismatch_operand(&r))),
            },
            Div => match (&l, &r) {
                (Value::Null, _) => Value::Num(0.0),
                (Value::Num(a), Value::Num(b)) => {
                    if *b == 0.0 {
                        return err("Division by zero");
                    }
                    Value::Num(*a / *b)
                }
                (Value::Num(_), Value::Null) => return err("Division by zero"),
                _ => return err(format!("Undefined operation: {} / {}", self.mismatch_operand(&l), self.mismatch_operand(&r))),
            },
            Pow => match (&l, &r) {
                (Value::Num(a), Value::Num(b)) => {
                    if *a < 0.0 && b.is_finite() && b.fract() != 0.0 {
                        return err(if a.is_infinite() {
                            format!("illegal: pow(-inf,{:.6})", b)
                        } else {
                            format!("illegal: pow({:.6},{:.6})", a, b)
                        });
                    }
                    Value::Num(a.powf(*b))
                }
                (Value::Null, Value::Num(b)) => Value::Num(0.0_f32.powf(*b)),
                (Value::Num(_) | Value::Null, _) => Value::Num(1.0),
                _ => return err(format!("type mismatch: {} ** {}", self.mismatch_operand(&l), self.mismatch_operand(&r))),
            },
            Mod | FloatMod => {
                let Some((a, b)) = nums(&l, &r) else {
                    return err(format!("type mismatch: {} {:?} {}", l.type_name(), op, r.type_name()));
                };
                Value::Num(if op == Mod {
                    match bits::rem_checked(a, b) {
                        Ok(rem) => rem,
                        Err(msg) => return err(msg),
                    }
                } else {
                    // %%: the float remainder, with the dividend's sign (BYOND: -7.5 %% 2 = -1.5).
                    if b == 0.0 {
                        return err("Division by zero");
                    }
                    a % b
                })
            }
            Eq => Value::bool(l.dm_eq(&r)),
            NotEq => Value::bool(!l.dm_eq(&r)),
            Equiv => Value::bool(self.equiv(&l, &r)),
            NotEquiv => Value::bool(!self.equiv(&l, &r)),
            Less | Greater | LessEq | GreaterEq | LessOrGreater => match (&l, &r) {
                (Value::Text(a), Value::Text(b)) => {
                    use std::cmp::Ordering as O;
                    let ord = a.flat().cmp(&b.flat());
                    match op {
                        Less => Value::bool(ord == O::Less),
                        Greater => Value::bool(ord == O::Greater),
                        LessEq => Value::bool(ord != O::Greater),
                        GreaterEq => Value::bool(ord != O::Less),
                        _ => Value::Num(match ord {
                            O::Less => -1.0,
                            O::Equal => 0.0,
                            O::Greater => 1.0,
                        }),
                    }
                }
                (Value::Null, Value::Text(b)) => {
                    use std::cmp::Ordering as O;
                    let ord = "".cmp(b.flat().as_ref());
                    match op {
                        Less => Value::bool(ord == O::Less),
                        Greater => Value::bool(ord == O::Greater),
                        LessEq => Value::bool(ord != O::Greater),
                        GreaterEq => Value::bool(ord != O::Less),
                        _ => Value::Num(match ord {
                            O::Less => -1.0,
                            O::Equal => 0.0,
                            O::Greater => 1.0,
                        }),
                    }
                }
                (Value::Text(_), _) | (_, Value::Text(_)) => {
                    return err(format!(
                        "type mismatch: cannot compare {} to {}",
                        self.mismatch_operand(&l),
                        self.mismatch_operand(&r)
                    ));
                }
                (Value::Num(_) | Value::Null, Value::Num(_) | Value::Null) => {
                    let (a, b) = (l.as_num().unwrap(), r.as_num().unwrap());
                    match op {
                        Less => Value::bool(a < b),
                        Greater => Value::bool(a > b),
                        LessEq => Value::bool(a <= b),
                        GreaterEq => Value::bool(a >= b),
                        _ => Value::Num(if a < b { -1.0 } else if a > b { 1.0 } else { 0.0 }),
                    }
                }
                (_, Value::Num(_) | Value::Null) => {
                    return err(format!(
                        "type mismatch: cannot compare {} to {}",
                        self.mismatch_operand(&l),
                        self.mismatch_operand(&r)
                    ));
                }
                _ => l,
            },
            BitAnd | BitOr | BitXor | RShift => {
                let Some((a, b)) = nums(&l, &r) else {
                    if let (Value::List(a_rc), BitAnd | BitOr | BitXor) = (&l, op) {
                        if op == BitAnd {
                            let a = a_rc.borrow();
                            let c = match &r {
                                Value::List(o) => a.intersection(&o.borrow().items),
                                v => a.intersection(std::slice::from_ref(v)),
                            };
                            let is_alist = c.alist && c.has_ref_keys;
                            let lr = ListCell::new_rc(c);
                            if is_alist {
                                let keys: Vec<Value> = lr
                                    .borrow()
                                    .items
                                    .iter()
                                    .filter(|v| matches!(v, Value::Ref(_)))
                                    .cloned()
                                    .collect();
                                for k in &keys {
                                    self.register_alist_ref_key(&lr, k);
                                }
                            }
                            return Ok(Value::List(lr));
                        }
                        if op == BitXor {
                            if let Value::List(o_rc) = &r {
                                let c = if Rc::ptr_eq(a_rc, o_rc) {
                                    let mut empty = DmList::default();
                                    let a = a_rc.borrow();
                                    if a.alist {
                                        empty.init_alist(false, self.obj_del_epoch);
                                    }
                                    empty
                                } else {
                                    a_rc.borrow().sym_diff(&o_rc.borrow())
                                };
                                let is_alist = c.alist && c.has_ref_keys;
                                let lr = ListCell::new_rc(c);
                                if is_alist {
                                    let keys: Vec<Value> = lr
                                        .borrow()
                                        .items
                                        .iter()
                                        .filter(|v| matches!(v, Value::Ref(_)))
                                        .cloned()
                                        .collect();
                                    for k in &keys {
                                        self.register_alist_ref_key(&lr, k);
                                    }
                                }
                                return Ok(Value::List(lr));
                            }
                        }
                        let a = a_rc.borrow();
                        let mut c = a.copy();
                        match &r {
                            Value::List(o) => {
                                let o = o.borrow();
                                let distinct = a.fully_indexed() && o.fully_indexed();
                                let missing = a.missing_from(&o.items, distinct);
                                for (item, _) in o.items.iter().zip(&missing).filter(|(_, &missing)| missing) {
                                    if c.alist {
                                        if c.contains(item) {
                                            continue;
                                        }
                                        let assoc_val = if !o.assoc.is_empty() && (distinct || !a.contains(item)) {
                                            o.assoc.get(&item.key()).cloned().unwrap_or(Value::Null)
                                        } else {
                                            Value::Null
                                        };
                                        let key_is_live = match item {
                                            Value::Ref(id) => self.obj(*id).is_some(),
                                            _ => true,
                                        };
                                        c.push_alist_entry_unchecked(item.clone(), assoc_val, key_is_live);
                                    } else {
                                        if !o.assoc.is_empty() && (distinct || !a.contains(item)) {
                                            let key = item.key();
                                            if let Some(value) = o.assoc.get(&key) {
                                                c.assoc.insert(key, value.clone());
                                            }
                                        }
                                        c.items.push(item.clone());
                                    }
                                }
                            }
                            v => {
                                let known = if op == BitXor { c.remove_first_collecting(v, None) } else { a.contains(v) };
                                if !known {
                                    if c.alist {
                                        let key_is_live = match v {
                                            Value::Ref(id) => self.obj(*id).is_some(),
                                            _ => true,
                                        };
                                        c.push_alist_entry_unchecked(v.clone(), Value::Null, key_is_live);
                                    } else {
                                        c.items.push(v.clone());
                                    }
                                }
                            }
                        }
                        let is_alist = c.alist && c.has_ref_keys;
                        let lr = ListCell::new_rc(c);
                        if is_alist {
                            let keys: Vec<Value> = lr
                                .borrow()
                                .items
                                .iter()
                                .filter(|v| matches!(v, Value::Ref(_)))
                                .cloned()
                                .collect();
                            for k in &keys {
                                self.register_alist_ref_key(&lr, k);
                            }
                        }
                        return Ok(Value::List(lr));
                    }
                    return err(format!("bad operands for {:?}", op));
                };
                // A null right operand of `|` and `^` leaves the number as it is.
                if matches!((op, &l, &r), (BitOr | BitXor, Value::Num(_), Value::Null)) {
                    return Ok(l);
                }
                Value::Num(match op {
                    BitAnd => bits::and(a, b),
                    BitOr => bits::or(a, b),
                    BitXor => bits::xor(a, b),
                    _ => bits::shr(a, b),
                })
            }
            LShift => match nums(&l, &r) {
                Some((a, b)) => Value::Num(bits::shl(a, b)),
                None => {
                    if let Some(sf) = self.savefile_id(&l) {
                        self.savefile_write(sf, None, &r)?;
                    } else if let Value::Resource(path) = &l {
                        // Route `file << text` through the same ordered async
                        // append queue as `text2file` so writes never reorder
                        // or stall the tick thread on btrfs.
                        if !matches!(&r, Value::Text(t) if t.flat().starts_with('\u{E0F0}')) {
                            if self.standby_mode {
                                if !crate::standby::overlay_active() {
                                    crate::standby::abort_standby("io:file_append");
                                }
                                let p = path.replace('\\', "/");
                                let target = std::path::Path::new(&p);
                                // Check overlay state before staging so:
                                // - Deleted (e.g. `fdel(f)` then `f << ...`) starts a fresh overlay file.
                                // - Overlay appends directly to the existing staged copy.
                                // - Real copy-on-writes an existing base file first so append preserves it.
                                let copy_base = matches!(
                                    crate::standby::overlay_read_path(target),
                                    crate::standby::OverlayRead::Real
                                ) && target.is_file();
                                if let Some(staged) = crate::standby::overlay_write_path(target) {
                                    if copy_base {
                                        let _ = std::fs::copy(target, &staged);
                                    }
                                    let mut line = text::strip_markers(&self.flat(&r));
                                    line.push('\n');
                                    use std::io::Write;
                                    let _ = std::fs::OpenOptions::new()
                                        .create(true)
                                        .append(true)
                                        .open(&staged)
                                        .and_then(|mut f| f.write_all(line.as_bytes()));
                                }
                            } else {
                                let mut line = text::strip_markers(&self.flat(&r));
                                line.push('\n');
                                let _ = self.ext.sf.io_append_text(std::path::Path::new(&**path), line.into_bytes());
                            }
                        }
                    } else {
                        self.output(&l, &r);
                    }
                    Value::Null
                }
            },
            And | Or | In | To => unreachable!(),
        })
    }

    /// How BYOND shows an operand in "type mismatch" errors.
    pub(crate) fn mismatch_operand(&self, v: &Value) -> String {
        match v {
            Value::Text(t) => format!("{:?}", text::strip_markers(&t.flat())),
            Value::Null => "null".into(),
            other => self.flat(other).to_string(),
        }
    }

    pub(crate) fn equiv(&self, a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::List(x), Value::List(y)) => {
                if x.borrow().contents_of().is_some() || y.borrow().contents_of().is_some() {
                    let (xi, yi) = (self.list_items_vec(x), self.list_items_vec(y));
                    xi.len() == yi.len() && xi.iter().zip(&yi).all(|(p, q)| p.dm_eq(q))
                } else {
                    let (x, y) = (x.borrow(), y.borrow());
                    if x.items.len() != y.items.len() {
                        return false;
                    }
                    let check_assoc = !x.assoc.is_empty() || !y.assoc.is_empty();
                    x.items.iter().zip(&y.items).all(|(p, q)| {
                        if !p.dm_eq(q) {
                            return false;
                        }
                        if check_assoc {
                            let xa = x.assoc.get(&p.key()).unwrap_or(&Value::Null);
                            let ya = y.assoc.get(&q.key()).unwrap_or(&Value::Null);
                            xa.dm_eq(ya)
                        } else {
                            true
                        }
                    })
                }
            }
            (Value::Ref(ia), Value::Ref(ib)) if self.is_vector(a) && self.is_vector(b) => {
                let (va, la) = self.vector_parts(*ia);
                let (vb, lb) = self.vector_parts(*ib);
                la == lb && va[..la] == vb[..lb]
            }
            (Value::Ref(ia), Value::Null) if self.is_matrix(a) => {
                self.mat_of(*ia) == crate::natives::matrix::IDENTITY
            }
            (Value::Null, Value::Ref(ib)) if self.is_matrix(b) => {
                self.mat_of(*ib) == crate::natives::matrix::IDENTITY
            }
            (Value::Ref(ia), _) if self.is_matrix(a) => {
                self.as_matrix(b).is_some_and(|mb| self.mat_of(*ia) == mb)
            }
            _ => self.pixloc_equiv(a, b).unwrap_or_else(|| a.dm_eq(b)),
        }
    }

    pub(crate) fn vector_index(&self, id: ObjId, idx: &Value) -> RtResult<Value> {
        let Value::Num(n) = idx else {
            return err("bad index");
        };
        let i = *n as isize;
        let (values, len) = self.vector_parts(id);
        if i < 1 || i as usize > len {
            return err("list index out of bounds");
        }
        Ok(Value::Num(values[(i - 1) as usize]))
    }

    pub(crate) fn assign(&mut self, f: &mut Frame, op: AssignOp, lhs: &'static Expression, rhs: &'static Expression) -> RtResult<Value> {
        // Normal assignments evaluate the right side before resolving the
        // target. A safe-navigation target must first check its receiver so
        // that null skips the right side altogether.
        let short_circuit = matches!(op, AssignOp::AndAssign | AssignOp::OrAssign);
        let mut base = None;
        if !short_circuit {
            if let Expression::Base { term, follow } = lhs {
                let safe = follow.iter().any(|x| is_safe_follow(&x.elem));
                if safe && !follow.is_empty() {
                    let (receiver, _, nulled) = self.eval_base_checked(f, &term.elem, &follow[..follow.len() - 1])?;
                    let last_safe = is_safe_follow(&follow[follow.len() - 1].elem);
                    if nulled || (last_safe && matches!(receiver, Value::Null)) {
                        return Ok(Value::Null);
                    }
                    base = Some(receiver);
                }
            }
        }
        let early_rhs = if short_circuit {
            None
        } else {
            let implied = f.implied;
            f.implied = self.expr_decl_type(f, lhs);
            let value = match &base {
                Some(base) => self.eval_holding(f, &[base], rhs),
                None => self.eval(f, rhs),
            };
            f.implied = implied;
            Some(value?)
        };
        let _roots = early_rhs.as_ref().filter(|v| v.is_gc()).map(|v| self.hold_values(&[v]));
        let place = if let (Some(base), Expression::Base { term, follow }) = (base, lhs) {
            self.place_with_base(f, &term.elem, follow, base, false)?
        } else {
            self.place_of(f, lhs)?
        };
        // `a?.b op= x` with a null: the whole assignment is skipped.
        if matches!(place, Place::Void) {
            return Ok(Value::Null);
        }
        // The declared type of the target: what `new()` / `locate()` create on the right.
        let declared = |vm: &Vm, f: &Frame| match &place {
            Place::Local(n) | Place::LocalSlot(_, n) => f.local_decl_type(*n),
            Place::ProcStatic(key) => f.cold().and_then(|c| {
                c.statics
                    .iter()
                    .find_map(|(name, k)| (k == key).then(|| f.local_decl_type(*name)).flatten())
            }),
            Place::Var(Value::Global, n) | Place::Global(n) => vm.declared_type_sym(vm.tree.root().index(), *n),
            Place::Static(owner, n) => vm.declared_type_sym(*owner, *n),
            Place::Var(t, n) => vm.var_decl_type_sym(t, *n),
            _ => None,
        };
        if op == AssignOp::Assign {
            let v = early_rhs.expect("assignment evaluated its right side");
            self.write(f, &place, v.clone())?;
            return Ok(v);
        }
        let _place_roots = self.hold_place(&place);
        let cur = self.read(f, &place)?;
        if matches!(op, AssignOp::AndAssign | AssignOp::OrAssign) {
            let take_rhs = if op == AssignOp::AndAssign { cur.truthy() } else { !cur.truthy() };
            if !take_rhs {
                return Ok(cur);
            }
            f.implied = declared(self, f);
            let v = self.eval(f, rhs);
            f.implied = None;
            let v = v?;
            self.write(f, &place, v.clone())?;
            return Ok(v);
        }
        let r = early_rhs.expect("compound assignment evaluated its right side");
        self.apply_compound_place(f, &place, op, cur, r)
    }

    pub(crate) fn apply_compound_place(&mut self, f: &mut Frame, place: &Place, op: AssignOp, cur: Value, r: Value) -> RtResult<Value> {
        let _roots = if matches!(cur, Value::Num(_)) && matches!(r, Value::Num(_)) {
            None
        } else {
            self.hold_place(place)
        };
        if op == AssignOp::AssignInto {
            if self.overload(&cur, "operator:=") {
                let res = self.call_overload(&cur, "operator:=", vec![r])?;
                self.write(f, place, res.clone())?;
                return Ok(res);
            }
            self.write(f, place, r.clone())?;
            return self.stored_compound_result(f, place, r);
        }
        // `a += b` on a datum: a.operator+=(b) defaults `.` to `src` and writes
        // its return value back into `a` (including `<<=` / `>>=` as of BYOND 516.1690);
        // without one, falls back to `a = a.operator+(b)` (binop below).
        if let Value::Ref(_) = &cur {
            let name = match op {
                AssignOp::AddAssign => "operator+=", AssignOp::SubAssign => "operator-=", AssignOp::MulAssign => "operator*=",
                AssignOp::DivAssign => "operator/=", AssignOp::ModAssign => "operator%=", AssignOp::FloatModAssign => "operator%%=",
                AssignOp::BitOrAssign => "operator|=", AssignOp::BitAndAssign => "operator&=", AssignOp::BitXorAssign => "operator^=",
                AssignOp::LShiftAssign => "operator<<=", AssignOp::RShiftAssign => "operator>>=",
                _ => "",
            };
            if !name.is_empty() && self.overload(&cur, name) {
                let res = self.call_overload(&cur, name, vec![r])?;
                self.write(f, place, res.clone())?;
                return Ok(res);
            }
        }
        if matches!(op, AssignOp::AddAssign | AssignOp::MulAssign) {
            if let Some(id) = self.is_icon_obj(&cur) {
                let operator = if op == AssignOp::MulAssign { BinaryOp::Mul } else { BinaryOp::Add };
                self.icon_arithmetic_in_place(id, &r, operator)?;
                self.write(f, place, cur.clone())?;
                return Ok(cur);
            }
        }
        // List compound assignment mutates in place.
        if let Value::List(l) = &cur {
            if matches!(op, AssignOp::AddAssign | AssignOp::BitOrAssign) && l.borrow().client_list().is_some() {
                self.append_client_display_list(l, &r)?;
                return Ok(cur);
            }
            let (args_proxy, contents_owner, appearances_owner, savedir, is_filters, is_vis, is_verbs) = {
                let lb = l.borrow();
                (
                    lb.args_of().is_some(),
                    lb.contents_of(),
                    lb.appearances(),
                    lb.savedir_of(),
                    lb.filters_of().is_some(),
                    lb.vis_contents_of().is_some() || lb.vis_locs_of().is_some(),
                    lb.verbs_of().is_some(),
                )
            };
            if is_vis {
                match op {
                    AssignOp::AddAssign | AssignOp::BitOrAssign => self.vis_add_all(l, &r),
                    AssignOp::SubAssign => {
                        let items: Vec<Value> = match &r {
                            Value::List(o) => self.list_items_vec(o),
                            other => vec![other.clone()],
                        };
                        for it in &items {
                            self.vis_remove_value(l, it);
                        }
                    }
                    AssignOp::BitAndAssign => self.vis_retain_only(l, &r),
                    _ => return err("unsupported list assignment operator"),
                }
                return Ok(cur);
            }
            if args_proxy {
                return match op {
                    AssignOp::AddAssign | AssignOp::BitOrAssign => err("cannot append to list"),
                    AssignOp::SubAssign | AssignOp::BitAndAssign => err("cannot remove from list"),
                    _ => err("cannot append to list"),
                };
            }
            let r = match r {
                Value::List(source) => Value::List(self.resolve_args_list(&source).unwrap_or(source)),
                other => other,
            };
            let r = DmList::detach(l, &r);
            // `x.contents += y` moves y into x; `-=` moves it out; proxy stays item-empty.
            if let Some(owner) = contents_owner {
                if owner == self.world {
                    return match op {
                        AssignOp::AddAssign | AssignOp::BitOrAssign => err("cannot append to list"),
                        AssignOp::SubAssign | AssignOp::BitAndAssign => err("cannot remove from list"),
                        _ => err("cannot append to list"),
                    };
                }
                let items: Vec<Value> = match &r {
                    Value::List(o) => self.list_items_vec(o),
                    v => vec![v.clone()],
                };
                match op {
                    AssignOp::AddAssign => {
                        self.contents_add_all(owner, &items)?;
                    }
                    AssignOp::BitOrAssign => {
                        let to_add: Vec<Value> = if self.obj(owner).is_some_and(|o| o.kind == Kind::Area) {
                            let current: crate::fast::HashSet<ObjId> = self.obj(owner).map_or_default(|area| {
                                let mut set = crate::fast::HashSet::default();
                                for t in area.contents.iter() {
                                    if let Some(turf) = self.obj(t).filter(|o| o.kind == Kind::Turf) {
                                        set.insert(t);
                                        set.extend(turf.contents.iter());
                                    }
                                }
                                set
                            });
                            items
                                .into_iter()
                                .filter(|v| !v.as_ref().is_some_and(|id| current.contains(&id)))
                                .collect()
                        } else {
                            items
                                .into_iter()
                                .filter(|v| !v.as_ref().is_some_and(|id| {
                                    self.obj(id).and_then(|o| o.loc) == Some(owner)
                                }))
                                .collect()
                        };
                        self.contents_add_all(owner, &to_add)?;
                    }
                    AssignOp::SubAssign => {
                        for it in &items {
                            self.contents_remove(owner, it);
                        }
                    }
                    AssignOp::BitXorAssign => {
                        let mut remaining: crate::fast::HashSet<ObjId> =
                            self.atom_contents(owner).into_iter().collect();
                        let mut missing = Vec::new();
                        for it in items {
                            if it.as_ref().is_some_and(|id| remaining.remove(&id)) {
                                self.contents_remove(owner, &it);
                            } else {
                                missing.push(it);
                            }
                        }
                        self.contents_add_all(owner, &missing)?;
                    }
                    AssignOp::BitAndAssign => {
                        let keep: crate::fast::HashSet<ObjId> = items.iter().filter_map(|v| v.as_ref()).collect();
                        let current = self.atom_contents(owner);
                        let area = self.obj(owner).is_some_and(|o| o.kind == Kind::Area);
                        for c in current {
                            if !keep.contains(&c) {
                                match self.obj(c).map(|o| o.kind) {
                                    Some(Kind::Turf) if area => self.relocate(c, None),
                                    Some(k) if k.is_movable() => self.relocate(c, None),
                                    _ => {}
                                }
                            }
                        }
                    }
                    _ => {}
                }
                return Ok(cur);
            }
            if let Some(sf) = savedir {
                self.savefile_dir_edit(l, sf, op, std::slice::from_ref(&r))?;
                return Ok(cur);
            }
            // Overlay lists hold appearances: convert what goes in or out.
            let (r, op) = match appearances_owner {
                Some(owner) => (self.overlay_items(owner, &r)?, if op == AssignOp::BitOrAssign { AssignOp::AddAssign } else { op }),
                None => (r, op),
            };
            if is_filters && op == AssignOp::BitOrAssign {
                return err("operation not supported by this list");
            }
            if is_filters && op == AssignOp::AddAssign {
                self.append_filters(l, &r)?;
                self.bump_appearance_rev_for_list(l);
                return Ok(cur);
            }
            if is_filters && op == AssignOp::SubAssign {
                self.remove_filters_from(l, &r, false);
                self.bump_appearance_rev_for_list(l);
                return Ok(cur);
            }
            if is_verbs {
                match op {
                    AssignOp::AddAssign | AssignOp::BitOrAssign => {
                        self.verb_list_add_unique(l, &r)?;
                    }
                    AssignOp::SubAssign => {
                        self.verb_list_remove_all(l, &r);
                    }
                    AssignOp::BitAndAssign => {
                        self.verb_list_retain_only(l, &r);
                    }
                    AssignOp::BitXorAssign => {
                        self.verb_list_xor(l, &r)?;
                    }
                    _ => return err("unsupported list assignment operator"),
                }
                return Ok(cur);
            }
            let mode = self.gc_list_mode(l);
            let tracked = mode != crate::gc::GcListMode::None;
            let mut released = Vec::new();
            match op {
                AssignOp::AddAssign => {
                    self.gc_list_add_all(l, &r);
                }
                AssignOp::SubAssign => {
                    let rel = tracked.then_some(&mut released);
                    match &r {
                        Value::List(o) if !Rc::ptr_eq(l, o) => {
                            if o.borrow().contents_of().is_some() {
                                let items = self.list_items_vec(o);
                                l.borrow_mut().remove_all_slice(&items, rel);
                            } else {
                                let ob = o.borrow();
                                l.borrow_mut().remove_all_slice(&ob.items, rel);
                            }
                        }
                        other => {
                            l.borrow_mut().remove_all_collecting(other, rel);
                        }
                    }
                }
                AssignOp::BitAndAssign => {
                    let rel = tracked.then_some(&mut released);
                    match &r {
                        Value::List(o) if o.borrow().contents_of().is_some() => {
                            let items = self.list_items_vec(o);
                            l.borrow_mut().retain_common(&items, rel);
                        }
                        Value::List(o) => l.borrow_mut().retain_common(&o.borrow().items, rel),
                        other => l.borrow_mut().retain_common(std::slice::from_ref(other), rel),
                    }
                }
                AssignOp::BitOrAssign | AssignOp::BitXorAssign => {
                    let xor = op == AssignOp::BitXorAssign;
                    let mut add: Vec<(Value, Option<Value>)> = Vec::new();
                    match &r {
                        Value::List(o) => {
                            let contents = o.borrow().contents_of().is_some().then(|| self.list_items_vec(o));
                            let mut shared = Vec::new();
                            {
                                let (original, o) = (l.borrow(), o.borrow());
                                let items = contents.as_deref().unwrap_or(&o.items);
                                let distinct = contents.is_none() && original.fully_indexed() && o.fully_indexed();
                                let missing = original.missing_from(items, distinct);
                                add.reserve_exact(missing.iter().filter(|&&missing| missing).count());
                                for (item, missing) in items.iter().zip(missing) {
                                    if missing {
                                        let value = (!o.assoc.is_empty() && (distinct || !original.contains(item)))
                                            .then(|| o.assoc.get(&item.key()).cloned()).flatten();
                                        add.push((item.clone(), value));
                                    } else if xor {
                                        shared.push(item.clone());
                                    }
                                }
                            }
                            if !shared.is_empty() {
                                l.borrow_mut().remove_all_slice(&shared, tracked.then_some(&mut released));
                            }
                        }
                        other => {
                            let known = if xor {
                                l.borrow_mut().remove_first_collecting(other, tracked.then_some(&mut released))
                            } else {
                                l.borrow().contains(other)
                            };
                            if !known {
                                add.push((other.clone(), None));
                            }
                        }
                    }
                    let mut lm = l.borrow_mut();
                    let is_alist = lm.alist;
                    let mut new_ref_keys = Vec::new();
                    for (item, assoc) in add {
                        if is_alist {
                            if lm.contains(&item) {
                                continue;
                            }
                            let key_is_live = match &item {
                                Value::Ref(id) => {
                                    new_ref_keys.push(item.clone());
                                    self.obj(*id).is_some()
                                }
                                _ => true,
                            };
                            let val = match assoc {
                                Some(value) => {
                                    self.gc_retain_in_mode(l, mode, &value);
                                    value
                                }
                                None => Value::Null,
                            };
                            self.gc_retain_in_mode(l, mode, &item);
                            if let Some(old) = lm.push_alist_entry_unchecked(item, val, key_is_live) {
                                if tracked && old.is_gc() {
                                    released.push(old);
                                }
                            }
                        } else {
                            if let Some(value) = assoc {
                                self.gc_retain_in_mode(l, mode, &value);
                                if let Some(old) = lm.assoc.insert(item.key(), value) {
                                    if tracked && old.is_gc() {
                                        released.push(old);
                                    }
                                }
                            }
                            self.gc_retain_in_mode(l, mode, &item);
                            lm.items.push(item);
                        }
                    }
                    drop(lm);
                    for k in &new_ref_keys {
                        self.register_alist_ref_key(l, k);
                    }
                }
                _ => return err("unsupported list assignment operator"),
            }
            for old in released {
                self.gc_release_in_mode(mode, &old);
            }
            self.bump_appearance_rev_for_list(l);
            // The list was a copy, the savefile keeps its own.
            let mut target = place;
            while let Place::Deref(ptr) = target {
                target = &ptr.place;
            }
            if matches!(target, Place::OverloadIdx(base, _) if self.savefile_id(base).is_some()) {
                return self.read(f, place);
            }
            return Ok(cur);
        }
        let bin = match op {
            AssignOp::AddAssign => BinaryOp::Add,
            AssignOp::SubAssign => BinaryOp::Sub,
            AssignOp::MulAssign => BinaryOp::Mul,
            AssignOp::DivAssign => BinaryOp::Div,
            AssignOp::ModAssign => BinaryOp::Mod,
            AssignOp::FloatModAssign => BinaryOp::FloatMod,
            AssignOp::BitAndAssign => BinaryOp::BitAnd,
            AssignOp::BitOrAssign => BinaryOp::BitOr,
            AssignOp::BitXorAssign => BinaryOp::BitXor,
            AssignOp::LShiftAssign => BinaryOp::LShift,
            AssignOp::RShiftAssign => BinaryOp::RShift,
            _ => return err(format!("unsupported assignment {op:?}")),
        };
        if matches!(cur, Value::Ref(_)) || matches!(r, Value::Ref(_)) {
            if let Some(result) = self.vector_compound(op, &cur, &r).or_else(|| self.matrix_compound(op, &cur, &r)) {
                let result = result?;
                self.write(f, place, result.clone())?;
                return Ok(result);
            }
        }
        let vector_id = cur.as_ref().filter(|_| self.is_vector(&cur));
        // BYOND 516 quirk (see docs/byond-quirks.md): compound `|=` and `^=` on
        // a `null` LHS coerce `null` to numeric `0` instead of returning `r` by
        // reference like binary `null | r` / `null ^ r`. Numeric/null RHS yields
        // a 24-bit integer; non-numeric RHS (including lists) raises a runtime
        // `type mismatch` error and leaves the LHS unchanged.
        let mut v = if matches!(bin, BinaryOp::BitOr | BinaryOp::BitXor) && matches!(cur, Value::Null) {
            match r.as_num() {
                Some(b) => Value::Num(bits::int24(b) as f32),
                None => {
                    let sym = if bin == BinaryOp::BitOr { "|=" } else { "^=" };
                    return err(format!("type mismatch: 0 {} {}", sym, self.mismatch_operand(&r)));
                }
            }
        } else {
            match (bin, cur.as_num(), r.as_num()) {
                (BinaryOp::LShift, Some(n), Some(count)) => Value::Num(bits::assign_shl(n, count)),
                (BinaryOp::RShift, Some(n), Some(count)) => Value::Num(bits::assign_shr(n, count)),
                _ => self.binop(bin, cur, r)?,
            }
        };
        if let (Some(id), Some(result)) = (vector_id, v.as_ref().filter(|_| self.is_vector(&v))) {
            let (values, len) = self.vector_parts(result);
            self.set_vector(id, values, len);
            v = Value::Ref(id);
        }
        self.write(f, place, v.clone())?;
        self.stored_compound_result(f, place, v)
    }

    /// Compound assignments (`op=` and `:=`) on built-in converting vars or
    /// `dir` return the stored value after conversion, even through `*ptr`
    /// dereferences or aliased `vars` lists.
    fn stored_compound_result(&mut self, f: &mut Frame, place: &Place, v: Value) -> RtResult<Value> {
        let mut target = place;
        while let Place::Deref(ptr) = target {
            target = &ptr.place;
        }
        let sym = match target {
            Place::Var(_, sym) => Some(*sym),
            Place::ListIdx(list, Value::Text(name)) if list.borrow().vars_of().is_some() => {
                self.sym_opt(&name.flat())
            }
            _ => None,
        };
        if let Some(sym) = sym {
            if (converts_on_write(sym) || sym == sym::DIR) && !kept_as_written(sym, &v) {
                return self.read(f, place);
            }
        }
        Ok(v)
    }

    pub(crate) fn place_of(&mut self, f: &mut Frame, e: &'static Expression) -> RtResult<Place> {
        let Expression::Base { term, follow } = e else { return err("invalid assignment target") };
        if follow.is_empty() {
            return match &term.elem {
                Term::Ident(name) => self.ident_place(f, name),
                Term::GlobalIdent(name) => Ok(Place::Global(self.intern(name.as_str()))),
                Term::Expr(inner) => self.place_of(f, inner),
                Term::Call(name, args) if name == "initial" && args.len() == 1 => self.place_of(f, &args[0]),
                _ => err("invalid assignment target"),
            };
        }
        if follow.len() == 1 {
            if let Follow::Field(_, name) = &follow[0].elem {
                if let Some(p) = self.static_member(f, &term.elem, name) {
                    return Ok(p);
                }
            }
        }
        // `*p = v`: the place the pointer names.
        if let Follow::Unary(UnaryOp::Dereference) = &follow[follow.len() - 1].elem {
            let (target, _, nulled) = self.eval_base_checked(f, &term.elem, &follow[..follow.len() - 1])?;
            if nulled {
                return Ok(Place::Void);
            }
            return match target {
                Value::Pointer(t) => Ok(Place::Deref(t)),
                other => err(format!("cannot dereference {}", other.type_name())),
            };
        }
        if let Some(Follow::Index(ikind, idx)) = follow.last().map(|x| &x.elem) {
            if follow.len() == 1
                && matches!(&term.elem, Term::Ident(id) if id == "vars")
                && !f.has_local(sym::VARS)
                && !f.has_static(sym::VARS)
                && !self.global_before_subtype_field(f, sym::VARS)
            {
                if let Value::Ref(_) = f.src {
                    let i = self.eval(f, idx)?;
                    if let Value::Text(name) = &i {
                        return Ok(Place::Var(f.src.clone(), self.intern(name.as_str())));
                    }
                    let vars = self.get_var_sym(&f.src.clone(), sym::VARS)?;
                    return match vars {
                        Value::List(l) => Ok(Place::ListIdx(l, i)),
                        other => err(format!("cannot index {}", other.type_name())),
                    };
                }
            }
            if follow.len() >= 2 {
                if let Follow::Field(fkind, fname) = &follow[follow.len() - 2].elem {
                    if fname.as_str() == "vars"
                        && !(follow.len() == 2 && self.static_member(f, &term.elem, fname).is_some())
                    {
                        let (base, _, nulled) = self.eval_base_checked(f, &term.elem, &follow[..follow.len() - 2])?;
                        if nulled || (matches!(base, Value::Null) && matches!(fkind, PropertyAccessKind::SafeDot | PropertyAccessKind::SafeColon)) {
                            return Ok(Place::Void);
                        }
                        if matches!(base, Value::Ref(_) | Value::Global) {
                            let i = self.eval_holding(f, &[&base], idx)?;
                            if let Value::Text(name) = &i {
                                let sym = self.intern(name.as_str());
                                if !(matches!(base, Value::Global) && sym == sym::VARS) {
                                    return Ok(Place::Var(base, sym));
                                }
                            }
                            let vars = self.get_var_sym(&base, sym::VARS)?;
                            if matches!(vars, Value::Null) && matches!(ikind, ListAccessKind::Safe) {
                                return Ok(Place::Void);
                            }
                            return match vars {
                                Value::List(l) => Ok(Place::ListIdx(l, i)),
                                other => err(format!("cannot index {}", other.type_name())),
                            };
                        }
                        let vars = self.get_var_sym(&base, sym::VARS)?;
                        return self.place_with_base(f, &term.elem, follow, vars, false);
                    }
                }
            }
        }
        let (base, _, nulled) = self.eval_base_checked(f, &term.elem, &follow[..follow.len() - 1])?;
        self.place_with_base(f, &term.elem, follow, base, nulled)
    }

    pub(super) fn place_with_base(&mut self, f: &mut Frame, _term: &'static Term, follow: &'static [Spanned<Follow>], base: Value, nulled: bool) -> RtResult<Place> {
        match &follow[follow.len() - 1].elem {
            Follow::Field(kind, name) => {
                if nulled || (matches!(base, Value::Null) && matches!(kind, PropertyAccessKind::SafeDot | PropertyAccessKind::SafeColon)) {
                    return Ok(Place::Void);
                }
                if let Value::List(l) = &base {
                    if name.as_str() == "len" {
                        return Ok(Place::ListLen(l.clone()));
                    }
                }
                Ok(Place::Var(base, self.intern(name.as_str())))
            }
            Follow::StaticField(name) => {
                if nulled {
                    return Ok(Place::Void);
                }
                // `/type::static_var = v`
                let Some(t) = self.type_of_value(&base) else { return err("::assignment on a non-type") };
                match self.static_owner(t, name) {
                    Some(owner) => Ok(Place::Static(owner, self.intern(name.as_str()))),
                    None => err(format!("{}::{name} is not a static var", self.type_path(t))),
                }
            }
            Follow::Index(kind, idx) => {
                if nulled || (matches!(base, Value::Null) && matches!(kind, ListAccessKind::Safe)) {
                    return Ok(Place::Void);
                }
                let i = self.eval_holding(f, &[&base], idx)?;
                match base {
                    Value::List(l) => Ok(Place::ListIdx(l, i)),
                    v if self.takes_index(&v) => Ok(Place::OverloadIdx(v, i)),
                    _ => err("cannot write to indexed value in this type of list"),
                }
            }
            Follow::Unary(UnaryOp::Dereference) => {
                if nulled {
                    return Ok(Place::Void);
                }
                match base {
                    Value::Pointer(t) => Ok(Place::Deref(t)),
                    other => err(format!("cannot dereference {}", other.type_name())),
                }
            }
            _ => err("invalid assignment target"),
        }
    }

    /// `base[i]` as a value (lists, text, vectors, savefiles).
    pub fn index_value(&mut self, base: &Value, i: &Value) -> RtResult<Value> {
        if self.overload(base, "operator[]") {
            return self.call_overload(base, "operator[]", vec![i.clone()]);
        }
        match base {
            Value::List(l) => self.list_get(l, i),
            Value::Text(t) => Ok(Value::str(&text_index(&t.flat(), i)?)),
            v if self.is_vector(v) => self.vector_index(v.as_ref().unwrap(), i),
            v => match self.savefile_id(v) {
                Some(id) => self.savefile_entry(id, i),
                None => err(format!("cannot index {}", v.type_name())),
            },
        }
    }

    /// True when `base[i]` names a place, apart from lists.
    pub(crate) fn takes_index(&self, base: &Value) -> bool {
        matches!(base, Value::Ref(_))
            && (self.savefile_id(base).is_some()
                || self.overload(base, "operator[]")
                || self.overload(base, "operator[]="))
    }

    /// The savefile (and key) a `>>` reads from: `F` or `F["key"]`. Only
    /// plain variables and fields are evaluated here (they have no side effects).
    pub(crate) fn savefile_source(&mut self, f: &mut Frame, e: &'static Expression) -> RtResult<Option<(ObjId, Option<String>)>> {
        let Expression::Base { term, follow } = e else { return Ok(None) };
        let pure = |t: &Term| matches!(t, Term::Ident(_) | Term::GlobalIdent(_));
        if !pure(&term.elem) || follow.iter().any(|x| !matches!(x.elem, Follow::Field(..) | Follow::Index(..))) {
            return Ok(None);
        }
        if let Some(Follow::Index(_, idx)) = follow.last().map(|x| &x.elem) {
            let (base, _) = self.eval_base(f, &term.elem, &follow[..follow.len() - 1])?;
            if let Some(sf) = self.savefile_id(&base) {
                let idx_val = self.eval_holding(f, &[&base], idx)?;
                let Some(key) = savefile_key(&idx_val) else { return err("bad input src") };
                return Ok(Some((sf, Some(key.into_owned()))));
            }
            return Ok(None);
        }
        let (v, _) = self.eval_base(f, &term.elem, follow)?;
        Ok(self.savefile_id(&v).map(|sf| (sf, None)))
    }

    /// Whether a value is of an input type (`as mob|obj|text|num...`).
    pub(crate) fn matches_input_type(&self, v: &Value, t: InputType) -> bool {
        match v {
            Value::Text(_) => t.intersects(InputType::TEXT | InputType::MESSAGE | InputType::KEY | InputType::PASSWORD | InputType::COLOR | InputType::COMMAND_TEXT),
            Value::Num(_) => t.contains(InputType::NUM),
            Value::Null => t.contains(InputType::NULL),
            Value::Resource(_) | Value::Icon(_) => t.intersects(InputType::FILE | InputType::ICON | InputType::SOUND),
            Value::Ref(id) => match self.obj(*id).map(|o| o.kind) {
                Some(Kind::Mob) => t.contains(InputType::MOB),
                Some(Kind::Obj) => t.contains(InputType::OBJ),
                Some(Kind::Turf) => t.contains(InputType::TURF),
                Some(Kind::Area) => t.contains(InputType::AREA),
                Some(k) if k.is_movable() => t.contains(InputType::OBJ),
                _ => false,
            },
            _ => false,
        }
    }

    pub(crate) fn eval_base(&mut self, f: &mut Frame, term: &'static Term, follows: &'static [Spanned<Follow>]) -> RtResult<(Value, Option<Place>)> {
        let (val, place, _) = self.eval_base_checked(f, term, follows)?;
        Ok((val, place))
    }

    pub(crate) fn eval_base_checked(&mut self, f: &mut Frame, term: &'static Term, follows: &'static [Spanned<Follow>]) -> RtResult<(Value, Option<Place>, bool)> {
        let mut skip_first = false;
        let (mut val, mut place) = if matches!(term, Term::Ident(id) if id == "vars")
            && matches!(follows.first().map(|x| &x.elem), Some(Follow::Index(ListAccessKind::Normal, _)))
            && !f.has_local(sym::VARS)
            && !f.has_static(sym::VARS)
            && !self.global_before_subtype_field(f, sym::VARS)
            && matches!(f.src, Value::Ref(_))
        {
            if let Some(Follow::Index(_, idx)) = follows.first().map(|x| &x.elem) {
                skip_first = true;
                let idx_val = self.eval(f, idx)?;
                if let Value::Text(name) = &idx_val {
                    let sym = self.intern(name.as_str());
                    let v = self.get_var_sym(&f.src.clone(), sym)?;
                    (v, Some(Place::Var(f.src.clone(), sym)))
                } else {
                    let vars = self.get_var_sym(&f.src.clone(), sym::VARS)?;
                    match &vars {
                        Value::List(l) => {
                            let v = self.list_get(l, &idx_val)?;
                            (v, Some(Place::ListIdx(l.clone(), idx_val)))
                        }
                        other => return err(format!("cannot index {}", other.type_name())),
                    }
                }
            } else {
                unreachable!()
            }
        } else if matches!(term, Term::Call(..) | Term::GlobalCall(..) | Term::SelfCall(..)
            | Term::ParentCall(..) | Term::DynamicCall(..) | Term::NewImplicit { .. }
            | Term::NewPrefab { .. } | Term::NewMiniExpr { .. }) {
            frame_call!(self, f, self.eval_term(f, term))
        } else {
            self.eval_term(f, term)?
        };
        // After `?.` / `?[` meets null the rest of the chain is null; only
        // trailing unary operators (`!a?.b`) still apply.
        let mut nulled = false;
        let mut skip_next = skip_first;
        for (i, fo) in follows.iter().enumerate() {
            if skip_next {
                skip_next = false;
                continue;
            }
            if nulled && !matches!(fo.elem, Follow::Unary(_)) {
                continue;
            }
            if let (0, Follow::Field(_, name)) = (i, &fo.elem) {
                if let Some(p) = self.static_member(f, term, name) {
                    val = self.read(f, &p)?;
                    place = Some(p);
                    continue;
                }
            }
            if let (Some(Follow::Field(fkind, fname)), Some(Follow::Index(_ikind, idx))) =
                (Some(&fo.elem), follows.get(i + 1).map(|x| &x.elem))
            {
                if fname.as_str() == "vars" {
                    if matches!(fkind, PropertyAccessKind::SafeDot | PropertyAccessKind::SafeColon)
                        && matches!(val, Value::Null)
                    {
                        val = Value::Null;
                        place = None;
                        nulled = true;
                        skip_next = true;
                        continue;
                    }
                    if matches!(val, Value::Ref(_) | Value::Global) {
                        let idx_val = self.eval_holding(f, &[&val], idx)?;
                        if let Value::Text(name) = &idx_val {
                            let sym = self.intern(name.as_str());
                            let next = if matches!(val, Value::Global) {
                                self.get_global_sym(sym)?.unwrap_or(Value::Null)
                            } else {
                                self.get_var_sym(&val, sym)?
                            };
                            place = if matches!(val, Value::Global) && sym == sym::VARS {
                                None
                            } else {
                                Some(Place::Var(val, sym))
                            };
                            val = next;
                            skip_next = true;
                            continue;
                        }
                        let vars = self.get_var_sym(&val, sym::VARS)?;
                        match &vars {
                            Value::List(l) => {
                                val = self.list_get(l, &idx_val)?;
                                place = Some(Place::ListIdx(l.clone(), idx_val));
                            }
                            other => return err(format!("cannot index {}", other.type_name())),
                        }
                        skip_next = true;
                        continue;
                    }
                }
            }
            match &fo.elem {
                Follow::Index(kind, idx) => {
                    if matches!(kind, ListAccessKind::Safe) && matches!(val, Value::Null) {
                        place = None;
                        nulled = true;
                        continue;
                    }
                    let i = self.eval_holding(f, &[&val], idx)?;
                    match &val {
                        Value::List(l) => {
                            let v = self.list_get(l, &i)?;
                            place = Some(Place::ListIdx(l.clone(), i));
                            val = v;
                        }
                        Value::Text(t) => {
                            val = Value::str(&text_index(&t.flat(), &i)?);
                            place = None;
                        }
                        Value::Ref(id) if self.is_vector(&val) => {
                            val = self.vector_index(*id, &i)?;
                            place = None;
                        }
                        v if self.savefile_id(v).is_some() => {
                            let target = v.clone();
                            val = self.index_value(&target, &i)?;
                            place = Some(Place::OverloadIdx(target, i));
                        }
                        v @ Value::Ref(_) if self.overload(v, "operator[]") => {
                            let target = v.clone();
                            let _roots = i.is_gc().then(|| self.hold_values(&[&target, &i]));
                            val = frame_call!(self, f, self.call_overload(&target, "operator[]", vec![i.clone()]));
                            place = Some(Place::OverloadIdx(target, i));
                        }
                        other => return err(format!("cannot index {}", other.type_name())),
                    }
                }
                Follow::Field(kind, name) => {
                    if matches!(kind, PropertyAccessKind::SafeDot | PropertyAccessKind::SafeColon) && matches!(val, Value::Null) {
                        place = None;
                        nulled = true;
                        continue;
                    }
                    if let (Value::List(l), "len") = (&val, name.as_str()) {
                        let l = l.clone();
                        let n = self.list_len(&l);
                        place = Some(Place::ListLen(l));
                        val = Value::Num(n as f32);
                        continue;
                    }
                    let v = self.get_var(&val, name)?;
                    place = Some(Place::Var(val, self.intern(name.as_str())));
                    val = v;
                }
                Follow::Call(kind, name, args) => {
                    if matches!(kind, PropertyAccessKind::SafeDot | PropertyAccessKind::SafeColon) && matches!(val, Value::Null) {
                        place = None;
                        nulled = true;
                        continue;
                    }
                    let _roots = (!args.is_empty() && val.is_gc()).then(|| self.hold_values(&[&val]));
                    let args = self.eval_args(f, args)?;
                    val = frame_call!(self, f, self.call_proc(val, name, args, f.usr.clone()));
                    place = None;
                }
                Follow::Unary(op) => {
                    // A safe-navigation miss skips ++/-- entirely. Other
                    // unary operators (notably !) still apply to null.
                    if nulled && matches!(op, UnaryOp::PreIncr | UnaryOp::PostIncr | UnaryOp::PreDecr | UnaryOp::PostDecr) {
                        val = Value::Null;
                        place = None;
                    } else {
                        val = frame_call!(self, f, self.unary(f, *op, val, place.take()));
                    }
                }
                Follow::StaticField(name) => {
                    let declared = match (term, i) {
                        (Term::Ident(id), 0) => self.ident_decl_type(f, id),
                        _ => None,
                    };
                    let sym = self.intern(name.as_str());
                    val = self.eval_static_field(declared, &val, sym, name)?;
                    place = None;
                }
                Follow::ProcReference(name) => {
                    let sym = self.intern(name.as_str());
                    val = self.proc_reference(&val, sym, name.as_str())?;
                    place = None;
                }
            }
        }
        Ok((val, place, nulled))
    }

    /// `type.proc/name` or `type::name()`, resolved to the type that defines the proc.
    pub(crate) fn proc_reference(&self, base: &Value, sym: Sym, name: &str) -> RtResult<Value> {
        let Some(ty) = self.type_of_value(base) else {
            return err(format!("unsupported proc reference on {}", base.type_name()));
        };
        let (owner, idx) = match self.find_proc_sym(ty, sym) {
            Some((owner, idx)) => (owner, Some(idx)),
            None => (ty, None),
        };
        Ok(Value::proc_ref_at(Some(owner), name, false, idx))
    }

    pub(crate) fn unary(&mut self, f: &mut Frame, op: UnaryOp, val: Value, place: Option<Place>) -> RtResult<Value> {
        if let Value::Ref(_) = &val {
            // Overloads: -A is operator-(), ~A operator~(), ++A operator++(),
            // A++ operator++(1) (and --); the in-place ones return src.
            let (name, args): (&str, Vec<Value>) = match op {
                UnaryOp::Neg => ("operator-", vec![]),
                UnaryOp::BitNot => ("operator~", vec![]),
                UnaryOp::PreIncr => ("operator++", vec![]),
                UnaryOp::PostIncr => ("operator++", vec![Value::Num(1.0)]),
                UnaryOp::PreDecr => ("operator--", vec![]),
                UnaryOp::PostDecr => ("operator--", vec![Value::Num(1.0)]),
                _ => ("", vec![]),
            };
            if !name.is_empty() && self.overload(&val, name) {
                let _val_root = self.hold_values(&[&val]);
                let _place_roots = place.as_ref().and_then(|p| self.hold_place(p));
                let r = self.call_overload(&val, name, args)?;
                if matches!(op, UnaryOp::Neg | UnaryOp::BitNot) {
                    return Ok(r);
                }
                if let Some(p) = place {
                    self.write(f, &p, r.clone())?;
                }
                return Ok(if matches!(op, UnaryOp::PreIncr | UnaryOp::PreDecr) { r } else { val });
            }
        }
        if matches!(op, UnaryOp::Neg) {
            if let Some(id) = val.as_ref().filter(|_| self.is_vector(&val)) {
                let (v, len) = self.vector_parts(id);
                return self.new_vector([-v[0], -v[1], -v[2]], len);
            }
            if let Some(result) = self.generator_neg(&val) { return result; }
        }
        Ok(match op {
            UnaryOp::Neg => match val {
                Value::Num(n) => Value::Num(-n),
                _ => Value::Num(0.0),
            },
            UnaryOp::Not => Value::bool(!val.truthy()),
            UnaryOp::BitNot => Value::Num(bits::not(val.as_num().unwrap_or(0.0))),
            UnaryOp::PreIncr | UnaryOp::PostIncr | UnaryOp::PreDecr | UnaryOp::PostDecr => {
                let Some(place) = place else { return err("++/-- needs a variable") };
                let n = val.as_num().unwrap_or(0.0);
                let delta = if matches!(op, UnaryOp::PreIncr | UnaryOp::PostIncr) { 1.0 } else { -1.0 };
                self.write(f, &place, Value::Num(n + delta))?;
                if matches!(op, UnaryOp::PreIncr | UnaryOp::PreDecr) {
                    Value::Num(n + delta)
                } else if matches!(val, Value::Null) {
                    Value::Null
                } else {
                    Value::Num(n)
                }
            }
            UnaryOp::Reference => match place {
                Some(place) => Value::Pointer(Rc::new(PointerTarget { place, frame: f.id })),
                None => return err("cannot take the address of this expression"),
            },
            UnaryOp::Dereference => match &val {
                Value::Pointer(t) => self.pointer_read(f, &t.clone())?,
                other => return err(format!("cannot dereference {}", other.type_name())),
            },
        })
    }

    pub fn eval_args(&mut self, f: &mut Frame, args: &'static [Expression]) -> RtResult<Vec<(Option<String>, Value)>> {
        let mut out = Vec::with_capacity(args.len());
        for a in args.iter() {
            if let Some(Term::Call(name, inner)) = a.as_term() {
                if name.as_str() == "arglist" && inner.len() == 1 {
                    if let Value::List(l) = self.eval(f, &inner[0])? {
                        if l.borrow().contents_of().is_some() {
                            for value in self.list_items_vec(&l) {
                                self.gc_push_expression_root(value.clone());
                                out.push((None, value));
                            }
                        } else {
                            let backing = self.resolve_args_list(&l);
                            let l = backing.as_ref().unwrap_or(&l);
                            let l = l.borrow();
                            for item in &l.items {
                                let (name, value) = match (item, l.assoc.get(&item.key())) {
                                    (Value::Text(k), Some(v)) => (Some(k.flat().to_string()), v.clone()),
                                    _ => (None, item.clone()),
                                };
                                self.gc_push_expression_root(value.clone());
                                out.push((name, value));
                            }
                        }
                    }
                    continue;
                }
            }
            if let Expression::AssignOp { op: AssignOp::Assign, lhs, rhs } = a {
                // `name = v`, or with the name as a string: `"name" = v`.
                let name = match lhs.as_term() {
                    Some(Term::Ident(name)) => Some(name.to_string()),
                    Some(Term::String(name)) => Some(name.to_string()),
                    _ => None,
                };
                if let Some(name) = name {
                    let v = self.eval(f, rhs)?;
                    self.gc_push_expression_root(v.clone());
                    out.push((Some(name), v));
                    continue;
                }
            }
            let value = self.eval(f, a)?;
            self.gc_push_expression_root(value.clone());
            out.push((None, value));
        }
        Ok(out)
    }

    pub(crate) fn template(&mut self, lead: &Ident2, parts: &'static [(Option<Expression>, Box<str>)]) -> Rc<Template> {
        let k = parts.as_ptr() as usize ^ (lead.as_str().as_ptr() as usize).rotate_left(17);
        if let Some(t) = self.tpl_cache.get(&k) {
            return t.clone();
        }
        let t = Rc::new(Template::new(lead, parts.iter().map(|(_, tail)| tail.as_ref())));
        self.tpl_cache.insert(k, t.clone());
        t
    }

    pub(super) fn eval_term(&mut self, f: &mut Frame, term: &'static Term) -> RtResult<(Value, Option<Place>)> {
        let v = match term {
            Term::Null => Value::Null,
            Term::Int(i) => Value::Num(*i as f32),
            Term::Float(x) => Value::Num(*x),
            Term::String(s) => {
                let k = s.as_ptr() as usize;
                if let Some(t) = self.str_cache.get(&k) {
                    Value::Text(t.clone())
                } else {
                    let t = Text::plain(&text::parse_string_literal(s));
                    self.str_cache.insert(k, t.clone());
                    Value::Text(t)
                }
            }
            Term::Resource(r) => Value::cached_resource(r.as_str()),
            Term::Ident(name) if matches!(f.src, Value::Null) && f.ctx_ty().is_some() && (name == "type" || name == "parent_type") => {
                // Compile-time defaults can mention the type being described.
                let t = f.ctx_ty().unwrap();
                if name == "type" {
                    Value::Path(t)
                } else {
                    self.parent_type_of(t).map(Value::Path).unwrap_or(Value::Null)
                }
            }
            Term::Ident(name) => {
                // Locals dominate identifier reads. Resolve and read them in
                // one lookup; proc statics still take precedence, and traced
                // reads use the normal path so they are logged as before.
                if trace_read_pattern().is_none() {
                    if let Some(sym) = self.sym_opt(name.as_str()) {
                        if !f.has_static(sym) {
                            if let Some(slot) = f.slot_of(sym) {
                                let v = f.slot_locals[slot as usize].clone();
                                return Ok((self.live(v), Some(Place::LocalSlot(slot, sym))));
                            }
                            if let Some(v) = f.get_local(sym) {
                                return Ok((self.live(v.clone()), Some(Place::Local(sym))));
                            }
                        }
                    }
                }
                if matches!(f.src, Value::Null) && f.ctx_ty().is_some() {
                    if let Some(value) = self.context_const(f, name)? {
                        return Ok((value, None));
                    }
                }
                let p = self.ident_place_read(f, name)?;
                let v = self.read(f, &p)?;
                return Ok((v, Some(p)));
            }
            Term::Expr(e) => self.eval(f, e)?,
            Term::Prefab(pf) if pf.path.last().is_some_and(|(_, n)| n == "proc" || n == "verb") && pf.path.len() > 1 => {
                // `/type/proc`: stands for the type's procs (typesof() expands it).
                let (group, owner) = pf.path.split_last().unwrap();
                Value::proc_ref(Some(self.resolve_type_path(owner)?), group.1.as_str(), false)
            }
            Term::Prefab(pf) if pf.path.len() == 1 && pf.path[0].1 == "proc" => Value::proc_ref(None, "proc", true),
            Term::Prefab(pf) => match pf.path.iter().position(|(_, n)| n == "proc" || n == "verb") {
                Some(i) if i + 1 < pf.path.len() => {
                    let name: &str = pf.path[i + 1].1.as_str();
                    if i == 0 {
                        // `/proc/x` is global; `.proc/x` resolves on the target.
                        if matches!(pf.path[0].0, PathOp::Slash) {
                            self.declared_proc_ref(None, name)
                        } else {
                            Value::proc_ref(None, name, false)
                        }
                    } else {
                        self.declared_proc_ref(Some(self.resolve_type_path(&pf.path[..i])?), name)
                    }
                }
                _ => self.resolve_path_value(&pf.path)?,
            },
            Term::InterpString(lead, parts) => {
                let tpl = self.template(lead, parts);
                // BYOND keeps the receiver of an interpolated field access
                // alive until the entire string has been evaluated, and
                // evaluates all embedded expressions before snapshotting
                // display names / genders for rendering.
                let _string_roots = crate::gc::TemporaryRoots::new(self);
                enum InterpSlot { Empty, Icon(Text), Val(Value) }
                let mut slots = Vec::with_capacity(parts.len());
                for (i, (e, _)) in parts.iter().enumerate() {
                    match e {
                        Some(e) => {
                            let (v, receiver) = {
                                let _roots = crate::gc::TemporaryRoots::new(self);
                                if let (Expression::Base { term, follow }, None) = (e, fold_const_bits(e)) {
                                    let (value, place) = self.eval_base(f, &term.elem, follow)?;
                                    let receiver = match place {
                                        Some(Place::Var(target, _)) => Some(target),
                                        _ => None,
                                    };
                                    (value, receiver)
                                } else {
                                    (self.eval(f, e)?, None)
                                }
                            };
                            if tpl.is_icon_arg(i) {
                                // Snapshot `\icon[...]` immediately before later embeds can mutate it.
                                slots.push(InterpSlot::Icon(self.inline_icon(&v)));
                            } else {
                                if let Some(receiver) = receiver {
                                    self.gc_push_root(receiver);
                                }
                                self.gc_push_expression_root(v.clone());
                                slots.push(InterpSlot::Val(v));
                            }
                        }
                        None => slots.push(InterpSlot::Empty),
                    }
                }
                let mut args = Vec::with_capacity(slots.len());
                for (i, slot) in slots.into_iter().enumerate() {
                    let v = match slot {
                        InterpSlot::Empty => {
                            args.push(Arg::Null(crate::interp::REF_NULL.into()));
                            continue;
                        }
                        InterpSlot::Icon(icon) => {
                            args.push(Arg::Text(icon));
                            continue;
                        }
                        InterpSlot::Val(v) => v,
                    };
                    // operator"" overload: the object chooses its own text.
                    // Non-text return values fall back to default object formatting.
                    if self.any_op_stringify && tpl.shows_text(i) {
                        if let Value::Ref(id) = v {
                            if let Some(ty) = self.obj(id).map(|o| o.ty) {
                                if let Some((pt, idx)) = self.find_proc(ty, "operator\"\"") {
                                    let t = frame_call!(self, f, self.call_operator_text(pt, idx, v.clone(), f.usr.clone()));
                                    if let Value::Text(txt) = t {
                                        args.push(self.interpolated_arg(&tpl, &v, Some(txt)));
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                    args.push(self.interpolated_arg(&tpl, &v, None));
                }
                Value::Text(Text::interp(tpl, args))
            }
            Term::Call(name, args) => self.call_unscoped(f, name, args)?,
            Term::GlobalCall(name, args) => {
                let args = self.eval_args(f, args)?;
                self.call_global(f, name, args)?
            }
            Term::GlobalIdent(name) => self.get_global(name)?.unwrap_or(Value::Null),
            Term::SelfCall(args) => {
                let Some((ty, idx, name)) = f.proc else { return err(".() outside a proc") };
                let args = self.eval_args(f, args)?;
                self.invoke(ty, idx, name, f.src.clone(), f.usr.clone(), args)?
            }
            Term::ParentCall(args) => {
                let Some((ty, idx, name)) = f.proc else { return err("..() outside a proc") };
                let args = if args.is_empty() {
                    self.current_arguments(f).into_iter().map(|v| (None, v)).collect()
                } else {
                    self.eval_args(f, args)?
                };
                match self.parent_proc(ty, idx, name) {
                    Some((pt, pidx)) => self.invoke(pt, pidx, name, f.src.clone(), f.usr.clone(), args)?,
                    None => Value::Null,
                }
            }
            Term::NewImplicit { args } => {
                let Some(ty) = f.implied else { return err("new() without a known type") };
                let global = f.take_init_global();
                let args = match args {
                    Some(a) => self.eval_args(f, a)?,
                    None => Vec::new(),
                };
                self.new_value(ty, CallArgs::Named(args), f.usr.clone(), global)?
            }
            Term::NewPrefab { prefab, args } => {
                let ty = self.resolve_type_path(&prefab.path)?;
                let global = f.take_init_global();
                let args = match args {
                    Some(a) => self.eval_args(f, a)?,
                    None => Vec::new(),
                };
                let mut overrides = Vec::with_capacity(prefab.vars.len());
                for (name, e) in prefab.vars.iter() {
                    let value = self.eval(f, e)?;
                    self.gc_push_expression_root(value.clone());
                    let sym = self.intern(name.as_str());
                    overrides.push((sym, value));
                }
                for (_, value) in &overrides {
                    self.gc_retain(value);
                }
                let previous = std::mem::take(&mut self.prefab_overrides);
                for (_, value) in previous {
                    self.gc_release(&value);
                }
                self.prefab_overrides = overrides;
                self.new_value(ty, CallArgs::Named(args), f.usr.clone(), global)?
            }
            Term::NewMiniExpr { expr, args } => {
                let global = f.take_init_global();
                let mut v = if matches!(f.src, Value::Null) && f.ctx_ty().is_some() {
                    match self.context_const(f, &expr.ident)? {
                        Some(v) => v,
                        None => self.ident_place_read(f, &expr.ident).and_then(|p| self.read(f, &p))?,
                    }
                } else {
                    self.ident_place_read(f, &expr.ident).and_then(|p| self.read(f, &p))?
                };
                for field in expr.fields.iter() {
                    v = self.get_var(&v, &field.ident)?;
                }
                let args = match args {
                    Some(a) => self.eval_args(f, a)?,
                    None => Vec::new(),
                };
                let ty = self.resolve_new_type(&v)?;
                self.new_value(ty, CallArgs::Named(args), f.usr.clone(), global)?
            }
            Term::List(items) => {
                if !items.is_empty() {
                    let template = self.caches.literal_lists.entry(term as *const _ as usize)
                        .or_insert_with(|| crate::vm_comp::literal_list(items));
                    if let Some(template) = template {
                        let list = Value::List(ListCell::new_rc(template.copy()));
                        self.gc_push_expression_root(list.clone());
                        return Ok((list, None));
                    }
                }
                let l = Value::list(Vec::new());
                let Value::List(lr) = &l else { unreachable!() };
                self.gc_push_expression_root(l.clone());
                for item in items.iter() {
                    if let Expression::AssignOp { op: AssignOp::Assign, lhs, rhs } = item {
                        let key = match lhs.as_term() {
                            Some(Term::Ident(name)) => Value::str(name),
                            Some(Term::Null) => Value::str("null"),
                            _ => self.eval(f, lhs)?,
                        };
                        let v = self.eval_holding(f, &[&key], rhs)?;
                        let known = lr.borrow().contains(&key);
                        if !known {
                            self.gc_list_retain_item(lr, &key);
                        }
                        self.gc_list_retain_item(lr, &v);
                        let mut lm = lr.borrow_mut();
                        if !known {
                            lm.items.push(key.clone());
                        }
                        let old = lm.assoc.insert(key.key(), v);
                        drop(lm);
                        if let Some(old) = old {
                            self.gc_list_release_item(lr, &old);
                        }
                    } else {
                        let v = self.eval(f, item)?;
                        self.gc_list_retain_item(lr, &v);
                        lr.borrow_mut().items.push(v);
                    }
                }
                l
            }
            Term::Pick(choices) => {
                let choice = if choices.is_empty() {
                    return Ok((Value::Null, None));
                } else if choices.len() == 1 {
                    0
                } else if choices.iter().all(|(w, _)| w.is_none()) {
                    crate::natives::rand_below(choices.len() as u32) as usize
                } else {
                    let mut weights = Vec::with_capacity(choices.len());
                    for (w, _) in choices.iter() {
                        let weight = match w {
                            Some(w) => self.eval(f, w)?.as_num().unwrap_or(0.0),
                            None => 100.0,
                        };
                        weights.push(weight);
                    }
                    let mut roll = crate::natives::rand_unit() * weights.iter().sum::<f32>();
                    weights.iter().position(|w| {
                        roll -= w;
                        roll < 0.0
                    }).unwrap_or(choices.len() - 1)
                };
                let chosen = self.eval(f, &choices[choice].1)?;
                if choices.len() == 1 {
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
                            return Ok((self.live(Value::Ref(hit)), None));
                        }
                        let backing = self.resolve_args_list(l);
                        let list = backing.as_ref().unwrap_or(l).borrow();
                        let items = &list.items;
                        if items.is_empty() {
                            return err("pick() from empty list");
                        }
                        let i = crate::natives::rand_below(items.len() as u32) as usize;
                        return Ok((items[i].clone(), None));
                    }
                }
                chosen
            }
            Term::Locate { args, in_list } => self.locate(f, args, in_list.as_deref())?,
            Term::DynamicCall(first, second) => {
                let a = self.eval_args(f, first)?;
                let args = self.eval_args(f, second)?;
                self.dynamic_call(f, &a, args)?
            }
            Term::ExternalCall { library, function, args } => {
                let lib = match library {
                    Some(l) => {
                        let v = self.eval(f, l)?;
                        self.flat(&v).to_string()
                    }
                    None => String::new(),
                };
                let fv = self.eval(f, function)?;
                let (lib, func) = if library.is_none() {
                    match fv {
                        Value::External(reference) => (*reference).clone(),
                        _ => return err("Invalid external function reference"),
                    }
                } else {
                    (lib, self.flat(&fv).to_string())
                };
                let a: Vec<Value> = self.eval_args(f, args)?.into_iter().map(|x| x.1).collect();
                self.call_ext(&lib, &func, &a, f.usr.clone())?
            }
            // as(type): the input type's flags (BYOND's own bit values).
            Term::As(t) => Value::Num(t.bits() as f32),
            Term::__IMPLIED_TYPE__ => f.implied.map(Value::Path).unwrap_or(Value::Null),
            Term::Input { args, input_type, in_list } => {
                // input(target?, message, title, default) [as type] [in list]
                let vals: Vec<Value> = self.eval_args(f, args)?.into_iter().map(|x| x.1).collect();
                let (target, rest) = match vals.first() {
                    Some(v @ Value::Ref(_)) if vals.len() >= 2 => (v.clone(), &vals[1..]),
                    _ => (f.usr.clone(), &vals[..]),
                };
                let msg = rest.first().cloned().unwrap_or(Value::Null);
                let title = rest.get(1).cloned().unwrap_or(Value::Null);
                let default = rest.get(2).filter(|v| !matches!(v, Value::Null)).map(|v| self.flat(v).to_string());
                let cancelable = input_type.is_some_and(|t| t.contains(InputType::NULL));
                match in_list {
                    Some(l) => {
                        let options: Vec<Value> = match self.eval(f, l)? {
                            Value::List(l) => self.list_items_vec(&l),
                            _ => Vec::new(),
                        };
                        let labels: Vec<String> = options.iter().map(|o| self.flat(o).to_string()).collect();
                        let pick = self.prompt(&target, "list", &msg, &title, &labels, default, cancelable)?;
                        if matches!(pick, Value::Null) {
                            return Ok((Value::Null, None));
                        }
                        // Hand back the chosen object, not its label.
                        let chosen = self.flat(&pick);
                        options.into_iter().zip(labels).find(|(_, l)| **l == *chosen).map(|(o, _)| o).unwrap_or(Value::Null)
                    }
                    None => {
                        let kind = crate::natives::input_prompt_kind(*input_type);
                        self.prompt(&target, kind, &msg, &title, &[], default, cancelable)?
                    }
                }
            }
            Term::__PROC__ => match f.proc {
                Some((t, idx, name)) if t == self.tree.root().index() => Value::proc_ref_at(None, name, true, Some(idx)),
                Some((t, idx, name)) => Value::proc_ref_at(Some(t), name, false, Some(idx)),
                None => Value::Null,
            },
            Term::__TYPE__ => match f.proc {
                Some((t, _, _)) if t != self.tree.root().index() => Value::Path(t),
                _ => Value::Null,
            },
        };
        Ok((v, None))
    }

    pub(super) fn call_unscoped(&mut self, f: &mut Frame, name: &str, arg_exprs: &'static [Expression]) -> RtResult<Value> {
        // text("[] and []", a, b): the empty embeds take the other arguments in order.
        if name == "text" && arg_exprs.len() > 1 {
            if let Some(Term::InterpString(lead, parts)) = arg_exprs[0].as_term() {
                let tpl = self.template(lead, parts);
                let _string_roots = crate::gc::TemporaryRoots::new(self);
                enum TextSlot { Icon(Text), Val(Value) }
                let mut extra = arg_exprs[1..].iter();
                let mut slots = Vec::with_capacity(parts.len());
                for (i, (e, _)) in parts.iter().enumerate() {
                    let v = match e.as_ref().or_else(|| extra.next()) {
                        Some(e) => {
                            let _roots = crate::gc::TemporaryRoots::new(self);
                            self.eval(f, e)?
                        }
                        None => Value::Null,
                    };
                    if tpl.is_icon_arg(i) {
                        slots.push(TextSlot::Icon(self.inline_icon(&v)));
                    } else {
                        self.gc_push_expression_root(v.clone());
                        slots.push(TextSlot::Val(v));
                    }
                }
                let mut args = Vec::with_capacity(slots.len());
                for (i, slot) in slots.into_iter().enumerate() {
                    let v = match slot {
                        TextSlot::Icon(icon) => {
                            args.push(Arg::Text(icon));
                            continue;
                        }
                        TextSlot::Val(v) => v,
                    };
                    if self.any_op_stringify && tpl.shows_text(i) {
                        if let Value::Ref(id) = v {
                            if let Some(ty) = self.obj(id).map(|o| o.ty) {
                                if let Some((pt, idx)) = self.find_proc(ty, "operator\"\"") {
                                    let t = frame_call!(self, f, self.call_operator_text(pt, idx, v.clone(), f.usr.clone()));
                                    if let Value::Text(txt) = t {
                                        args.push(self.interpolated_arg(&tpl, &v, Some(txt)));
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                    args.push(self.interpolated_arg(&tpl, &v, None));
                }
                return Ok(Value::Text(Text::interp(tpl, args)));
            }
        }
        if name == "issaved" && arg_exprs.len() == 1 {
            let place = self.place_of(f, &arg_exprs[0])?;
            return Ok(Value::bool(self.saved_place(&place)));
        }
        // `istype(x)` with the declared type of x is a parse-time special form.
        if name == "istype" && arg_exprs.len() == 1 {
            let ty = self.expr_decl_type(f, &arg_exprs[0]);
            let val = self.eval(f, &arg_exprs[0])?;
            return Ok(Value::bool(ty.is_some_and(|t| self.istype(&val, t))));
        }
        if name == "initial" && arg_exprs.len() == 1 {
            return self.initial(f, &arg_exprs[0]);
        }
        if name == "nameof" && arg_exprs.len() == 1 {
            return self.nameof(f, &arg_exprs[0]);
        }
        if name == "alist" {
            // alist(k = v, ...): keys may be numbers; L[n] looks up key n.
            let l = Value::list(Vec::new());
            let Value::List(lr) = &l else { unreachable!() };
            lr.borrow_mut().init_alist(false, self.obj_del_epoch);
            self.gc_push_expression_root(l.clone());
            for item in arg_exprs.iter() {
                if let Expression::AssignOp { op: AssignOp::Assign, lhs, rhs } = item {
                    let key = match lhs.as_term() {
                        Some(Term::Ident(n)) => Value::str(n),
                        Some(Term::Null) => Value::str("null"),
                        _ => self.eval(f, lhs)?,
                    };
                    let v = self.eval_holding(f, &[&key], rhs)?;
                    let key_is_live = match &key {
                        Value::Ref(id) => self.obj(*id).is_some(),
                        _ => true,
                    };
                    self.gc_list_retain_item(lr, &v);
                    let old = lr.borrow_mut().put_alist_assoc(&key, v, key_is_live, || {
                        self.gc_list_retain_item(lr, &key);
                    });
                    if matches!(key, Value::Ref(_)) {
                        self.register_alist_ref_key(lr, &key);
                    }
                    if let Some(old) = old {
                        self.gc_list_release_item(lr, &old);
                    }
                } else {
                    let v = self.eval(f, item)?;
                    if !lr.borrow().contains(&v) {
                        let key_is_live = match &v {
                            Value::Ref(id) => self.obj(*id).is_some(),
                            _ => true,
                        };
                        self.gc_list_retain_item(lr, &v);
                        lr.borrow_mut().push_alist_entry_unchecked(v.clone(), Value::Null, key_is_live);
                        if matches!(v, Value::Ref(_)) {
                            self.register_alist_ref_key(lr, &v);
                        }
                    }
                }
            }
            return Ok(l);
        }
        // Multi-argument atom predicates short-circuit left-to-right like &&.
        if arg_exprs.len() >= 2
            && matches!(name, "ismob" | "isobj" | "isturf" | "isarea" | "isloc" | "ismovable")
            && !arg_exprs.iter().any(|a| {
                matches!(a.as_term(), Some(Term::Call(n, inner)) if n.as_str() == "arglist" && inner.len() == 1)
            })
        {
            for expr in arg_exprs {
                let v = self.eval(f, expr)?;
                let k = self.kind(&v);
                let matched = match name {
                    "ismob" => k == Some(Kind::Mob),
                    "isobj" => matches!(k, Some(Kind::Obj | Kind::Movable)),
                    "isturf" => k == Some(Kind::Turf),
                    "isarea" => k == Some(Kind::Area),
                    "ismovable" => k.is_some_and(|k| k.is_movable()),
                    _ => k.is_some_and(|k| k.is_atom()),
                };
                if !matched {
                    return Ok(Value::bool(false));
                }
            }
            return Ok(Value::bool(true));
        }
        let args = self.eval_args(f, arg_exprs)?;
        let sym = self.intern(name);
        self.call_unscoped_named(f, sym, name, args)
    }

    pub(crate) fn resolve_new_type(&self, v: &Value) -> RtResult<dm::objtree::NodeIndex> {
        match v {
            Value::Path(ty) => Ok(*ty),
            Value::Text(text) => {
                let s = text.flat();
                match self.find_type(&s).filter(|t| t.index() != 0) {
                    Some(ty) => Ok(ty),
                    None => err("new on a non-type value"),
                }
            }
            _ => err("new on a non-type value"),
        }
    }

    pub(crate) fn call_unscoped_named(&mut self, f: &mut Frame, sym: Sym, name: &str, args: Vec<(Option<String>, Value)>) -> RtResult<Value> {
        if let Value::Ref(id) = f.src {
            if let Some(o) = self.obj(id) {
                if let Some(proc_id) = self.resolve_proc_dispatch(o.ty, sym, name) {
                    return self.invoke_proc_entry_args(proc_id, f.src.clone(), f.usr.clone(), CallArgs::Named(args));
                }
            }
        }
        self.call_global(f, name, args)
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macros_that_show_no_text_never_call_the_text_operator() {
        assert!(!crate::text::Template::new(r"\icon", std::iter::once("")).shows_text(0));
        let src = r#"
/datum/named/var/asked = 0
/datum/named/proc/operator""()
    asked++
    return "named"
/world/New()
    var/datum/named/D = new
    var/datum/named/D2 = new
    world.log << "[locate("\ref[D]") == D] [locate(text("\ref[]", D)) == D] [D.asked]"
    world.log << "\roman[D][D]\th"
    world.log << "[D.asked] [D] [D.asked]"
    var/esc = "\\ref[D]"
    world.log << "[esc] [D.asked]"
    var/both = "\the \ref[D] [D2]"
    world.log << "[both == "the named [ref(D2)]"] [D.asked] [D2.asked]"
"#;
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("ref_operator_text.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            let log = vm.log_sink.take().unwrap().into_inner();
            assert_eq!(
                log,
                ["1 1 0", "0th", "0 named 0", r"\refnamed 2", "1 3 0"],
                "vm={vm_enabled}",
            );
        }
    }

    #[test]
    fn initial_reads_declared_values_through_vars_in_vm_and_ast() {
        let src = r#"
var/OUT = ""
/obj/big_box
    var/v = 5
    var/static/st = 4
    proc/own(key)
        v = 8
        name = "own"
        return "[initial(vars[key])] [initial(src.vars[key])] [initial(name)]"
/world/New()
    var/obj/big_box/T = new
    T.v = 7
    T.st = 11
    var/list/L = list("v" = 3, 4)
    OUT = "[initial(T.vars["v"])] [initial(T.vars["name"])] [isnull(initial(T.vars["nope"]))] [T.own("v")]"
    OUT += " [initial(T.vars["st"])] [isnull(initial(L["v"]))] [initial(L[2])]"
"#;
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("initial_vars.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();
            if vm_enabled {
                assert_eq!(vm.vm_stats.compiled_fallback, 0);
            }
            let val = vm.get_global("OUT").unwrap().unwrap();
            assert_eq!(vm.flat(&val).to_string(), "5 big box 1 5 5 big box 11 1 4", "vm={vm_enabled}");
        }
    }

    #[test]
    fn fresh_operands_survive_dm_code_in_the_same_expression() {
        let src = r#"
/datum/coin/var/v = 7
/datum/coin/proc/operator""()
    work()
    return "coin"
/datum/coin/proc/operator+(x)
    work()
    return v + (isnum(x) ? x : x:v)
/datum/coin/proc/operator[](i)
    work()
    return i
/datum/coin/proc/operator[]=(i, x)
    work()
    world.log << "set [i:v] [x] [v]"
/datum/coin/proc/pay(x)
    work()
    return v + x
/datum/purse/var/datum/coin/coin = new
/datum/purse/Del()
    world.log << "gone [coin]"
    ..()
/datum/clobber/proc/operator[](i)
    i = null
    work()
    return 10
/datum/clobber/proc/operator[]=(i, x)
    work()
    world.log << "clobber [i:v] [x]"
/proc/work(r = 1)
    for(var/i in 1 to 5)
        new /datum/coin
    return r
/proc/nap(r)
    sleep(1)
    return r
/proc/purse()
    return new /datum/purse
/world/New()
    world.log << "[new /datum/coin] [new /datum/coin]"
    world.log << "[new /datum/coin] [new /datum/coin] [5]"
    world.log << text("[] []", new /datum/coin, new /datum/coin)
    world.log << (new /datum/coin) + ((new /datum/coin) + 1)
    world.log << (new /datum/coin) + nap(2)
    world.log << (new /datum/coin)[(new /datum/coin) + 1]
    world.log << (new /datum/coin).pay(work(3))
    (new /datum/coin)[new /datum/coin] += 2
    (new /datum/clobber)[new /datum/coin] += 2
    purse().coin += work(2)
    *(&purse().coin) += work(2)
    *(&purse().coin) &&= work(3)
    for(var/k in 1 to 10)
        switch("[new /datum/coin] [new /datum/coin]")
            if("coin coin")
                k = k
    var/list/L = list((new /datum/coin) = work(5))
    world.log << "[L[1]] [L[L[1]]]"
"#;
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("fresh_operands.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.headless = true;
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            for _ in 0..5 {
                vm.tick_start = std::time::Instant::now();
                vm.tick();
            }
            assert!(vm.active_roots.expression.is_empty(), "vm={vm_enabled}");
            assert!(vm.gc_roots.expression.is_empty(), "vm={vm_enabled}");
            assert!(vm.gc_task_roots.is_empty(), "vm={vm_enabled}");
            // The collector has a time budget per tick, a slow machine deletes the purses later
            vm.collect_garbage().unwrap();
            let log = vm.log_sink.take().unwrap().into_inner();
            let (mut gone, log): (Vec<_>, Vec<_>) = log.into_iter().partition(|line| line.starts_with("gone "));
            gone.sort();
            assert_eq!(
                log.join("\n"),
                "coin coin\ncoin coin 5\ncoin coin\n15\n9\n8\n10\nset 7 9 7\nclobber 7 12\ncoin 5",
                "vm={vm_enabled}"
            );
            assert_eq!(gone, ["gone 3", "gone 9", "gone 9"], "vm={vm_enabled}");
        }
    }

    #[test]
    fn static_initializers_read_type_constants_in_vm_and_ast() {
        let src = r#"
var/OUT = ""
/datum/foo
    var/const/lim = 80
    var/static/list/L = list(lim, lim + 1)
    proc/go()
        var/static/x = lim
        return x
/datum/foo/child
    var/static/text = "[lim]"
/world/New()
    var/datum/foo/child/F = new
    OUT = "[F.L[1]] [F.L[2]] [F.text] [F.go()]"
"#;
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("static_const.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();
            let val = vm.get_global("OUT").unwrap().unwrap();
            assert_eq!(vm.flat(&val).to_string(), "80 81 80 80", "vm={vm_enabled}");
        }

        // Lenient trees: context_const must materialize lists (not leak EmptyListInitializer)
        // and reject cyclic var/const declarations without overflowing the stack.
        let lenient_src = r#"
var/OUT = ""
/datum/lenient_list
    var/const/list/L = list()
    var/static/S = L
/datum/lenient_cycle
    var/const/A = list(A)
    var/static/S = A
/world/New()
    var/datum/lenient_list/LL = new
    OUT = "[islist(LL.S)]|[LL.S:len]|[isnull(/datum/lenient_cycle::S)]"
"#;
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("lenient_const.dme");
        std::fs::write(&dme, lenient_src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, true, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.lenient = true;
        vm.boot(&[]).unwrap();
        let val = vm.get_global("OUT").unwrap().unwrap();
        assert_eq!(vm.flat(&val).to_string(), "1|0|1");

        // Lazy proc-static init (hot-reload path) must also respect proc-local
        // var/const shadowing an enclosing type's var/const.
        let lazy_src = r#"
/datum/lazy_pc
    var/const/lim = 80
    proc/go()
        var/const/lim = 5
        var/static/x = lim
        return x
/world/New()
    return
"#;
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("lazy_const.dme");
            std::fs::write(&dme, lazy_src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();
            // Drop pre-booted proc statics so `go()` exercises `init_lazy_proc_static`.
            vm.proc_statics.clear();
            let ty = vm.find_type("/datum/lazy_pc").unwrap();
            let obj = Value::Ref(vm.instantiate(ty).unwrap());
            let res = vm.call_proc(obj, "go", vec![], Value::Null).unwrap();
            assert_eq!(vm.flat(&res).to_string(), "5", "lazy proc static vm={vm_enabled}");
        }
    }

    #[test]
    fn dynamic_new_accepts_text_typepaths_in_vm_and_ast() {
        let src = r#"
var/OUT = ""

/proc/foo()
    return 1

/datum/foo
    var/label = "default"
    New(l)
        if(!isnull(l))
            label = l

/proc/try_new_pos(t)
    try
        var/datum/foo/x = new t()
        return "[x.type]:[x.label]"
    catch(var/exception/e)
        return e.name

/proc/try_new_named(t)
    try
        var/datum/foo/x = new t(l = "named")
        return "[x.type]:[x.label]"
    catch(var/exception/e)
        return e.name

/world/New()
    var/t = "/datum/foo"
    var/r_pos = try_new_pos(t)
    var/datum/foo/b = new t("pos")
    var/r_named = try_new_named(t)
    var/r_bad = try_new_pos("/not/a/type")
    var/r_bad_named = try_new_named("/not/a/type")
    var/r_proc = try_new_pos("/proc/foo")
    var/r_root = try_new_pos("/")
    var/r_num = try_new_pos(42)
    OUT = "[r_pos]|[b.type]:[b.label]|[r_named]|[r_bad]|[r_bad_named]|[r_proc]|[r_root]|[r_num]"
"#;
        let expected = "/datum/foo:default|/datum/foo:pos|/datum/foo:named|new on a non-type value|new on a non-type value|new on a non-type value|new on a non-type value|new on a non-type value";
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("dynamic_new_text.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();
            if vm_enabled {
                assert_eq!(vm.vm_stats.compiled_fallback, 0);
            }
            let val = vm.get_global("OUT").unwrap().unwrap();
            assert_eq!(vm.flat(&val).to_string(), expected, "vm={vm_enabled}");
        }
    }

    #[test]
    fn huge_numbers_neither_panic_nor_hang() {
        let src = r#"
var/OUT
/proc/try_radix(base)
    try
        return num2text(35, 40, base)
    catch(var/exception/e)
        return e.name
/world/New()
    var/huge = 1.#INF
    var/list/L = list(1)
    L.len = huge
    var/obj/O = new
    O.step_x = -1e30
    var/icon/I = icon()
    I.Crop(1, 1, 5000, 5)
    OUT = "[-huge % -1] [huge % 7] [2147483648 % 7]"
    OUT += "|\roman[-huge] [huge]\th [-huge]\th"
    OUT += "|[num2text(1.5, huge)] [num2text(huge, huge, 2)] [try_radix(36)] [try_radix(37)]"
    OUT += "|[roll(huge, 1)] [L.len] [I.Width()]"
"#;
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("huge.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();
            let val = vm.get_global("OUT").unwrap().unwrap();
            assert_eq!(
                vm.flat(&val).to_string(),
                format!("0 1 -2|-inf umpteenth -2147483647th|1.5 {} {:0>32} bad radix|2.14748e+09 0 0", "1".repeat(32), "z"),
                "vm={vm_enabled}",
            );
        }
    }

    #[test]
    fn large_bitwise_operands_and_shift_counts_agree_in_vm_and_ast() {
        let src = r#"
var/OUT = ""
/proc/ops(a, b, n)
    return "[a & b],[a | b],[~a],[b << n],[b >> n],[b << -n]"
/proc/compound(a, n)
    var/b = a
    a <<= n
    b >>= n
    return "[a],[b]"
/world/New()
    var/hot
    for(var/i in 1 to 5000)
        hot = ops(4294967296, 5, 33)
        hot = ops(7, 5, 33)
    OUT = "[ops(4294967296, 5, 33)]|[hot]|[compound(-1, 24)]|[compound(5, 33)]|[~(-3)],[-3 << 1],[1 << 32]|[4294967296 | null]"
"#;
        let expected = "5,16777215,0,10,2,5|5,7,16777208,10,2,5|0,255|10,2|16777215,0,1|4.29497e+09";
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("bitwise_operands.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();
            let val = vm.get_global("OUT").unwrap().unwrap();
            assert_eq!(vm.flat(&val).to_string(), expected, "vm={vm_enabled}");
        }
    }

    #[test]
    fn failing_proc_returns_its_dot_in_vm_and_ast() {
        let src = r#"
var/OUT = ""
/datum/a
    var/foo

/proc/index()
    . = 7
    var/list/L
    L[1] = 5
    return 8

/proc/crash()
    . = "dot"
    CRASH("boom")

/proc/nodot()
    CRASH("boom")

/proc/nowait()
    set waitfor = 0
    . = "early"
    CRASH("boom")

/proc/bad_default(datum/a/A, x = A.foo)
    . = "body"
    return x

/proc/caught()
    . = "outer"
    try
        . = crash()
    catch
        . += "+"

/world/New()
    OUT = "[index()]|[crash()]|[isnull(nodot())]|[nowait()]|[isnull(bad_default())]|[caught()]"
"#;
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("failing_proc_dot.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();
            let val = vm.get_global("OUT").unwrap().unwrap();
            assert_eq!(vm.flat(&val).to_string(), "7|dot|1|early|1|outer+", "vm={vm_enabled}");
        }
    }

    #[test]
    fn failing_proc_dot_survives_world_error_gc_and_pure_leaf_in_vm_and_ast() {
        let src = r#"
var/OUT = ""
var/DELETED = 0
var/ERR_COUNT = 0

/datum/box
    var/val = 42
    Del()
        DELETED++
        ..()

/world/Error(exception/e)
    ERR_COUNT++
    var/list/trash = list()
    for(var/i in 1 to 16)
        trash += new /datum()
    trash = null

/proc/make_and_crash()
    . = new /datum/box()
    CRASH("after alloc")

/proc/pure_div(x)
    . = 7
    return 1 / x

/proc/pure_idx(list/L)
    . = 9
    return L[1]

/world/New()
    var/datum/box/b = make_and_crash()
    var/d1 = pure_div(0)
    var/d2 = pure_idx(null)
    OUT = "[istype(b, /datum/box) ? b.val : 0]|[DELETED]|[d1]|[d2]|[ERR_COUNT]"
"#;
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("failing_proc_dot_gc_pure_leaf.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();
            if vm_enabled {
                for name in ["pure_div", "pure_idx"] {
                    let sym = vm.intern(name);
                    let &(_, _, id) = vm.root_user_procs.get(&sym).expect(name);
                    let cp = vm.proc_entries[id as usize].compiled.as_ref().expect(name);
                    assert!(cp.pure_leaf, "{name} should compile as pure_leaf");
                }
            }
            let val = vm.get_global("OUT").unwrap().unwrap();
            assert_eq!(vm.flat(&val).to_string(), "42|0|7|9|3", "vm={vm_enabled}");
        }
    }

    #[test]
    fn savefile_entries_are_assignable_by_index_in_vm_and_ast() {
        let src = r#"
var/OUT
/proc/store(savefile/S, key)
    try
        S[key] = 1
    catch(var/exception/e)
        return e.name
/world/New()
    var/savefile/S = new
    S["a"] = 5
    S["a"] += 3
    S["a"]++
    S["b/c"] ||= "x"
    S["l"] = list(1)
    S["l"] += 2
    var/pointer = &S["p"]
    *pointer = 6
    S.cd = "/b"
    S["d"] = 7
    OUT = "[S["/a"]] [S["c"]] [length(S["/l"])] [S["/p"]] [S["/b/d"]]|[S[2]] [isnull(S[3])]|[store(S, 9)]|[store(S, null)]"
"#;
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("savefile_index.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();
            let val = vm.get_global("OUT").unwrap().unwrap();
            assert_eq!(vm.flat(&val).to_string(), "9 x 1 6 7|d 1|index out of bounds|bad index", "vm={vm_enabled}");
        }
    }

    #[test]
    fn null_list_and_bitwise_ops_match_byond_516_in_vm_and_ast() {
        let src = r#"
var/OUT = ""
var/list/GLOB_A = list("pistol")
var/list/GLOB_B = list("ammo")
var/GLOB_TARGET = null

/datum/jacket
    var/list/allowed = list("base")
    proc/init_allowed()
        allowed += GLOB_A

/datum/jacket/frontier
    allowed = null
    init_allowed()
        ..()
        allowed += GLOB_B

/proc/check_args(a, b)
    var/R = null + args
    var/X = null
    X += args
    var/R_or = null | args
    var/R_xor = null ^ args
    R[1] = 77
    return "[R == args]:[X == args]:[R_or == args]:[R_xor == args]:[a]:[args[1]]"

/proc/check_quickened_slot_add()
    var/x = 0
    for(var/i in 1 to 10)
        x += 1
    var/list/L = list(10)
    x = null
    x += L
    x += 20
    return "[x == L]:[L.len]:[L[2]]"

/proc/try_err(code)
    var/list/L = list(1, 2)
    try
        switch(code)
            if(1)
                var/a = 0 + L
                return "NOERR:[a]"
            if(2)
                var/b = 0
                b += L
                return "NOERR:[b]"
            if(3)
                var/c = null
                c |= L
                return "NOERR:[c]"
            if(4)
                var/d = null
                d ^= L
                return "NOERR:[d]"
            if(5)
                var/e = null
                e |= "hi"
                return "NOERR:[e]"
    catch(var/exception/ex)
        return "ERR:[ex.name]"

/proc/check_unchanged_after_err()
    var/list/L = list(1)
    var/c = null
    var/d = null
    try
        c |= L
    catch(var/exception/e1)
    try
        d ^= L
    catch(var/exception/e2)
    return "[isnull(c)]:[isnull(d)]"

/world/New()
    // Binary +, |, ^ alias list by reference
    var/list/L1 = list(1, 2)
    var/R_add = null + L1
    R_add += 3
    var/list/L2 = list(1, 2)
    var/X_add = null
    X_add += L2
    X_add += 3
    var/list/L3 = list(1, 2)
    var/R_or = null | L3
    R_or += 3
    var/list/L4 = list(1, 2)
    var/R_xor = null ^ L4
    R_xor += 3

    // Global & value-used compound +=
    var/list/L5 = list("g")
    GLOB_TARGET = null
    var/ret = (GLOB_TARGET += L5)
    ret += "h"

    // null & L and null &= L yield numeric 0
    var/list/L6 = list(1, 2)
    var/R_and = null & L6
    var/X_and = null
    X_and &= L6

    // Compound |= / ^= on null with null or numeric RHS
    var/n_or = null; n_or |= null
    var/n_xor = null; n_xor ^= null
    var/f_or = null; f_or |= 1.5
    var/f_xor = null; f_xor ^= -1

    // Binary | / ^ on null with float/negative RHS preserve RHS verbatim
    var/b_or = null | 1.5
    var/b_xor = null ^ -1

    // Proxy lists (contents, args) and alist preserve live reference
    var/obj/A = new()
    var/obj/B = new(A)
    var/C_ref = null + A.contents
    var/obj/C = new()
    C_ref += C
    var/alist/AL = alist("k" = 1)
    var/AL_ref = null + AL
    AL_ref["m"] = 2

    // Frontier colonist inheritance aliasing case
    var/datum/jacket/frontier/F = new()
    F.init_allowed()

    // Special ref types (matrix, vector) return RHS by reference
    var/matrix/M = matrix(1, 2, 3, 4, 5, 6)
    var/M_ref = null + M
    var/vector/V = vector(3, 4)
    var/V_ref = null + V

    var/parts = list(
        "add=[R_add == L1]:[L1.len]",
        "addassign=[X_add == L2]:[L2.len]",
        "bitor=[R_or == L3]:[L3.len]",
        "bitxor=[R_xor == L4]:[L4.len]",
        "glob=[GLOB_TARGET == L5]:[ret == L5]:[L5.len]",
        "and=[isnum(R_and)]:[R_and]:[isnum(X_and)]:[X_and]",
        "nullbit=[isnum(n_or)]:[n_or]:[isnum(n_xor)]:[n_xor]:[f_or]:[f_xor]",
        "binbit=[b_or]:[b_xor]",
        "contents=[C_ref == A.contents]:[C.loc == A]:[A.contents.len]",
        "args=[check_args(10, 20)]",
        "alist=[AL_ref == AL]:[AL["m"]]",
        "frontier=[F.allowed == GLOB_A]:[GLOB_A.len]:[("ammo" in GLOB_A)]",
        "quickened=[check_quickened_slot_add()]",
        "matvec=[M_ref == M]:[V_ref == V]",
        "e1=[try_err(1)]",
        "e2=[try_err(2)]",
        "e3=[try_err(3)]",
        "e4=[try_err(4)]",
        "e5=[try_err(5)]",
        "unchanged=[check_unchanged_after_err()]"
    )
    OUT = jointext(parts, "|")
"#;
        let expected = [
            "add=1:3",
            "addassign=1:3",
            "bitor=1:3",
            "bitxor=1:3",
            "glob=1:1:2",
            "and=1:0:1:0",
            "nullbit=1:0:1:0:1:16777215",
            "binbit=1.5:-1",
            "contents=1:1:2",
            "args=1:1:1:1:77:77",
            "alist=1:2",
            "frontier=1:2:1",
            "quickened=1:2:20",
            "matvec=1:1",
            "e1=ERR:type mismatch: 0 + /list",
            "e2=ERR:type mismatch: 0 + /list",
            "e3=ERR:type mismatch: 0 |= /list",
            "e4=ERR:type mismatch: 0 ^= /list",
            "e5=ERR:type mismatch: 0 |= \"hi\"",
            "unchanged=1:1",
        ]
        .join("|");
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("null_list_ops.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();
            if vm_enabled {
                assert_eq!(vm.vm_stats.compiled_fallback, 0);
            }
            let val = vm.get_global("OUT").unwrap().unwrap();
            assert_eq!(vm.flat(&val).to_string(), expected, "vm={vm_enabled}");
        }
    }

    #[test]
    fn operator_overload_exceptions_propagate_except_text_operator() {
        let src = r#"
/datum/op/proc/operator+(x)
    . = 1
    fail()
    world.log << "operator goes on"
/datum/op/proc/operator[](x)
    throw 5
/datum/op/proc/operator""()
    . = "text"
    throw 6
/proc/fail()
    CRASH("bang")
/world/New()
    var/datum/op/D = new
    try
        world.log << "[D + 1]"
    catch(var/exception/e)
        world.log << "caught+ [e.name]"
    try
        world.log << "[isnull(D[1])]"
    catch(var/e)
        world.log << "caught_idx [e]"
    try
        world.log << "[D] [jointext(list(D), "")]"
        D.operator+(1)
        world.log << "not here"
    catch(var/exception/e)
        world.log << "caught [e.name]"
"#;
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("operator_errors.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            let log = vm.log_sink.take().unwrap().into_inner();
            assert_eq!(log, ["caught+ bang", "caught_idx 5", "text text", "caught bang"], "vm={vm_enabled}");
        }
    }

    #[test]
    fn errors_in_the_text_operator_are_never_printed() {
        let text = r#"
/datum/text/proc/operator""()
    . = "text"
    fails()
    world.log << "goes on"
    throw EXCEPTION("thrown")
/datum/late/proc/operator""()
    . = "late"
    detached()
/proc/fails()
    CRASH("bang")
/proc/detached()
    set waitfor = 0
    sleep(1)
    throw EXCEPTION("after a sleep")
/world/New()
    var/datum/late/L = new
    world.log << "[new /datum/text] [jointext(list(new /datum/text), "")] [L]"
    outside()
/proc/outside()
    throw EXCEPTION("outside")
"#;
        let handler = r#"
/world/Error(exception/e)
    world.log << "handler [isnull(e) ? "null" : e.name]"
"#;
        let bare = ["handler null", "goes on", "handler thrown"];
        let handled = [&bare[..], &bare[..], &["text text late", "handler outside", "handler after a sleep"]].concat();
        let printed = ["goes on", "goes on", "text text late", "runtime error: outside", "runtime error: after a sleep"];
        for vm_enabled in [true, false] {
            for (src, wanted) in [(text.to_owned(), &printed[..]), (format!("{text}{handler}"), &handled[..])] {
                let dir = tempfile::tempdir().unwrap();
                let dme = dir.path().join("operator_text_errors.dme");
                std::fs::write(&dme, src).unwrap();
                let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
                let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
                vm.headless = true;
                vm.vm_enabled = vm_enabled;
                vm.log_sink = Some(Default::default());
                vm.boot(&[]).unwrap();
                for _ in 0..4 {
                    vm.tick_start = std::time::Instant::now();
                    vm.tick();
                }
                assert_eq!(vm.log_sink.take().unwrap().into_inner(), wanted, "vm={vm_enabled}");
            }
        }
    }
}
