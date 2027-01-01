use super::*;

impl Vm {
    /// BYOND's lines naming where an error happened.
    pub fn error_origin(&self, ty: NodeIndex, name: &str, src: &Value, usr: &Value) -> Vec<String> {
        let shown = |vm: &Vm, v: &Value| match v {
            Value::Null => "null".to_string(),
            Value::Ref(id) if *id == vm.world => "world".to_string(),
            v => vm.flat(v).to_string(),
        };
        let (src_text, usr_text) = (shown(self, src), if usr.dm_eq(src) { "(src)".to_string() } else { shown(self, usr) });
        // A proc declared here shows as /type/proc/name; an override of an
        // inherited or built-in proc as /type/name (BYOND names the source form).
        let declared = self.user_proc_decl(ty, name).is_some();
        let owner = self.type_path(ty).trim_end_matches('/');
        let path = if declared || ty == self.tree.root().index() { format!("{owner}/proc/{name}") } else { format!("{owner}/{name}") };
        vec![
            format!("proc name: {} ({path})", self.proc_shown_name(ty, name)),
            format!("  usr: {usr_text}"),
            format!("  src: {src_text}"),
        ]
    }

    /// Record a runtime error hit against active hot-reload rollback watches.
    /// Zero overhead when no rollback window is active.
    pub(crate) fn record_hot_reload_error(&mut self, ty: NodeIndex, name: &str, msg: &str) -> bool {
        if self.rollback_watched_procs.is_empty() {
            return false;
        }
        const MAX_ROLLBACK_ERROR_HITS_PER_TICK: usize = 8192;
        let matched = self
            .sym_opt(name)
            .and_then(|s| self.rollback_watched_procs.get(&(ty, s)).copied())
            .map(|pname| (ty, pname))
            .or_else(|| {
                self.call_stack.iter().rev().find_map(|&(frame_ty, frame_name)| {
                    self.sym_opt(frame_name)
                        .and_then(|s| self.rollback_watched_procs.get(&(frame_ty, s)).copied())
                        .map(|pname| (frame_ty, pname))
                })
            });
        let Some((matched_ty, matched_name)) = matched else {
            return false;
        };
        if self.rollback_error_hits.len() < MAX_ROLLBACK_ERROR_HITS_PER_TICK {
            self.rollback_error_hits.push(HotReloadErrorHit {
                ty: matched_ty,
                name: matched_name,
                at: std::time::Instant::now(),
                msg: msg.to_owned(),
            });
        }
        true
    }

    /// Uncaught runtime error: world/Error() if the code defines one, else
    /// BYOND's own report format in world.log. True when world/Error() took it
    pub fn runtime_error(&mut self, e: &RtError, ty: NodeIndex, name: &str, src: &Value, usr: &Value) -> bool {
        if e.reported {
            return e.handled;
        }
        if let Some(slot) = &mut self.post_reload_hook_error {
            if slot.is_none() {
                *slot = Some(e.msg.clone());
            }
        }
        if !e.hot_reload_recorded && !self.rollback_watched_procs.is_empty() {
            self.record_hot_reload_error(ty, name, &e.msg);
        }
        // The caller already excluded DM try/catch. Count once before world/Error
        // can consume the exception or emit a multi-line diagnostic.
        // Engine-internal VM defects increment `vm_defects_total` separately
        // from ordinary DM script `runtime_errors_total`.
        let is_defect = e.is_vm_defect();
        if !self.standby_mode {
            if is_defect {
                crate::metrics::global().inc_vm_defects();
            } else {
                crate::metrics::global().inc_runtime_errors();
            }
        } else if let Some(errors) = &self.shadow_boot_errors {
            if is_defect {
                crate::metrics::global().inc_vm_defects();
            } else {
                crate::metrics::global().inc_runtime_errors();
            }
            if let Ok(mut list) = errors.lock() {
                if list.len() < 5 {
                    list.push(e.msg.clone());
                }
            }
        }
        let world_ty = self.find_type("/world");
        let user_handler = world_ty.is_some_and(|w| self.type_has_code_proc(w, "Error"));
        let in_error = self.in_error_handler
            || world_ty.is_some_and(|w| {
                (ty == w && name == "Error")
                    || self.call_stack.iter().any(|&(t, n)| t == w && n == "Error")
            });
        if user_handler && !in_error {
            self.in_error_handler = true;
            let ex = if self.error_reach == ErrorReach::BareHandler && e.thrown.is_none() {
                Value::Null
            } else {
                self.make_exception(e)
            };
            let world = Value::Ref(self.world);
            let saved = self.try_depth;
            self.try_depth = 0;
            let ended_callers = std::mem::take(&mut self.ended_callers);
            let r = self.call_proc(world, "Error", vec![(None, ex), (None, src.clone())], usr.clone());
            self.try_depth = saved;
            self.ended_callers = ended_callers;
            self.in_error_handler = false;
            match r {
                Ok(_) => return true,
                Err(own) if own.reported => return false,
                Err(_) => {}
            }
        }
        if self.error_reach > ErrorReach::Log || self.standby_mode {
            return false;
        }
        if let Some(thrown) = &e.thrown {
            self.report(e);
            // BYOND names no proc here, and no value that is not an /exception
            if thrown.as_ref().is_none_or(|id| !self.is_subtype_path(id, "/exception")) {
                self.emit_world_log("runtime error: ");
            } else if let Err(e) = self.report_exception(thrown) {
                self.report(&e);
            }
            return false;
        }
        let origin = if e.origin.is_empty() { self.error_origin(ty, name, src, usr) } else { e.origin.clone() };
        let mut lines = vec![format!("runtime error: {}", e.msg)];
        lines.extend(origin);
        lines.push("  call stack:".to_string());
        lines.extend(e.trace.iter().cloned());
        if let Some(l) = e.loc {
            eprintln!("runtime error at {}:{}: {}", self.ctx.file_path(l.file).display(), l.line, e.msg);
        }
        for l in lines {
            self.emit_world_log(&l);
        }
        false
    }

