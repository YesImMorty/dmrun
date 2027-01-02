use crate::interp::*;
use crate::value::*;
use super::rand::seed;
use super::util::{arg, num};

#[cfg(windows)]
fn cmd_working_dir(dir: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    use std::path::{Component, Prefix};

    let mut components = dir.components();
    if let Some(Component::Prefix(prefix)) = components.next() {
        if components.clone().next() == Some(Component::RootDir) {
            match prefix.kind() {
                Prefix::Disk(_) => return Ok(dir.to_owned()),
                Prefix::VerbatimDisk(drive) => {
                    // Keep the rooted OS-string suffix, including non-UTF-8 names.
                    let mut dos = std::ffi::OsString::from(format!("{}:", char::from(drive)));
                    dos.push(components.as_path());
                    return Ok(dos.into());
                }
                _ => {}
            }
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        "cmd.exe requires an absolute drive-letter working directory",
    ))
}

#[cfg(windows)]
fn windows_program(command: &str) -> Option<(&str, &str)> {
    let command = command.trim_start_matches([' ', '\t']);
    let (program, args) = if let Some(quoted) = command.strip_prefix('"') {
        let (program, tail) = quoted.split_once('"')?;
        (program, if tail.is_empty() { "" } else { tail.strip_prefix([' ', '\t'])? })
    } else {
        command.split_once([' ', '\t']).unwrap_or((command, ""))
    };
    (!program.is_empty()).then_some((program, args))
}

fn shell_status(command: &str) -> std::io::Result<std::process::ExitStatus> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::path::{Path, PathBuf};

        let (program, args) = windows_program(command)
            .ok_or_else(|| std::io::Error::other("missing or invalid program name"))?;
        let name = Path::new(program).file_name().and_then(|s| s.to_str())
            .ok_or_else(|| std::io::Error::other("missing program name"))?
            .trim_end_matches([' ', '.']).to_ascii_lowercase();
        // Command would implicitly invoke cmd.exe for a batch file.
        if name.ends_with(".bat") || name.ends_with(".cmd") {
            return Err(std::io::Error::other("batch files require explicit cmd.exe"));
        }
        let is_cmd = name == "cmd" || name == "cmd.exe";
        let mut child = if program.eq_ignore_ascii_case("cmd") || program.eq_ignore_ascii_case("cmd.exe") {
            let root = std::env::var_os("SystemRoot").map(PathBuf::from)
                .filter(|root| root.is_absolute())
                .ok_or_else(|| std::io::Error::other("missing absolute SystemRoot"))?;
            std::process::Command::new(root.join("System32").join("cmd.exe"))
        } else {
            std::process::Command::new(program)
        };
        if is_cmd {
            child.current_dir(cmd_working_dir(&std::env::current_dir()?)?);
        }
        if !args.is_empty() {
            child.raw_arg(args);
        }
        child.status()
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("sh").arg("-c").arg(command).status()
    }
}

#[cfg(all(test, windows))]
mod cmd_tests {
    use super::{cmd_working_dir, windows_program};
    use std::path::Path;

