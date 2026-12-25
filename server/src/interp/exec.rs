use super::*;

enum LoopStep {
    Continue,
    Break,
    Propagate(Flow),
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

impl Vm {
    // -----------------------------------------------------------------------
    // Statements
    pub fn exec_block(&mut self, f: &mut Frame, block: &'static Block) -> RtResult<Flow> {
        let mut start = 0;
        loop {
            match self.exec_from(f, block, start)? {
                Flow::Goto(label) => {
                    let found = block.iter().position(|s| matches!(&s.elem, Statement::Label { name, .. } if name.as_str() == label));
                    match found {
                        Some(i) => start = i,
                        None => return Ok(Flow::Goto(label)),
                    }
                }
                other => return Ok(other),
            }
        }
    }

    pub(super) fn exec_from(&mut self, f: &mut Frame, block: &'static Block, start: usize) -> RtResult<Flow> {
        for stmt in block[start..].iter() {
            self.budget += 1;
            if self.budget % 65_536 == 0 {
                self.slow_report();
            }
            if self.budget > 2_000_000_000 {
                return err("too many instructions this tick (infinite loop?)");
            }
            let roots = crate::gc::TemporaryRoots::new(self);
            let executed = self.exec_stmt(f, &stmt.elem);
            drop(roots);
            let executed = match executed {
                Ok(flow) if self.has_runnable_gc() => {
                    let before = self.deleted_count;
                    self.collect_garbage_for_tick().map(|()| {
                        if self.returned_to_deleted_src(f, before) { Flow::Return } else { flow }
                    })
                }
                Ok(flow) if !self.has_gc_pending() => self.collect_garbage().map(|()| flow),
                Ok(flow) => Ok(flow),
                // A thrown value lives in RtError until the enclosing catch
                // stores it; it is not a root during this unwinding step.
                Err(error) => Err(error),
            };
            match executed {
                Ok(Flow::Normal) => {}
                Ok(other) => return Ok(other),
                Err(e) if e.deleted_src_return => return Ok(Flow::Return),
                Err(mut e) => {
                    if e.loc.is_none() {
                        e.loc = Some(stmt.location);
                    }
                    return Err(e);
                }
            }
        }
        Ok(Flow::Normal)
    }

    /// Run a spawned frame while exposing its locals to pointers and root scans.
    pub(crate) fn exec_spawned(&mut self, frame: &mut Frame, block: &'static Block) -> RtResult<Value> {
        if self.frame_src_deleted(frame) {
            return Ok(Value::Null);
        }
        let frame_guard = LiveFrameGuard::register(self, frame);
        self.depth += 1;
        let caller = frame.proc.map_or((self.tree.root().index(), ""), |(ty, _, name)| (ty, name));
        self.call_stack.push(caller);
        let result = self.exec_block(frame, block);
        self.call_stack.pop();
        self.depth -= 1;
        frame_guard.unregister();
        match result {
            Ok(_) => self.end_proc(Value::Null),
            Err(e) => self.end_failed_spawn(frame, e),
        }
    }

    pub(crate) fn throw_value(&mut self, v: Value) -> Box<RtError> {
        let msg = match v.as_ref().filter(|id| self.is_subtype_path(*id, "/exception")) {
            Some(id) => self.get_var(&Value::Ref(id), "name").map(|n| self.flat(&n).to_string()).unwrap_or_default(),
            None => self.flat(&v).to_string(),
        };
        Box::new(RtError { msg, thrown: Some(v), ..RtError::default() })
    }

    fn loop_step(flow: Flow, labels: &[&str]) -> LoopStep {
        match flow {
            Flow::Normal | Flow::Continue(None) => LoopStep::Continue,
            Flow::Continue(Some(ref l)) if labels.contains(&l.as_str()) => LoopStep::Continue,
            Flow::Break(None) => LoopStep::Break,
            Flow::Break(Some(ref l)) if labels.contains(&l.as_str()) => LoopStep::Break,
            other => LoopStep::Propagate(other),
        }
    }

    pub(super) fn exec_stmt(&mut self, f: &mut Frame, stmt: &'static Statement) -> RtResult<Flow> {
        self.exec_stmt_labeled(f, stmt, &[])
    }