    /// The built-in world/Error(): `desc` already holds the proc, usr, src and call stack lines.
    pub(crate) fn report_exception(&mut self, exception: &Value) -> RtResult<()> {
        if self.standby_mode {
            return Ok(());
        }
        let name = self.get_var(exception, "name")?;
        let desc = self.get_var(exception, "desc")?;
        self.emit_world_log(&format!("runtime error: {}", self.flat(&name)));
        for line in self.flat(&desc).lines() {
            self.emit_world_log(line);
        }
        Ok(())
    }

    /// Printed when one task runs for a long time without sleeping.
    pub(crate) fn slow_report(&mut self) {
        let now = std::time::Instant::now();
        static INTERVAL: std::sync::OnceLock<std::time::Duration> = std::sync::OnceLock::new();
        let interval = *INTERVAL.get_or_init(|| {
            let ms = crate::settings::env_var("DMRUN_SLOW_TICK_MS").ok().and_then(|s| s.parse().ok()).unwrap_or(5000);
            std::time::Duration::from_millis(ms)
        });
        if now.duration_since(self.slow_mark.0) < interval || now.duration_since(self.tick_start) < interval {
            return;
        }
        self.slow_mark = (now, self.budget);
        let frames: Vec<String> = self
            .call_stack
            .iter()
            .rev()
            .take(12)
            .map(|(t, n)| format!("{}/{}", self.type_path(*t).trim_end_matches('/'), n))
            .collect();
        eprintln!("[slow] {}M statements in this task; stack: {}", self.budget / 1_000_000, frames.join(" <- "));
    }