    #[test]
    fn windows_program_preserves_the_argument_tail() {
        assert_eq!(windows_program(r#""C:\my tools\probe.exe" /x "a b" "" >file"#),
                   Some((r"C:\my tools\probe.exe", r#"/x "a b" "" >file"#)));
        assert_eq!(windows_program("cmd.exe\t/d  /c exit 3"), Some(("cmd.exe", "/d  /c exit 3")));
        assert_eq!(windows_program("dmrun_missing.exe"), Some(("dmrun_missing.exe", "")));
        assert_eq!(windows_program("\"unterminated"), None);
        assert_eq!(windows_program(" \t"), None);
    }

    #[test]
    fn cmd_uses_an_absolute_dos_directory() {
        for (cwd, expected) in [
            (r"C:\room", r"C:\room"),
            (r"\\?\D:\", r"D:\"),
            (r"\\?\C:\Users\测试用户\hello room", r"C:\Users\测试用户\hello room"),
        ] {
            assert_eq!(cmd_working_dir(Path::new(cwd)).unwrap(), Path::new(expected));
        }
        for cwd in [
            r"\\host\share\room",
            r"\\?\UNC\host\share\room",
            r"\\.\C:\room",
            r"C:room",
            r"\room",
            "room",
        ] {
            let error = cmd_working_dir(Path::new(cwd)).unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput, "{cwd}");
        }
    }
}

impl Vm {

    pub(crate) fn global_sleep(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "sleep" => {
                let delay = num(&a, 0, 0.0);
                let delay = if delay < 0.0 { self.negative_sleep_delay() } else { Some(delay) };
                if delay.is_some_and(|d| !self.sleep_dm_task(d)) {
                    self.warn_once("sleep-outside", "sleep() outside a task: continuing immediately");
                }
                Value::Null
            }
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_hints(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "missile" => self.native_missile(a)?,
            "load_resource" => self.native_load_resource(a)?,
            _ => return Ok(None),
        }))
    }

    fn native_missile(&mut self, a: &[Value]) -> RtResult<Value> {
        let Some(start_id) = a.get(1).and_then(Value::as_ref) else {
            return Ok(Value::Null);
        };
        let Some(end_id) = a.get(2).and_then(Value::as_ref) else {
            return Ok(Value::Null);
        };
        let (Some(start), Some(end)) = (self.coords(start_id), self.coords(end_id)) else {
            return Ok(Value::Null);
        };
        if start.2 != end.2 {
            return Ok(Value::Null);
        }
        let type_arg = arg(a, 0);
        let mut icon = String::new();
        let mut icon_state = String::new();
        let mut color: Option<String> = None;
        let mut alpha: Option<f32> = None;
        let mut pixel_x = 0.0f32;
        let mut pixel_y = 0.0f32;
        let mut layer: Option<f32> = None;
        let mut plane: Option<f32> = None;
        let mut default_dir: Option<u8> = None;
        let mut source_obj: Option<ObjId> = None;

        match &type_arg {
            Value::Path(ty) => {
                if !self.has_type_flag(*ty, tflags::ATOM) {
                    return Ok(Value::Null);
                }
                let (_, defaults) = self.var_inits(*ty);
                if let Some(v) = defaults.get(sym::ICON) {
                    match v {
                        Value::Resource(r) => icon = r.normalized().to_string(),
                        Value::Text(t) => icon = t.flat().replace('\\', "/"),
                        _ => {}
                    }
                }
                if let Some(Value::Text(t)) = defaults.get(sym::ICON_STATE) {
                    icon_state = t.flat().to_string();
                }
                if let Some(Value::Text(t)) = defaults.get(sym::COLOR) {
                    let s = t.flat();
                    if !s.is_empty() {
                        color = Some(s.to_string());
                    }
                }
                if let Some(Value::Num(n)) = defaults.get(sym::ALPHA) {
                    alpha = Some(*n);
                }
                if let Some(Value::Num(n)) = defaults.get(sym::PIXEL_X) {
                    pixel_x = *n;
                }
                if let Some(Value::Num(n)) = defaults.get(sym::PIXEL_Y) {
                    pixel_y = *n;
                }
                if let Some(Value::Num(n)) = defaults.get(sym::LAYER) {
                    layer = Some(*n);
                }
                if let Some(Value::Num(n)) = defaults.get(sym::PLANE) {
                    plane = Some(*n);
                }
                if let Some(Value::Num(n)) = defaults.get(sym::DIR) {
                    let d = *n as i32;
                    if (1..=15).contains(&d) {
                        default_dir = Some(d as u8);
                    }
                }
            }
            Value::Ref(id) => {
                let is_icon_datum = self.obj(*id).is_some_and(|o| Some(o.ty) == self.ty_icon);
                if is_icon_datum {
                    if let Value::Resource(r) = self.icon_var_value(Value::Ref(*id)) {
                        icon = r.normalized().to_string();
                    }
                } else if let Some(obj) = self.obj(*id).filter(|o| {
                    o.kind.is_atom()
                        || o.kind == Kind::Appearance
                        || self.has_type_flag(o.ty, tflags::IMAGE)
                }) {
                    source_obj = Some(*id);
                    if let Some(v) = obj.vars.get_sym(sym::ICON).cloned() {
                        match self.icon_var_value(v) {
                            Value::Resource(r) => icon = r.normalized().to_string(),
                            Value::Text(t) => icon = t.flat().replace('\\', "/"),
                            _ => {}
                        }
                    }
                    let obj = self.obj(*id).unwrap();
                    if let Some(Value::Text(t)) = obj.vars.get_sym(sym::ICON_STATE) {
                        icon_state = t.flat().to_string();
                    }
                    if let Some(Value::Text(t)) = obj.vars.get_sym(sym::COLOR) {
                        let s = t.flat();
                        if !s.is_empty() {
                            color = Some(s.to_string());
                        }
                    }
                    if let Some(Value::Num(n)) = obj.vars.get_sym(sym::ALPHA) {
                        alpha = Some(*n);
                    }
                    if let Some(Value::Num(n)) = obj.vars.get_sym(sym::PIXEL_X) {
                        pixel_x = *n;
                    }
                    if let Some(Value::Num(n)) = obj.vars.get_sym(sym::PIXEL_Y) {
                        pixel_y = *n;
                    }
                    if let Some(Value::Num(n)) = obj.vars.get_sym(sym::LAYER) {
                        layer = Some(*n);
                    }
                    if let Some(Value::Num(n)) = obj.vars.get_sym(sym::PLANE) {
                        plane = Some(*n);
                    }
                    if let Some(Value::Num(n)) = obj.vars.get_sym(sym::DIR) {
                        let d = *n as i32;
                        if (1..=15).contains(&d) {
                            default_dir = Some(d as u8);
                        }
                    }
                } else {
                    return Ok(Value::Null);
                }
            }
            Value::Resource(_) | Value::Icon(_) => {
                if let Value::Resource(r) = self.icon_var_value(type_arg) {
                    icon = r.normalized().to_string();
                }
            }
            _ => return Ok(Value::Null),
        }

        if icon.is_empty() {
            return Ok(Value::Null);
        }
        let mut dir = 0u8;
        if end.1 > start.1 {
            dir |= 1;
        } else if end.1 < start.1 {
            dir |= 2;
        }
        if end.0 > start.0 {
            dir |= 4;
        } else if end.0 < start.0 {
            dir |= 8;
        }
        if dir == 0 {
            dir = default_dir.unwrap_or(2);
        }
        let spec = crate::world::view::MissileVisual {
            icon,
            icon_state,
            color,
            alpha,
            pixel_x,
            pixel_y,
            layer,
            plane,
            dir,
            start_id,
            end_id,
            source_obj,
            start,
            end,
        };
        self.emit_missile(&spec);
        Ok(Value::Null)
    }

    pub(crate) fn resolve_preload_resource(&mut self, value: &Value) -> Option<ResourceFile> {
        let candidate = match value {
            Value::Resource(r) => r.normalized(),
            Value::Icon(_) => match self.icon_var_value(value.clone()) {
                Value::Resource(r) => r.normalized(),
                _ => return None,
            },
            Value::Ref(id) if self.obj(*id).is_some_and(|o| Some(o.ty) == self.ty_icon) => {
                match self.icon_var_value(Value::Ref(*id)) {
                    Value::Resource(r) => r.normalized(),
                    _ => return None,
                }
            }
            Value::Ref(id) if self.obj(*id).is_some_and(|o| self.type_path(o.ty) == "/sound") => {
                let sound_file = self.obj(*id)?.vars.get_sym(sym::FILE).cloned()?;
                match sound_file {
                    Value::Resource(r) => r.normalized(),
                    Value::Text(t) => {
                        let raw = t.flat();
                        if raw.is_empty() || raw.contains('\0') {
                            return None;
                        }
                        ResourceFile::Filesystem(raw.to_string().into()).normalized()
                    }
                    _ => return None,
                }
            }
            Value::Text(t) => {
                let raw = t.flat();
                if raw.is_empty() || raw.contains('\0') {
                    return None;
                }
                ResourceFile::Filesystem(raw.to_string().into()).normalized()
            }
            _ => return None,
        };
        if candidate.is_empty() || candidate.contains('\0') {
            return None;
        }
        let path = candidate.as_ref();
        if crate::prompt_upload::is_prompt_traversal(path) {
            return None;
        }
        let known = self.compiled_browser_resource(&candidate).ok().flatten().is_some()
            || self.ext.native_resources.as_ref().is_some_and(|r| r.slot(path).is_some())
            || crate::net::safe_join(&self.rsc_root, path, true).is_some_and(|p| p.is_file())
            || std::path::Path::new(path).is_file();
        if !known {
            return None;
        }
        // Ensure the resource is registered in the VM resource reference table.
        self.resource_refs.borrow_mut().intern(&ResourceName::from(path));
        Some(candidate)
    }

    fn native_load_resource(&mut self, a: &[Value]) -> RtResult<Value> {
        let mut pending: Vec<ResourceFile> = Vec::new();
        let mut entries: Vec<(ResourceFile, i32)> = Vec::new();
        for item in a {
            match item {
                Value::Num(n) => {
                    let keep_time = if n.is_finite() {
                        n.round().clamp(i32::MIN as f32, i32::MAX as f32) as i32
                    } else {
                        0
                    };
                    for file in pending.drain(..) {
                        entries.push((file, keep_time));
                    }
                }
                other => {
                    if let Some(file) = self.resolve_preload_resource(other) {
                        pending.push(file);
                    }
                }
            }
        }
        for file in pending {
            entries.push((file, 0));
        }
        if entries.is_empty() {
            return Ok(Value::Null);
        }
        Ok(self.load_resource_marker(&entries))
    }

    #[inline]
    pub(crate) fn native_hascall(&self, a: &[Value]) -> Value {
        let Some(Value::Text(proc_name)) = a.get(1) else {
            return Value::bool(false);
        };
        let proc_name = proc_name.as_str();
        Value::bool(match a.first() {
            Some(Value::Ref(id)) => self.reflected_type(*id).is_some_and(|ty| {
                self.find_proc(ty, proc_name).is_some()
                    || self.has_proc_by_text(*id, ty, proc_name)
            }),
            Some(Value::List(l)) => self.find_proc(self.list_type(l), proc_name).is_some(),
            _ => false,
        })
    }

    #[inline]
    pub(crate) fn native_refcount(&mut self, a: &[Value]) -> Value {
        match a.first() {
            Some(Value::Ref(id)) if self.gc_eligible(*id) => {
                let count = self.reference_count(*id);
                if count == 0 {
                    self.gc_queue_candidate(*id);
                }
                Value::Num(count as f32)
            }
            Some(Value::List(l)) => {
                let target = self.resolve_args_list(l);
                let list = target.as_ref().unwrap_or(l);
                let count_stack = |stack: &crate::gc::RootStack| -> usize {
                    stack
                        .values
                        .iter()
                        .chain(stack.expression.iter())
                        .filter(|v| matches!(v, Value::List(r) if std::rc::Rc::ptr_eq(r, list)))
                        .count()
                };
                let rooted = count_stack(&self.gc_roots)
                    + count_stack(&self.active_roots)
                    + self.gc_task_roots.values().map(count_stack).sum::<usize>();
                let extra = 1 + usize::from(target.is_some()) + rooted;
                let count = std::rc::Rc::strong_count(list).saturating_sub(extra);
                Value::Num(count as f32)
            }
            _ => Value::Num(0.0),
        }
    }

    pub(crate) fn ext_types(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "hascall" => self.native_hascall(a),
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_conversion(&mut self, f: &mut Frame, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "astype" => {
                // astype(x, type), or astype(x) with the type of the var it is assigned to.
                let v = arg(a, 0);
                let ty = match a.get(1) {
                    Some(Value::Path(t)) => Some(*t),
                    _ if a.len() < 2 => f.implied,
                    _ => None,
                };
                match ty {
                    Some(t) if !self.istype(&v, t) => Value::Null,
                    _ => v,
                }
            }
            "rand_seed" => {
                seed(num(a, 0, 1.0) as u64);
                Value::Null
            }
            "refcount" => self.native_refcount(a),
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_generator(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "generator" => self.native_generator(a)?,
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_process(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        let s = |vm: &Vm, i: usize| vm.flat(&arg(a, i));
        Ok(Some(match name {
            // shell(command): only in trusted mode (--trusted), as in DreamDaemon;
            // the exit code, or null when it cannot run. shell() asks if allowed.
            "shell" => {
                if self.standby_mode && !a.is_empty() {
                    crate::standby::abort_standby("system:shell");
                }
                if a.is_empty() {
                    Value::bool(crate::trusted())
                } else if !crate::trusted() {
                    if crate::ops_guards::security_mode() == crate::ops_guards::SecurityMode::Ultrasafe {
                        self.warn_once("shell", "shell() is blocked in --ultrasafe mode");
                    } else {
                        self.warn_once("shell", "shell() needs --trusted (DreamDaemon's -trusted)");
                    }
                    Value::Null
                } else {
                    match shell_status(&s(self, 0)) {
                        Ok(st) => Value::Num(st.code().unwrap_or(-1) as f32),
                        Err(_) => Value::Null,
                    }
                }
            }
            // startup(file, port, options...): another server (trusted mode
            // only); its address, or null.
            "startup" => {
                if self.standby_mode {
                    crate::standby::abort_standby("system:startup");
                }
                if !crate::trusted() {
                    if crate::ops_guards::security_mode() == crate::ops_guards::SecurityMode::Ultrasafe {
                        self.warn_once("startup", "startup() is blocked in --ultrasafe mode");
                    } else {
                        self.warn_once("startup", "startup() needs --trusted (DreamDaemon's -trusted)");
                    }
                    return Ok(Some(Value::Null));
                }
                let file = match arg(a, 0) {
                    Value::Null => crate::START_DME.get().cloned().unwrap_or_default(),
                    v => self.flat(&v).to_string(),
                };
                let mut port = num(a, 1, 0.0) as u16;
                if port == 0 {
                    port = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map(|a| a.port()).unwrap_or(0);
                }
                let exe = std::env::current_exe().unwrap_or_default();
                match std::process::Command::new(exe).args(["run", &file, "--lenient", "--http", &port.to_string()]).spawn() {
                    Ok(_) => Value::str(&format!("127.0.0.1:{port}")),
                    Err(_) => Value::Null,
                }
            }
            // load_ext(lib, func): a function reference for call_ext(ref)(args).
            "load_ext" => {
                if crate::ops_guards::security_mode() == crate::ops_guards::SecurityMode::Ultrasafe {
                    self.warn_once("load_ext-ultrasafe", "load_ext() is blocked in --ultrasafe mode");
                    Value::Null
                } else {
                    self.load_ext(&s(self, 0), &s(self, 1))?
                }
            }
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_unlint(&mut self, name: &str, _a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "SpacemanDMM_unlint" => {
                self.warn_once(&format!("stub:{name}"), &format!("{name}() is a placeholder in this prototype"));
                Value::Null
            }
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_shutdown(&mut self, name: &str, _a: &[Value]) -> RtResult<Option<Value>> {
        if name != "shutdown" {
            return Ok(None);
        }
        if self.standby_mode {
            crate::standby::abort_standby("system:shutdown");
        }
        if self.defer_savefile_exit(false) { return Ok(Some(Value::Null)); }
        self.flush_extension_audit();
        self.flush_savefiles_at_exit()?;
        self.finalize_recordings()?;
        crate::exit_world(0, None)
    }

}

#[cfg(test)]
mod tests {
    use crate::{run_headless_case, HeadlessConfig};

    #[test]
    fn refcount_tracks_lists_and_alists() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("refcount_parity.dme");
        std::fs::write(
            &dme,
            r#"
/world/New()
	var/datum/D = new()
	var/_rc_d = refcount(D)
	var/list/L = list(1, 2)
	var/alist/AL = alist("k" = 1)
	world.log << "[refcount(L) >= 1] [refcount(AL) >= 1]"
	var/list/L2 = L
	world.log << "[refcount(L) > 1] [refcount(L2) == refcount(L)]"
	del(world)
"#,
        )
        .unwrap();
        for vm_enabled in [true, false] {
            let res = run_headless_case(
                &dme,
                &HeadlessConfig {
                    vm_enabled,
                    gc_verify: true,
                    max_ticks: 10,
                    trusted: true,
                    lenient: false,
                    ..HeadlessConfig::default()
                },
            )
            .unwrap();
            assert_eq!(res.world_log, vec!["1 1", "1 1"], "vm_enabled={vm_enabled}");
        }
    }
}
