//! Load operator-configured DM extensions and serve BYONDAPI callbacks for workers.
//! DM objects stay in the VM. Worker sessions are shared by all calls to a library.
use crate::gc::TemporaryRoots;
use crate::interp::{err, Frame, Kind, Place, RtResult, Vm};
use crate::value::{Key, ObjId, Value};
use serde_json::{json, Value as Json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

const AWAIT_PREFIX: &str = "byond,await:";
const WAITING_PROC: u64 = 88;

// Keep BYOND's extensionless and DLL aliases on Linux, without searching the
// process loader's library paths. The caller must still select a trusted root.
pub(crate) fn relative_library_path(library: &str) -> Option<&Path> {
    let path = Path::new(library);
    (!library.contains(['\\', '\0'])
        && path.components().all(|part| {
            matches!(
                part,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        }))
    .then_some(path)
}

fn library_paths(library: &str) -> Option<Vec<PathBuf>> {
    let path = relative_library_path(library)?;
    let name = path.file_name()?.to_str()?;
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("so") => Some(vec![path.to_owned()]),
        Some("dll") => {
            Some(vec![path.with_file_name(format!(
                "lib{}.so",
                path.file_stem()?.to_str()?
            ))])
        }
        None => Some(vec![
            path.with_file_name(format!("{name}.so")),
            path.with_file_name(format!("lib{name}.so")),
        ]),
        _ => None,
    }
}

fn resolve_library(dir: &Path, paths: &[PathBuf]) -> std::io::Result<Option<PathBuf>> {
    let dir = dir.canonicalize()?;
    for path in paths {
        let file = match dir.join(path).canonicalize() {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if !file.starts_with(&dir) || !file.is_file() {
            return Err(std::io::Error::other(
                "extension must be a file inside the configured directory",
            ));
        }
        return Ok(Some(file));
    }
    Ok(None)
}

#[derive(Copy, Clone)]
enum Abi<'a> {
    Classic(&'a str),
    Byond(&'a str),
    Await(&'a str),
}

impl<'a> Abi<'a> {
    fn parse(symbol: &'a str) -> Self {
        if let Some(name) = symbol.strip_prefix(AWAIT_PREFIX) {
            Self::Await(name)
        } else if let Some(name) = symbol.strip_prefix("byond:") {
            Self::Byond(name)
        } else {
            Self::Classic(symbol)
        }
    }

    fn name(self) -> &'a str {
        match self {
            Self::Classic(name) | Self::Byond(name) | Self::Await(name) => name,
        }
    }
}

enum Architecture {
    I686,
    Host,
}

fn library_architecture(path: &Path) -> std::io::Result<Architecture> {
    let mut header = [0; 20];
    std::fs::File::open(path)?.read_exact(&mut header)?;
    let invalid = || std::io::Error::other("unsupported extension ELF architecture");
    if !header.starts_with(b"\x7fELF") {
        return Err(invalid());
    }
    let machine = match header[5] {
        1 => u16::from_le_bytes([header[18], header[19]]),
        2 => u16::from_be_bytes([header[18], header[19]]),
        _ => return Err(invalid()),
    };
    let architecture = match (header[4], machine, std::env::consts::ARCH) {
        (1, 3, "x86" | "x86_64") => Architecture::I686,
        (2, 62, "x86_64")
        | (2, 183, "aarch64")
        | (2, 243, "riscv64")
        | (2, 21, "powerpc64")
        | (2, 22, "s390x")
        | (2, 258, "loongarch64") => Architecture::Host,
        _ => return Err(invalid()),
    };
    Ok(architecture)
}

fn configured_host(architecture: Architecture, executable: Option<&Path>) -> Option<PathBuf> {
    let (variable, names) = match architecture {
        Architecture::I686 => (
            "DMRUN_EXTENSION_HOST",
            ["dmrun-byondapi-host", "dmrun-extension-host"],
        ),
        Architecture::Host => (
            "DMRUN_EXTENSION_HOST64",
            ["dmrun-byondapi-host64", "dmrun-extension-host64"],
        ),
    };
    find_host(
        crate::settings::env_var_os(variable).map(PathBuf::from),
        executable,
        &names,
    )
}

fn find_host(
    explicit: Option<PathBuf>,
    executable: Option<&Path>,
    names: &[&str],
) -> Option<PathBuf> {
    explicit.or_else(|| {
        let dir = executable?.parent()?;
        names
            .iter()
            .map(|name| dir.join(name))
            .find(|path| path.is_file())
    })
}

fn classic_arg(value: &Value) -> std::rc::Rc<str> {
    match value {
        Value::Text(s) => s.flat(),
        _ => "".into(),
    }
}

#[cfg(target_os = "linux")]
struct NativeLibrary(std::ptr::NonNull<libc::c_void>);

#[cfg(target_os = "linux")]
impl NativeLibrary {
    fn open(path: &Path) -> Result<Self, String> {
        use std::os::unix::ffi::OsStrExt;
        let path =
            std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
        // SAFETY: this canonical path came from the operator's extension directory.
        unsafe {
            // Keep code mapped even if an extension leaves background threads running.
            let handle = libc::dlopen(
                path.as_ptr(),
                libc::RTLD_NOW | libc::RTLD_LOCAL | libc::RTLD_NODELETE,
            );
            std::ptr::NonNull::new(handle).map(Self).ok_or_else(|| {
                std::ffi::CStr::from_ptr(libc::dlerror())
                    .to_string_lossy()
                    .into_owned()
            })
        }
    }

    fn call(&self, name: &str, args: &[Value], execute: bool) -> Option<Value> {
        use std::ffi::{c_char, c_int, CStr, CString};
        let name = CString::new(name).ok()?;
        // SAFETY: the handle lives through this call. The DM caller selects the
        // classic ABI and must use it only with exports of this signature.
        unsafe {
            let symbol = libc::dlsym(self.0.as_ptr(), name.as_ptr());
            if symbol.is_null() {
                return None;
            }
            if !execute {
                return Some(Value::Null);
            }
            let strings: Vec<_> = args
                .iter()
                .map(|arg| {
                    let text = classic_arg(arg);
                    CString::new(text.split('\0').next().unwrap_or_default()).unwrap()
                })
                .collect();
            let pointers: Vec<_> = strings.iter().map(|text| text.as_ptr()).collect();
            let call: unsafe extern "C" fn(c_int, *const *const c_char) -> *const c_char =
                std::mem::transmute(symbol);
            let result = call(pointers.len() as c_int, pointers.as_ptr());
            Some(if result.is_null() {
                Value::str("")
            } else {
                Value::str(&CStr::from_ptr(result).to_string_lossy())
            })
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for NativeLibrary {
    fn drop(&mut self) {
        // SAFETY: each instance owns one reference acquired by dlopen.
        unsafe { libc::dlclose(self.0.as_ptr()) };
    }
}

struct Host {
    process: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Host {
    fn open(host: &Path, file: &Path) -> Result<Self, String> {
        if !file.is_absolute() || !host.is_absolute() {
            return Err("extension library and host must be absolute".into());
        }
        let mut process = Command::new(host)
            .arg(file)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let input = process.stdin.take().unwrap();
        let output = BufReader::new(process.stdout.take().unwrap());
        Ok(Self {
            process,
            input,
            output,
        })
    }

    fn send(&mut self, msg: &Json) -> std::io::Result<()> {
        serde_json::to_writer(&mut self.input, msg)?;
        self.input.write_all(b"\n")?;
        self.input.flush()
    }

    fn receive(&mut self) -> std::io::Result<Json> {
        let mut line = String::new();
        if self.output.read_line(&mut line)? == 0 {
            return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof));
        }
        Ok(serde_json::from_str(&line)?)
    }

    #[cfg(target_os = "linux")]
    fn ready(&self) -> bool {
        use std::os::fd::AsRawFd;
        let mut fd = libc::pollfd {
            fd: self.output.get_ref().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // Include HUP so an idle crash is noticed without another DM call.
        // SAFETY: fd is initialized and the child stdout owns it throughout poll.
        !self.output.buffer().is_empty() || unsafe { libc::poll(&mut fd, 1, 0) } > 0
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

struct Session {
    host: RefCell<Option<Host>>,
    opened: Instant,
    in_call: Cell<bool>,
    wake: Cell<bool>,
    classic_supported: Cell<bool>,
    handles: RefCell<Handles>,
    pinned: RefCell<HashMap<Key, (Value, usize)>>,
    waiting: RefCell<HashMap<u32, Option<Value>>>,
    next_waiter: Cell<u32>,
}
#[derive(Default)]
struct Handles {
    next: u32,
    ids: HashMap<Key, u32>,
    values: HashMap<u32, Value>,
    candidates: Vec<u32>,
}
#[derive(Default)]
pub struct Extensions {
    sessions: HashMap<PathBuf, Rc<Session>>,
    retries: HashMap<PathBuf, Retry>,
    #[cfg(target_os = "linux")]
    native: HashMap<PathBuf, NativeLibrary>,
}
struct Retry {
    failures: u32,
    after: Instant,
    reason: String,
}
impl Extensions {
    fn failed(&mut self, library: &Path, reason: String, opened: Option<Instant>) {
        let now = Instant::now();
        let failures = match self.retries.get(library) {
            Some(previous) if opened.is_none_or(|t| now - t < Duration::from_secs(30)) => {
                previous.failures.saturating_add(1)
            }
            _ => 1,
        };
        // One immediate retry, then exponential backoff capped at 30 seconds.
        let delay = if failures == 1 {
            0
        } else {
            (250 << (failures - 2).min(7)).min(30_000)
        };
        self.retries.insert(
            library.to_owned(),
            Retry {
                failures,
                after: now + Duration::from_millis(delay),
                reason,
            },
        );
    }

    pub fn visit_roots(&self, mut visit: impl FnMut(&Value)) {
        for session in self.sessions.values() {
            for (v, n) in session.pinned.borrow().values() {
                for _ in 0..*n {
                    visit(v);
                }
            }
            for v in session.waiting.borrow().values().flatten() {
                visit(v);
            }
        }
    }
}

struct Call<'a> {
    session: &'a Rc<Session>,
    nested: bool,
}
impl Drop for Call<'_> {
    fn drop(&mut self) {
        self.session.in_call.set(self.nested);
        if self.nested {
            return;
        }
        self.session.prune_handles();
    }
}
/// A native call into DM returns at the first sleep. The coroutine owns all
/// subsequent work; only this synchronous caller may send the IPC reply.
fn run_dm_callback(
    vm: &mut Vm,
    body: impl FnOnce(&mut Vm) -> RtResult<Value> + 'static,
    on_sleep: fn(&Frame) -> Value,
) -> RtResult<Value> {
    let first_frame = vm.frame_stack.len();
    if let Some(result) = vm.run_task(body) {
        return result;
    }
    // run_task just appended the parked coroutine. A deeper DM proc may have
    // slept, so take the outermost registered frame belonging to this call.
    let task = vm.tasks.last().expect("suspended callback task").id;
    let frame = vm
        .frame_stack
        .iter()
        .skip(first_frame)
        .find(|frame| frame.task == Some(task));
    // SAFETY: run_task has parked this task on its own live stack. Its registered
    // frames cannot move or unregister until we give control back to the scheduler.
    Ok(frame.map_or(Value::Null, |frame| on_sleep(unsafe { &*frame.ptr })))
}

impl Call<'_> {
    fn pack(&mut self, vm: &Vm, v: &Value) -> Json {
        let tag = match v {
            Value::Null => return json!([0, 0]),
            Value::Num(n) => return json!([42, n.to_bits()]),
            Value::Text(s) => return json!([6, s.flat().as_ref()]),
            Value::Global => return json!([14, 1]),
            Value::Ref(id) => {
                let Some(o) = vm.obj(*id) else {
                    return json!([0, 0]);
                };
                let t = match o.kind {
                    Kind::Turf => 1,
                    Kind::Obj | Kind::Movable | Kind::Atom => 2,
                    Kind::Mob => 3,
                    Kind::Area => 4,
                    Kind::Client => 5,
                    Kind::World => return json!([14, 0]),
                    Kind::Appearance => 58,
                    Kind::Datum if vm.is_subtype_path(*id, "/image") => 13,
                    _ => 33,
                };
                return json!([t, id.0]);
            }
            Value::List(_) => 15,
            Value::ProcRef(_) => 38,
            Value::Path(t) => match vm.type_path(*t).split('/').nth(1) {
                Some("mob") => 8,
                Some("obj") => 9,
                Some("turf") => 10,
                Some("area") => 11,
                _ => 32,
            },
            Value::Resource(_) | Value::Icon(_) => 12,
            Value::Pointer(_) => 60,
            _ => return json!([0, 0]),
        };
        let mut h = self.session.handles.borrow_mut();
        let key = v.key();
        let id = if let Some(id) = h.ids.get(&key) {
            *id
        } else {
            h.next += 1;
            let id = h.next;
            h.ids.insert(key, id);
            h.values.insert(id, v.clone());
            h.candidates.push(id);
            id
        };
        json!([tag, id])
    }
}

impl Session {
    fn new(host: Host) -> Self {
        Self {
            host: RefCell::new(Some(host)),
            opened: Instant::now(),
            in_call: Cell::new(false),
            wake: Cell::new(false),
            classic_supported: Cell::new(false),
            handles: RefCell::default(),
            pinned: RefCell::default(),
            waiting: RefCell::default(),
            next_waiter: Cell::new(0),
        }
    }

    fn retain(&self, vm: &mut Vm, v: &Value) {
        vm.gc_retain(v);
        self.pinned
            .borrow_mut()
            .entry(v.key())
            .or_insert_with(|| (v.clone(), 0))
            .1 += 1;
    }

    fn prune_handles(&self) {
        let mut h = self.handles.borrow_mut();
        let pinned = self.pinned.borrow();
        for id in std::mem::take(&mut h.candidates) {
            if h.values
                .get(&id)
                .is_some_and(|v| !pinned.contains_key(&v.key()))
            {
                let v = h.values.remove(&id).unwrap();
                h.ids.remove(&v.key());
            }
        }
    }

    fn unpack(&self, vm: &Vm, j: &Json) -> RtResult<Value> {
        let Some(tag) = j[0].as_u64() else {
            return err("invalid BYONDAPI value");
        };
        if tag == 6 {
            return match j[1].as_str() {
                Some(text) => Ok(Value::str(text)),
                None => err("invalid BYONDAPI string"),
            };
        }
        let Some(id) = j[1].as_u64().and_then(|id| u32::try_from(id).ok()) else {
            return err("invalid BYONDAPI value");
        };
        Ok(match tag {
            0 => Value::Null,
            42 => Value::Num(f32::from_bits(id)),
            14 if id == 0 => Value::Ref(vm.world),
            14 if id == 1 => Value::Global,
            WAITING_PROC => return err("invalid use of a BYONDAPI waiting proc"),
            1..=5 | 13 | 33 | 58 => {
                if vm.obj(ObjId(id)).is_some() {
                    Value::Ref(ObjId(id))
                } else {
                    Value::Null
                }
            }
            _ => match self.handles.borrow().values.get(&id) {
                Some(v) => v.clone(),
                None => return err("invalid BYONDAPI handle"),
            },
        })
    }
    fn args(&self, vm: &Vm, a: &Json) -> RtResult<Vec<(Option<String>, Value)>> {
        let Some(args) = a.as_array() else {
            return err("invalid BYONDAPI argument list");
        };
        args.iter()
            .map(|v| Ok((None, self.unpack(vm, v)?)))
            .collect()
    }
    /// Only this task's VM values and frame can survive the first sleep. There
    /// is no pipe or reply guard on its stack.
    fn dm_operation(&self, vm: &mut Vm, usr: Value, request: Json) -> RtResult<Value> {
        let op = request[1].as_str().unwrap_or_default();
        let a = &request[2];
        let text = |i: usize| a[i].as_str().unwrap_or_default();
        match op {
            "global" => vm.call_global_pub(
                &mut Frame::new(Value::Null, usr),
                text(0),
                self.args(vm, &a[1])?,
            ),
            "call" => vm.call_proc(self.unpack(vm, &a[0])?, text(1), self.args(vm, &a[2])?, usr),
            "get" => vm.get_var(&self.unpack(vm, &a[0])?, text(1)),
            "set" => {
                vm.set_var(&self.unpack(vm, &a[0])?, text(1), self.unpack(vm, &a[2])?)?;
                Ok(Value::Null)
            }
            "index" => vm.index_value(&self.unpack(vm, &a[0])?, &self.unpack(vm, &a[1])?),
            "store" | "replace" => {
                let Value::List(list) = self.unpack(vm, &a[0])? else {
                    return err("expected BYONDAPI list");
                };
                let mut frame = Frame::new(Value::Null, usr);
                if op == "store" {
                    vm.write(
                        &mut frame,
                        &Place::ListIdx(list, self.unpack(vm, &a[1])?),
                        self.unpack(vm, &a[2])?,
                    )?;
                } else {
                    let items = self.args(vm, &a[1])?;
                    let _roots = TemporaryRoots::new(vm);
                    vm.gc_push_expression_root(Value::List(list.clone()));
                    for (_, v) in &items {
                        vm.gc_push_expression_root(v.clone());
                    }
                    vm.set_list_len(&list, Value::Num(0.))?;
                    vm.set_list_len(&list, Value::Num(items.len() as f32))?;
                    for (i, (_, v)) in items.into_iter().enumerate() {
                        vm.write(
                            &mut frame,
                            &Place::ListIdx(list.clone(), Value::Num((i + 1) as f32)),
                            v,
                        )?;
                    }
                }
                Ok(Value::Null)
            }
            "new" => {
                let ty = match self.unpack(vm, &a[0])? {
                    Value::Path(ty) => ty,
                    Value::Text(path) => match vm.find_type(&path.flat()) {
                        Some(ty) => ty,
                        None => return err("unknown BYONDAPI type path"),
                    },
                    _ => return err("expected type path"),
                };
                vm.create(ty, self.args(vm, &a[1])?, usr).map(Value::Ref)
            }
            _ => unreachable!("non-DM callback dispatched to task"),
        }
    }
}

impl Call<'_> {
    fn pack_result(&mut self, vm: &mut Vm, v: &Value, persistent: bool) -> Json {
        if persistent && v.is_gc() && vm.kind(v) != Some(Kind::Turf) {
            self.session.retain(vm, v);
        } else if v.is_gc() {
            vm.gc_push_expression_root(v.clone());
        }
        self.pack(vm, v)
    }

    fn callback(&mut self, vm: &mut Vm, usr: &Value, request: Json) -> RtResult<Json> {
        let op = request[1].as_str().unwrap_or_default();
        let a = &request[2];
        let persistent = request[3].as_bool().unwrap_or(false);
        let text = |i: usize| a[i].as_str().unwrap_or_default();
        let num = |i: usize| a[i].as_i64().unwrap_or_default() as i32;
        let v = match op {
            "known_string" => {
                return Ok(json!(
                    vm.syms.get(text(0)).is_some() || vm.find_type(text(0)).is_some()
                ))
            }
            "item_count" => {
                let Value::List(l) = self.session.unpack(vm, &a[0])? else {
                    return err("expected list");
                };
                return Ok(json!(
                    vm.list_len(&l) * if a[1].as_bool() == Some(true) { 2 } else { 1 }
                ));
            }
            "locate" => vm
                .grid
                .get(&(num(0), num(1), num(2)))
                .copied()
                .map(Value::Ref)
                .unwrap_or(Value::Null),
            "xyz" => {
                let Some(c) = self
                    .session
                    .unpack(vm, &a[0])?
                    .as_ref()
                    .and_then(|id| vm.coords(id))
                else {
                    return err("not an atom");
                };
                return Ok(json!([c.0, c.1, c.2]));
            }
            "pixloc" | "bound_pixloc" => {
                let src = self.session.unpack(vm, &a[0])?;
                let Some(id) = src
                    .as_ref()
                    .filter(|_| vm.kind(&src).is_some_and(Kind::is_atom))
                else {
                    return err("BYONDAPI pixel coordinates require an atom");
                };
                let kind = vm.kind(&src).unwrap();
                let size = vm.icon_size;
                let tile_pixels = |(x, y, z): (i32, i32, i32)| {
                    (
                        (x - 1) as f32 * f32::from(size.0) + 1.0,
                        (y - 1) as f32 * f32::from(size.1) + 1.0,
                        z,
                    )
                };
                let coords = if op == "pixloc" {
                    // The C API reports the step position without bound_x/y.
                    vm.coords(id).filter(|_| kind != Kind::Area).map(|xyz| {
                        let (x, y, z) = tile_pixels(xyz);
                        let obj = vm.obj(id).unwrap();
                        let step =
                            |sym| obj.vars.get_sym(sym).and_then(Value::as_num).unwrap_or(0.0);
                        (
                            x + step(crate::interp::sym::STEP_X),
                            y + step(crate::interp::sym::STEP_Y),
                            z,
                        )
                    })
                } else {
                    let atom = if kind == Kind::Area {
                        vm.grid.get(&vm.atom_var_coords(id)).copied()
                    } else {
                        Some(id)
                    };
                    let point = vm.native_bound_pixloc(&[
                        atom.map_or(Value::Null, Value::Ref),
                        Value::Num(num(1) as f32),
                    ])?;
                    point.as_ref().map(|id| vm.pixloc_parts(id))
                };
                let (x, y, z) = coords.unwrap_or((0.0, 0.0, 0));
                return Ok(json!([x.to_bits(), y.to_bits(), z]));
            }
            "block" => {
                let range =
                    |i, max| num(i).min(num(i + 3)).max(1)..=num(i).max(num(i + 3)).min(max);
                let capacity = a[6].as_u64().unwrap_or(0) as usize;
                let mut count = 0;
                let mut items = Vec::new();
                for z in range(2, vm.maxz) {
                    for y in range(1, vm.maxy) {
                        for x in range(0, vm.maxx) {
                            if let Some(id) = vm.grid.get(&(x, y, z)) {
                                count += 1;
                                if count <= capacity {
                                    items.push(json!([1, id.0]));
                                }
                            }
                        }
                    }
                }
                return Ok(if count <= capacity {
                    json!({"count": count, "items": items})
                } else {
                    json!({"count": count})
                });
            }
            "complete" => {
                if a[0][0].as_u64() != Some(WAITING_PROC) {
                    return Ok(json!(false));
                }
                let Some(id) = a[0][1].as_u64().and_then(|id| u32::try_from(id).ok()) else {
                    return Ok(json!(false));
                };
                let mut waiting = self.session.waiting.borrow_mut();
                let Some(slot @ None) = waiting.get_mut(&id) else {
                    return Ok(json!(false));
                };
                let result = self.session.unpack(vm, &a[1])?;
                vm.gc_retain(&result);
                *slot = Some(result);
                return Ok(json!(true));
            }
            "list" => {
                let n = a[0].as_u64().unwrap_or(0);
                if n > i32::MAX as u64 {
                    return err("invalid list length");
                }
                Value::list(vec![Value::Null; n as usize])
            }
            "string" => return Ok(json!(vm.flat(&self.session.unpack(vm, &a[0])?).as_ref())),
            "items" | "length" => {
                let list = self.session.unpack(vm, &a[0])?;
                let Value::List(l) = &list else {
                    return err("expected BYONDAPI list");
                };
                match op {
                    "length" => Value::Num(vm.list_len(l) as f32),
                    _ => {
                        let borrow = l.borrow();
                        if a[2].as_bool() == Some(true)
                            && a[1].as_bool() == Some(false)
                            && !borrow.has_index_hooks()
                            && borrow.items.len() >= 64
                        {
                            let mut bytes = Vec::with_capacity(borrow.items.len() * 4);
                            for v in &borrow.items {
                                let Value::Num(n) = v else { break };
                                bytes.extend_from_slice(&n.to_le_bytes());
                            }
                            if bytes.len() / 4 == borrow.items.len() {
                                return Ok(
                                    json!({"count":borrow.items.len(),"f32le":crate::natives::base64(&bytes)}),
                                );
                            }
                        }
                        drop(borrow);
                        let items = vm.list_items_vec(l);
                        let assoc = a[1].as_bool() == Some(true);
                        let count = items.len() * if assoc { 2 } else { 1 };
                        if a[3].as_u64().is_some_and(|cap| cap < count as u64) {
                            return Ok(json!({"count": count}));
                        }
                        let mut out = Vec::with_capacity(count);
                        for item in items {
                            out.push(self.pack_result(vm, &item, persistent));
                            if assoc {
                                let assoc = l
                                    .borrow()
                                    .assoc
                                    .get(&item.key())
                                    .cloned()
                                    .unwrap_or(Value::Null);
                                out.push(self.pack_result(vm, &assoc, persistent));
                            }
                        }
                        return Ok(Json::Array(out));
                    }
                }
            }
            // These operations can run arbitrary DM, including through list
            // hooks, variable initializers, client transfers or constructors.
            "get" | "set" | "index" | "store" | "replace" | "call" | "global" | "new" => {
                let on_sleep: fn(&Frame) -> Value = match op {
                    "new" => |f| f.src.clone(),
                    "set" | "store" | "replace" => |_| Value::Null,
                    _ => |f| f.dot.clone(),
                };
                let session = self.session.clone();
                let usr = usr.clone();
                run_dm_callback(
                    vm,
                    move |vm| session.dm_operation(vm, usr, request),
                    on_sleep,
                )
                .and_then(|v| {
                    if self.session.host.borrow().is_none() {
                        return err("extension worker disconnected during callback");
                    }
                    Ok(v)
                })?
            }
            "equiv" => {
                return Ok(json!(self
                    .session
                    .unpack(vm, &a[0])?
                    .dm_eq(&self.session.unpack(vm, &a[1])?)))
            }
            "valid" => {
                if a[0][0].as_u64() == Some(WAITING_PROC) {
                    return Ok(json!(a[0][1]
                        .as_u64()
                        .and_then(|id| u32::try_from(id).ok())
                        .is_some_and(|id| self
                            .session
                            .waiting
                            .borrow()
                            .get(&id)
                            .is_some_and(Option::is_none))));
                }
                return Ok(json!(!matches!(
                    self.session.unpack(vm, &a[0])?,
                    Value::Null
                )));
            }
            "istype" => {
                return Ok(json!(self
                    .session
                    .unpack(vm, &a[0])?
                    .as_ref()
                    .is_some_and(|id| vm.is_subtype_path(id, text(1)))))
            }
            "refcount" => {
                return Ok(json!(self
                    .session
                    .unpack(vm, &a[0])?
                    .as_ref()
                    .map_or(0, |id| vm.reference_count(id))))
            }
            "retain" | "release" => {
                let v = if matches!(a[0][0].as_u64(), Some(1..=5 | 13 | 33 | 58)) {
                    // An explicit DM del can precede the extension releasing its handle.
                    Value::Ref(ObjId(a[0][1].as_u64().unwrap_or_default() as u32))
                } else {
                    self.session.unpack(vm, &a[0])?
                };
                let key = v.key();
                if op == "retain" {
                    if v.as_ref().is_none_or(|id| vm.obj(id).is_some()) {
                        self.session.retain(vm, &v);
                    }
                } else {
                    let mut pins = self.session.pinned.borrow_mut();
                    if let Some((_, n)) = pins.get_mut(&key) {
                        *n -= 1;
                        if *n == 0 {
                            pins.remove(&key);
                            let mut h = self.session.handles.borrow_mut();
                            if let Some(id) = h.ids.get(&key).copied() {
                                h.candidates.push(id);
                            }
                        }
                        vm.gc_release(&v);
                    }
                }
                Value::Null
            }
            _ => return err(format!("unsupported BYONDAPI callback: {op}")),
        };
        Ok(self.pack_result(vm, &v, persistent))
    }
}

impl Vm {
    fn close_extension(&mut self, library: &Path, session: &Rc<Session>, reason: String) {
        // A nested call may already have closed this session. Its outer call
        // must never close a replacement worker or count the same failure twice.
        let sessions = &mut self.ext.byond_api.sessions;
        if !sessions
            .get(library)
            .is_some_and(|s| Rc::ptr_eq(s, session))
        {
            return;
        }
        sessions.remove(library);
        session.host.borrow_mut().take();
        session.handles.take();
        for (_, (v, count)) in session.pinned.take() {
            for _ in 0..count {
                self.gc_release(&v);
            }
        }
        for v in session.waiting.take().into_values().flatten() {
            self.gc_release(&v);
        }
        self.ext
            .byond_api
            .failed(library, reason, Some(session.opened));
    }

    fn extension_session(&mut self, library: &Path, host: &Path) -> RtResult<Rc<Session>> {
        let ext = &mut self.ext.byond_api;
        if let Some(session) = ext.sessions.get(library) {
            return Ok(session.clone());
        }
        if let Some(retry) = ext
            .retries
            .get(library)
            .filter(|r| Instant::now() < r.after)
        {
            return err(format!(
                "{}: extension worker restart delayed: {}",
                library.display(),
                retry.reason
            ));
        }
        let host = match Host::open(host, library) {
            Ok(host) => host,
            Err(reason) => {
                ext.failed(library, reason.clone(), None);
                return err(format!("{}: {reason}", library.display()));
            }
        };
        let session = Rc::new(Session::new(host));
        ext.sessions.insert(library.to_owned(), session.clone());

        #[cfg(target_os = "linux")]
        {
            let weak = Rc::downgrade(&session);
            let library = library.to_owned();
            self.run_task(move |vm| {
                // There is no pipe traffic while idle. A worker thread signals
                // readiness, and the VM services it on a scheduler turn.
                while vm.sleep_task(0.0) {
                    let Some(session) = weak.upgrade().filter(|s| s.host.borrow().is_some()) else {
                        break;
                    };
                    if session.in_call.get() {
                        continue;
                    }
                    if session.wake.replace(false)
                        || session.host.borrow().as_ref().is_some_and(Host::ready)
                    {
                        // The exchange handles worker failure and cleans its roots.
                        let _ = vm.extension_exchange(
                            &library,
                            &session,
                            "poll",
                            "",
                            &[],
                            &Value::Null,
                            None,
                        );
                    }
                }
                Ok(Value::Null)
            });
        }
        Ok(session)
    }

    fn extension_exchange(
        &mut self,
        library: &Path,
        session: &Rc<Session>,
        mode: &str,
        symbol: &str,
        args: &[Value],
        usr: &Value,
        waiter: Option<u32>,
    ) -> RtResult<Option<Value>> {
        let mut call = Call {
            session,
            nested: session.in_call.replace(true),
        };
        let _roots = TemporaryRoots::new(self);
        for v in args.iter().chain([usr]) {
            self.gc_push_expression_root(v.clone());
        }
        let mut msg = match mode {
            "poll" | "capabilities" => json!([mode, ""]),
            "classic" => json!([
                mode,
                symbol,
                args.iter()
                    .map(|arg| classic_arg(arg).to_string())
                    .collect::<Vec<_>>()
            ]),
            _ => {
                let packed: Vec<_> = args.iter().map(|v| call.pack(self, v)).collect();
                json!([
                    mode,
                    symbol,
                    packed,
                    waiter.map(|id| [WAITING_PROC, u64::from(id)])
                ])
            }
        };
        let reason = loop {
            let next = {
                let mut host = session.host.borrow_mut();
                let Some(host) = host.as_mut() else {
                    return err(format!(
                        "{}: extension worker disconnected",
                        library.display()
                    ));
                };
                let result = host.send(&msg);
                result.and_then(|()| loop {
                    let reply = host.receive()?;
                    if reply[0].as_str() != Some("wake") {
                        break Ok(reply);
                    }
                    session.wake.set(true);
                })
            };
            let r = match next {
                Ok(r) => r,
                Err(e) => break format!("extension worker disconnected: {e}"),
            };
            match r[0].as_str() {
                Some("result") if mode != "poll" => match session.unpack(self, &r[1]) {
                    Ok(v) => return Ok(Some(v)),
                    Err(e) => break e.msg,
                },
                Some("idle") if mode == "poll" => return Ok(Some(Value::Null)),
                Some("capabilities") if mode == "capabilities" && r[1] == 1 => {
                    return Ok(Some(Value::Null))
                }
                Some("missing") if mode != "poll" => return Ok(None),
                Some("error") if mode != "poll" => {
                    // Older BYONDAPI workers signaled missing exports as an error.
                    let message = r[1].as_str().unwrap_or_default();
                    if mode == "capabilities" || message == format!("undefined symbol: {symbol}") {
                        return Ok(None);
                    }
                    return err(format!("{}: {message}", library.display()));
                }
                Some("fatal") => break format!("extension worker failed: {}", r[1]),
                Some("callback") => {
                    let op = r[1].as_str().unwrap_or_default().to_owned();
                    msg = match call.callback(self, usr, r) {
                        Ok(v) => json!(["return", v]),
                        Err(e) => {
                            self.audit_extension(&library.to_string_lossy(), &op, "call_failed");
                            json!(["error", e.msg])
                        }
                    };
                }
                _ => break "invalid BYONDAPI worker message".into(),
            }
        };
        self.close_extension(library, session, reason.clone());
        err(format!("{}: {reason}", library.display()))
    }

    pub fn byond_api_call(
        &mut self,
        library: &str,
        symbol: &str,
        args: &[Value],
        usr: Value,
        execute: bool,
    ) -> RtResult<Option<Value>> {
        let Some(paths) = library_paths(library) else {
            return err(format!("{library}: invalid extension path"));
        };
        let abi = Abi::parse(symbol);
        if abi.name().is_empty() || abi.name().contains('\0') {
            return err(format!("{library}: invalid extension symbol"));
        }
        let dir = crate::settings::env_var_os("DMRUN_EXTENSION_DIR")
            .map(PathBuf::from)
            .or_else(|| {
                (crate::settings::env_var_os("DMRUN_EXTENSION_GAME_DIR").as_deref() == Some("1".as_ref()))
                    .then(|| self.rsc_root.clone())
            });
        let clear_userdata = matches!(abi, Abi::Byond("clear_ref_userdata"))
            && paths
                .iter()
                .any(|path| path == Path::new("libdreamluau.so"));
        let Some(dir) = dir else {
            return Ok(clear_userdata.then_some(Value::Null));
        };
        let executable = std::env::current_exe().ok();
        let host32 = configured_host(Architecture::I686, executable.as_deref());
        let host64 = configured_host(Architecture::Host, executable.as_deref());
        if clear_userdata && host32.is_none() && host64.is_none() {
            return Ok(Some(Value::Null));
        }
        let Some(path) = resolve_library(&dir, &paths).map_err(|error| crate::interp::RtError {
            msg: format!("{library}: {error}"),
            ..Default::default()
        })?
        else {
            return Ok(None);
        };
        if let Some(session) = self.ext.byond_api.sessions.get(&path).cloned() {
            return self.invoke_extension(&path, &session, abi, args, &usr, execute);
        }
        #[cfg(target_os = "linux")]
        if let Abi::Classic(name) = abi {
            if let Some(native) = self.ext.byond_api.native.get(&path) {
                return Ok(native.call(name, args, execute));
            }
        }
        let arch = library_architecture(&path).map_err(|error| crate::interp::RtError {
            msg: format!("{library}: {error}"),
            ..Default::default()
        })?;
        let (host, variable) = match arch {
            Architecture::I686 => (host32, "DMRUN_EXTENSION_HOST"),
            Architecture::Host => (host64, "DMRUN_EXTENSION_HOST64"),
        };
        if let Some(host) = host {
            let session = self.extension_session(&path, &host)?;
            return self.invoke_extension(&path, &session, abi, args, &usr, execute);
        }
        #[cfg(target_os = "linux")]
        if let (Architecture::Host, Abi::Classic(name)) = (arch, abi) {
            let native = NativeLibrary::open(&path).map_err(|error| crate::interp::RtError {
                msg: format!("{library}: {error}"),
                ..Default::default()
            })?;
            let result = native.call(name, args, execute);
            self.ext.byond_api.native.insert(path, native);
            return Ok(result);
        }
        err(format!("{library}: {variable} is unset"))
    }

    fn invoke_extension(
        &mut self,
        library: &Path,
        session: &Rc<Session>,
        abi: Abi<'_>,
        args: &[Value],
        usr: &Value,
        execute: bool,
    ) -> RtResult<Option<Value>> {
        let name = abi.name();
        if !execute {
            return self.extension_exchange(library, session, "resolve", name, args, usr, None);
        }
        match abi {
            Abi::Classic(_) => {
                if !session.classic_supported.get() {
                    session.classic_supported.set(
                        self.extension_exchange(
                            library,
                            session,
                            "capabilities",
                            "",
                            &[],
                            usr,
                            None,
                        )?
                        .is_some(),
                    );
                    if !session.classic_supported.get() {
                        return err("extension worker needs an update for classic C-ABI calls");
                    }
                }
                return self.extension_exchange(library, session, "classic", name, args, usr, None);
            }
            Abi::Byond(_) => {
                return self.extension_exchange(library, session, "invoke", name, args, usr, None);
            }
            Abi::Await(_) => {}
        }

        if !cfg!(target_os = "linux") || !self.in_task() {
            return err("asynchronous BYONDAPI calls require a Linux VM task");
        }
        let id = session.next_waiter.get();
        let Some(next) = id.checked_add(1) else {
            return err("exhausted BYONDAPI waiting proc IDs");
        };
        session.next_waiter.set(next);
        session.waiting.borrow_mut().insert(id, None);
        let started = self.extension_exchange(library, session, "await", name, args, usr, Some(id));
        if !matches!(started, Ok(Some(_))) {
            if let Some(Some(v)) = session.waiting.borrow_mut().remove(&id) {
                self.gc_release(&v);
            }
            return started;
        }
        loop {
            // Even a completion from inside the native function resumes the
            // calling proc through the scheduler.
            self.sleep_task(0.0);
            let mut waiting = session.waiting.borrow_mut();
            match waiting.get(&id) {
                Some(Some(_)) => {
                    let v = waiting.remove(&id).unwrap().unwrap();
                    self.gc_release(&v);
                    return Ok(Some(v));
                }
                Some(None) => continue,
                None => {
                    return err(format!(
                        "{}: extension worker disconnected during await",
                        library.display()
                    ))
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_vm() -> (tempfile::TempDir, Vm) {
        let root = tempfile::tempdir().unwrap();
        let dme = root.path().join("test.dme");
        std::fs::write(&dme, "/world\n    maxx = 3\n    maxy = 3\n    maxz = 2\n").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        (root, vm)
    }

    #[test]
    fn dreamluau_clear_ref_userdata_noops_when_extension_dir_unset() {
        if crate::settings::env_var_os("DMRUN_EXTENSION_DIR").is_some()
            && configured_host(Architecture::I686, std::env::current_exe().ok().as_deref())
                .is_some()
        {
            return;
        }
        let (_root, mut vm) = test_vm();
        assert!(matches!(
            vm.byond_api_call(
                "libdreamluau.so",
                "byond:clear_ref_userdata",
                &[Value::Null],
                Value::Null,
                true
            ),
            Ok(Some(Value::Null))
        ));
        assert!(vm
            .byond_api_call("libdreamluau.so", "byond:new_state", &[], Value::Null, true)
            .unwrap()
            .is_none());
    }

    #[test]
    fn discovers_host_beside_executable_and_honors_override() {
        let root = tempfile::tempdir().unwrap();
        let dmrun = root.path().join("dmrun");
        let sibling = root.path().join("dmrun-byondapi-host");
        let explicit = root.path().join("custom");
        let names = ["dmrun-byondapi-host", "dmrun-extension-host"];
        assert!(find_host(None, Some(&dmrun), &names).is_none());
        std::fs::write(&sibling, "").unwrap();
        assert_eq!(find_host(None, Some(&dmrun), &names), Some(sibling));
        assert_eq!(
            find_host(Some(explicit.clone()), Some(&dmrun), &names),
            Some(explicit)
        );
    }

    #[cfg(unix)]
    fn worker(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let (draft, path) = (dir.join("host.draft"), dir.join("host"));
        std::fs::write(&draft, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        std::fs::set_permissions(&draft, std::fs::Permissions::from_mode(0o700)).unwrap();
        // Linux refuses to start a file while a process forked by another test still has it open for writing.
        let _ = std::fs::remove_file(&path);
        assert!(Command::new("cp").arg(&draft).arg(&path).status().unwrap().success());
        path
    }

    #[cfg(unix)]
    #[test]
    fn crashes_release_retained_and_pending_refs_and_respawn_with_backoff() {
        let (dir, mut vm) = test_vm();
        let lib = dir.path().join("test.so");
        let path = worker(
            dir.path(),
            r#"
printf '+\n' >> "$1.attempts"
read -r call
case "$call" in
  *'"crash"'*) ;;
  *) printf '%s\n' '["error","unknown symbol"]'; read -r call ;;
esac
printf '%s\n' '["callback","retain",[[33,9999]]]'
read -r reply
exit 17
"#,
        );
        let first = vm.extension_session(&lib, &path).unwrap();
        let ty = vm.find_type("/datum").unwrap();
        let id = vm.instantiate(ty).unwrap();
        let value = Value::Ref(id);
        let baseline = vm.reference_count(id);
        first.retain(&mut vm, &value);
        first.retain(&mut vm, &value);
        let mut call = Call {
            session: &first,
            nested: true,
        };
        let list = Value::list(vec![value.clone()]);
        let handle = call.pack(&vm, &list);
        first.retain(&mut vm, &list);
        first.waiting.borrow_mut().insert(4, None);
        assert_eq!(
            call.callback(
                &mut vm,
                &Value::Null,
                json!(["callback", "complete", [[WAITING_PROC, 4], handle]])
            )
            .unwrap(),
            json!(true)
        );
        assert_eq!(vm.reference_count(id), baseline + 3);
        drop(call);

        let error = vm
            .invoke_extension(&lib, &first, Abi::Byond("missing"), &[], &Value::Null, true)
            .unwrap_err();
        assert!(error.msg.contains("unknown symbol"));
        assert!(vm.ext.byond_api.sessions.contains_key(&lib));
        let error = vm
            .invoke_extension(&lib, &first, Abi::Byond("crash"), &[], &Value::Null, true)
            .unwrap_err();
        assert!(error.msg.contains("disconnected"));
        assert!(!vm.ext.byond_api.sessions.contains_key(&lib));
        assert!(first.host.borrow().is_none());
        assert!(first.handles.borrow().values.is_empty());
        assert!(first.pinned.borrow().is_empty());
        assert!(first.waiting.borrow().is_empty());
        assert_eq!(vm.reference_count(id), baseline);

        let second = vm.extension_session(&lib, &path).unwrap();
        assert!(!Rc::ptr_eq(&first, &second));
        vm.close_extension(&lib, &first, "old nested call".into());
        assert!(Rc::ptr_eq(&second, &vm.ext.byond_api.sessions[&lib]));
        assert!(vm
            .invoke_extension(&lib, &second, Abi::Byond("crash"), &[], &Value::Null, true)
            .is_err());
        for _ in 0..8 {
            assert!(vm
                .extension_session(&lib, &path)
                .err()
                .unwrap()
                .msg
                .contains("restart delayed"));
        }
        assert_eq!(
            std::fs::read_to_string(dir.path().join("test.so.attempts")).unwrap(),
            "+\n+\n"
        );

        vm.ext.byond_api.retries.get_mut(&lib).unwrap().after = Instant::now();
        worker(
            dir.path(),
            "read -r call\nprintf '%s\\n' '[\"result\",[42,1109917696]]'\nread -r call",
        );
        let recovered = vm.extension_session(&lib, &path).unwrap();
        let answer = vm
            .invoke_extension(
                &lib,
                &recovered,
                Abi::Byond("after"),
                &[],
                &Value::Null,
                true,
            )
            .unwrap();
        assert_eq!(answer.unwrap().as_num(), Some(42.0));
    }

    #[cfg(unix)]
    #[test]
    fn spatial_callbacks_use_stock_pixel_coordinates_and_block_order() {
        let (dir, mut vm) = test_vm();
        let host = Host::open(
            &worker(dir.path(), "read -r call"),
            &dir.path().join("test.so"),
        )
        .unwrap();
        let session = Rc::new(Session::new(host));
        let mut call = Call {
            session: &session,
            nested: false,
        };
        let turf = *vm.grid.get(&(2, 2, 2)).unwrap();
        let ty = vm.find_type("/obj").unwrap();
        let movable = Value::Ref(
            vm.create(ty, vec![(None, Value::Ref(turf))], Value::Null)
                .unwrap(),
        );
        for (name, number) in [("bound_x", 3.0), ("step_x", 2.0), ("bound_width", 13.0)] {
            vm.set_var(&movable, name, Value::Num(number)).unwrap();
        }
        let atom = call.pack(&vm, &movable);
        let mut callback =
            |op, args| call.callback(&mut vm, &Value::Null, json!(["callback", op, args]));
        assert_eq!(
            callback("pixloc", json!([atom])).unwrap(),
            json!([35f32.to_bits(), 33f32.to_bits(), 2])
        );
        assert_eq!(
            callback("bound_pixloc", json!([atom, 0])).unwrap(),
            json!([44.5f32.to_bits(), 49f32.to_bits(), 2])
        );
        assert!(callback("pixloc", json!([[0, 0]])).is_err());
        assert_eq!(
            callback("block", json!([2, 2, 2, 1, 1, 1, 7])).unwrap(),
            json!({"count": 8})
        );
        let block = callback("block", json!([2, 2, 2, 1, 1, 1, 8])).unwrap();
        let coords = [
            (1, 1, 1),
            (2, 1, 1),
            (1, 2, 1),
            (2, 2, 1),
            (1, 1, 2),
            (2, 1, 2),
            (1, 2, 2),
            (2, 2, 2),
        ];
        assert_eq!(
            block,
            json!({"count": 8, "items": coords.map(|xyz| [1, vm.grid.get(&xyz).unwrap().0])})
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn await_completes_once_through_the_scheduler() {
        let (dir, mut vm) = test_vm();
        let lib = dir.path().join("test.so");
        let host = worker(
            dir.path(),
            r#"
read -r call
case "$call" in *'"await","work"'*) ;; *) exit 1 ;; esac
printf '%s\n' '["result",[0,0]]' '["wake"]'
read -r poll
printf '%s\n' '["callback","complete",[[88,0],[42,1109917696]],true]'
read -r reply
test "$reply" = '["return",true]'
printf '%s\n' '["callback","complete",[[88,0],[42,0]],true]'
read -r reply
test "$reply" = '["return",false]'
printf '%s\n' '["idle"]'
read -r poll
printf '%s\n' '["idle"]'
read -r remaining
"#,
        );
        let session = vm.extension_session(&lib, &host).unwrap();
        let answer = Rc::new(Cell::new(None));
        let result = answer.clone();
        let worker = session.clone();
        assert!(vm
            .run_task(move |vm| {
                let v = vm.invoke_extension(
                    &lib,
                    &worker,
                    Abi::Await("work"),
                    &[],
                    &Value::Null,
                    true,
                )?;
                result.set(v.unwrap().as_num());
                Ok(Value::Null)
            })
            .is_none());
        assert_eq!(answer.get(), None);
        for _ in 0..100 {
            vm.run_scheduler();
            if answer.get().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(answer.get(), Some(42.0));
        assert!(session.waiting.borrow().is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn idle_worker_crash_resumes_pending_await_with_an_error() {
        let (dir, mut vm) = test_vm();
        let lib = dir.path().join("test.so");
        let path = worker(
            dir.path(),
            r#"
read -r call
printf '%s\n' '["result",[0,0]]'
exit 17
"#,
        );
        let session = vm.extension_session(&lib, &path).unwrap();
        let worker_path = lib.clone();
        let done = Rc::new(Cell::new(false));
        let result = done.clone();
        let worker = session.clone();
        assert!(vm
            .run_task(move |vm| {
                let error = vm
                    .invoke_extension(
                        &worker_path,
                        &worker,
                        Abi::Await("work"),
                        &[],
                        &Value::Null,
                        true,
                    )
                    .unwrap_err();
                result.set(error.msg.contains("disconnected during await"));
                Ok(Value::Null)
            })
            .is_none());
        for _ in 0..100 {
            vm.run_scheduler();
            if done.get() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(done.get());
        assert!(session.waiting.borrow().is_empty());
        assert!(!vm.ext.byond_api.sessions.contains_key(&lib));
    }
}