    pub fn report(&self, e: &RtError) {
        if e.reported {
            return;
        }
        let at = e
            .loc
            .map(|l| format!(" ({}:{})", self.ctx.file_path(l.file).display(), l.line))
            .unwrap_or_default();
        eprintln!("runtime error: {}{at}", e.msg);
        for t in &e.trace {
            eprintln!("  in {t}");
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_error_parent_reports_the_given_exception_in_vm_and_ast() {
        let src = r#"
/world/Error(exception/e)
    world.log << "handler [istype(e) ? e.name : e]"
    ..()
    world.log << "end"
/proc/boom()
    CRASH("bang")
/proc/thrown()
    throw 5
/world/New()
    boom()
    thrown()
    world.Error(new /exception("direct"))
"#;
        let expected = [
            "handler bang", "runtime error: bang", "proc name: boom (/proc/boom)", "  usr: (src)", "  src: null",
            "  call stack:", "boom()", "world: New()", "end", "handler 5", "end", "handler direct", "runtime error: direct", "end",
        ];
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("world_error.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            let log = vm.log_sink.take().unwrap().into_inner();
            assert_eq!(log, expected, "vm={vm_enabled}");
        }
    }

    #[test]
    fn errors_in_spawned_blocks_are_reported_in_vm_and_ast() {
        let src = r#"
/world/Error(exception/e)
    world.log << "handler [istype(e) ? e.name : e]"
    spawn(-1)
        CRASH("in the handler")
    spawn(0)
        CRASH("later in the handler")
/proc/f()
    . = 1
    spawn(-1)
        . = 2
        CRASH("negative")
    spawn(0)
        throw 5
    world.log << "went on [.]"
/proc/g()
    spawn(-1)
        sleep(1)
        CRASH("slept")
    spawn(-1)
        CRASH("block")
    world.log << "g went on"
/world/New()
    f()
    try
        g()
        world.log << "end of try"
    catch
        world.log << "not here"
"#;
        let own = |text: &str| {
            let mut lines = vec![format!("runtime error: {text}")];
            lines.extend(["proc name: Error (/world/Error)", "  usr: null", "  src: world", "  call stack:"].map(String::from));
            lines
        };
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("spawn_errors.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            for _ in 0..3 {
                vm.tick_start = std::time::Instant::now();
                vm.tick();
            }
            let log = vm.log_sink.take().unwrap().into_inner();
            let log: Vec<_> = log.into_iter().filter(|l| !l.ends_with("()")).collect();
            let expected = [
                vec!["handler negative".to_string()], own("in the handler"), vec!["went on 1".into()],
                vec!["handler block".into(), "g went on".into(), "end of try".into()],
                own("later in the handler"), vec!["handler 5".into()], own("in the handler"), own("later in the handler"),
                own("later in the handler"), vec!["handler slept".into()], own("in the handler"), own("later in the handler"),
            ].concat();
            assert_eq!(log, expected, "vm={vm_enabled}");
        }
    }

    #[test]
    fn world_error_spawn_callee_does_not_reenter_but_helper_spawn_does() {
        let src = r#"
/var/mode = 0
/var/err_count = 0

/proc/trigger(msg)
    CRASH(msg)

/proc/helper_fail()
    CRASH("in helper_fail")

/proc/helper_spawn()
    spawn(0)
        CRASH("in helper_spawn")

/world/Error(exception/e)
    err_count++
    world.log << "ERR#[err_count] mode=[mode] name=[istype(e) ? e.name : e]"
    if(err_count >= 5)
        return
    if(mode == 1)
        spawn(0)
            helper_fail()
    else if(mode == 2)
        spawn(0)
            sleep(1)
            helper_fail()
    else if(mode == 3)
        helper_spawn()

/world/New()
    mode = 1
    trigger("trigger 1")
    sleep(3)
    mode = 2
    trigger("trigger 2")
    sleep(3)
    mode = 3
    trigger("trigger 3")
    sleep(5)
"#;
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("world_error_spawn.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.gc_verify_override = Some((1, true));
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            for _ in 0..16 {
                vm.tick_start = std::time::Instant::now();
                vm.tick();
            }
            let log = vm.log_sink.take().unwrap().into_inner();
            let summary: Vec<&str> = log
                .iter()
                .map(String::as_str)
                .filter(|l| l.starts_with("ERR#") || l.starts_with("runtime error:"))
                .collect();
            assert_eq!(
                summary,
                [
                    "ERR#1 mode=1 name=trigger 1",
                    "runtime error: in helper_fail",
                    "ERR#2 mode=2 name=trigger 2",
                    "runtime error: in helper_fail",
                    "ERR#3 mode=3 name=trigger 3",
                    "ERR#4 mode=3 name=in helper_spawn",
                    "ERR#5 mode=3 name=in helper_spawn",
                ],
                "vm={vm_enabled}, full log={log:?}"
            );
        }
    }

    #[test]
    fn thrown_exception_stays_rooted_across_gc_in_world_error() {
        let src = r#"
/var/thrown_ref
/datum/junk
/world/Error(exception/e)
    world.log << "handler [istype(e) ? e.name : e]"
    e = null
    for(var/i in 1 to 16)
        var/datum/junk/J = new
        J = null
    world.log << "after_gc:[!isnull(locate(thrown_ref))]"
/proc/throw_direct()
    var/exception/ex = new /exception("fresh_direct")
    thrown_ref = "\ref[ex]"
    throw ex
/proc/throw_spawn()
    spawn(0)
        var/exception/ex = new /exception("fresh_spawn")
        thrown_ref = "\ref[ex]"
        throw ex
/world/New()
    throw_direct()
    throw_spawn()
    sleep(2)
"#;
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("thrown_gc.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.gc_verify_override = Some((1, true));
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            for _ in 0..5 {
                vm.tick_start = std::time::Instant::now();
                vm.tick();
            }
            let log = vm.log_sink.take().unwrap().into_inner();
            assert_eq!(
                log,
                [
                    "handler fresh_direct",
                    "after_gc:1",
                    "handler fresh_spawn",
                    "after_gc:1",
                ],
                "vm={vm_enabled}: {log:?}"
            );
        }
    }

    #[test]
    fn endless_recursion_ends_the_whole_chain_in_vm_and_ast() {
        let src = r#"
/var/deep = 0
/proc/f(n)
    deep = n
    f(n + 1)
    world.log << "> f went on"
/proc/twice()
    deep++
    twice()
    twice()
/proc/outer()
    f(1)
    world.log << "> outer went on"
/proc/detached()
    set waitfor = 0
    outer()
/datum/own/var/datum/own/inner = new
/datum/endless/Del()
    deep++
    del(new /datum/endless)
    ..()
/proc/deletes()
    var/datum/endless/E = new
    del(E)
    world.log << "> del [deep > 100] [isnull(E)]"
/proc/spawns()
    spawn(-1)
        f(1)
    world.log << "> spawns went on"
/proc/twice_spawned()
    spawn(-1)
        twice_spawned()
    spawn(-1)
        twice_spawned()
/proc/by_default2(a = by_default2(), b = by_default2())
    return 1
/world/New()
    spawn(0)
        deletes()
        world.log << "> not here"
    spawn(0)
        try
            spawns()
            world.log << "> not here"
        catch
            world.log << "> not here"
    spawn(0)
        try
            new /datum/own
            world.log << "> not here"
        catch
            world.log << "> not here"
    spawn(0)
        by_default2()
        world.log << "> not here"
    spawn(0)
        twice_spawned()
    try
        detached()
    catch(var/exception/e)
        world.log << "> [copytext(e.name, 1, 32)] [deep > 100]"
    deep = 0
    try
        twice()
    catch
        world.log << "> twice [deep > 100]"
    deep = 0
    new /datum/own
    world.log << "> not here"
"#;
        let expected = [
            "> Maximum recursion level reached 1", "> twice 1", "> del 1 1", "> spawns went on",
        ];
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("recursion.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            for _ in 0..3 {
                vm.tick_start = std::time::Instant::now();
                vm.tick();
            }
            assert_eq!((vm.stack_floor, vm.ended_callers.below), (0, 0));
            let log = vm.log_sink.take().unwrap().into_inner();
            let own: Vec<_> = log.iter().filter(|l| l.starts_with('>')).collect();
            assert_eq!(own, expected, "vm={vm_enabled}");
            // Each block of twice_spawned() reports once, a full double recursion would never end
            let errors = log.iter().filter(|l| l.starts_with("runtime error: Maximum recursion")).count();
            assert!((3..400).contains(&errors), "{errors}");
        }
    }

