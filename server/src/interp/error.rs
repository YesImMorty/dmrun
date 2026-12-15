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
            format!("proc name: {name} ({path})"),
            format!("  usr: {usr_text}"),
            format!("  src: {src_text}"),
        ]
    }

    /// Uncaught runtime error: world/Error() if the code defines one, else
    /// BYOND's own report format in world.log.
    pub fn runtime_error(&mut self, e: &RtError, ty: NodeIndex, name: &str, src: &Value, usr: &Value) {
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