    fn exec_stmt_labeled(&mut self, f: &mut Frame, stmt: &'static Statement, labels: &[&str]) -> RtResult<Flow> {
        match stmt {
            Statement::Expr(e) => {
                self.eval(f, e)?;
            }
            Statement::Return(e) => {
                if let Some(e) = e {
                    let value = self.eval(f, e)?;
                    self.gc_retain(&value);
                    let old = std::mem::replace(&mut f.dot, value);
                    self.gc_release(&old);
                }
                return Ok(Flow::Return);
            }
            // `throw x`: catch(var/e) gets x itself (an /exception or any value).
            Statement::Throw(e) => {
                let v = self.eval(f, e)?;
                return Err(self.throw_value(v));
            }
            Statement::While { condition, block } => {
                while self.eval(f, condition)?.truthy() {
                    let fl = self.exec_block(f, block)?;
                    match Self::loop_step(fl, labels) {
                        LoopStep::Continue => {}
                        LoopStep::Break => break,
                        LoopStep::Propagate(out) => return Ok(out),
                    }
                }
            }
            Statement::DoWhile { block, condition } => loop {
                let fl = self.exec_block(f, block)?;
                match Self::loop_step(fl, labels) {
                    LoopStep::Continue => {}
                    LoopStep::Break => break,
                    LoopStep::Propagate(out) => return Ok(out),
                }
                if !self.eval(f, &condition.elem)?.truthy() {
                    break;
                }
            },
            Statement::If { arms, else_arm } => {
                for (cond, block) in arms {
                    if self.eval(f, &cond.elem)?.truthy() {
                        return self.exec_block(f, block);
                    }
                }
                if let Some(b) = else_arm {
                    return self.exec_block(f, b);
                }
            }
            Statement::ForInfinite { block } => loop {
                let fl = self.exec_block(f, block)?;
                match Self::loop_step(fl, labels) {
                    LoopStep::Continue => {}
                    LoopStep::Break => break,
                    LoopStep::Propagate(out) => return Ok(out),
                }
            },
            Statement::ForLoop { init, test, inc, block } => {
                let mut run_inc_first = false;
                if let Some(init) = init {
                    let init_flow = match &**init {
                        Statement::Var(v) => {
                            self.exec_var_inner(f, v, true)?;
                            Flow::Normal
                        }
                        Statement::Vars(vs) => {
                            for v in vs {
                                self.exec_var_inner(f, v, true)?;
                            }
                            Flow::Normal
                        }
                        _ => self.exec_stmt(f, init)?,
                    };
                    match init_flow {
                        Flow::Normal => {}
                        Flow::Continue(None) => run_inc_first = true,
                        Flow::Continue(Some(ref l)) if labels.contains(&l.as_str()) => run_inc_first = true,
                        Flow::Break(None) => return Ok(Flow::Normal),
                        Flow::Break(Some(ref l)) if labels.contains(&l.as_str()) => return Ok(Flow::Normal),
                        other => return Ok(other),
                    }
                }
                if run_inc_first {
                    if let Some(inc) = inc {
                        match Self::loop_step(self.exec_stmt(f, inc)?, labels) {
                            LoopStep::Continue => {}
                            LoopStep::Break => return Ok(Flow::Normal),
                            LoopStep::Propagate(out) => return Ok(out),
                        }
                    }
                }
                loop {
                    if let Some(t) = test {
                        if !self.eval(f, t)?.truthy() {
                            break;
                        }
                    }
                    let fl = self.exec_block(f, block)?;
                    match Self::loop_step(fl, labels) {
                        LoopStep::Continue => {}
                        LoopStep::Break => break,
                        LoopStep::Propagate(out) => return Ok(out),
                    }
                    if let Some(inc) = inc {
                        match Self::loop_step(self.exec_stmt(f, inc)?, labels) {
                            LoopStep::Continue => {}
                            LoopStep::Break => break,
                            LoopStep::Propagate(out) => return Ok(out),
                        }
                    }
                }
            }
            Statement::ForList(fl) => {
                let name_sym = self.intern(fl.name.as_str());
                if let Some(t) = fl.var_type.as_ref().and_then(|vt| self.tree_path_type(&vt.type_path)) {
                    f.insert_local_type(name_sym, t);
                }
                // The world iterator enumerates weak IDs. Iterating a regular
                // list, on the other hand, owns a snapshot of its values.
                let roots = crate::gc::TemporaryRoots::new(self);
                // `for(var/obj/O in L)` keeps only matching instances; `as obj|text`
                // keeps the values of those input types instead (`as anything`: all).
                let input = fl.input_type.filter(|t| !t.is_empty() && !t.contains(InputType::ANYTHING));
                let anything = fl.input_type.is_some_and(|t| t.contains(InputType::ANYTHING));
                let filter = if anything || input.is_some() {
                    None
                } else if fl.name == LOOP_VALUE {
                    self.reset_decl_type(f, &fl.reset)
                } else if let Some(vt) = &fl.var_type {
                    self.tree_path_type(&vt.type_path)
                } else {
                    self.ident_decl_type(f, fl.name.as_str())
                };
                let mut world_iteration = false;
                let datum_plan = if fl.in_list.is_none() {
                    self.datum_loop_plan(filter, input)
                } else {
                    DatumLoop::World
                };
                let mut datums = match datum_plan {
                    DatumLoop::Scan(ty) => Some((ty, 0usize)),
                    DatumLoop::Empty | DatumLoop::World => None,
                };
                let mut items: Box<dyn Iterator<Item = Value>> = match &fl.in_list {
                    Some(e) => match self.eval(f, e)? {
                        Value::List(l) => {
                            if let Some(id) = l.borrow().contents_of() {
                                let items = if id == self.world {
                                    world_iteration = true;
                                    self.filtered_world_objects(filter, input)
                                } else {
                                    let items = self.filtered_atom_contents(id, filter, input);
                                    self.gc_push_id_root(id);
                                    for item in &items {
                                        self.gc_push_id_root(*item);
                                    }
                                    items
                                };
                                Box::new(items.into_iter().map(Value::Ref))
                            } else {
                                let backing = self.resolve_args_list(&l);
                                let lr = backing.as_ref().unwrap_or(&l);
                                self.prune_alist_dead_refs(lr);
                                let items = lr.borrow().iter_order();
                                for value in &items { self.gc_push_root(value.clone()); }
                                Box::new(items.into_iter())
                            }
                        }
                        Value::Ref(id) if id == self.world => {
                            world_iteration = true;
                            let items = self.filtered_world_objects(filter, input);
                            Box::new(items.into_iter().map(Value::Ref))
                        }
                        Value::Ref(id) => {
                            let items = self.filtered_atom_contents(id, filter, input);
                            self.gc_push_id_root(id);
                            for item in &items { self.gc_push_id_root(*item); }
                            Box::new(items.into_iter().map(Value::Ref))
                        }
                        // BYOND treats non-containers, including numbers and
                        // text, as empty when used as a for-in source.
                        _ => Box::new(std::iter::empty()),
                    },
                    None if datum_plan != DatumLoop::World => Box::new(std::iter::empty()),
                    None => {
                        world_iteration = true;
                        let items = self.implicit_loop_objects(filter, input);
                        Box::new(items.into_iter().map(Value::Ref))
                    }
                };
                let place = if fl.var_type.is_some() {
                    None
                } else {
                    Some(self.ident_place(f, fl.name.as_str())?)
                };
                let mut broke = false;
                let iterated = (|| -> RtResult<Flow> {
                    loop {
                        let item = match &mut datums {
                            Some((ty, next)) => self.next_loop_datum(*ty, next).map(Value::Ref),
                            None => items.next(),
                        };
                        let Some(item) = item else { break };
                        if world_iteration && item.as_ref().is_some_and(|id| self.obj(id).is_none()) {
                            continue;
                        }
                        if let Some(t) = filter {
                            if !self.istype(&item, t) {
                                continue;
                            }
                        }
                        if let Some(t) = input {
                            if !self.matches_input_type(&item, t) {
                                continue;
                            }
                        }
                        if let Some(place) = &place {
                            self.write(f, place, item)?;
                        } else {
                            self.gc_retain(&item);
                            if let Some(old) = f.insert_local(name_sym, item) {
                                self.gc_release(&old);
                            }
                        }
                        let flow = self.exec_block(f, &fl.block)?;
                        match Self::loop_step(flow, labels) {
                            LoopStep::Continue => {}
                            LoopStep::Break => {
                                broke = true;
                                break;
                            }
                            LoopStep::Propagate(out) => return Ok(out),
                        }
                    }
                    Ok(Flow::Normal)
                })();
                drop(roots);
                let flow: Flow = iterated?;
                if !matches!(flow, Flow::Normal) {
                    return Ok(flow);
                }
                if !broke {
                    if let Some(place) = &place {
                        self.write(f, place, Value::Null)?;
                    } else if datum_plan != DatumLoop::World {
                        // Release the loop-local datum reference on normal exhaustion
                        // without inserting a Null binding that shadows src/global vars.
                        if let Some(old) = f.remove_local(name_sym) {
                            self.gc_release(&old);
                        }
                        f.remove_local_type(name_sym);
                    }
                    for e in &fl.reset { self.eval(f, e)?; }
                } else if place.is_none() && datum_plan != DatumLoop::World {
                    if let Some(old) = f.remove_local(name_sym) {
                        self.gc_release(&old);
                    }
                    f.remove_local_type(name_sym);
                }
            }
            Statement::ForKeyValue(kv) => {
                let key_sym = self.intern(kv.key.as_str());
                let val_sym = self.intern(kv.value.as_str());
                let deferred_key = kv.var_type.is_some() && kv.value == LOOP_VALUE && kv.key != LOOP_KEY;
                let loop_key_sym = deferred_key.then(|| self.intern(LOOP_KEY));
                let filter = if kv.key == LOOP_KEY {
                    self.reset_decl_type(f, &kv.reset)
                } else if let Some(vt) = &kv.var_type {
                    self.tree_path_type(&vt.type_path)
                } else {
                    self.ident_decl_type(f, kv.key.as_str())
                };
                let places = if kv.var_type.is_some() {
                    None
                } else {
                    Some((self.ident_place(f, kv.key.as_str())?, self.ident_place(f, kv.value.as_str())?))
                };
                let Some(e) = &kv.in_list else { return err("for(k, v) needs a list") };
                let pairs: Vec<(Value, Value)> = match self.eval(f, e)? {
                    Value::List(l) => {
                        if let Some(owner) = l.borrow().contents_of() {
                            self.atom_contents(owner).into_iter().map(|id| (Value::Ref(id), Value::Null)).collect()
                        } else {
                            let backing = self.resolve_args_list(&l);
                            let l = backing.as_ref().unwrap_or(&l);
                            self.prune_alist_dead_refs(l);
                            let b = l.borrow();
                            b.iter_order().into_iter().map(|k| { let v = b.assoc.get(&k.key()).cloned().unwrap_or(Value::Null); (k, v) }).collect()
                        }
                    }
                    _ => Vec::new(),
                };
                if kv.var_type.is_some() && kv.key != LOOP_KEY {
                    if let Some(t) = filter {
                        f.insert_local_type(key_sym, t);
                    }
                }
                if deferred_key {
                    if let Some(old) = f.insert_local(key_sym, Value::Null) {
                        self.gc_release(&old);
                    }
                }
                let roots = crate::gc::TemporaryRoots::new(self);
                for (key, value) in &pairs {
                    self.gc_push_root(key.clone());
                    self.gc_push_root(value.clone());
                }
                let mut broke = false;
                let iterated = (|| -> RtResult<Flow> {
                    for (k, v) in pairs {
                        if let Some(t) = filter {
                            if !self.istype(&k, t) {
                                continue;
                            }
                        }
                        if let Some((kp, vp)) = &places {
                            self.write(f, kp, k)?;
                            self.write(f, vp, v)?;
                        } else {
                            let key_dst = loop_key_sym.unwrap_or(key_sym);
                            self.gc_retain(&k);
                            if let Some(old) = f.insert_local(key_dst, k) {
                                self.gc_release(&old);
                            }
                            self.gc_retain(&v);
                            if let Some(old) = f.insert_local(val_sym, v) {
                                self.gc_release(&old);
                            }
                        }
                        let flow = self.exec_block(f, &kv.block)?;
                        match Self::loop_step(flow, labels) {
                            LoopStep::Continue => {}
                            LoopStep::Break => {
                                broke = true;
                                break;
                            }
                            LoopStep::Propagate(out) => return Ok(out),
                        }
                    }
                    Ok(Flow::Normal)
                })();
                drop(roots);
                let flow = iterated?;
                if !matches!(flow, Flow::Normal) {
                    return Ok(flow);
                }
                if !broke {
                    if let Some((kp, vp)) = &places {
                        self.write(f, kp, Value::Null)?;
                        self.write(f, vp, Value::Null)?;
                    }
                    for e in &kv.reset { self.eval(f, e)?; }
                }
            }
            Statement::ForRange(r) => {
                let Value::Num(start) = self.eval(f, &r.start)? else {
                    return err("bad number");
                };
                let Value::Num(end) = self.eval(f, &r.end)? else {
                    return err("bad number");
                };
                let step = match &r.step {
                    Some(s) => match self.eval(f, s)? {
                        Value::Num(n) => n,
                        _ => return err("bad number"),
                    },
                    None => 1.0,
                };
                let name = self.intern(r.name.as_str());
                let place = if r.var_type.is_some() {
                    if let Some(old) = f.insert_local(name, Value::Null) {
                        self.gc_release(&old);
                    }
                    Place::Local(name)
                } else {
                    self.ident_place(f, r.name.as_str())?
                };
                // The range has its own counter. Assign the target only for
                // iterations actually entered; body writes do not change it.
                let mut i = start;
                while if step > 0.0 { i <= end } else if step == 0.0 { false } else { i >= end } {
                    self.write(f, &place, Value::Num(i))?;
                    let flow = self.exec_block(f, &r.block)?;
                    match Self::loop_step(flow, labels) {
                        LoopStep::Continue => {}
                        LoopStep::Break => break,
                        LoopStep::Propagate(out) => return Ok(out),
                    }
                    i += step;
                }
            }
            Statement::Var(v) => self.exec_var(f, v)?,
            Statement::Vars(vs) => {
                for v in vs {
                    self.exec_var(f, v)?;
                }
            }
            Statement::Setting { .. } => {}
            Statement::Spawn { delay, block } => {
                let d = match delay {
                    Some(d) => self.eval(f, d)?.as_num().unwrap_or(0.0),
                    None => 0.0,
                };
                if d < 0.0 {
                    // A negative-delay spawn starts immediately and runs until it sleeps.
                    let mut frame = f.fork(true);
                    let source_frame = f.id;
                    if let Some(Err(e)) = self.outside_try(|vm| vm.run_task(move |vm| {
                        vm.rebase_spawn_frame(source_frame, frame.id);
                        vm.exec_spawned(&mut frame, block)
                    })) {
                        if e.abort_fiber { self.end_callers(e)?; } else { self.report(&e); }
                    }
                    if self.frame_src_deleted(f) { return Ok(Flow::Return); }
                } else {
                    // One queue for spawns and sleepers, ordered by (due, scheduling order).
                    self.task_seq += 1;
                    let rebases = self.current_frame_rebases();
                    let frame = f.fork(false);
                    self.gc_retain_frame(&frame);
                    if !(d > 0.0) && self.should_queue_same_tick() {
                        self.same_tick_spawns.push_back(Spawned {
                            due: crate::tasks::TimerDeadline::Time(self.time),
                            seq: self.task_seq,
                            block,
                            compiled: None,
                            frame,
                            rebases,
                        });
                    } else {
                        self.spawns.push(Spawned {
                            due: self.dm_spawn_deadline(d),
                            seq: self.task_seq,
                            block,
                            compiled: None,
                            frame,
                            rebases,
                        });
                    }
                }
            }
            Statement::Switch { input, cases, default } => {
                let v = self.eval(f, input)?;
                let v_root = v.is_gc().then(|| self.hold_values(&[&v]));
                if self.has_runnable_gc() {
                    let before = self.deleted_count;
                    self.collect_garbage_for_tick()?;
                    if self.returned_to_deleted_src(f, before) {
                        return Ok(Flow::Return);
                    }
                }
                for (case_list, block) in cases.iter() {
                    for case in &case_list.elem {
                        let hit = match case {
                            Case::Exact(e) => self.eval(f, e)?.dm_eq(&v),
                            Case::Range(a, b) => {
                                let (a, b) = (self.eval(f, a)?, self.eval(f, b)?);
                                match (&v, a.as_num(), b.as_num()) {
                                    (Value::Num(x), Some(a), Some(b)) => *x >= a && *x <= b,
                                    _ => false,
                                }
                            }
                        };
                        if hit {
                            drop(v_root);
                            return self.exec_block(f, block);
                        }
                    }
                }
                drop(v_root);
                if let Some(d) = default {
                    return self.exec_block(f, d);
                }
            }
            Statement::TryCatch { try_block, catch_params, catch_block } => {
                self.try_depth += 1;
                let outer_try = std::mem::replace(&mut f.in_try, true);
                let r = self.exec_block(f, try_block);
                f.in_try = outer_try;
                self.try_depth -= 1;
                match r {
                    Ok(fl) => return Ok(fl),
                    Err(e) if e.reported => return Err(e),
                    Err(e) => {
                        self.enter_frame_catch(f);
                        if let Some(p) = catch_params.first() {
                            if let Some(name) = p.last() {
                                let name_sym = self.intern(name.as_str());
                                let start = usize::from(p.first().is_some_and(|s| s == "var"));
                                let type_path = &p[start..p.len() - 1];
                                if !type_path.is_empty() {
                                    if let Some(t) = self.tree_path_type(type_path) {
                                        f.insert_local_type(name_sym, t);
                                    }
                                }
                                let ex = self.make_exception(&e);
                                self.gc_retain(&ex);
                                if let Some(old) = f.insert_local(name_sym, ex) {
                                    self.gc_release(&old);
                                }
                            }
                        }
                        return self.exec_block(f, catch_block);
                    }
                }
            }
            Statement::Continue(l) => return Ok(Flow::Continue(l.clone())),
            Statement::Break(l) => return Ok(Flow::Break(l.clone())),
            Statement::Label { name, block } => {
                if let Some((inner_labels, loop_stmt)) = unwrap_labeled_loop(block) {
                    let mut attached_labels = Vec::with_capacity(1 + inner_labels.len());
                    attached_labels.push(name.as_str());
                    attached_labels.extend(inner_labels);
                    loop {
                        let before = self.deleted_count;
                        match self.exec_stmt_labeled(f, &loop_stmt.elem, &attached_labels) {
                            Ok(Flow::Goto(target)) if attached_labels[1..].contains(&target) => {
                                self.collect_garbage()?;
                                if self.returned_to_deleted_src(f, before) {
                                    return Ok(Flow::Return);
                                }
                            }
                            Ok(other) => return Ok(other),
                            Err(mut e) => {
                                if e.loc.is_none() {
                                    e.loc = Some(loop_stmt.location);
                                }
                                return Err(e);
                            }
                        }
                    }
                }
                return Ok(match self.exec_block(f, block)? {
                    Flow::Break(Some(l)) if &l == name => Flow::Normal,
                    Flow::Continue(Some(l)) if &l == name => Flow::Normal,
                    other => other,
                });
            }
            Statement::Block(block) => return self.exec_block(f, block),
            Statement::Goto(label) => return Ok(Flow::Goto(label.as_str())),
            Statement::Del(e) => {
                let v = self.eval(f, e)?;
                if self.delete_operand(f, e, v)? || self.frame_src_deleted(f) { return Ok(Flow::Return); }
            }
            Statement::Crash(e) => {
                let msg = match e {
                    Some(e) => {
                        let v = self.eval(f, e)?;
                        self.flat(&v).to_string()
                    }
                    None => String::new(),
                };
                return err(msg);
            }
        }
        Ok(Flow::Normal)
    }

