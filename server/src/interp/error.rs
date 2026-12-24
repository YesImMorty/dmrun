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
        let declared = self.ty(ty).procs.get(name).and_then(|p| p.declaration.as_ref()).is_some_and(|d| !d.location.is_builtins());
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
    /// BYOND's own report format in world.log.
    pub fn runtime_error(&mut self, e: &RtError, ty: NodeIndex, name: &str, src: &Value, usr: &Value) {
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
        if !self.standby_mode {crate::metrics::global().inc_runtime_errors();}
        let tree: &'static ObjectTree = self.tree;
        let world_ty = self.find_type("/world");
        let user_handler = world_ty
            .and_then(|w| tree[w].procs.get("Error"))
            .is_some_and(|p| p.value.iter().any(|v| self.active_proc(v).code.is_some()));
        if user_handler && !self.in_error_handler {
            self.in_error_handler = true;
            let ex = self.make_exception(e);
            let world = Value::Ref(self.world);
            let saved = self.try_depth;
            self.try_depth = 0;
            let r = self.call_proc(world, "Error", vec![(None, ex), (None, src.clone())], usr.clone());
            self.try_depth = saved;
            self.in_error_handler = false;
            if r.is_ok() {
                return;
            }
        }
        if self.silent_errors {
            return;
        }
        if let Some(thrown) = &e.thrown {
            self.report(e);
            // BYOND names no proc here, and no value that is not an /exception
            if thrown.as_ref().is_none_or(|id| !self.is_subtype_path(id, "/exception")) {
                self.emit_world_log("runtime error: ");
            } else if let Err(e) = self.report_exception(thrown) {
                self.report(&e);
            }
            return;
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
}