    #[test]
    fn new_with_init_works_inside_world_error_at_low_native_stack() {
        let src = r#"
/datum/with_init
    var/list/L = list(42)
/datum/own/var/datum/own/inner = new
/world/Error(exception/e)
    var/datum/with_init/W = new
    world.log << "error_new [W.L[1]]"
/proc/f(n)
    f(n + 1)
/world/New()
    world.loop_checks = 0
    f(1)
"#;
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("low_stack_new.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            let log = vm.log_sink.take().unwrap().into_inner();
            assert_eq!(log, ["error_new 42"], "vm={vm_enabled}");
        }
    }

    #[test]
    fn vm_defect_increments_vm_defects_separately_from_runtime_errors() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("defect_sep.dme");
        std::fs::write(&dme, "/world/New()\n    return\n").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.log_sink = Some(Default::default());
        vm.boot(&[]).unwrap();

        let root_ty = vm.tree.root().index();
        let m = crate::metrics::global();

        // Record an engine-internal VM defect (via err_vm_defect) and verify it
        // increments vm_defects_total without touching runtime_errors_total.
        let rt_before = m.runtime_errors();
        let def_before = m.vm_defects();
        let defect_err = err_vm_defect::<()>("simulated VM invariant failure").unwrap_err();
        assert!(defect_err.is_vm_defect());
        vm.runtime_error(&defect_err, root_ty, "probe", &Value::Null, &Value::Null);
        assert_eq!(m.vm_defects(), def_before + 1);
        assert_eq!(m.runtime_errors(), rt_before);

        // Record an unsupported-engine-op error and verify it also routes to vm_defects_total.
        let unsup_err = err::<()>("unsupported list assignment operator").unwrap_err();
        assert!(unsup_err.is_vm_defect());
        vm.runtime_error(&unsup_err, root_ty, "probe", &Value::Null, &Value::Null);
        assert_eq!(m.vm_defects(), def_before + 2);
        assert_eq!(m.runtime_errors(), rt_before);

        // Record an ordinary DM script runtime error and verify it increments
        // runtime_errors_total without touching vm_defects_total.
        let script_err = err::<()>("Cannot read null.type").unwrap_err();
        assert!(!script_err.is_vm_defect());
        vm.runtime_error(&script_err, root_ty, "probe", &Value::Null, &Value::Null);
        assert_eq!(m.vm_defects(), def_before + 2);
        assert_eq!(m.runtime_errors(), rt_before + 1);

        // User-thrown DM exceptions are never classified as VM defects even if
        // their text resembles an engine message.
        let thrown_err = Box::new(RtError {
            msg: "unsupported list assignment operator".into(),
            thrown: Some(Value::Num(1.0)),
            ..RtError::default()
        });
        assert!(!thrown_err.is_vm_defect());
        vm.runtime_error(&thrown_err, root_ty, "probe", &Value::Null, &Value::Null);
        assert_eq!(m.vm_defects(), def_before + 2);
        assert_eq!(m.runtime_errors(), rt_before + 2);
    }
}