    pub(super) fn exec_var(&mut self, f: &mut Frame, v: &'static VarStatement) -> RtResult<()> {
        self.exec_var_inner(f, v, false)
    }

    fn exec_var_inner(&mut self, f: &mut Frame, v: &'static VarStatement, predeclare: bool) -> RtResult<()> {
        let name_sym = self.intern(v.name.as_str());
        let declared = self.tree_path_type(&v.var_type.type_path);
        if let Some(t) = declared {
            f.insert_local_type(name_sym, t);
        }
        if v.var_type.flags.is_static() {
            let site = v as *const VarStatement as usize;
            let key = self.hot_statics.get(&site).copied().unwrap_or(site);
            if !self.proc_statics.contains_key(&key) {
                self.init_lazy_proc_static(f, key, v, declared)?;
            }
            f.insert_static(name_sym, key);
            return Ok(());
        }
        if predeclare {
            f.remove_static(name_sym);
            if let Some(old) = f.insert_local(name_sym, Value::Null) {
                self.gc_release(&old);
            }
        }
        let val = match &v.value {
            Some(e) => {
                f.implied = declared;
                let r = self.eval(f, e);
                f.implied = None;
                r?
            }
            None => Value::Null,
        };
        f.remove_static(name_sym);
        self.gc_retain(&val);
        if let Some(old) = f.insert_local(name_sym, val) {
            self.gc_release(&old);
        }
        Ok(())
    }

}
