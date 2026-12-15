pub use dmrun_core::{fast, persistence, settings, shutdown, sym};
pub use dmrun_media::{rustg_cave, rustg_git, rustg_sound, rustg_sql};
pub use dmrun_ops::{accounts, auth, host_ops, hub, metrics, sync};
pub use dmrun_protocol::{
    byond, byond_auth, byond_client, byond_media, byond_resources, byond_ui, skin,
};

// Studio's log readers disappear if its process crashes. Losing a log line
// must not unwind the world, skip a disconnect, or abort a savefile flush.
macro_rules! eprintln {
    ($($arg:tt)*) => {{
        if crate::rollout::studio_logs() {
            use std::io::Write as _;
            let _ = writeln!(std::io::stderr(), $($arg)*);
        } else { std::eprintln!($($arg)*); }
    }};
}
macro_rules! println {
    ($($arg:tt)*) => {{
        if crate::rollout::studio_logs() {
            use std::io::Write as _;
            let _ = writeln!(std::io::stdout(), $($arg)*);
        } else { std::println!($($arg)*); }
    }};
}

mod appearance;
mod atelier_index;
mod atelier_preview;
mod batch_diff;
mod bridge;
mod byond_api;
mod byond_native;
mod compat;
mod compiled_cache;
mod coverage;
mod database;
mod gags;
mod gc;
mod generator;
mod hot_reload;
mod i18n;
mod icons;
mod interp;
mod natives;
mod net;
mod perf_census;
pub mod profiler;
pub mod replay;
mod pixloc;
mod rollout;
mod readiness;
mod savefile;
pub mod snapshot;
mod tasks;
mod text;
mod value;
mod vm_code;
mod vm_comp;
mod vm_exec;
mod world;

use crate::fast::HashMap;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Context as _;

const MAX_PENDING_INPUTS: usize = 256;
const MAX_PENDING_INPUT_BYTES: usize = 2 * 1024 * 1024;
const FAST_INIT_TICK_BUDGET_SCALE: f32 = 4.0;
const FAST_INIT_DEFAULT_MAX_SECS: u64 = 120;
const FAST_INIT_MIN_TICKS: u64 = 10;
const FAST_INIT_WARMUP_TICKS: u64 = 45;
const FAST_INIT_IDLE_CONSECUTIVE_TICKS: u64 = 20;
const FAST_INIT_IDLE_WORK_THRESHOLD: Duration = Duration::from_millis(3);
const FAST_INIT_ASYNC_POLL_SLEEP: Duration = Duration::from_millis(1);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FastInitExitReason {
    Idle,
    PlayerJoined,
    Timeout,
}

impl FastInitExitReason {
    fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::PlayerJoined => "player_joined",
            Self::Timeout => "timeout",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FastInitSummary {
    elapsed: Duration,
    ticks: u64,
    reason: FastInitExitReason,
}

/// Automatic empty-world boot acceleration for networked servers.
/// Skips wall-clock tick sleeps and widens the cooperative `world.tick_usage`
/// budget until the first player connects, initialization settles into an idle
/// lobby, or the wall-clock safety cap is reached.
struct FastInitBurst {
    active: bool,
    started_at: Instant,
    max_duration: Duration,
    ticks: u64,
    consecutive_idle: u64,
    seen_heavy_work: bool,
}

impl FastInitBurst {
    fn new(enabled: bool, has_clients: bool, started_at: Instant, max_duration: Duration) -> Self {
        Self {
            active: enabled && !has_clients,
            started_at,
            max_duration,
            ticks: 0,
            consecutive_idle: 0,
            seen_heavy_work: false,
        }
    }

    #[inline]
    fn is_active(&self) -> bool {
        self.active
    }

    fn finish(&mut self, now: Instant, reason: FastInitExitReason) -> FastInitSummary {
        self.active = false;
        FastInitSummary {
            elapsed: now.saturating_duration_since(self.started_at),
            ticks: self.ticks,
            reason,
        }
    }

    fn on_clients_connected(&mut self, now: Instant, has_clients: bool) -> Option<FastInitSummary> {
        if self.active && has_clients {
            Some(self.finish(now, FastInitExitReason::PlayerJoined))
        } else {
            None
        }
    }

    fn on_tick(
        &mut self,
        now: Instant,
        tick_work: Duration,
        continuing_pass: bool,
        has_clients: bool,
        has_scheduled_tasks: bool,
        has_async_jobs: bool,
    ) -> Option<FastInitSummary> {
        if !self.active {
            return None;
        }
        self.ticks += 1;
        if has_clients {
            return Some(self.finish(now, FastInitExitReason::PlayerJoined));
        }
        if now.saturating_duration_since(self.started_at) >= self.max_duration {
            return Some(self.finish(now, FastInitExitReason::Timeout));
        }
        if !continuing_pass && !has_async_jobs && tick_work < FAST_INIT_IDLE_WORK_THRESHOLD {
            self.consecutive_idle += 1;
        } else {
            self.consecutive_idle = 0;
            self.seen_heavy_work = true;
        }
        let min_ticks = if self.seen_heavy_work || !has_scheduled_tasks {
            FAST_INIT_MIN_TICKS
        } else {
            FAST_INIT_WARMUP_TICKS
        };
        if self.ticks >= min_ticks && self.consecutive_idle >= FAST_INIT_IDLE_CONSECUTIVE_TICKS {
            return Some(self.finish(now, FastInitExitReason::Idle));
        }
        None
    }
}

fn parse_fast_init_enabled(args: &[String], env_value: Option<&str>) -> bool {
    for arg in args.iter().rev() {
        match arg.as_str() {
            "--no-fast-init" => return false,
            "--fast-init" => return true,
            _ => {}
        }
    }
    match env_value.map(str::trim) {
        Some(v)
            if v == "0"
                || v.eq_ignore_ascii_case("off")
                || v.eq_ignore_ascii_case("false") =>
        {
            false
        }
        _ => true,
    }
}

fn parse_fast_init_max_duration(env_value: Option<&str>) -> Duration {
    let secs = env_value
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&s| s > 0)
        .unwrap_or(FAST_INIT_DEFAULT_MAX_SECS);
    Duration::from_secs(secs)
}

fn log_fast_init_complete(summary: FastInitSummary) {
    eprintln!(
        "[boot] fast-init complete in {:.2}s ({} ticks, reason={})",
        summary.elapsed.as_secs_f64(),
        summary.ticks,
        summary.reason.as_str(),
    );
}

#[derive(Default)]
struct InputQueue {
    lanes: HashMap<Option<u64>, InputLane>,
    ready: VecDeque<Option<u64>>,
}

#[derive(Default)]
struct InputLane {
    events: VecDeque<(Instant, net::NetEvent)>,
    out: Option<net::WsOut>,
    input_bytes: usize,
    closing: bool,
}

/// Let each ready lane take a turn before spending the rest of the soft
/// budget on repeats. The hard deadline still leaves time to tick the world.
struct InputSlice {
    turns: usize,
    processed: usize,
    max_input_wait: Duration,
    limit: usize,
    soft_deadline: Instant,
    hard_deadline: Instant,
}

impl InputSlice {
    fn new(start: Instant, budget: Duration, clients: usize, turns: usize) -> Self {
        Self {
            turns,
            processed: 0,
            max_input_wait: Duration::ZERO,
            limit: (clients * 2).max(turns).max(64),
            soft_deadline: start + budget / 3,
            hard_deadline: start + budget * 2 / 3,
        }
    }

    fn permits(&self, now: Instant) -> bool {
        self.processed == 0 || (self.processed < self.limit && now < self.hard_deadline
            && (self.processed < self.turns || now < self.soft_deadline))
    }
}

impl InputQueue {
    fn receive(incoming: Receiver<net::NetEvent>) -> std::io::Result<Arc<Mutex<Self>>> {
        let queue = Arc::new(Mutex::new(Self::default()));
        let receiver_queue = Arc::downgrade(&queue);
        std::thread::Builder::new().name("dmrun-input".into()).spawn(move || {
            for event in incoming {
                let queued = Instant::now();
                let Some(queue) = receiver_queue.upgrade() else { break };
                queue.lock().unwrap().push(queued, event);
            }
        })?;
        Ok(queue)
    }

    fn register_native(&mut self, conn: u64, out: net::WsOut) {
        self.lanes.entry(Some(conn)).or_default().out = Some(out);
        // The native listener sends NativeReady before starting its reader.
        // Move input that arrived during login to the new connection's lane.
        let Some(control) = self.lanes.get_mut(&None) else { return };
        let mut pending = std::mem::take(&mut control.events);
        while let Some((queued, event)) = pending.pop_front() {
            match event {
                net::NetEvent::Input { conn: id, .. } | net::NetEvent::Disconnect { conn: id }
                    if id == conn => self.push(queued, event),
                _ => self.lanes.get_mut(&None).unwrap().events.push_back((queued, event)),
            }
        }
        if self.lanes[&None].events.is_empty() {
            self.ready.retain(Option::is_some);
        }
    }

    fn push(&mut self, queued: Instant, event: net::NetEvent) {
        use net::NetEvent::*;
        // Keep native setup and input together until NativeReady identifies
        // the attached client. Standalone world.Topic also uses this lane.
        let key = match &event {
            Connect { conn, .. } => Some(*conn),
            Admission { conn, .. } | Input { conn, .. } | Disconnect { conn }
                if self.lanes.contains_key(&Some(*conn)) => Some(*conn),
            _ => None,
        };
        let lane = self.lanes.entry(key).or_default();
        let was_empty = lane.events.is_empty();
        match &event {
            Connect { out, .. } => lane.out = Some(out.clone()),
            Input { text, .. } if key.is_some() => {
                if lane.closing {
                    return;
                }
                // Coalesce adjacent pointer updates only. Mouse enter/exit
                // and every command, move, click and reply retain FIFO order.
                let out = lane.out.as_ref().unwrap();
                let pointer = !out.is_native() && net::is_pointer_update(text);
                if pointer {
                    if let Some((_, Input { text: prior, .. })) = lane.events.back() {
                        if net::is_pointer_update(prior) {
                            let bytes = lane.input_bytes - prior.capacity() + text.capacity();
                            if bytes <= MAX_PENDING_INPUT_BYTES {
                                lane.input_bytes = bytes;
                                *lane.events.back_mut().unwrap() = (queued, event);
                            }
                            return;
                        }
                    }
                }
                if lane.events.len() >= MAX_PENDING_INPUTS
                    || text.capacity() > MAX_PENDING_INPUT_BYTES - lane.input_bytes
                {
                    if !pointer {
                        lane.closing = true;
                        let _ = out.send(net::CLOSE.to_owned());
                    }
                    return;
                }
                lane.input_bytes += text.capacity();
            }
            _ => {}
        }
        if was_empty {
            self.ready.push_back(key);
        }
        lane.events.push_back((queued, event));
    }

    fn pop(&mut self, slice: &mut InputSlice, now: Instant) -> Option<net::NetEvent> {
        if !slice.permits(now) {
            return None;
        }
        let key = self.ready.pop_front()?;
        let lane = self.lanes.get_mut(&key).unwrap();
        let (queued, event) = lane.events.pop_front().unwrap();
        if matches!(event, net::NetEvent::Input { .. }) {
            slice.max_input_wait = slice.max_input_wait.max(now.saturating_duration_since(queued));
        }
        if key.is_some() {
            if let net::NetEvent::Input { text, .. } = &event {
                lane.input_bytes -= text.capacity();
            }
        }
        if key.is_some() && matches!(event, net::NetEvent::Disconnect { .. }) {
            // A late admission reply cannot log in a closed connection.
            self.lanes.remove(&key);
        } else if !lane.events.is_empty() {
            self.ready.push_back(key);
        }
        slice.processed += 1;
        Some(event)
    }

    fn oldest_input(&self, now: Instant) -> Duration {
        self.ready.iter().filter_map(|key| {
            self.lanes[key].events.iter().find_map(|(queued, event)| {
                matches!(event, net::NetEvent::Input { .. }).then_some(*queued)
            })
        }).min().map_or(Duration::ZERO, |queued| now.saturating_duration_since(queued))
    }
}

#[cfg(target_os = "linux")]
fn thread_usage() -> Option<libc::rusage> {
    let mut usage = std::mem::MaybeUninit::uninit();
    // On success getrusage initializes this thread's complete usage snapshot.
    unsafe {
        (libc::getrusage(libc::RUSAGE_THREAD, usage.as_mut_ptr()) == 0)
            .then(|| usage.assume_init())
    }
}

fn build_predefines(config_defines: &[String], extra: &[String]) -> Vec<(String, String)> {
    let mut out: Vec<String> = config_defines.to_vec();
    if crate::settings::early_observer_views_enabled() {
        out.push("DMRUN_CAP_EARLY_OBSERVER_VIEW".into());
    }
    if crate::settings::input_observer_views_enabled() {
        out.push("DMRUN_CAP_INPUT_OBSERVER_VIEW".into());
    }
    out.push("DMRUN_CAP_MOVEMENT_TRACE".into());
    out.extend(extra.iter().cloned());
    out.into_iter()
        .map(|d| match d.split_once('=') {
            Some((k, v)) => (k.trim().to_string(), v.trim().to_string()),
            None => (d.trim().to_string(), String::new()),
        })
        .filter(|(k, _)| !k.is_empty())
        .collect()
}

/// Macros to define before reading the .dme: `"defines"` in the game's
/// dmrun.json, then `-D NAME[=value]` (or `-DNAME`) on the command line.
pub fn predefines(dme: &Path) -> Vec<(String, String)> {
    let dir = dme.parent().unwrap_or(Path::new("."));
    let config_defines = compat::load_config(dir).map(|c| c.defines).unwrap_or_default();
    let args: Vec<String> = std::env::args().collect();
    let mut extra = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "-D" {
            extra.extend(args.get(i + 1).cloned());
            i += 1;
        } else if let Some(d) = args[i].strip_prefix("-D").filter(|d| !d.is_empty()) {
            extra.push(d.to_string());
        }
        i += 1;
    }
    build_predefines(&config_defines, &extra)
}

/// Unwind payload used when running headless worlds in-process (`run_headless_case` / `batch-diff`)
/// so `del(world)`, `shutdown()`, `world.Reboot()`, and fatal GC drift stop only the active VM.
pub struct WorldStopped {
    pub code: i32,
    pub message: Option<String>,
}

thread_local! {
    static IN_PROCESS_EXIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static DEBUG_INFO_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static TRUSTED_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

struct InProcessGuard {
    prev_exit: bool,
    prev_debug: Option<bool>,
    prev_trusted: Option<bool>,
}

impl InProcessGuard {
    fn enter(debug: bool, trusted: bool) -> Self {
        Self {
            prev_exit: IN_PROCESS_EXIT.with(|c| c.replace(true)),
            prev_debug: DEBUG_INFO_OVERRIDE.with(|c| c.replace(Some(debug))),
            prev_trusted: TRUSTED_OVERRIDE.with(|c| c.replace(Some(trusted))),
        }
    }
}

impl Drop for InProcessGuard {
    fn drop(&mut self) {
        IN_PROCESS_EXIT.with(|c| c.set(self.prev_exit));
        DEBUG_INFO_OVERRIDE.with(|c| c.set(self.prev_debug));
        TRUSTED_OVERRIDE.with(|c| c.set(self.prev_trusted));
    }
}

pub(crate) fn exit_world(code: i32, message: Option<String>) -> ! {
    if IN_PROCESS_EXIT.with(|c| c.get()) {
        std::panic::resume_unwind(Box::new(WorldStopped { code, message }));
    }
    std::process::exit(code)
}

/// Whether the world defines DEBUG (in its .dme or with -D): then runtime
/// errors carry their file and line, as in BYOND.
pub fn debug_info() -> bool {
    if let Some(v) = DEBUG_INFO_OVERRIDE.with(|c| c.get()) {
        return v;
    }
    *DEBUG_INFO.get().unwrap_or(&false)
}
static DEBUG_INFO: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// Configuration for running a headless DM world in-process.
#[derive(Clone, Debug)]
pub struct HeadlessConfig {
    pub vm_enabled: bool,
    pub gc_verify: bool,
    pub max_ticks: u64,
    pub trusted: bool,
    pub lenient: bool,
}

impl Default for HeadlessConfig {
    fn default() -> Self {
        Self {
            vm_enabled: true,
            gc_verify: false,
            max_ticks: 5000,
            trusted: true,
            lenient: false,
        }
    }
}

/// Outcome of an in-process headless world execution.
#[derive(Clone, Debug)]
pub struct HeadlessResult {
    pub exit_code: i32,
    pub world_log: Vec<String>,
    pub error: Option<String>,
}

/// A pre-parsed headless world that can be executed multiple times (e.g. VM + AST).
pub struct ParsedHeadlessWorld {
    ctx: &'static dm::Context,
    tree: &'static dm::objtree::ObjectTree,
    dme_dir: PathBuf,
    maps: Vec<PathBuf>,
    declared_resources: Vec<String>,
    skin_controls: fast::HashMap<String, String>,
    config: compat::Config,
    debug_info: bool,
}

/// Parse a `.dme` into an immutable object tree for one or more in-process headless runs.
pub fn parse_headless_world(
    dme: &Path,
    allow_parse_errors: bool,
    extra_defines: &[String],
) -> anyhow::Result<ParsedHeadlessWorld> {
    let parent = dme.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let dme_dir = parent.canonicalize()?;
    let config = compat::load_config(&dme_dir)?;
    let defines = build_predefines(&config.defines, extra_defines);
    let dme_source = std::fs::read_to_string(dme).unwrap_or_default();
    let in_dme = dme_source.lines().any(|l| {
        let mut w = l.split_whitespace();
        w.next() == Some("#define") && w.next() == Some("DEBUG")
    });
    let debug = in_dme || defines.iter().any(|(k, _)| k == "DEBUG");

    let ctx: &'static mut dm::Context = Box::leak(Box::default());
    ctx.set_print_severity(None);
    let ctx: &'static dm::Context = ctx;
    let mut pp = dm::preprocessor::Preprocessor::with_dependencies(ctx, dme.to_path_buf(), false)
        .with_context(|| format!("open {}", dme.display()))?;
    for (k, v) in &defines {
        pp.define(k, v);
    }
    let tokens: Vec<_> = pp.by_ref().collect();
    let mut declared_resources = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for token in &tokens {
        if let dm::lexer::Token::Resource(path) = &token.token {
            if seen.insert(path) {
                declared_resources.push(path.clone());
            }
        }
    }
    let outputs = pp.take_outputs();
    let indents = dm::indents::IndentProcessor::new(ctx, tokens);
    let mut parser = dm::parser::Parser::new(ctx, indents);
    parser.enable_procs();
    let (fatal, mut tree) = parser.parse_object_tree_2();
    let errors = ctx.errors().iter().filter(|e| e.severity() == dm::Severity::Error).count();
    if fatal {
        anyhow::bail!("fatal parse error");
    }
    if errors > 0 && !allow_parse_errors {
        anyhow::bail!("world failed to parse ({errors} diagnostics)");
    }
    tree.compact_runtime_initializers();
    let tree: &'static dm::objtree::ObjectTree = Box::leak(Box::new(tree));

    let skins = outputs.skins.iter().map(std::path::absolute).collect::<std::io::Result<Vec<_>>>()?;
    let skin_controls = if skins.is_empty() {
        fast::HashMap::default()
    } else {
        skin::read_interfaces(&skins)
            .ok()
            .and_then(|text| skin::parse(&text).ok())
            .map(|parsed| skin::collect_controls(&parsed))
            .unwrap_or_default()
    };

    // An empty output list is also authoritative. Re-scanning the DME text
    // would bring back includes behind inactive conditionals or in comments.
    let maps = outputs.maps;

    Ok(ParsedHeadlessWorld {
        ctx,
        tree,
        dme_dir,
        maps,
        declared_resources,
        skin_controls,
        config,
        debug_info: debug,
    })
}

/// Execute a pre-parsed world headlessly in-process, capturing `[world.log]` into memory.
pub fn run_parsed_headless_case(
    parsed: &ParsedHeadlessWorld,
    config: &HeadlessConfig,
) -> anyhow::Result<HeadlessResult> {
    let _guard = InProcessGuard::enter(parsed.debug_info, config.trusted);
    let catalogs = i18n::load_dir(&parsed.dme_dir.join("i18n"));
    let mut vm = interp::Vm::new(parsed.ctx, parsed.tree, parsed.dme_dir.clone(), catalogs);
    vm.headless = true;
    vm.vm_enabled = config.vm_enabled;
    vm.lenient = config.lenient;
    vm.log_sink = Some(std::cell::RefCell::new(Vec::new()));
    vm.gc_verify_override = config.gc_verify.then_some((1, true));
    for path in &parsed.declared_resources {
        let name = value::SharedName::from(path.as_str());
        vm.resource_refs.get_mut().intern(&name);
    }
    if !parsed.skin_controls.is_empty() {
        vm.ext.skin_controls = parsed.skin_controls.clone();
    }
    vm.install_config(&parsed.config)?;

    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> anyhow::Result<()> {
        vm.boot(&parsed.maps)?;
        for _ in 0..config.max_ticks {
            vm.tick_start = Instant::now();
            vm.tick();
            vm.flush_extension_audit();
        }
        vm.flush_savefiles_at_exit().map_err(|e| anyhow::anyhow!(e.msg))?;
        Ok(())
    }));

    let world_log = vm.log_sink.take().map(|c| c.into_inner()).unwrap_or_default();
    match outcome {
        Ok(Ok(())) => Ok(HeadlessResult {
            exit_code: 0,
            world_log,
            error: None,
        }),
        Ok(Err(err)) => Ok(HeadlessResult {
            exit_code: 1,
            world_log,
            error: Some(err.to_string()),
        }),
        Err(payload) => {
            if let Some(stopped) = payload.downcast_ref::<WorldStopped>() {
                Ok(HeadlessResult {
                    exit_code: stopped.code,
                    world_log,
                    error: stopped.message.clone(),
                })
            } else {
                std::panic::resume_unwind(payload);
            }
        }
    }
}

/// Convenience API: parse and execute a headless `.dme` fixture in-process.
pub fn run_headless_case(dme: &Path, config: &HeadlessConfig) -> anyhow::Result<HeadlessResult> {
    let parsed = parse_headless_world(dme, false, &[])?;
    run_parsed_headless_case(&parsed, config)
}

pub fn load(dme: &Path, allow_parse_errors: bool, resources: Option<&mut Vec<String>>) -> anyhow::Result<(&'static dm::Context, &'static dm::objtree::ObjectTree, dm::preprocessor::Outputs)> {
    let defines = predefines(dme);
    let lenient = std::env::args().any(|arg| arg == "--lenient");
    load_with_history(dme, &defines, allow_parse_errors, lenient, resources, None)
}

fn load_with_history(
    dme: &Path,
    defines: &[(String, String)],
    allow_parse_errors: bool,
    lenient: bool,
    resources: Option<&mut Vec<String>>,
    history: Option<&mut Option<compiled_cache::BootHistory>>,
) -> anyhow::Result<(&'static dm::Context, &'static dm::objtree::ObjectTree, dm::preprocessor::Outputs)> {
    let ctx: &'static mut dm::Context = Box::leak(Box::default());
    ctx.set_print_severity(Some(dm::Severity::Error));
    let ctx: &'static dm::Context = ctx;
    if !defines.is_empty() {
        eprintln!("[parse] predefined: {}", defines.iter().map(|(k, v)| if v.is_empty() { k.clone() } else { format!("{k}={v}") }).collect::<Vec<_>>().join(" "));
    }
    let dme_source = std::fs::read_to_string(dme).unwrap_or_default();
    let in_dme = dme_source.lines().any(|l| {
        let mut w = l.split_whitespace();
        w.next() == Some("#define") && w.next() == Some("DEBUG")
    });
    let _ = DEBUG_INFO.set(in_dme || defines.iter().any(|(k, _)| k == "DEBUG"));
    let cache = compiled_cache::Cache::new(dme, defines, allow_parse_errors,
        lenient, history.is_some());
    if let Some(cache) = cache.as_ref() {
        match cache.read(ctx) {
            Ok(hit) => {
                if let Some(history) = history { *history = hit.history; }
                if let Some(resources) = resources { resources.extend(hit.resources); }
                let errors = ctx.errors().iter().filter(|e| e.severity() == dm::Severity::Error).count();
                if errors > 0 { eprintln!("[parse] {errors} errors (continuing with best-effort tree)"); }
                eprintln!("[cache] hit");
                return Ok((ctx, Box::leak(Box::new(hit.tree)), hit.outputs));
            }
            Err(err) if cache.path().exists() => {
                eprintln!("[cache] miss: {err:#}");
            }
            Err(_) => {}
        }
    }
    let mut pp = dm::preprocessor::Preprocessor::with_dependencies(ctx, dme.to_path_buf(), cache.is_some())
        .with_context(|| format!("open {}", dme.display()))?;
    if history.is_some() { pp.record_history(); }
    for (k, v) in defines { pp.define(k, v); }
    let tokens: Vec<_> = pp.by_ref().collect();
    let mut declared = Vec::new();
    if resources.is_some() || cache.is_some() {
        let mut seen = std::collections::HashSet::new();
        for token in &tokens {
            if let dm::lexer::Token::Resource(path) = &token.token {
                if seen.insert(path) { declared.push(path.clone()); }
            }
        }
    }
    let dependencies = pp.take_dependencies();
    let journal = pp.take_history();
    let outputs = pp.take_outputs();
    let indents = dm::indents::IndentProcessor::new(ctx, tokens);
    let mut parser = dm::parser::Parser::new(ctx, indents);
    parser.enable_procs();
    let (fatal, mut tree) = parser.parse_object_tree_2();
    let errors = ctx.errors().iter().filter(|e| e.severity() == dm::Severity::Error).count();
    if fatal {
        anyhow::bail!("fatal parse error");
    }
    if errors > 0 {
        if !allow_parse_errors { anyhow::bail!("world failed to parse ({errors} diagnostics)"); }
        eprintln!("[parse] {errors} errors (continuing with best-effort tree)");
    }
    tree.compact_runtime_initializers();
    compiled_cache::strip_unused_tree_metadata(&mut tree);
    let mut cached_journal = None;
    if let (Some(cache), Some(deps)) = (cache, dependencies) {
        match cache.write(&deps, ctx, &tree, &outputs, &declared, journal.as_ref()) {
            Ok(saved) => { cached_journal = saved; eprintln!("[cache] stored"); }
            Err(e) => eprintln!("[cache] skipped: {e}"),
        }
    }
    if let Some(history) = history {
        *history = cached_journal.or_else(|| journal.map(|j| compiled_cache::BootHistory::Ready(Arc::new(j))));
    }
    if let Some(resources) = resources { resources.extend(declared); }
    Ok((ctx, Box::leak(Box::new(tree)), outputs))
}

fn require_includes(outputs: &dm::preprocessor::Outputs) -> anyhow::Result<()> {
    if let Some(path) = outputs.missing_includes.first() {
        anyhow::bail!("incomplete deployment: missing active #include {}", path.display());
    }
    Ok(())
}

// The native listener binds IPv4. As on DD, the local hostname may resolve
// to loopback; it does not establish the address seen from the Internet.
fn local_ipv4_address() -> Option<std::net::Ipv4Addr> {
    use std::net::{IpAddr, ToSocketAddrs};
    let host = hostname::get().ok()?;
    (host.to_str()?, 0).to_socket_addrs().ok()?.find_map(|addr| match addr.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() => Some(ip),
        _ => None,
    })
}

/// Declarative server configuration loaded from `dmrun.toml` or `config.toml`.
/// Works in parallel with CLI flags and environment variables:
/// Precedence: CLI flags > Environment variables > `dmrun.toml`/`config.toml` > defaults.
#[derive(serde::Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct DmrunTomlConfig {
    pub server: ServerTomlSection,
    pub hub: HubTomlSection,
    pub sso: SsoTomlSection,
}

#[derive(serde::Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct ServerTomlSection {
    pub dme: Option<String>,
    pub http: Option<u16>,
    pub ws: Option<u16>,
    pub byond_native: Option<u16>,
    pub byond_topic: Option<u16>,
    pub lenient: Option<bool>,
    pub defines: Vec<String>,
    pub id: Option<String>,
    pub name: Option<String>,
    pub public_url: Option<String>,
    pub web_url: Option<String>,
    pub tagline: Option<String>,
    pub banner_url: Option<String>,
    pub codebase: Option<String>,
    pub language: Option<String>,
    pub tags: Vec<String>,
    pub max_players: Option<u64>,
    pub auth_mode: Option<String>,
    pub behind_proxy: Option<bool>,
}

#[derive(serde::Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct HubTomlSection {
    pub enabled: Option<bool>,
    pub url: Option<String>,
    pub urls: Vec<String>,
    pub token: Option<String>,
    pub token_file: Option<String>,
    pub heartbeat_secs: Option<u64>,
}

impl HubTomlSection {
    pub fn is_enabled(&self) -> bool {
        match self.enabled {
            Some(v) => v,
            None => {
                self.url.as_deref().is_some_and(|s| !s.trim().is_empty())
                    || self.urls.iter().any(|s| !s.trim().is_empty())
                    || self.token.as_deref().is_some_and(|s| !s.trim().is_empty())
            }
        }
    }

    /// Collect all configured Hub URLs from `[hub].url` and `[hub].urls` in order,
    /// skipping empty entries and deduplicating case-insensitively after trimming trailing `/`.
    pub fn configured_urls(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = Vec::new();
        let mut push_unique = |raw: &str| {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return;
            }
            let key = trimmed.trim_end_matches('/').to_ascii_lowercase();
            if !seen.iter().any(|k| k == &key) {
                seen.push(key);
                out.push(trimmed.to_owned());
            }
        };
        if let Some(u) = self.url.as_deref() {
            push_unique(u);
        }
        for u in &self.urls {
            push_unique(u);
        }
        out
    }
}

#[derive(serde::Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct SsoTomlSection {
    pub provider_id: Option<String>,
    pub label: Option<String>,
    pub label_en: Option<String>,
    pub url: Option<String>,
    pub secret: Option<String>,
    pub cookie_name: Option<String>,
    pub unlink_secret: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct LoadedTomlConfig {
    pub config: DmrunTomlConfig,
    pub path: Option<PathBuf>,
}

#[derive(Clone, Debug)]
struct ResolvedRunSettings {
    dme: PathBuf,
    toml: LoadedTomlConfig,
    http_port: u16,
    ws_port: u16,
    byond_topic_port: Option<u16>,
    byond_native_port: Option<u16>,
    lenient: bool,
    extra_defines: Vec<String>,
    max_players: Option<u64>,
    behind_proxy: bool,
}

fn is_run_value_flag(flag: &str) -> bool {
    matches!(
        flag,
        "--config"
            | "--bind"
            | "--http"
            | "--ws"
            | "--byond-topic"
            | "--byond-native"
            | "--byond-rsc"
            | "--asset-cdn-url"
            | "--hot-reload-interval"
            | "--auto-reboot-idle"
            | "--auth-mode"
            | "--hub-token"
            | "--hub-token-file"
            | "--server-id"
            | "--server-name"
            | "--public-url"
            | "--web-url"
            | "--max-players"
            | "--max-conns-per-ip"
            | "--prune-icons-days"
            | "--record-replay"
            | "--replay"
            | "--replay-checkpoint-interval"
            | "--save-snapshot"
            | "--load-snapshot"
            | "--replay-inspect"
            | "--snapshot-inspect"
            | "--ticks"
            | "--map"
    )
}

fn parse_cli_flag_list(args: &[String], flag: &str) -> anyhow::Result<Vec<String>> {
    let prefix = format!("{flag}=");
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == flag {
            let val = args
                .get(i + 1)
                .filter(|v| !v.starts_with("--") && !v.trim().is_empty())
                .with_context(|| format!("{flag} requires a value"))?;
            out.push(val.clone());
            i += 2;
            continue;
        }
        if let Some(val) = arg.strip_prefix(&prefix) {
            anyhow::ensure!(!val.trim().is_empty(), "{flag} requires a non-empty value");
            out.push(val.to_owned());
        }
        i += 1;
    }
    Ok(out)
}

fn resolve_cli_map_overrides(
    raw_maps: &[String],
    cwd: &Path,
    dme_dir: &Path,
) -> anyhow::Result<Vec<PathBuf>> {
    let mut out = Vec::with_capacity(raw_maps.len());
    for raw in raw_maps {
        let trimmed = raw.trim();
        anyhow::ensure!(!trimmed.is_empty(), "--map requires a .dmm file path");
        let p = Path::new(trimmed);
        let is_dmm = p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("dmm"));
        anyhow::ensure!(is_dmm, "--map file must have a .dmm extension: {trimmed}");
        let resolved = if p.is_absolute() {
            std::path::absolute(p)?
        } else {
            let from_cwd = std::path::absolute(cwd.join(p))?;
            if from_cwd.is_file() {
                from_cwd
            } else {
                let from_dme = std::path::absolute(dme_dir.join(p))?;
                if from_dme.is_file() {
                    from_dme
                } else {
                    from_cwd
                }
            }
        };
        anyhow::ensure!(
            resolved.is_file(),
            "--map file not found: {}",
            resolved.display()
        );
        out.push(resolved);
    }
    Ok(out)
}

fn parse_cli_flag_str(args: &[String], flag: &str) -> anyhow::Result<Option<String>> {
    let prefix = format!("{flag}=");
    let mut found = None;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == flag {
            let val = args
                .get(i + 1)
                .filter(|v| !v.starts_with("--"))
                .with_context(|| format!("{flag} requires a value"))?;
            found = Some(val.clone());
            i += 2;
            continue;
        }
        if let Some(val) = arg.strip_prefix(&prefix) {
            anyhow::ensure!(!val.trim().is_empty(), "{flag} requires a non-empty value");
            found = Some(val.to_owned());
        }
        i += 1;
    }
    Ok(found)
}

fn parse_cli_u16_flag(args: &[String], flag: &str) -> anyhow::Result<Option<u16>> {
    match parse_cli_flag_str(args, flag)? {
        Some(raw) => {
            let port = raw
                .trim()
                .parse::<u16>()
                .with_context(|| format!("{flag} requires a valid port number (got '{raw}')"))?;
            Ok(Some(port))
        }
        None => Ok(None),
    }
}

fn parse_auto_reboot_idle_secs(args: &[String], env_value: Option<&str>) -> anyhow::Result<u64> {
    if let Some(raw) = parse_cli_flag_str(args, "--auto-reboot-idle")? {
        return raw.trim().parse::<u64>().with_context(|| {
            format!("--auto-reboot-idle requires non-negative integer seconds (got '{raw}')")
        });
    }
    Ok(env_value
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(0))
}

fn apply_pending_reboot_status(
    status: &mut serde_json::Value,
    staged_bin_pending: bool,
    hot_reload_needs_reboot: bool,
) {
    if let Some(obj) = status.as_object_mut() {
        if staged_bin_pending {
            obj.insert("stagedBinaryPending".into(), serde_json::Value::Bool(true));
        }
        if hot_reload_needs_reboot {
            obj.insert("hotReloadNeedsReboot".into(), serde_json::Value::Bool(true));
        }
    }
}

fn find_run_positional_dme(args: &[String]) -> Option<PathBuf> {
    let mut i = 2;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "-D" {
            i += 2;
            continue;
        }
        if arg.starts_with("-D") {
            i += 1;
            continue;
        }
        if arg == "--hub" {
            if let Some(next) = args.get(i + 1) {
                let is_val = !next.starts_with('-')
                    && (next.eq_ignore_ascii_case("auto")
                        || next.starts_with("http://")
                        || next.starts_with("https://")
                        || !next.ends_with(".dme"));
                i += if is_val { 2 } else { 1 };
                continue;
            }
            i += 1;
            continue;
        }
        if is_run_value_flag(arg) {
            i += 2;
            continue;
        }
        if arg.starts_with('-') {
            i += 1;
            continue;
        }
        return Some(PathBuf::from(arg));
    }
    None
}

fn load_toml_file(path: &Path) -> anyhow::Result<LoadedTomlConfig> {
    let source = std::fs::read_to_string(path)
        .with_context(|| format!("read config {}", path.display()))?;
    let config: DmrunTomlConfig = toml::from_str(&source)
        .with_context(|| format!("parse TOML config {}", path.display()))?;
    Ok(LoadedTomlConfig {
        config,
        path: Some(path.to_path_buf()),
    })
}

/// Auto-discover `dmrun.toml` / `config.toml` in precedence order:
/// `--config` > `<dme_dir>/dmrun.toml` > `<dme_dir>/config.toml` > `./dmrun.toml` > `./config.toml`.
pub fn discover_toml_config(
    explicit_config: Option<&Path>,
    cli_dme: Option<&Path>,
    cwd: &Path,
) -> anyhow::Result<LoadedTomlConfig> {
    if let Some(cfg_path) = explicit_config {
        let resolved = if cfg_path.is_absolute() {
            cfg_path.to_path_buf()
        } else {
            cwd.join(cfg_path)
        };
        return load_toml_file(&resolved);
    }

    let mut candidates = Vec::with_capacity(4);
    if let Some(dme_path) = cli_dme {
        let abs_dme = if dme_path.is_absolute() {
            dme_path.to_path_buf()
        } else {
            cwd.join(dme_path)
        };
        let dme_dir = abs_dme
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(cwd);
        candidates.push(dme_dir.join("dmrun.toml"));
        candidates.push(dme_dir.join("config.toml"));
    }
    candidates.push(cwd.join("dmrun.toml"));
    candidates.push(cwd.join("config.toml"));

    let mut seen = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        if seen.iter().any(|p| p == &candidate) {
            continue;
        }
        seen.push(candidate.clone());
        if candidate.is_file() {
            return load_toml_file(&candidate);
        }
    }

    Ok(LoadedTomlConfig::default())
}

fn parse_env_bool(val: Option<&str>) -> Option<bool> {
    let v = val?.trim();
    if v.is_empty() {
        return None;
    }
    if v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes") || v.eq_ignore_ascii_case("on") {
        Some(true)
    } else if v == "0" || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("no") || v.eq_ignore_ascii_case("off") {
        Some(false)
    } else {
        None
    }
}

fn resolve_run_settings(
    args: &[String],
    cwd: &Path,
    mut lookup_env: impl FnMut(&str) -> Option<String>,
) -> anyhow::Result<ResolvedRunSettings> {
    let explicit_config = parse_cli_flag_str(args, "--config")?.map(PathBuf::from);
    let cli_dme = find_run_positional_dme(args);
    let toml = discover_toml_config(explicit_config.as_deref(), cli_dme.as_deref(), cwd)?;

    let dme = if let Some(p) = cli_dme {
        p
    } else if let Some(dme_str) = toml
        .config
        .server
        .dme
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let raw = PathBuf::from(dme_str);
        if raw.is_absolute() {
            raw
        } else {
            let base = toml
                .path
                .as_deref()
                .and_then(Path::parent)
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(cwd);
            base.join(raw)
        }
    } else {
        anyhow::bail!(
            "missing <file.dme> argument and no [server].dme found in dmrun.toml / config.toml (run 'dmrun init' to create dmrun.toml)"
        );
    };

    let env_u16 = |key: &str, lookup: &mut dyn FnMut(&str) -> Option<String>| -> Option<u16> {
        lookup(key).and_then(|v| v.trim().parse::<u16>().ok())
    };

    let http_port = parse_cli_u16_flag(args, "--http")?
        .or_else(|| env_u16("DMRUN_HTTP_PORT", &mut lookup_env))
        .or(toml.config.server.http)
        .unwrap_or(8380);

    let ws_port = parse_cli_u16_flag(args, "--ws")?
        .or_else(|| env_u16("DMRUN_WS_PORT", &mut lookup_env))
        .or(toml.config.server.ws)
        .unwrap_or(http_port);

    let byond_topic_port = parse_cli_u16_flag(args, "--byond-topic")?
        .or_else(|| env_u16("DMRUN_BYOND_TOPIC_PORT", &mut lookup_env))
        .or(toml.config.server.byond_topic)
        .filter(|&port| port != 0);

    let byond_native_port = parse_cli_u16_flag(args, "--byond-native")?
        .or_else(|| env_u16("DMRUN_BYOND_NATIVE_PORT", &mut lookup_env))
        .or(toml.config.server.byond_native)
        .filter(|&port| port != 0);

    let lenient = if args.iter().any(|a| a == "--lenient") {
        true
    } else if args.iter().any(|a| a == "--no-lenient") {
        false
    } else if let Some(v) = parse_env_bool(lookup_env("DMRUN_LENIENT").as_deref()) {
        v
    } else {
        toml.config.server.lenient.unwrap_or(false)
    };

    let mut extra_defines = toml.config.server.defines.clone();
    let mut arg_i = 0;
    while arg_i < args.len() {
        if args[arg_i] == "-D" {
            extra_defines.extend(args.get(arg_i + 1).cloned());
            arg_i += 1;
        } else if let Some(d) = args[arg_i].strip_prefix("-D").filter(|d| !d.is_empty()) {
            extra_defines.push(d.to_string());
        }
        arg_i += 1;
    }

    let cli_max_players = parse_cli_flag_str(args, "--max-players")?
        .and_then(|v| v.trim().parse::<u64>().ok());
    let env_max_players = lookup_env("DMRUN_SERVER_MAX_PLAYERS")
        .or_else(|| lookup_env("DMRUN_MAX_PLAYERS"))
        .and_then(|v| v.trim().parse::<u64>().ok());
    let max_players = cli_max_players
        .or(env_max_players)
        .or(toml.config.server.max_players);

    let behind_proxy = args
        .iter()
        .any(|s| matches!(s.as_str(), "--behind-proxy" | "--no-localhost-trust"))
        || parse_env_bool(lookup_env("DMRUN_BEHIND_PROXY").as_deref()) == Some(true)
        || toml.config.server.behind_proxy == Some(true);

    Ok(ResolvedRunSettings {
        dme,
        toml,
        http_port,
        ws_port,
        byond_topic_port,
        byond_native_port,
        lenient,
        extra_defines,
        max_players,
        behind_proxy,
    })
}

fn apply_sso_env_defaults(sso: &SsoTomlSection) {
    let set_if_absent = |key: &str, val: Option<&str>| {
        if let Some(v) = val.map(str::trim).filter(|s| !s.is_empty()) {
            if std::env::var_os(key).is_none() {
                std::env::set_var(key, v);
            }
        }
    };
    set_if_absent("DMRUN_SSO_PROVIDER_ID", sso.provider_id.as_deref());
    set_if_absent("DMRUN_SSO_FEEDBACK_LABEL", sso.label.as_deref());
    set_if_absent("DMRUN_SSO_LABEL", sso.label.as_deref());
    set_if_absent("DMRUN_SSO_FEEDBACK_LABEL_EN", sso.label_en.as_deref());
    set_if_absent("DMRUN_SSO_COOKIE_NAME", sso.cookie_name.as_deref());
    set_if_absent("DMRUN_SSO_UNLINK_SECRET", sso.unlink_secret.as_deref());
    let has_secret = sso.secret.as_deref().is_some_and(|s| !s.trim().is_empty());
    if has_secret {
        set_if_absent("DMRUN_HUB_SECRET", sso.secret.as_deref());
        set_if_absent("DMRUN_HUB_URL", sso.url.as_deref());
    } else {
        set_if_absent("DMRUN_SSO_FEEDBACK_ME_URL", sso.url.as_deref());
    }
}

fn toml_server_branding(server: &ServerTomlSection) -> net::ServerBranding {
    let non_empty = |v: &Option<String>| {
        v.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    net::ServerBranding {
        name: non_empty(&server.name),
        tagline: non_empty(&server.tagline),
        banner_url: non_empty(&server.banner_url),
        codebase: non_empty(&server.codebase),
        language: non_empty(&server.language),
        tags: server
            .tags
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
    }
}

fn detect_dme_in_dir(dir: &Path) -> Option<String> {
    let mut found: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_file() {
                return None;
            }
            let name = entry.file_name().to_str()?.to_owned();
            name.to_ascii_lowercase().ends_with(".dme").then_some(name)
        })
        .collect();
    found.sort();
    if let Some(tg) = found.iter().find(|name| name.eq_ignore_ascii_case("tgstation.dme")) {
        return Some(tg.clone());
    }
    found.into_iter().next()
}

/// Generate a clean, well-commented `dmrun.toml` template (`dmrun init [path]`).
pub fn init_config_file(args: &[String], cwd: &Path) -> anyhow::Result<(PathBuf, Option<String>)> {
    let mut force = false;
    let mut raw_target: Option<String> = None;
    for arg in args {
        match arg.as_str() {
            "--force" | "-f" => force = true,
            s if s.starts_with('-') => anyhow::bail!("unknown option '{s}' for dmrun init"),
            s => {
                if raw_target.is_some() {
                    anyhow::bail!("unexpected extra argument '{s}' for dmrun init");
                }
                raw_target = Some(s.to_owned());
            }
        }
    }

    let target_path = match raw_target {
        None => cwd.join("dmrun.toml"),
        Some(raw) => {
            let candidate = PathBuf::from(&raw);
            let abs = if candidate.is_absolute() {
                candidate
            } else {
                cwd.join(candidate)
            };
            if abs.is_dir() || raw.ends_with('/') || raw.ends_with('\\') {
                abs.join("dmrun.toml")
            } else {
                abs
            }
        }
    };

    if target_path.exists() && !force {
        anyhow::bail!(
            "{} already exists (pass --force to overwrite)",
            target_path.display()
        );
    }

    let search_dir = target_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(cwd);
    let detected_dme = detect_dme_in_dir(search_dir).or_else(|| detect_dme_in_dir(cwd));
    let dme_value = detected_dme.as_deref().unwrap_or("tgstation.dme");
    let is_tg_like = dme_value.eq_ignore_ascii_case("tgstation.dme");
    let dme_stem = Path::new(dme_value)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("my-station");
    let default_id = net::sanitize_hub_server_id(dme_stem);
    let defines_toml = if is_tg_like { r#"["CBT"]"# } else { "[]" };
    let lenient_toml = if is_tg_like { "true" } else { "false" };
    let codebase_toml = if is_tg_like { "tg" } else { "unknown" };

    let template = format!(
        r#"# DMRun server configuration (dmrun.toml)
# Precedence: CLI flags > Environment variables > dmrun.toml > defaults
# Start your server with: dmrun run

[server]
# Path to your world .dme entry file (relative to this config file).
dme = "{dme_value}"
# Unified HTTP + WebSocket port.
http = 8380
# Optional separate legacy WebSocket port (defaults to sharing `http`).
# ws = 8381
# Optional DreamSeeker 516 native listener and world.Topic ports.
# byond_native = 8382
# byond_topic = 8382
lenient = {lenient_toml}
# Preprocessor macros (equivalent to `-D NAME[=value]`). tg/Nova builds use ["CBT"].
defines = {defines_toml}

# Public directory & /status metadata
id = "{default_id}"
name = "My DMRun Station"
# Public URL players connect to (required when registering with DMRun Hub).
# public_url = "https://play.example.com/"
# Optional browser play URL advertised on Hub (defaults to public_url when http(s)://;
# set explicitly for byond://-only servers or when browser play lives at a different URL).
# web_url = "https://play.example.com/"
tagline = "Powered by DMRun"
# banner_url = "https://play.example.com/banner.png"
codebase = "{codebase_toml}"
language = "en"
tags = ["DMRun"]
max_players = 100
# auth_mode = "legacy"   # legacy | email | email-verify | pubkey
# behind_proxy = false
#
# dmrun.org Passport ckey reminder (when DMRUN_HUB_PUBLIC_KEY is configured):
# - Pure dmrun.org Passport accounts join as `<ckey>@dmrun` (e.g. `alice@dmrun`)
#   by default (`DMRUN_PASSPORT_CKEY_POLICY=namespace`) to avoid BYOND ckey collisions.
# - Accounts signed in via BYOND One-Click Login or linked to BYOND join with
#   their original bare BYOND ckey (e.g. `alice`).
# - Reminder for admins/whitelists (`config/admins.txt`, whitelists, SQL configs):
#   append `@dmrun` (e.g. `alice@dmrun = Host`) for unlinked dmrun.org accounts,
#   or have the admin claim/link their BYOND key!

[hub]
# Set enabled = true (or run `dmrun run --hub`) for one-click Hub self-registration.
# No manual shared secret required — DMRun automatically claims and saves a per-server token!
enabled = false
url = "{default_hub}"
# Optional Federated Multi-Hub list (spawns independent claim/heartbeat loops per Hub,
# storing each Hub's token keyed by (hub_url, server_id) in `token_file`):
# urls = ["{default_hub}", "https://hub.example.org"]
# Optional explicit Hub token; leave unset to use automatic self-claim.
# token = ""
token_file = "{default_token_file}"
heartbeat_secs = 45

[sso]
# Optional community SSO provider settings (env vars override these).
# provider_id = "community-sso"
# label = "Community SSO"
# label_en = "Community SSO"
# url = "http://127.0.0.1:8791/feedback/api/auth/me"
# secret = ""
"#,
        default_hub = net::DEFAULT_HUB_URL,
        default_token_file = net::DEFAULT_HUB_TOKEN_FILE,
    );

    if let Some(parent) = target_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&target_path, template)
        .with_context(|| format!("write {}", target_path.display()))?;
    Ok((target_path, detected_dme))
}

/// Build the same parser cache as a normal launch, without constructing a VM.
/// In particular, run --headless --ticks 0 would still execute world/New.
fn prewarm(settings: ResolvedRunSettings) -> anyhow::Result<()> {
    anyhow::ensure!(compiled_cache::enabled(), "prewarm requires the compiled cache");
    let dme = settings.dme.as_path();
    let parent = dme.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let config = compat::load_config(&parent.canonicalize()?)?;
    let defines = build_predefines(&config.defines, &settings.extra_defines);
    let mut history = None;
    let allow_parse_errors = std::env::args().any(|arg| arg == "--allow-parse-errors");
    let (_, tree, outputs) = load_with_history(dme, &defines, allow_parse_errors, settings.lenient, None, Some(&mut history))?;
    readiness::preflight(tree)?;
    require_includes(&outputs)?;
    if !outputs.skins.is_empty() {
        skin::parse(&skin::read_interfaces(&outputs.skins)?).map_err(anyhow::Error::msg)
            .context("invalid startup interface")?;
    }
    world::check_startup_maps(&outputs.maps)?;
    // A normal run can continue after a cache write failure. Prewarm cannot.
    anyhow::ensure!(matches!(history, Some(compiled_cache::BootHistory::Cached { .. })),
        "prewarm could not store the compiled cache");
    Ok(())
}

fn game_bind_ip(value: Option<&str>) -> anyhow::Result<std::net::IpAddr> {
    use std::net::Ipv4Addr;
    let value = value.unwrap_or_default().trim();
    match value {
        "" | "*" => Ok(Ipv4Addr::UNSPECIFIED.into()),
        "localhost" => Ok(Ipv4Addr::LOCALHOST.into()),
        _ => value.strip_prefix('[').and_then(|v| v.strip_suffix(']')).unwrap_or(value)
            .parse().context("DMRUN_BIND must be an IP address or localhost"),
    }
}

/// Resolve symlinks and ".." before comparing outputs. Both files may be
/// new, so compare the not-yet-created suffixes under their real ancestors.
/// An unresolvable parent is an error, never evidence of separate targets.
fn same_world_file(a: &Path, b: &Path) -> anyhow::Result<bool> {
    if a == b {
        return Ok(true);
    }
    let key = |p: &Path| savefile::resolve_io_key(p)
        .with_context(|| format!("cannot safely compare world file {}", p.display()));
    let (a, b) = (key(a)?, key(b)?);
    #[cfg(any(windows, target_os = "macos"))]
    {
        let fold = |path: &Path| path.components()
            .map(|c| c.as_os_str().to_string_lossy().trim_end_matches([' ', '.']).to_uppercase())
            .collect::<Vec<_>>();
        Ok(fold(&a) == fold(&b))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    Ok(a == b)
}

fn run(settings: ResolvedRunSettings) -> anyhow::Result<()> {
    let _world_lease = rollout::acquire_world_lease()?;
    use metrics::{RoundPhase, RoundTick, Startup};
    let args: Vec<_> = std::env::args().collect();
    let dme = settings.dme.as_path();
    let http_port = settings.http_port;
    let ws_port = settings.ws_port;
    let byond_topic_port = settings.byond_topic_port;
    let byond_native_port = settings.byond_native_port;
    if let Some(cfg_path) = settings.toml.path.as_deref() {
        eprintln!("[config] loaded {}", cfg_path.display());
    }
    // Snapshot DMRUN_HUB_URL before applying [sso] defaults so legacy Hub SSO URLs
    // never accidentally enable Hub directory heartbeats.
    let env_hub_url_snapshot = crate::settings::env_var("DMRUN_HUB_URL").ok();
    apply_sso_env_defaults(&settings.toml.config.sso);
    net::set_toml_server_branding(toml_server_branding(&settings.toml.config.server));

    let mut admission_args = args.clone();
    if settings.behind_proxy
        && !admission_args
            .iter()
            .any(|s| matches!(s.as_str(), "--behind-proxy" | "--no-localhost-trust"))
    {
        admission_args.push("--behind-proxy".into());
    }
    if let Some(max_p) = settings.max_players {
        if !admission_args.iter().any(|s| s == "--max-players") {
            admission_args.push("--max-players".into());
            admission_args.push(max_p.to_string());
        }
    }
    net::admission::configure(&admission_args)?;
    let asset_cdn = args.iter().position(|arg| arg == "--asset-cdn-url")
        .map(|i| net::AssetCdn::parse(args.get(i + 1).context("--asset-cdn-url requires a URL")?))
        .transpose()?;
    let opt_path = |flag: &str| -> anyhow::Result<Option<PathBuf>> {
        let prefix = format!("{flag}=");
        anyhow::ensure!(
            args.iter().filter(|arg| *arg == flag || arg.starts_with(&prefix)).count() <= 1,
            "{flag} specified more than once",
        );
        let Some(path) = parse_cli_flag_str(&args, flag)? else { return Ok(None) };
        anyhow::ensure!(!path.trim().is_empty(), "{flag} requires a file path");
        Ok(Some(PathBuf::from(path)))
    };
    if let Some(inspect_path) = opt_path("--replay-inspect")? {
        println!("{}", replay::inspect_file_json(&inspect_path)?);
        return Ok(());
    }
    if let Some(inspect_path) = opt_path("--snapshot-inspect")? {
        println!("{}", snapshot::inspect_file_json(&inspect_path)?);
        return Ok(());
    }
    let record_replay_path = opt_path("--record-replay")?
        .map(std::path::absolute)
        .transpose()?;
    let replay_path = opt_path("--replay")?
        .map(std::path::absolute)
        .transpose()?;
    let replay_verify = args.iter().any(|a| a == "--replay-verify");
    let max_ticks = parse_cli_flag_str(&args, "--ticks")?
        .map(|value| value.parse::<u64>().context("--ticks requires a non-negative integer"))
        .transpose()?;
    let replay_checkpoint_interval = parse_cli_flag_str(&args, "--replay-checkpoint-interval")?
        .map(|value| {
            value.parse::<u64>().ok()
                .filter(|&n| n > 0)
                .context("--replay-checkpoint-interval requires a positive integer")
        })
        .transpose()?
        .unwrap_or(replay::DEFAULT_CHECKPOINT_INTERVAL);
    let save_snapshot_path = opt_path("--save-snapshot")?
        .map(std::path::absolute)
        .transpose()?;
    let load_snapshot_path = opt_path("--load-snapshot")?
        .map(std::path::absolute)
        .transpose()?;
    // An explicit restore is a request for a specific world. Do not boot and
    // overwrite that world merely because restoration or verification failed.
    let allow_snapshot_fallback = args.iter().any(|a| a == "--allow-snapshot-fallback");
    if allow_snapshot_fallback {
        anyhow::ensure!(load_snapshot_path.is_some(), "--allow-snapshot-fallback requires --load-snapshot");
        anyhow::ensure!(save_snapshot_path.is_none() && record_replay_path.is_none(),
            "--allow-snapshot-fallback cannot be used with --save-snapshot or --record-replay");
        anyhow::ensure!(_world_lease.is_none() && std::env::var_os("DMRUN_DEPLOY_CHANNEL").is_none()
            && std::env::var_os("DMRUN_DEPLOY_HOLD").is_none(),
            "--allow-snapshot-fallback is only available for standalone worlds");
    }
    anyhow::ensure!(
        replay_path.is_none() || (load_snapshot_path.is_none() && save_snapshot_path.is_none()),
        "snapshot paths cannot be used with --replay",
    );
    let check_world_outputs = || -> anyhow::Result<()> {
        if let Some(record) = &record_replay_path {
            for snap in load_snapshot_path.iter().chain(&save_snapshot_path) {
                anyhow::ensure!(!same_world_file(snap, record)?,
                    "snapshot and replay output paths must be distinct");
            }
            // DMRPLAY1 reconstructs its starting state from world/New and
            // the seed. It cannot embed an arbitrary restored heap.
            anyhow::ensure!(load_snapshot_path.is_none(),
                "--record-replay cannot start from --load-snapshot; record a fresh world");
        }
        Ok(())
    };
    check_world_outputs()?;
    if replay_path.is_some() && record_replay_path.is_some() {
        anyhow::bail!("--replay and --record-replay cannot be used together");
    }
    anyhow::ensure!(!replay_verify || replay_path.is_some(), "--replay-verify requires --replay");
    let replay_file = replay_path
        .as_deref()
        .map(replay::ReplayFile::load)
        .transpose()?;

    shutdown::install().context("install shutdown signal handlers")?;
    net::probe().set_booting();
    let mut profile_out = profiler::init_from_env();
    let t0 = Instant::now();
    let round = &metrics::global().round;
    let effective_seed = if let Some(ref rf) = replay_file {
        replay::seed_rng(rf.header.random_seed);
        Some(rf.header.random_seed)
    } else if let Some(raw) = crate::settings::env_var_os("DMRUN_RANDOM_SEED") {
        let n = raw.to_str().and_then(|s| s.parse::<u64>().ok())
            .context("DMRUN_RANDOM_SEED must be an unsigned integer")?;
        replay::seed_rng(n);
        Some(n)
    } else if record_replay_path.is_some() {
        let n = replay::generate_seed();
        replay::seed_rng(n);
        Some(n)
    } else {
        None
    };
    let boot = std::time::SystemTime::now();
    let watch = args.iter().any(|a| matches!(a.as_str(), "--watch" | "--hot-reload"));
    let interval = args.iter().position(|a| a == "--hot-reload-interval")
        .map(|i| args.get(i+1).and_then(|s| s.parse::<u64>().ok()).context("--hot-reload-interval requires milliseconds"))
        .transpose()?.unwrap_or(1000).clamp(250,10000);
    let auto_reboot_idle_secs = parse_auto_reboot_idle_secs(
        &args,
        crate::settings::env_var("DMRUN_AUTO_REBOOT_IDLE_SECS").ok().as_deref(),
    )?;
    // Keep the supplied DME's directory when the file itself is a symlink.
    // Resolving the file would send game writes to the target's directory.
    let parent = dme.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let dme_dir = parent.canonicalize()?;
    let cwd = std::env::current_dir()?;
    let cli_map_args = parse_cli_flag_list(&args, "--map")?;
    let cli_maps = resolve_cli_map_overrides(&cli_map_args, &cwd, &dme_dir)?;
    let config = compat::load_config(&dme_dir)?;
    let defines = build_predefines(&config.defines, &settings.extra_defines);
    let lenient = settings.lenient;

    let mut history = None;
    let mut declared_resources = Vec::new();
    eprintln!("[boot] compiling {} ...", dme.display());
    let (ctx, tree, outputs) = load_with_history(
        dme,
        &defines,
        args.iter().any(|arg| arg == "--allow-parse-errors"),
        lenient,
        Some(&mut declared_resources),
        Some(&mut history),
    )?;
    round.mark(Startup::Parsed, t0.elapsed());
    let headless = std::env::args().any(|a| a == "--headless") || replay_file.is_some();
    let deployment = if headless { None } else { rollout::configure()? };
    let held_at_start = !headless && net::admission::verifying();
    if held_at_start { require_includes(&outputs)?; }
    let skins = outputs.skins.iter().map(std::path::absolute).collect::<std::io::Result<Vec<_>>>()?;
    let maps = if !cli_maps.is_empty() {
        eprintln!(
            "[boot] overriding startup maps with {} --map argument(s)",
            cli_maps.len()
        );
        cli_maps
    } else {
        outputs.maps
    };
    let skin_source = if skins.is_empty() { None } else {
        skin::read_interfaces(&skins).map_err(|e| eprintln!("[skin] {e:#}")).ok()
    };
    host_ops::startup(&dme_dir, &args)?;
    let dme = dme_dir.join(dme.file_name().context("DME has no filename")?);
    let _ = START_DME.set(dme.to_string_lossy().into_owned());
    // BYOND runs with the .dmb's directory as the working directory.
    let gags_cache = compiled_cache::enabled().then(|| compiled_cache::directory(&dme_dir))
        .and_then(|dir| std::path::absolute(dir.join("gags")).ok());
    std::env::set_current_dir(&dme_dir)?;
    eprintln!("[parse] {} in {:.2?}", dme.display(), t0.elapsed());
    let catalogs = i18n::load_dir(&dme_dir.join("i18n"));
    let skin_fonts = serde_json::json!(skin::fonts(&declared_resources));
    let skin_json = skin_source.as_deref().and_then(|text| {
        let mut skin = skin::parse(text).map_err(|e| eprintln!("[skin] {e}")).ok()?;
        skin["fonts"] = skin_fonts.clone();
        Some(skin)
    });
    anyhow::ensure!(!held_at_start || skins.is_empty() || skin_json.is_some(), "invalid startup interface");
    let skin_source = skin_source.filter(|_| skin_json.is_some());
    let mut vm = interp::Vm::new(ctx, tree, dme_dir.clone(), catalogs);
    let bind = if headless {
        None
    } else {
        parse_cli_flag_str(&args, "--bind")?
            .or_else(|| crate::settings::env_var("DMRUN_BIND").ok())
    };
    let bind_ip = game_bind_ip(bind.as_deref())?;
    let game_ready = if headless { None } else { readiness::Signal::configured(&vm)? };
    let mut awaiting_startup = game_ready.is_some() || held_at_start;
    if awaiting_startup {
        // Install before the first listener can reserve a slot, including the
        // legacy WebSocket port and native BYOND connections.
        net::admission::set_initializing(true);
    }
    let start_paused = args.iter().any(|a| a == "--start-paused");
    let need_fingerprint = record_replay_path.is_some()
        || replay_file.is_some()
        || save_snapshot_path.is_some()
        || load_snapshot_path.is_some();
    let mut world_fingerprint: Option<[u8; 32]> = need_fingerprint
        .then(|| replay::compute_world_fingerprint(&dme, ctx, tree, &defines, &maps));
    // Verification must fail before running world/New or any recorded input.
    if let Some(rf) = replay_file.as_ref() {
        let fp = world_fingerprint.unwrap();
        if rf.header.dme_fingerprint != fp {
            anyhow::ensure!(!replay_verify, "replay world fingerprint differs from recording");
            eprintln!(
                "[replay] warning: world fingerprint differs from recording (recorded={}.., current={}..)",
                &replay::hex32(&rf.header.dme_fingerprint)[..16],
                &replay::hex32(&fp)[..16],
            );
        }
        if replay_verify { rf.require_checkpoints(max_ticks)?; }
    }
    if save_snapshot_path.is_some() || load_snapshot_path.is_some() || start_paused || !headless {
        // Capture proc-static AST addresses before `vm.boot` prunes compiled proc bodies.
        snapshot::capture_proc_static_index(tree);
    }
    let declared_resources_copy = if allow_snapshot_fallback {
        declared_resources.clone()
    } else {
        Vec::new()
    };
    let mut icons = Vec::new();
    let mut web_icons = fast::HashMap::default();
    let mut init_vm_shell = |vm: &mut interp::Vm, resources_list: &[String], collect_icons: bool| -> anyhow::Result<()> {
        vm.ext.gags.cache_dir = gags_cache.clone().map(Into::into);
        vm.headless = headless;
        for path in resources_list {
            let name = value::SharedName::from(path.as_str());
            if !headless && Path::new(path).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("dmi")) {
                let reference = vm.resource_ref_string(&name);
                if collect_icons {
                    if byond_native_port.is_some() { icons.push(path.clone()); }
                    web_icons.insert(reference, path.clone());
                }
            } else {
                if collect_icons
                    && !headless
                    && byond_native_port.is_some()
                    && byond_resources::resource_kind_for_path(path) == Some(byond_resources::RESOURCE_SOUND)
                {
                    icons.push(path.clone());
                }
                vm.resource_refs.get_mut().intern(&name);
            }
        }
        if let Some(skin) = &skin_json {
            vm.ext.skin_controls = skin::collect_controls(skin);
        }
        vm.lenient = lenient;
        vm.install_config(&config)?;
        if !headless {
            vm.ext.world_port = byond_native_port.unwrap_or(http_port);
            if byond_native_port.is_some() {
                vm.ext.world_address = local_ipv4_address().map(|ip| text::Text::plain(&ip.to_string()));
            }
        }
        if record_replay_path.is_some() || replay_file.is_some() {
            vm.log_sink = Some(std::cell::RefCell::new(Vec::new()));
        }
        Ok(())
    };
    init_vm_shell(&mut vm, &declared_resources, true)?;
    let auth_mode_fallback = settings
        .toml
        .config
        .server
        .auth_mode
        .clone()
        .or_else(|| config.auth_mode.clone());
    let auth_mode = auth::mode(&args, auth_mode_fallback)?;
    if !headless { auth::configure(&dme_dir.join("data"), &auth_mode, byond_native_port)?; }
    let dme_stem = dme
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("dmrun");
    let mut hub_heartbeat_cfgs = if headless {
        Vec::new()
    } else {
        let auth_cfg = auth::config(auth::http_service());
        net::HubHeartbeatConfig::from_args_env_and_toml_all(
            &args,
            http_port,
            &dme_dir,
            dme_stem,
            &auth_cfg,
            &settings.toml.config,
            env_hub_url_snapshot,
        )?
    };
    let mut reload = if headless {
        None
    } else {
        Some(hot_reload::Runtime::start(
            &dme, &vm, history.context("missing boot directive journal")?, skins, skin_json.as_ref(),
            watch.then_some(Duration::from_millis(interval)), boot,
        )?)
    };
    round.mark(Startup::VmPrepared, t0.elapsed());
    let mut loaded_from_snapshot = false;
    if let Some(snap_path) = load_snapshot_path.as_deref() {
        // A matching snapshot may have been made by an unmanaged world
        // that tolerated a malformed DMM. Restore bypasses Vm::boot.
        if held_at_start { world::check_startup_maps(&maps)?; }
        let fp = world_fingerprint.unwrap();
        match snapshot::load_and_restore(&mut vm, snap_path, &fp, &maps) {
            Ok(summary) => {
                loaded_from_snapshot = true;
                eprintln!(
                    "[snapshot] restored {} ({} objs, {} lists, {} bytes, {:.1} ms, hash={}..)",
                    summary.path.display(),
                    summary.live_objs,
                    summary.list_count,
                    summary.file_bytes,
                    summary.elapsed.as_secs_f64() * 1000.0,
                    &replay::hex32(&summary.state_hash)[..16],
                );
            }
            Err(err) if !allow_snapshot_fallback => {
                return Err(anyhow::Error::new(err))
                    .with_context(|| format!("snapshot restore failed for {}", snap_path.display()));
            }
            Err(err) => {
                eprintln!("[snapshot] {err}; falling back to normal boot by explicit request");
                let fresh_catalogs = i18n::load_dir(&dme_dir.join("i18n"));
                vm = interp::Vm::new(ctx, tree, dme_dir.clone(), fresh_catalogs);
                init_vm_shell(&mut vm, &declared_resources_copy, false)?;
                eprintln!("[boot] initializing world ({} maps) ...", maps.len());
                vm.boot(&maps)?;
            }
        }
    } else {
        eprintln!("[boot] initializing world ({} maps) ...", maps.len());
        vm.boot(&maps)?;
    }

    round.mark(Startup::WorldBoot, t0.elapsed());
    if let Some(rf) = replay_file {
        let player = replay::ReplayPlayer::new(rf, replay_verify, true);
        let report = player.run(&mut vm, max_ticks)?;
        let check = if replay_verify {
            format!("{} checkpoints verified", report.checkpoints_verified)
        } else {
            format!("{} checkpoints observed, verification disabled", report.checkpoint_hashes.len())
        };
        eprintln!(
            "[replay] completed {} ticks ({} input events, {}, {:.2?}, final_hash={})",
            report.ticks_executed,
            report.input_events_replayed,
            check,
            report.elapsed,
            replay::hex32(&report.final_hash),
        );
        vm.flush_savefiles_at_exit().map_err(|e| anyhow::anyhow!(e.msg))?;
        return Ok(());
    }

    let recording = record_replay_path.as_ref().map(|rec_path| {
        let seed = effective_seed.unwrap_or_else(replay::generate_seed);
        let mut recorder = replay::ReplayRecorder::new(
            rec_path.clone(),
            dme.to_string_lossy().into_owned(),
            world_fingerprint.unwrap(),
            seed,
            vm.tick_lag(),
            defines.clone(),
            replay_checkpoint_interval,
            true,
        );
        // Record tick-0 checkpoint so replay verifies boot determinism as well.
        recorder.record_checkpoint(&vm);
        recorder
    });

    let finish_recording = |recorder: Option<replay::ReplayRecorder>, vm: &interp::Vm| -> anyhow::Result<()> {
        if let Some(recorder) = recorder {
            // Files and directories can also be created by the running world.
            check_world_outputs()?;
            let summary = recorder.finish(vm)?;
            eprintln!(
                "[replay] saved {} ({} ticks, {} events, {} checkpoints, {} bytes, final_hash={})",
                summary.path.display(),
                summary.total_ticks,
                summary.total_events,
                summary.checkpoints,
                summary.bytes_written,
                replay::hex32(&summary.final_hash),
            );
        }
        Ok(())
    };

    // Immediate post-boot snapshot save (when --ticks is omitted or 0).
    let mut deferred_save_snapshot = save_snapshot_path.clone();
    if let Some(snap_path) = save_snapshot_path.as_deref() {
        if max_ticks.is_none_or(|m| m == 0) {
            check_world_outputs()?;
            let unchanged = match load_snapshot_path.as_deref() {
                Some(input) if loaded_from_snapshot => same_world_file(input, snap_path)?,
                _ => false,
            };
            if !unchanged {
                let summary = snapshot::save_snapshot(
                    &mut vm,
                    snap_path,
                    &dme.to_string_lossy(),
                    world_fingerprint.unwrap(),
                    defines.clone(),
                )?;
                eprintln!(
                    "[snapshot] saved {} ({} bytes from {} raw, {} objs, {} lists, {:.1} ms, hash={}..)",
                    summary.path.display(),
                    summary.bytes_written,
                    summary.uncompressed_bytes,
                    summary.live_objs,
                    summary.list_count,
                    summary.elapsed.as_secs_f64() * 1000.0,
                    &replay::hex32(&summary.state_hash)[..16],
                );
            }
            deferred_save_snapshot = None;
            if headless || max_ticks == Some(0) {
                vm.flush_savefiles_at_exit().map_err(|e| anyhow::anyhow!(e.msg))?;
                return finish_recording(recording, &vm);
            }
        }
    }

    if let Some(recorder) = recording {
        replay::install_recorder(recorder);
    }

    // --fast: no clients to serve, so ticks run back to back (tests).
    let fast = std::env::args().any(|a| a == "--fast");
    let fast_init_env = crate::settings::env_var("DMRUN_FAST_INIT").ok();
    let fast_init_max_env = crate::settings::env_var("DMRUN_FAST_INIT_MAX_SECS").ok();
    let has_pending_startup_maps = start_paused && vm.startup_maps.pending()?;
    let subsystems_initializing = world::mapping_mode::world_subsystems_initializing(&vm);
    let wait_for_start_paused_init = start_paused
        && (has_pending_startup_maps || awaiting_startup || subsystems_initializing);
    let fast_init_enabled = !headless
        && !fast
        && (wait_for_start_paused_init || !start_paused)
        && parse_fast_init_enabled(&args, fast_init_env.as_deref());
    let fast_init_max_duration = parse_fast_init_max_duration(fast_init_max_env.as_deref());
    let mut accounts = if headless || auth::get().is_some() { None } else {
        Some(accounts::Accounts::open(&dme_dir.join("data")).context("load account database")?)
    };
    let (tx, rx) = channel();
    let input = if headless { None } else { Some(InputQueue::receive(rx)?) };
    let status: net::ServerStatus = Default::default();
    let mut hub_heartbeat: Option<net::HubHeartbeatHandle> = None;
    if !headless && !shutdown::requested() {
        if let Some(port) = byond_topic_port.filter(|p| Some(*p) != byond_native_port) {
            net::spawn_byond_topic((bind_ip, port).into(), tx.clone())?;
            eprintln!("[net] BYOND world.Topic listening on port {port}");
        }
        *status.lock().unwrap() = vm.server_status().to_string();
        let client_dir = net::client_dir();
        let skin = skin_json
            .map(|s| s.to_string())
            .unwrap_or_else(|| serde_json::json!({ "windows": {}, "fonts": skin_fonts }).to_string());
        let next_conn = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1));
        if let Some(port) = byond_native_port {
            let world_name = vm.server_status()["name"].as_str().unwrap_or("").to_string();
            let args: Vec<_> = std::env::args_os().collect();
            let archive = args.iter().position(|a| a == "--byond-rsc")
                .map(|i| args.get(i + 1).map(PathBuf::from).context("--byond-rsc needs a file")).transpose()?;
            let required = archive.is_some();
            let archive = archive.unwrap_or_else(|| dme.with_extension("rsc"));
            let resources = byond_resources::Resources::load(&dme_dir, icons, &archive, required)?;
            let resources = resources.bind_vm_slots(vm.resource_refs.borrow().values_by_id().map(AsRef::as_ref));
            let resources = std::sync::Arc::new(resources);
            vm.ext.native_resources = Some(resources.clone());
            let (rx, ry) = vm.world_view_extent();
            let dimensions = [vm.maxx, vm.maxy, rx, ry].map(|v| v.clamp(0, i32::from(u16::MAX)) as u16);
            let [mx, my, rx, ry] = dimensions;
            let view = world::native_view::encode_view_resize(mx, my, rx, ry, 1);
            let world_hub = match vm.get_var(&value::Value::Ref(vm.world), "hub") {
                Ok(value::Value::Text(text)) => text.flat().to_string(),
                _ => String::new(),
            };
            let icon_size = match vm.get_var(&value::Value::Ref(vm.world), "icon_size") {
                Ok(value::Value::Num(n)) if n >= 1.0 => n.round().clamp(1.0, f32::from(u16::MAX)) as u16,
                _ => 32,
            };
            let tick_ms = (vm.tick_lag() * 100.0).round().clamp(1.0, u32::MAX as f32) as u32;
            let caps = vm.native_client_caps();
            byond_native::spawn((bind_ip, port).into(), tx.clone(), next_conn.clone(), world_name,
                std::sync::Arc::new(view), resources, skin_source, world_hub,
                byond_topic_port == Some(port), tick_ms, icon_size, caps)?;
            if byond_topic_port == Some(port) {
                eprintln!("[net] BYOND world.Topic shares native port {port}");
            }
            eprintln!("[net] BYOND native sessions on port {port}");
        }
        net::spawn_http((bind_ip, http_port).into(), client_dir, dme_dir.clone(), net::CacheFiles::World(vm.ext.rsc_cache.clone(), web_icons), skin, status.clone(), tx.clone(), next_conn.clone(), byond_topic_port.is_some(), asset_cdn, reload.as_ref().map(|r| r.admin.clone()))?;
        if ws_port != http_port { net::spawn_ws((bind_ip, ws_port).into(), tx.clone(), next_conn)?; }
        SERVING.store(true, std::sync::atomic::Ordering::Relaxed);
        metrics::global().set_up(true);
        round.mark(Startup::Listening, t0.elapsed());
        if awaiting_startup {
            eprintln!("[boot] waiting for gameplay readiness (signal={}, supervised={held_at_start})", game_ready.is_some());
        } else {
            net::probe().set_ready(0, 0, f64::from(vm.tick_lag()) * 100.0);
        }
        if !awaiting_startup && !hub_heartbeat_cfgs.is_empty() && !net::admission::verifying() {
            let cfgs = std::mem::take(&mut hub_heartbeat_cfgs);
            hub_heartbeat = Some(net::spawn_world_heartbeats(cfgs, status.clone()));
        }
        let host = if bind_ip.is_unspecified() { "localhost".to_owned() }
            else if bind_ip.is_ipv6() { format!("[{bind_ip}]") } else { bind_ip.to_string() };
        eprintln!("[net] open http://{host}:{http_port}/");
    }
    let mut ticks = 0u64;
    let mut loop_iters = 0u64;
    const START_PAUSED_INIT_MAX_DURATION: Duration = Duration::from_secs(90);
    let mut mapping = world::mapping_mode::MappingState::default();
    let mut pause_after_init = false;
    let mut pause_init_started_at: Option<Instant> = None;
    if start_paused {
        if wait_for_start_paused_init {
            pause_after_init = true;
            pause_init_started_at = Some(Instant::now());
            mapping.initializing = true;
            eprintln!("[mapping] waiting for world initialization before pausing (--start-paused)");
        } else {
            mapping.paused = true;
            eprintln!("[mapping] started paused (--start-paused)");
        }
    } else {
        mapping.initializing =
            vm.startup_maps.pending()? || awaiting_startup || subsystems_initializing;
    }

    let mut pending = HashMap::default();
    let mut conns: HashMap<u64, value::ObjId> = HashMap::default();
    let mut fast_init = FastInitBurst::new(
        fast_init_enabled,
        !conns.is_empty(),
        Instant::now(),
        fast_init_max_duration,
    );
    if fast_init.is_active() {
        vm.set_fast_init_tick_budget_scale(FAST_INIT_TICK_BUDGET_SCALE);
    }
    let mut normal_since = (!fast_init.is_active()).then(Instant::now);
    if normal_since.is_some() {
        round.mark(Startup::Normal, t0.elapsed());
    }
    let mut waiting_for_view = true;
    let mut tick_times = Vec::with_capacity(600);
    let mut overruns = 0u64;
    let mut stats_start = Instant::now();
    const STAGED_BIN_CHECK_INTERVAL: Duration = Duration::from_secs(10);
    let mut staged_bin_pending = if headless { false } else { staged_binary_pending() };
    let mut last_staged_bin_check = Instant::now();
    let mut idle_since: Option<Instant> = None;
    let mut idle_serial = 0;
    let mut drained = None;
    let trace_ticks = crate::settings::env_var_os("DMRUN_TRACE_TICKS").is_some();
    let trace_phases = crate::settings::env_var_os("DMRUN_TRACE_PHASES").is_some();
    let heap_stats = crate::settings::env_var_os("DMRUN_HEAP_STATS").is_some();
    while !shutdown::requested() {
        loop_iters += 1;
        let start = Instant::now();
        vm.tick_start = start;
        let prof_active = profiler::is_active();
        let reload_start = prof_active.then(Instant::now);
        if let Some(reload) = reload.as_mut() { reload.tick(&mut vm, &conns); }
        let reload_dur = reload_start.map_or(Duration::ZERO, |t| t.elapsed());
        let input_start = (!headless || prof_active).then(Instant::now);
        #[cfg(target_os = "linux")]
        let usage_start = trace_ticks.then(thread_usage).flatten();
        let tick_budget = Duration::from_secs_f32(vm.tick_lag() / 10.0);
        let (mut slice, oldest_input) = {
            let queue = input.as_ref().map(|queue| queue.lock().unwrap());
            let turns = queue.as_ref().map_or(0, |queue| queue.ready.len());
            let oldest = queue.filter(|_| trace_phases)
                .map_or(Duration::ZERO, |queue| queue.oldest_input(start));
            (InputSlice::new(start, tick_budget, conns.len(), turns), oldest)
        };
        while let Some(queue) = input.as_ref().filter(|_| !shutdown::requested()) {
            let Some(ev) = queue.lock().unwrap().pop(&mut slice, Instant::now()) else { break };
            match ev {
                net::NetEvent::Connect { conn, mut login, out } => {
                    let verified = out.auth_verified();
                    if accounts.is_some() && !verified { login.key = world::clean_key(&login.key); }
                    let ckey = world::ckey(&login.key);
                    if !verified && !accounts::valid_token(&login.token) {
                        let _ = out.send(serde_json::json!({"t":"denied","reason":"invalid_login"}).to_string());
                        let _ = out.send(net::CLOSE.to_owned());
                        continue;
                    }
                    // The server's own machine is trusted (it is tg's localhost admin anyway).
                    let local = login.address.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
                    if !verified && !local && (accounts.as_ref().and_then(|a| a.matches_existing(&ckey, &login.token)) == Some(false)
                        || auth::http_service().is_some_and(|a| a.owns_ckey(&ckey)))
                    {
                        let _ = out.send(serde_json::json!({"t":"denied","reason":"taken"}).to_string());
                        let _ = out.send(net::CLOSE.to_owned());
                        continue;
                    }
                    login.prepare_identity();
                    pending.insert(conn, (login, out, ckey, local));
                    vm.check_admission(conn, &pending[&conn].0, tx.clone());
                }
                net::NetEvent::CheckNativeLogin { conn, key, cid, peer, version, reply } => {
                    vm.check_native_login(conn, key, cid, peer, version, reply);
                }
                net::NetEvent::NativeReady { guest, out } => {
                    if let Some((conn, client, replaced)) = guest.enter(&mut vm, out.clone()) {
                        queue.lock().unwrap().register_native(conn, out);
                        if let Some(old) = replaced {
                            conns.retain(|_, c| *c != old);
                        }
                        if replay::is_recording() {
                            replay::record_native_connect(&vm, client);
                        }
                        conns.insert(conn, client);
                    }
                }
                net::NetEvent::Admission { conn, denial } => {
                    // A sleeping IsBanned can finish after the socket has closed.
                    let Some((login, out, ckey, local)) = pending.remove(&conn) else { continue };
                    if let Some(message) = denial {
                        let _ = out.send(serde_json::json!({"t":"denied","reason":"world_ban","message":message}).to_string());
                        let _ = out.send(net::CLOSE.to_owned());
                        continue;
                    }
                    if !out.auth_verified() {
                        if let Some(accounts) = accounts.as_mut().filter(|_| !ckey.is_empty()) {
                            match accounts.claim(&ckey, &login.token) {
                                Err(error) => {
                                    eprintln!("[accounts] cannot save {}: {error}", accounts.path().display());
                                    let _ = out.send(serde_json::json!({ "t": "denied", "reason": "storage" }).to_string());
                                    let _ = out.send(net::CLOSE.to_string());
                                    continue;
                                }
                                Ok(accounts::Claim::Taken) if local => {}
                                Ok(accounts::Claim::Taken) => {
                                    let _ = out.send(serde_json::json!({ "t": "denied", "reason": "taken" }).to_string());
                                    let _ = out.send(net::CLOSE.to_string());
                                    continue;
                                }
                                Ok(accounts::Claim::New(token)) => {
                                    let _ = out.send(serde_json::json!({ "t": "token", "key": login.key, "token": token }).to_string());
                                }
                                Ok(accounts::Claim::Known) => {}
                            }
                        }
                    }
                    if let Some(id) = reload.as_mut().and_then(|r| r.resume(&mut vm, &login, &out)) {
                        conns.retain(|_,c| *c != id);
                        conns.insert(conn,id);
                        continue;
                    }
                    // Logging in again (a page reload) replaces the old connection, as in BYOND.
                    if let Some(old) = vm.client_by_key(&login.key) {
                        if login.key.starts_with("Guest-") {
                            let _ = out.send(net::CLOSE.to_owned());
                            continue;
                        }
                        vm.send(old, serde_json::json!({ "t": "replaced" }));
                        vm.send_raw(old, net::CLOSE);
                        conns.retain(|_, c| *c != old);
                        if replay::is_recording() { replay::record_disconnect(&vm, old); }
                        vm.disconnect(old);
                    }
                    if replay::is_recording() { replay::record_connect(&vm, &login); }
                    let c = vm.connect(&login, out);
                    if let Some(reload) = reload.as_ref() { reload.sync_assets(&vm, c); }
                    conns.insert(conn, c);
                }
                net::NetEvent::Input { conn, text } => {
                    if let Some(c) = conns.get(&conn) {
                        vm.handle_input(*c, &text);
                    }
                }
                net::NetEvent::Disconnect { conn } => {
                    pending.remove(&conn);
                    if let Some(c) = conns.remove(&conn) {
                        if reload.as_ref().is_some_and(|r| r.held(c)) { vm.clear_move_trace(c); }
                        else {
                            if replay::is_recording() { replay::record_disconnect(&vm, c); }
                            vm.disconnect(c);
                        }
                    }
                }
                net::NetEvent::Topic { query, address, reply } => {
                    if replay::is_recording() { replay::record_world_topic(&vm, &query.query, &address); }
                    vm.world_topic(query, address, reply);
                }
                net::NetEvent::Mapping { cmd, reply } => {
                    let fp = if cmd.needs_fingerprint() {
                        *world_fingerprint.get_or_insert_with(|| {
                            replay::compute_world_fingerprint(&dme, ctx, tree, &defines, &maps)
                        })
                    } else {
                        world_fingerprint.unwrap_or([0u8; 32])
                    };
                    let mctx = world::mapping_mode::MappingContext {
                        dme_path: &dme,
                        dme_dir: &dme_dir,
                        maps: &maps,
                        defines: &defines,
                        world_fingerprint: fp,
                    };
                    let resp = world::mapping_mode::handle_mapping_cmd(
                        &mut vm,
                        &mut mapping,
                        &mut conns,
                        &mctx,
                        cmd,
                    );
                    let _ = reply.send(resp);
                }
            }
        }
        if shutdown::requested() {
            break;
        }
        if let Some(summary) = fast_init.on_clients_connected(Instant::now(), !conns.is_empty()) {
            vm.set_fast_init_tick_budget_scale(1.0);
            log_fast_init_complete(summary);
            normal_since = Some(start);
            round.mark(Startup::Normal, t0.elapsed());
        }
        let input_done = (!headless || trace_ticks || trace_phases).then(Instant::now);
        if prof_active {
            let input_dur = input_start.map_or(Duration::ZERO, |t| t.elapsed());
            profiler::set_pending_host_phases(reload_dur, input_dur);
        }
        let paused_idle = mapping.is_paused();
        let views = if paused_idle {
            vm.flush_views()
        } else {
            if mapping.step_budget > 0 {
                mapping.step_budget -= 1;
            }
            vm.tick()
        };
        let loading_maps = held_at_start && awaiting_startup && vm.startup_maps.pending()?;
        let tick_done = (!headless || trace_phases).then(Instant::now);
        vm.flush_extension_audit();
        if !paused_idle {
            ticks += 1;
        }
        let dm_needs_reboot = reload.as_ref().is_some_and(|r| r.needs_reboot_pending());
        if !headless && last_staged_bin_check.elapsed() >= STAGED_BIN_CHECK_INTERVAL {
            staged_bin_pending = staged_binary_pending();
            last_staged_bin_check = Instant::now();
        }
        if !headless && (if paused_idle { loop_iters % 20 == 1 } else { ticks % 10 == 1 }) {
            let mut status_val = vm.server_status();
            apply_pending_reboot_status(&mut status_val, staged_bin_pending, dm_needs_reboot);
            *status.lock().unwrap() = status_val.to_string();
        }
        let work_done = (!headless || trace_ticks || trace_phases).then(Instant::now);
        if trace_ticks {
            let end = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            let work = work_done.unwrap() - start;
            #[cfg(target_os = "linux")]
            if work >= tick_budget {
                if let Some((a, b)) = usage_start.zip(thread_usage()) {
                    let micros = |t: libc::timeval| t.tv_sec as i64 * 1_000_000 + t.tv_usec as i64;
                    eprintln!("[tick-resource] tick={} user_us={} system_us={} voluntary={} involuntary={} minor_faults={} major_faults={}",
                        ticks, micros(b.ru_utime) - micros(a.ru_utime), micros(b.ru_stime) - micros(a.ru_stime),
                        b.ru_nvcsw - a.ru_nvcsw, b.ru_nivcsw - a.ru_nivcsw, b.ru_minflt - a.ru_minflt, b.ru_majflt - a.ru_majflt);
                }
            }
            eprintln!("[tick-trace] end_us={} tick={} clients={} input_us={} work_us={}",
                end.as_micros(), ticks, conns.len(), (input_done.unwrap() - start).as_micros(), work.as_micros());
        }
        if let Some(tick_done) = tick_done.filter(|_| trace_phases) {
            let input_done = input_done.unwrap();
            let tick_work = tick_done - input_done;
            let views = views.min(tick_work);
            let timers = &vm.caches.timer_sample;
            eprintln!("[tick-phases] tick={} clients={} input_us={} tick_us={} views_us={} periodic_us={} oldest_input_ms={} input_events={} timers_pending={} timers_ready={} earliest_late_ds={} spawns_skipped={}",
                ticks, conns.len(), (input_done - start).as_micros(), (tick_work - views).as_micros(),
                views.as_micros(), (work_done.unwrap() - tick_done).as_micros(), oldest_input.as_millis(), slice.processed,
                vm.tasks.len() + vm.spawns.len(), timers.ready, timers.late_ds, timers.skipped);
        }
        if max_ticks.is_some_and(|m| ticks >= m) {
            if std::env::args().any(|a| a == "--dump-tasks") {
                vm.dump_parked();
            }
            if interp::native_stats_enabled() {
                vm.dump_native_stats();
            }
            if interp::proc_stats_enabled() {
                vm.dump_proc_stats();
            }
            if vm_code::vm_stats_enabled() {
                vm.dump_vm_stats();
            }
            let recorded = finish_recording(replay::take_recorder(), &vm);
            if let Some(snap_path) = deferred_save_snapshot.as_deref() {
                let summary = snapshot::save_snapshot(
                    &mut vm,
                    snap_path,
                    &dme.to_string_lossy(),
                    world_fingerprint.unwrap(),
                    defines.clone(),
                )?;
                eprintln!(
                    "[snapshot] saved {} ({} bytes from {} raw, {} objs, {} lists, {:.1} ms, hash={}..)",
                    summary.path.display(),
                    summary.bytes_written,
                    summary.uncompressed_bytes,
                    summary.live_objs,
                    summary.list_count,
                    summary.elapsed.as_secs_f64() * 1000.0,
                    &replay::hex32(&summary.state_hash)[..16],
                );
            }
            profiler::finish_env_session(&mut profile_out, &mut vm);
            vm.flush_savefiles_at_exit().map_err(|e| anyhow::anyhow!(e.msg))?;
            return recorded;
        }
        let mut fast_init_async_yield = false;
        if !headless {
            let now = work_done.unwrap();
            let tick_work = now - start;
            let phase = RoundPhase::at(normal_since.map(|t| start.saturating_duration_since(t)));
            if ticks == 1 {
                round.mark(Startup::FirstTick, now - t0);
            }
            // A server-side snapshot is not an acknowledgement of receipt.
            if waiting_for_view && vm.clients.values().any(|c| {
                c.last_snapshot.is_some() || c.native.as_ref().is_some_and(|v| v.has_view())
            }) {
                waiting_for_view = false;
                round.mark(Startup::FirstView, now - t0);
            }
            let vm_work = tick_done.unwrap() - input_done.unwrap();
            if !paused_idle {
                round.record(phase, RoundTick {
                    work: tick_work,
                    budget: tick_budget,
                    input: input_done.unwrap() - input_start.unwrap(),
                    vm: vm_work.saturating_sub(views),
                    views: views.min(vm_work),
                    max_input_wait: slice.max_input_wait,
                });
            }
            let continuing = vm.continuing_pass();
            let has_async_jobs = !vm.ext.jobs.is_empty();
            let keep_fast_init_for_subsystems = !held_at_start
                && pause_after_init
                && world::mapping_mode::world_subsystems_initializing(&vm);
            if !paused_idle {
                if let Some(summary) = fast_init.on_tick(
                    now,
                    tick_work,
                    continuing || keep_fast_init_for_subsystems,
                    !conns.is_empty(),
                    !vm.tasks.is_empty() || !vm.spawns.is_empty(),
                    has_async_jobs,
                ) {
                    vm.set_fast_init_tick_budget_scale(1.0);
                    log_fast_init_complete(summary);
                    normal_since = Some(now);
                    round.mark(Startup::Normal, now - t0);
                }
            }
            fast_init_async_yield = !paused_idle
                && fast_init.is_active()
                && has_async_jobs
                && !continuing
                && tick_work < FAST_INIT_IDLE_WORK_THRESHOLD;
            let busy = loading_maps || mapping.paused || !conns.is_empty() || !pending.is_empty() || !vm.clients.is_empty()
                || fast_init.is_active() || continuing || has_async_jobs;
            // Latch once at a tick boundary. A later controller restart or
            // stage change must never eject players or close an active round.
            if awaiting_startup && (!held_at_start || !busy) && !shutdown::requested()
                && game_ready.as_ref().is_none_or(|condition| condition.satisfied(&vm)) {
                awaiting_startup = false;
                net::admission::set_initializing(false);
                net::probe().set_ready(0, ticks, f64::from(vm.tick_lag()) * 100.0);
                eprintln!("[boot] gameplay ready after {:.2?} ({ticks} ticks)", t0.elapsed());
            }
            let queue_empty = || input.as_ref().is_none_or(|q| q.lock().unwrap().ready.is_empty());
            if let Some(channel) = &deployment {
                drained = channel.poll(ticks, busy, || {
                    queue_empty() && vm.flush_savefiles_at_exit().is_ok() && queue_empty()
                });
                if drained.is_some() {
                    break;
                }
            }
            if !awaiting_startup && !hub_heartbeat_cfgs.is_empty() && !net::admission::verifying() && !shutdown::requested() {
                let cfgs = std::mem::take(&mut hub_heartbeat_cfgs);
                hub_heartbeat = Some(net::spawn_world_heartbeats(cfgs, status.clone()));
            }
            if busy || awaiting_startup || auto_reboot_idle_secs == 0 || !(staged_bin_pending || dm_needs_reboot) {
                idle_since = None;
            } else {
                let (serial, idle, verifying) = net::admission::snapshot();
                if serial != idle_serial || !idle || verifying || !queue_empty() {
                    idle_since = None;
                    idle_serial = serial;
                }
                let since = *idle_since.get_or_insert_with(Instant::now);
                if idle && !verifying && !shutdown::requested()
                    && since.elapsed() >= Duration::from_secs(auto_reboot_idle_secs)
                {
                    if metrics::global().binary_savefile_warnings() > 0 {
                        idle_since = None;
                        eprintln!("[dmrun] idle reboot deferred: memory-only binary savefile changes");
                    } else if vm.flush_savefiles_at_exit().is_err() {
                        // An idle update is optional. Keep the pending writes alive
                        // and wait another full idle interval before retrying.
                        idle_since = Some(Instant::now());
                        eprintln!("[dmrun] idle reboot deferred: savefile flush failed");
                    } else if shutdown::requested() || !queue_empty() || !net::admission::close_if_idle(serial) {
                        idle_since = None;
                    } else {
                        // close_if_idle already fenced admission atomically.
                        net::probe().set_shutting_down();
                        eprintln!(
                            "[dmrun] idle server ({auto_reboot_idle_secs}s with 0 players) has pending update (staged_binary={staged_bin_pending}, hot_reload_needs_reboot={dm_needs_reboot}): rebooting cleanly"
                        );
                        reboot();
                    }
                }
            }
            let native_sessions = vm.clients.values().filter(|c| c.out.is_native()).count() as u64;
            if !paused_idle {
                metrics::global().record_tick(tick_work, tick_budget);
                tick_times.push(tick_work.as_secs_f64() * 1000.0);
                overruns += u64::from(tick_work > tick_budget);
            }
            metrics::global().set_sessions(vm.clients.len() as u64, native_sessions);
            net::probe().update_tick(vm.clients.len() as u64, ticks, f64::from(vm.tick_lag()) * 100.0);
            if !tick_times.is_empty() && stats_start.elapsed() >= Duration::from_secs(60) {
                tick_times.sort_unstable_by(|a, b| a.total_cmp(b));
                let n = tick_times.len();
                let mean = tick_times.iter().sum::<f64>() / n as f64;
                eprintln!("[tick] samples={n} clients={} mean_ms={mean:.2} p95_ms={:.2} max_ms={:.2} overruns={overruns}",
                    conns.len(), tick_times[(n - 1) * 95 / 100], tick_times[n - 1]);
                tick_times.clear();
                overruns = 0;
                if heap_stats {
                    perf_census::dump(&vm);
                }
                stats_start = Instant::now();
            }
        }
        let startup_maps_pending = vm.startup_maps.pending()?;
        let subsystems_still_init = world::mapping_mode::world_subsystems_initializing(&vm);
        let still_initializing = startup_maps_pending || awaiting_startup || subsystems_still_init;
        if pause_after_init {
            let timed_out = pause_init_started_at
                .is_some_and(|started| started.elapsed() >= START_PAUSED_INIT_MAX_DURATION);
            if !still_initializing || timed_out {
                pause_after_init = false;
                mapping.initializing = false;
                mapping.paused = true;
                mapping.step_budget = 0;
                if fast_init.is_active() {
                    let now = Instant::now();
                    let reason = if timed_out {
                        FastInitExitReason::Timeout
                    } else {
                        FastInitExitReason::Idle
                    };
                    let summary = fast_init.finish(now, reason);
                    vm.set_fast_init_tick_budget_scale(1.0);
                    log_fast_init_complete(summary);
                    normal_since = Some(now);
                    round.mark(Startup::Normal, t0.elapsed());
                }
                if timed_out {
                    eprintln!(
                        "[mapping] world initialization safety cap ({}s) reached; entering paused mode (--start-paused)",
                        START_PAUSED_INIT_MAX_DURATION.as_secs()
                    );
                } else {
                    eprintln!("[mapping] world initialization finished; entering paused mode (--start-paused)");
                }
            } else {
                mapping.initializing = true;
            }
        } else {
            mapping.initializing = still_initializing;
        }
        let now_paused_idle = paused_idle || mapping.is_paused();
        if (fast || fast_init.is_active()) && conns.is_empty() && !now_paused_idle {
            if !fast && fast_init_async_yield {
                shutdown::sleep_until(start + FAST_INIT_ASYNC_POLL_SLEEP);
            }
            continue;
        }
        // One tick every world.tick_lag (tg runs at 20 fps: 50 ms).
        // When paused in mapping mode, poll faster for low-latency live edits and VV.
        let tick = if now_paused_idle {
            Duration::from_millis(16)
        } else {
            Duration::from_secs_f32(vm.tick_lag() / 10.0)
        };
        shutdown::sleep_until(start + tick);
    }

    net::probe().set_shutting_down();
    if let Some(mut hb) = hub_heartbeat.take() {
        hb.shutdown();
    }
    SERVING.store(false, std::sync::atomic::Ordering::Relaxed);
    metrics::global().set_up(false);
    let recorded = finish_recording(replay::take_recorder(), &vm);
    profiler::finish_env_session(&mut profile_out, &mut vm);
    net::admission::stop();
    if let Some(plan) = drained {
        eprintln!("[dmrun] stopping drained world for plan {plan}");
    } else {
        eprintln!("[dmrun] stopping world after shutdown signal");
    }
    for client in conns.into_values() {
        vm.disconnect(client);
    }
    vm.finish_world();
    vm.flush_extension_audit();
    vm.flush_savefiles_at_exit().map_err(|e| anyhow::anyhow!(e.msg))?;
    net::admission::drain(Duration::from_secs(1));
    recorded.context("save replay on shutdown")?;
    if drained.is_some() && !shutdown::requested() && metrics::global().binary_savefile_warnings() == 0 {
        // Only a successful final flush and teardown permit activation.
        DRAINED.store(true, std::sync::atomic::Ordering::Release);
    }
    Ok(())
}

static START_EXE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
static DRAINED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Canonical path of the binary that booted this process (for staged-upgrade detection).
static BOOT_EXE_CANONICAL: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
/// The working directory dmrun started in (run() changes to the game's directory).
static START_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
/// The world being run (startup(null) runs it again).
pub static START_DME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
/// Set when serving players: world.Reboot() then restarts the process.
static SERVING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// When this process started (unix seconds): clients notice a restarted server by it.
pub static BOOT_TIME: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
/// `--trusted`: like DreamDaemon's -trusted, the game may run shell() and startup().
pub fn trusted() -> bool {
    if let Some(v) = TRUSTED_OVERRIDE.with(|c| c.get()) {
        return v;
    }
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::args().any(|a| a == "--trusted" || a == "-trusted"))
}

#[cfg(windows)]
mod reboot_windows;

fn resolve_reboot_exe(
    argv0: Option<&std::ffi::OsStr>,
    start_dir: Option<&Path>,
    env_override: Option<&std::ffi::OsStr>,
    current_exe: Option<PathBuf>,
) -> Option<PathBuf> {
    let resolve_existing = |raw: &std::ffi::OsStr| -> Option<PathBuf> {
        if raw.is_empty() {
            return None;
        }
        let path = PathBuf::from(raw);
        let candidate = if path.is_absolute() {
            path
        } else if let Some(dir) = start_dir {
            dir.join(path)
        } else {
            path
        };
        candidate.exists().then_some(candidate)
    };

    if let Some(override_path) = env_override.and_then(resolve_existing) {
        return Some(override_path);
    }

    if let Some(raw) = argv0.filter(|s| !s.is_empty()) {
        if raw.to_string_lossy().contains(['/', '\\']) {
            if let Some(resolved) = resolve_existing(raw) {
                return Some(resolved);
            }
        }
    }

    current_exe.or_else(|| argv0.filter(|s| !s.is_empty()).map(PathBuf::from))
}

fn staged_binary_pending_for(boot_canonical: Option<&Path>, reboot_exe: Option<&Path>) -> bool {
    let (Some(boot), Some(target)) = (boot_canonical, reboot_exe) else {
        return false;
    };
    let Ok(new_canonical) = std::fs::canonicalize(target) else {
        return false;
    };
    new_canonical != boot
}

/// Returns `true` when the reboot target currently resolves to a different
/// canonical executable on disk than the one that started this process.
pub fn staged_binary_pending() -> bool {
    #[cfg(target_os = "linux")]
    if rollout::managed() {
        return false;
    }
    let env_override = std::env::var_os("DMRUN_REBOOT_EXE");
    let target = resolve_reboot_exe(
        None,
        START_DIR.get().map(PathBuf::as_path),
        env_override.as_deref(),
        START_EXE.get().cloned(),
    );
    staged_binary_pending_for(
        BOOT_EXE_CANONICAL.get().map(PathBuf::as_path),
        target.as_deref(),
    )
}

fn restart_target(dir: &Path) -> anyhow::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    if rollout::managed() {
        // exec opens the kernel's reference to this image. A check of the
        // release pathname followed by exec(path) would still race a rename.
        return Ok(PathBuf::from("/proc/self/exe"));
    }
    // Allow standalone operators to override the reboot target via DMRUN_REBOOT_EXE;
    // otherwise use the symlink-preserving startup path captured in START_EXE
    // (after an atomic Unix upgrade, current_exe() points to the old release).
    let env_override = std::env::var_os("DMRUN_REBOOT_EXE");
    resolve_reboot_exe(
        None,
        Some(dir),
        env_override.as_deref(),
        START_EXE.get().cloned(),
    )
    .or_else(|| std::env::args_os().next().map(PathBuf::from))
    .context("missing executable for world restart")
}

fn restart_process() -> anyhow::Result<()> {
    let dir = START_DIR.get().context("initial working directory unavailable for world restart")?;
    let exe = restart_target(dir)?;
    if let (Some(old), Some(new)) = (BOOT_EXE_CANONICAL.get(), std::fs::canonicalize(&exe).ok()) {
        if old != &new {
            eprintln!(
                "[dmrun] world.Reboot(): switching binary {} -> {}",
                old.display(),
                new.display()
            );
        }
    }
    let mut command = std::process::Command::new(exe);
    command.args(std::env::args_os().skip(1)).current_dir(dir);
    if !net::admission::verifying() {
        command.env_remove("DMRUN_DEPLOY_HOLD");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(command.exec().into())
    }
    #[cfg(windows)]
    {
        reboot_windows::spawn(command)
    }
}

/// After successful persistence, stop new arrivals before notifying existing
/// clients or waiting for Hub shutdown. Keep the hold bit intact across exec.
pub(crate) fn begin_reboot() {
    if SERVING.load(std::sync::atomic::Ordering::Relaxed) {
        net::admission::stop();
        net::probe().set_shutting_down();
    }
}

/// Restart a serving world after notifying its clients. Headless worlds exit.
pub fn reboot() -> ! {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    if SERVING.load(std::sync::atomic::Ordering::Relaxed) {
        // Let the connection threads deliver the reboot notice.
        shutdown::sleep_until(Instant::now() + Duration::from_millis(500));
        if shutdown::requested() {
            std::process::exit(0);
        }
        eprintln!("[dmrun] world.Reboot(): restarting");
        #[cfg(windows)]
        if rollout::studio_logs() {
            use dmrun_core::deployment::{REBOOT_CHANNEL, REBOOT_PROTOCOL, REBOOT_REQUESTED};
            if std::env::var(REBOOT_CHANNEL).as_deref() == Ok(REBOOT_PROTOCOL) {
                // A held candidate that exits before verification is rejected.
                // Only Studio can continue an accepted generation.
                std::process::exit(REBOOT_REQUESTED);
            }
        }
        if let Err(err) = restart_process() {
            eprintln!("[dmrun] restart failed: {err:#}");
            std::process::exit(1);
        }
    }
    exit_world(0, None)
}

pub fn cli_main() -> anyhow::Result<()> {
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "atelier-preview") {
        anyhow::ensure!(std::env::args_os().count() == 2, "atelier-preview accepts only stdin");
        return atelier_preview::run();
    }
    #[cfg(windows)]
    reboot_windows::wait_for_previous_process()?;
    let start_dir = std::env::current_dir().ok();
    if let Some(dir) = start_dir.as_ref() {
        let _ = START_DIR.set(dir.clone());
    }
    let argv0 = std::env::args_os().next();
    let env_override = std::env::var_os("DMRUN_REBOOT_EXE");
    if let Some(path) = resolve_reboot_exe(
        argv0.as_deref(),
        start_dir.as_deref(),
        env_override.as_deref(),
        std::env::current_exe().ok(),
    ) {
        let boot_canonical = std::fs::canonicalize(&path)
            .or_else(|_| std::env::current_exe().and_then(std::fs::canonicalize))
            .ok();
        let _ = START_EXE.set(path);
        if let Some(canonical) = boot_canonical {
            let _ = BOOT_EXE_CANONICAL.set(canonical);
        }
    } else if let Ok(canonical) = std::env::current_exe().and_then(std::fs::canonicalize) {
        let _ = BOOT_EXE_CANONICAL.set(canonical);
    }
    let boot_time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|time| time.as_millis() as u64)
        .unwrap_or(0);
    let _ = BOOT_TIME.set(boot_time);
    metrics::init_boot(boot_time);
    let args: Vec<String> = std::env::args().collect();
    #[cfg(feature = "view-quic")]
    if args.get(1).is_some_and(|arg| arg == "view-quic-proxy") { return net::view_rescue_quic::proxy(); }
    let flag = |name: &str, default: u16| -> u16 {
        args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(default)
    };
    match (args.get(1).map(String::as_str), args.get(2)) {
        (Some("init"), _) => {
            let cwd = std::env::current_dir()?;
            let (created, detected_dme) = init_config_file(&args[2..], &cwd)?;
            match detected_dme {
                Some(dme) => println!(
                    "Created {} (detected {}). Run `dmrun run` to start your server.",
                    created.display(),
                    dme
                ),
                None => println!(
                    "Created {}. Edit `[server].dme` and run `dmrun run` to start your server.",
                    created.display()
                ),
            }
            Ok(())
        }
        (Some("deployment-protocol"), _) => {
            #[cfg(windows)]
            if args.get(2).is_some_and(|v| v == "--studio-reboot") {
                println!("{}", dmrun_core::deployment::REBOOT_PROTOCOL);
                return Ok(());
            }
            println!("{}", dmrun_core::deployment::PROTOCOL);
            Ok(())
        }
        (Some("atelier-index"), _) => atelier_index::run(&args),
        (Some("prewarm"), _) => {
            let cwd = std::env::current_dir()?;
            prewarm(resolve_run_settings(&args, &cwd, |k| crate::settings::env_var(k).ok())?)
        }
        (Some("run"), _) => {
            if let Some(inspect_path) = parse_cli_flag_str(&args, "--replay-inspect")? {
                println!("{}", replay::inspect_file_json(Path::new(&inspect_path))?);
                return Ok(());
            }
            if let Some(inspect_path) = parse_cli_flag_str(&args, "--snapshot-inspect")? {
                println!("{}", snapshot::inspect_file_json(Path::new(&inspect_path))?);
                return Ok(());
            }
            let cwd = std::env::current_dir()?;
            let settings = resolve_run_settings(&args, &cwd, |k| crate::settings::env_var(k).ok())?;
            run(settings)?;
            if DRAINED.load(std::sync::atomic::Ordering::Acquire) {
                std::process::exit(dmrun_core::deployment::DRAINED);
            }
            Ok(())
        }
        (Some("bridge"), Some(upstream)) => {
            let arg_value = |key| args.iter().position(|a| a == key).and_then(|i| args.get(i + 1));
            let has_flag = |key| args.iter().any(|a| a == key);
            let auth = match (arg_value("--auth"), arg_value("--auth-profiles"), has_flag("--guest"), has_flag("--named")) {
                (Some(path), None, false, false) => bridge::AuthMode::Single(PathBuf::from(path)),
                (None, Some(path), false, false) => bridge::AuthMode::Profiles(PathBuf::from(path)),
                (None, None, true, false) => bridge::AuthMode::Guest,
                (None, None, false, true) => bridge::AuthMode::Named,
                _ => anyhow::bail!("choose one of --auth <credential>, --auth-profiles <manifest.json>, --guest, or --named"),
            };
            bridge::run(bridge::BridgeConfig {
                upstream: upstream.clone(),
                preload_rsc: arg_value("--preload-rsc").map(|url| bridge::parse_preload_url(url)).transpose()?,
                bind: arg_value("--bind").map(|s| s.as_str()).unwrap_or("127.0.0.1").parse()?,
                auth,
                http_port: flag("--http", 8380),
                ws_port: flag("--ws", flag("--http", 8380)),
            })
        }
        (Some("sync"), _) => {
            let token = crate::settings::env_var("DMRUN_SYNC_TOKEN").unwrap_or_default();
            sync::run(flag("--http", 8392), token)
        }
        (Some("studio" | "control"), _) => {
            let arg_value = |key: &str| args.iter().position(|a| a == key).and_then(|i| args.get(i + 1)).cloned();
            let has_flag = |key: &str| args.iter().any(|a| a == key);
            let bind = arg_value("--bind").unwrap_or_else(|| "127.0.0.1".into()).parse()?;
            let http_port = arg_value("--port")
                .or_else(|| arg_value("--http"))
                .and_then(|v| v.parse::<u16>().ok())
                .unwrap_or(8400);
            let workspace_root = PathBuf::from(arg_value("--workspace").unwrap_or_else(|| ".".into()));
            let data_dir = PathBuf::from(arg_value("--data").unwrap_or_else(|| "data/dmrun-studio".into()));
            let web_dir = PathBuf::from(arg_value("--web").unwrap_or_else(|| "studio/dist".into()));
            let token = arg_value("--token").or_else(|| {
                crate::settings::env_var("DMRUN_STUDIO_TOKEN")
                    .ok()
                    .filter(|s| !s.is_empty())
            });
            let no_auth = has_flag("--no-auth");
            dmrun_studio::run(dmrun_studio::StudioConfig {
                bind,
                http_port,
                data_dir,
                workspace_root,
                web_dir,
                token,
                no_auth,
                dmrun_bin: std::env::current_exe().ok(),
                atelier_handler: None,
            })
        }
        (Some("hub"), _) => {
            let arg_value = |key| args.iter().position(|a| a == key).and_then(|i| args.get(i + 1)).cloned();
            let bind = arg_value("--bind").unwrap_or_else(|| "127.0.0.1".into()).parse()?;
            let http_port = flag("--http", 8385);
            let data_dir = PathBuf::from(arg_value("--data").unwrap_or_else(|| "data/hub".into()));
            let web_dir = PathBuf::from(arg_value("--web").unwrap_or_else(|| "hub/web".into()));
            let servers_file = PathBuf::from(arg_value("--servers").unwrap_or_else(|| "hub/servers.json".into()));
            let byond_url = arg_value("--byond-url").unwrap_or_else(|| "byond://auth.dmrun.org:8382".into());
            let byond_port = args.iter().position(|a| a == "--byond-port")
                .and_then(|i| args.get(i + 1))
                .and_then(|v| v.parse::<u16>().ok())
                .or(Some(8382));
            hub::run(hub::HubConfig { bind, http_port, data_dir, web_dir, servers_file, byond_url, byond_port })
        }
        (Some("--replay-inspect" | "replay-inspect"), Some(path)) => {
            println!("{}", replay::inspect_file_json(Path::new(path))?);
            Ok(())
        }
        (Some("--snapshot-inspect" | "snapshot-inspect"), Some(path)) => {
            println!("{}", snapshot::inspect_file_json(Path::new(path))?);
            Ok(())
        }
        (Some("batch-diff"), _) => batch_diff::cli(&args[2..]),
        (Some("coverage"), Some(dme)) => coverage::run(Path::new(dme)),
        (Some("typeinfo"), Some(dme)) => {
            let (ctx, tree, _) = load(Path::new(dme), true, None)?;
            let mut vm = interp::Vm::new(ctx, tree, PathBuf::from("."), HashMap::default());
            for path in &args[3..] {
                let Some(t) = vm.find_type(path) else { eprintln!("{path}: no such type"); continue };
                let (dynamic, shared) = vm.type_layout(t);
                println!("{path}: {shared} shared defaults, {} per-instance initializers: {}", dynamic.len(), dynamic.join(", "));
            }
            Ok(())
        }
        _ => {
            eprintln!("DMRun\nusage: dmrun init [path] [--force]\n       dmrun atelier-index file.dme [--config <dmrun.toml>] [--lenient] [-D <define>]\n       dmrun prewarm [file.dme] [--config <dmrun.toml>] [--lenient] [-D <define>]\n       dmrun run [file.dme] [--config <dmrun.toml>] [--http 8380] [--ws <legacy-port>] [--byond-topic <port>] [--byond-native <port>] [--byond-rsc <file>] [--allow-parse-errors] [--no-cache] [--fast-init|--no-fast-init] [--hot-reload|--watch] [--hot-reload-interval MS] [--auto-reboot-idle SECS] [--behind-proxy] [--auth-mode legacy|email|email-verify|pubkey] [--asset-cdn-url <https-url>] [--hub [url|auto]]... [--hub-token <secret>] [--hub-token-file <path>] [--server-id <id>] [--server-name <name>] [--public-url <url>] [--web-url <url>] [--max-players N] [--max-conns-per-ip N] [--prune-icons-days DAYS] [--record-replay <file.dmreplay>] [--replay <file.dmreplay> [--replay-verify]] [--save-snapshot <file.dmsnap>] [--load-snapshot <file.dmsnap> [--allow-snapshot-fallback]] [--map <file.dmm>]... [--start-paused]\n       dmrun --replay-inspect <file.dmreplay>\n       dmrun --snapshot-inspect <file.dmsnap>\n       dmrun batch-diff [--dir tests/diff] [--manifest <file>] [--vm both|on|off] [--gc-verify] [--jobs N] [--ticks 5000] [--json] [--quiet] [names...]\n       dmrun bridge <byond://host:port> (--auth <file> | --auth-profiles <manifest> | --guest | --named) [--bind <ip>] [--http 8380] [--ws <port>] [--preload-rsc <url>]\n       dmrun sync [--http 8392]  (requires DMRUN_SYNC_TOKEN)\n       dmrun studio [--bind 127.0.0.1] [--port 8400] [--workspace .] [--data data/dmrun-studio] [--web studio/dist] [--token <secret>|--no-auth]\n       dmrun hub [--bind 127.0.0.1] [--http 8385] [--data <dir>] [--web <dir>] [--servers <json>] [--byond-url <byond://host:port>]\n       dmrun coverage <file.dme>");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod main_tests {
    use super::*;
    use net::{Login, NetEvent, WsOut};

    const TICK: Duration = Duration::from_millis(50);
    const CLIENTS: usize = 100;

    fn connected_queue(now: Instant) -> InputQueue {
        let mut queue = InputQueue::default();
        for conn in 0..CLIENTS as u64 {
            queue.push(now, NetEvent::Connect {
                conn,
                login: Login {
                    key: format!("Player{conn}"),
                    locale: "en".into(),
                    token: String::new(),
                    cid: String::new(),
                    address: "127.0.0.1".into(),
                    view_delta: true,
                },
                out: WsOut::from_channel(channel().0),
            });
        }
        let mut slice = InputSlice::new(now, TICK, 0, queue.ready.len());
        for conn in 0..CLIENTS as u64 {
            assert!(matches!(queue.pop(&mut slice, now), Some(NetEvent::Connect { conn: id, .. }) if id == conn));
        }
        assert!(queue.pop(&mut slice, now).is_none());
        queue
    }

    #[test]
    fn sustained_movement_for_100_clients_drains_on_the_next_tick() {
        // Model 20 fps, synchronized 4 Hz input and 250 us of VM work per
        // message. Use a simulated clock so host scheduling cannot flake.
        let origin = Instant::now();
        let mut queue = connected_queue(origin);
        let mut delivered = [0; CLIENTS];
        for tick in 0..320 {
            let now = origin + TICK * (tick + 1);
            if tick % 5 == 0 {
                for conn in 0..CLIENTS as u64 {
                    let text = serde_json::json!({"t":"move", "dir":4, "seq":tick / 5}).to_string();
                    queue.push(now - TICK + Duration::from_millis(1), NetEvent::Input { conn, text });
                }
            }
            let mut slice = InputSlice::new(now, TICK, CLIENTS, queue.ready.len());
            let oldest = queue.oldest_input(now);
            assert!(oldest < Duration::from_millis(100));
            assert_eq!(oldest, if tick % 5 == 0 { Duration::from_millis(49) } else { Duration::ZERO });
            let mut dispatch = now;
            while let Some(NetEvent::Input { conn, text }) = queue.pop(&mut slice, dispatch) {
                let seq = serde_json::from_str::<serde_json::Value>(&text).unwrap()["seq"].as_u64().unwrap();
                assert_eq!(seq, delivered[conn as usize]);
                assert!(oldest + (dispatch - now) < Duration::from_millis(100));
                delivered[conn as usize] += 1;
                dispatch += Duration::from_micros(250);
            }
            assert!(queue.ready.is_empty(), "pending input after tick {tick}");
        }
        assert_eq!(delivered, [64; CLIENTS]);
    }

    #[test]
    fn motion_flood_preserves_fifo_and_other_clients_get_a_turn() {
        let now = Instant::now();
        let mut queue = connected_queue(now);
        let (send, close) = channel();
        queue.lanes.get_mut(&Some(0)).unwrap().out = Some(WsOut::from_channel(send));
        let push = |queue: &mut InputQueue, conn, text: &str| {
            queue.push(now, NetEvent::Input { conn, text: text.to_owned() });
        };
        for _ in 0..1000 {
            push(&mut queue, 0, r#"{"t":"mouse_move","ix":1}"#);
        }
        push(&mut queue, 0, r#"{"t":"mouse_move","ix":2}"#);
        for _ in 1..MAX_PENDING_INPUTS {
            push(&mut queue, 0, r#"{"t":"move","dir":4}"#);
        }
        push(&mut queue, 0, r#"{"t":"move","dir":4}"#);
        assert_eq!(close.try_recv().unwrap(), net::CLOSE);
        push(&mut queue, 1, r#"{"t":"winget_reply","id":3}"#);
        push(&mut queue, 1, r#"{"t":"cmd","verb":"north"}"#);
        push(&mut queue, 1, r#"{"t":"click","id":4}"#);
        queue.push(now, NetEvent::Disconnect { conn: 0 });
        let mut slice = InputSlice::new(now, TICK, CLIENTS, queue.ready.len());
        let mut pop = || match queue.pop(&mut slice, now).unwrap() {
            NetEvent::Input { conn, text } => (conn, text),
            _ => panic!("expected input"),
        };
        assert_eq!(pop(), (0, r#"{"t":"mouse_move","ix":2}"#.into()));
        assert_eq!(pop(), (1, r#"{"t":"winget_reply","id":3}"#.into()));
        assert_eq!(pop(), (0, r#"{"t":"move","dir":4}"#.into()));
        assert_eq!(pop(), (1, r#"{"t":"cmd","verb":"north"}"#.into()));
        assert_eq!(pop(), (0, r#"{"t":"move","dir":4}"#.into()));
        assert_eq!(pop(), (1, r#"{"t":"click","id":4}"#.into()));
        assert!(queue.pop(&mut slice, now + TICK).is_none());
    }

    #[test]
    fn fast_init_exits_on_idle_after_heavy_work_and_respects_continuing_pass() {
        let t0 = Instant::now();
        let mut burst = FastInitBurst::new(true, false, t0, Duration::from_secs(120));
        assert!(burst.is_active());

        // Simulate initial Master.Initialize(10) sleep: 20 lightweight ticks while
        // scheduled tasks are waiting must NOT prematurely exit fast-init.
        for i in 1..=25 {
            assert_eq!(
                burst.on_tick(t0 + Duration::from_millis(i), Duration::from_micros(500), false, false, true, false),
                None,
                "should stay active during startup delay on tick {i}"
            );
        }

        // Heavy initialization ticks reset the idle counter and mark heavy work seen.
        for i in 26..=30 {
            assert_eq!(
                burst.on_tick(t0 + Duration::from_millis(i * 10), Duration::from_millis(40), false, false, true, false),
                None
            );
        }

        // 19 lightweight ticks followed by an async background job tick or a
        // continuing_pass tick must reset the idle streak.
        for i in 1..=19 {
            assert_eq!(
                burst.on_tick(t0 + Duration::from_secs(1) + Duration::from_millis(i), Duration::from_millis(1), false, false, true, false),
                None
            );
        }
        assert_eq!(
            burst.on_tick(t0 + Duration::from_secs(2), Duration::from_micros(50), false, false, true, true),
            None
        );
        for i in 1..=19 {
            assert_eq!(
                burst.on_tick(t0 + Duration::from_secs(2) + Duration::from_millis(i), Duration::from_millis(1), false, false, true, false),
                None
            );
        }
        assert_eq!(
            burst.on_tick(t0 + Duration::from_secs(3), Duration::from_millis(1), true, false, true, false),
            None
        );

        // Now 20 consecutive lightweight non-continuing ticks settle into idle lobby.
        let mut summary = None;
        for i in 1..=20 {
            let res = burst.on_tick(
                t0 + Duration::from_secs(4) + Duration::from_millis(i),
                Duration::from_millis(1),
                false,
                false,
                true,
                false,
            );
            if i < 20 {
                assert_eq!(res, None);
            } else {
                summary = res;
            }
        }
        let summary = summary.expect("expected idle exit on 20th consecutive light tick");
        assert_eq!(summary.reason, FastInitExitReason::Idle);
        assert_eq!(summary.ticks, 90);
        assert!(!burst.is_active());
        assert_eq!(burst.on_tick(t0 + Duration::from_secs(5), Duration::from_millis(1), false, false, false, false), None);
    }

    #[test]
    fn fast_init_exits_immediately_on_player_join() {
        let t0 = Instant::now();
        let mut burst = FastInitBurst::new(true, false, t0, Duration::from_secs(120));
        assert!(burst.is_active());
        assert_eq!(
            burst.on_tick(t0 + Duration::from_millis(50), Duration::from_millis(20), false, false, true, false),
            None
        );
        let summary = burst
            .on_clients_connected(t0 + Duration::from_millis(75), true)
            .expect("expected immediate player_joined exit");
        assert_eq!(summary.reason, FastInitExitReason::PlayerJoined);
        assert_eq!(summary.ticks, 1);
        assert_eq!(summary.elapsed, Duration::from_millis(75));
        assert!(!burst.is_active());
    }

    #[test]
    fn fast_init_exits_on_timeout_cap() {
        let t0 = Instant::now();
        let mut burst = FastInitBurst::new(true, false, t0, Duration::from_secs(10));
        assert_eq!(
            burst.on_tick(t0 + Duration::from_secs(9), Duration::from_millis(50), false, false, true, false),
            None
        );
        let summary = burst
            .on_tick(t0 + Duration::from_secs(10), Duration::from_millis(50), false, false, true, false)
            .expect("expected timeout exit at wall-clock cap");
        assert_eq!(summary.reason, FastInitExitReason::Timeout);
        assert_eq!(summary.ticks, 2);
        assert!(!burst.is_active());
    }

    #[test]
    fn fast_init_disabled_mode_and_flag_parsing() {
        let t0 = Instant::now();
        let mut disabled = FastInitBurst::new(false, false, t0, Duration::from_secs(120));
        assert!(!disabled.is_active());
        assert_eq!(disabled.on_clients_connected(t0, true), None);
        assert_eq!(disabled.on_tick(t0, Duration::from_millis(1), false, false, false, false), None);

        let args = |xs: &[&str]| xs.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        assert!(parse_fast_init_enabled(&args(&["dmrun", "run", "w.dme"]), None));
        assert!(!parse_fast_init_enabled(&args(&["dmrun", "run", "w.dme", "--no-fast-init"]), None));
        assert!(parse_fast_init_enabled(&args(&["dmrun", "run", "w.dme", "--fast-init"]), Some("0")));
        assert!(!parse_fast_init_enabled(&args(&["dmrun", "run", "w.dme"]), Some("0")));
        assert!(!parse_fast_init_enabled(&args(&["dmrun", "run", "w.dme"]), Some("off")));
        assert!(!parse_fast_init_enabled(&args(&["dmrun", "run", "w.dme"]), Some("OFF")));
        assert!(parse_fast_init_enabled(&args(&["dmrun", "run", "w.dme", "--no-fast-init", "--fast-init"]), None));
        assert!(!parse_fast_init_enabled(&args(&["dmrun", "run", "w.dme", "--fast-init", "--no-fast-init"]), None));

        assert_eq!(parse_fast_init_max_duration(None), Duration::from_secs(120));
        assert_eq!(parse_fast_init_max_duration(Some("45")), Duration::from_secs(45));
        assert_eq!(parse_fast_init_max_duration(Some("0")), Duration::from_secs(120));
        assert_eq!(parse_fast_init_max_duration(Some("invalid")), Duration::from_secs(120));
    }

    #[test]
    fn fast_init_tick_budget_scale_scales_world_tick_usage_without_altering_time() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("scale.dme");
        std::fs::write(&dme, "/world\n    fps = 20\n").unwrap();
        let (ctx, tree, _) = load(&dme, false, None).unwrap();
        let mut vm = interp::Vm::new(ctx, tree, dir.path().into(), HashMap::default());
        vm.boot(&[]).unwrap();
        let world = value::Value::Ref(vm.world);

        vm.tick_start = Instant::now() - Duration::from_millis(40);
        let normal = vm.get_var(&world, "tick_usage").unwrap().as_num().unwrap();
        vm.set_fast_init_tick_budget_scale(4.0);
        vm.tick_start = Instant::now() - Duration::from_millis(40);
        let scaled = vm.get_var(&world, "tick_usage").unwrap().as_num().unwrap();
        assert!(normal > 60.0 && normal < 120.0, "unexpected normal tick_usage={normal}");
        assert!(scaled > 10.0 && scaled < 35.0, "unexpected scaled tick_usage={scaled}");
        assert!(scaled * 3.0 < normal, "expected ~4x lower tick_usage: normal={normal} scaled={scaled}");

        let t_before = vm.time;
        vm.tick();
        assert!((vm.time - (t_before + vm.tick_lag())).abs() < 1e-5);
        vm.set_fast_init_tick_budget_scale(1.0);
        assert_eq!(vm.fast_init_tick_budget_scale(), 1.0);
    }

    #[test]
    fn toml_config_discovery_bare_run_and_precedence() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path().join("cwd");
        let game = dir.path().join("game");
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("world.dme"), "").unwrap();

        // 1. Bare `dmrun run` discovers ./config.toml when ./dmrun.toml is absent.
        std::fs::write(
            cwd.join("config.toml"),
            r#"
[server]
dme = "../game/world.dme"
http = 9001
ws = 9002
byond_native = 9003
byond_topic = 9004
lenient = true
defines = ["TOML_DEF=1"]
id = "toml-srv"
name = "TOML Station"
public_url = "https://toml.example.org/"
tagline = "From config.toml"
banner_url = "https://toml.example.org/banner.png"
codebase = "tg"
language = "zh-Hans"
tags = ["MRP", "CN"]
max_players = 64

[hub]
enabled = true
url = "https://dmrun.org"
token_file = "data/custom-token.json"
heartbeat_secs = 30

[sso]
provider_id = "station-sso"
label = "空间站登录"
label_en = "Station SSO"
url = "http://127.0.0.1:8791/feedback/api/auth/me"
secret = "sso-secret"
"#,
        )
        .unwrap();

        let bare_args: Vec<String> = vec!["dmrun".into(), "run".into()];
        let resolved = resolve_run_settings(&bare_args, &cwd, |_| None).unwrap();
        assert_eq!(resolved.dme, cwd.join("../game/world.dme"));
        assert_eq!(resolved.http_port, 9001);
        assert_eq!(resolved.ws_port, 9002);
        assert_eq!(resolved.byond_native_port, Some(9003));
        assert_eq!(resolved.byond_topic_port, Some(9004));
        assert!(resolved.lenient);
        assert_eq!(resolved.extra_defines, vec!["TOML_DEF=1"]);
        assert_eq!(resolved.max_players, Some(64));
        assert_eq!(resolved.toml.config.sso.provider_id.as_deref(), Some("station-sso"));
        assert_eq!(resolved.toml.config.hub.heartbeat_secs, Some(30));

        // 2. Environment overrides TOML, and CLI flags override Environment.
        let cli_args: Vec<String> = vec![
            "dmrun".into(),
            "run".into(),
            "--http".into(),
            "9111".into(),
            "-D".into(),
            "CLI_DEF=2".into(),
        ];
        let over = resolve_run_settings(&cli_args, &cwd, |k| match k {
            "DMRUN_HTTP_PORT" => Some("9099".into()),
            "DMRUN_WS_PORT" => Some("9222".into()),
            "DMRUN_LENIENT" => Some("0".into()),
            "DMRUN_SERVER_MAX_PLAYERS" => Some("120".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(over.http_port, 9111); // CLI > Env > TOML
        assert_eq!(over.ws_port, 9222); // Env > TOML
        assert!(!over.lenient); // Env (0) > TOML (true)
        assert_eq!(over.max_players, Some(120)); // Env > TOML
        assert_eq!(over.extra_defines, vec!["TOML_DEF=1", "CLI_DEF=2"]);

        // 3. Discovery order: <dme_dir>/dmrun.toml > <dme_dir>/config.toml > <cwd>/dmrun.toml > <cwd>/config.toml
        std::fs::write(cwd.join("dmrun.toml"), "[server]\nhttp = 8100\n").unwrap();
        std::fs::write(game.join("config.toml"), "[server]\nhttp = 8200\n").unwrap();
        std::fs::write(game.join("dmrun.toml"), "[server]\nhttp = 8300\n").unwrap();

        let dme_arg = game.join("world.dme");
        let loaded = discover_toml_config(None, Some(&dme_arg), &cwd).unwrap();
        assert_eq!(loaded.config.server.http, Some(8300));
        std::fs::remove_file(game.join("dmrun.toml")).unwrap();
        let loaded2 = discover_toml_config(None, Some(&dme_arg), &cwd).unwrap();
        assert_eq!(loaded2.config.server.http, Some(8200));
        std::fs::remove_file(game.join("config.toml")).unwrap();
        let loaded3 = discover_toml_config(None, Some(&dme_arg), &cwd).unwrap();
        assert_eq!(loaded3.config.server.http, Some(8100));

        // 4. Explicit --config overrides everything.
        let explicit_path = dir.path().join("explicit.toml");
        std::fs::write(&explicit_path, "[server]\ndme = \"game/world.dme\"\nhttp = 8444\n").unwrap();
        let explicit_args = vec![
            "dmrun".into(),
            "run".into(),
            "--config".into(),
            explicit_path.to_string_lossy().into_owned(),
        ];
        let resolved_explicit = resolve_run_settings(&explicit_args, &cwd, |_| None).unwrap();
        assert_eq!(resolved_explicit.http_port, 8444);
        assert_eq!(resolved_explicit.dme, dir.path().join("game/world.dme"));
    }

    #[test]
    fn dmrun_init_auto_detects_dme_and_writes_parseable_template() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("tgstation.dme"), "// tg\n").unwrap();

        let (created, detected) = init_config_file(&[], dir.path()).unwrap();
        assert_eq!(created, dir.path().join("dmrun.toml"));
        assert_eq!(detected.as_deref(), Some("tgstation.dme"));

        let content = std::fs::read_to_string(&created).unwrap();
        let parsed: DmrunTomlConfig = toml::from_str(&content).unwrap();
        assert_eq!(parsed.server.dme.as_deref(), Some("tgstation.dme"));
        assert_eq!(parsed.server.defines, vec!["CBT"]);
        assert_eq!(parsed.server.lenient, Some(true));
        assert_eq!(parsed.hub.enabled, Some(false));
        assert_eq!(parsed.hub.url.as_deref(), Some("https://dmrun.org"));
        assert_eq!(parsed.hub.token_file.as_deref(), Some("data/dmrun-hub-token.json"));
        assert_eq!(parsed.hub.heartbeat_secs, Some(45));
        assert!(content.contains("# web_url ="), "init template should document web_url");
        assert!(content.contains("# urls ="), "init template should document federated multi-Hub urls");
        assert!(
            content.contains("@dmrun") && content.contains("config/admins.txt"),
            "init template should remind hosts about @dmrun ckeys for admins/whitelists"
        );

        // Repeatable --hub and --web-url flags keep positional .dme detection intact.
        let pos_args = vec![
            "dmrun".into(),
            "run".into(),
            "--hub".into(),
            "https://dmrun.org".into(),
            "--hub".into(),
            "https://hub.example.org".into(),
            "--web-url".into(),
            "https://play.example.org/".into(),
            "tgstation.dme".into(),
        ];
        assert_eq!(find_run_positional_dme(&pos_args), Some(PathBuf::from("tgstation.dme")));

        // Refuses to overwrite without --force.
        assert!(init_config_file(&[], dir.path()).is_err());
        // Overwrites cleanly with --force.
        assert!(init_config_file(&["--force".into()], dir.path()).is_ok());

        // Supports custom subpath target.
        let (custom, _) = init_config_file(&["nested/custom.toml".into()], dir.path()).unwrap();
        assert_eq!(custom, dir.path().join("nested/custom.toml"));
        assert!(custom.is_file());
    }

    #[test]
    fn resolve_reboot_exe_preserves_symlinks_and_supports_override_and_fallback() {
        use std::ffi::OsStr;

        let dir = tempfile::tempdir().unwrap();
        let v1 = dir.path().join("v1");
        let v2 = dir.path().join("v2");
        let override_bin = dir.path().join("override-bin");
        std::fs::write(&v1, b"v1").unwrap();
        std::fs::write(&v2, b"v2").unwrap();
        std::fs::write(&override_bin, b"override").unwrap();

        #[cfg(unix)]
        {
            let link = dir.path().join("dmrun");
            std::os::unix::fs::symlink(&v1, &link).unwrap();

            // 1. Absolute symlinked argv[0] stays un-dereferenced even when current_exe points to v1.
            let resolved = resolve_reboot_exe(
                Some(link.as_os_str()),
                Some(dir.path()),
                None,
                Some(v1.clone()),
            )
            .unwrap();
            assert_eq!(resolved, link, "must preserve symlink path instead of canonicalizing to v1");

            // Repointing symlink to v2: the preserved path still resolves to v2 without changing START_EXE.
            std::fs::remove_file(&link).unwrap();
            std::os::unix::fs::symlink(&v2, &link).unwrap();
            assert_eq!(std::fs::read_link(&resolved).unwrap(), v2);
            assert_eq!(std::fs::read(&resolved).unwrap(), b"v2");

            // 2. Relative symlinked argv[0] resolves against start_dir without dereferencing.
            let rel_resolved = resolve_reboot_exe(
                Some(OsStr::new("./dmrun")),
                Some(dir.path()),
                None,
                Some(v1.clone()),
            )
            .unwrap();
            assert_eq!(rel_resolved, dir.path().join("./dmrun"));
            assert_eq!(std::fs::read_link(&rel_resolved).unwrap(), v2);
        }

        // 3. Bare argv[0] without path separator falls back cleanly to current_exe.
        let bare = resolve_reboot_exe(
            Some(OsStr::new("dmrun")),
            Some(dir.path()),
            None,
            Some(v1.clone()),
        );
        assert_eq!(bare, Some(v1.clone()));

        // 4. Bare argv[0] with no current_exe falls back to PathBuf::from(argv0).
        let bare_no_cur = resolve_reboot_exe(
            Some(OsStr::new("dmrun")),
            Some(dir.path()),
            None,
            None,
        );
        assert_eq!(bare_no_cur, Some(PathBuf::from("dmrun")));

        // 5. DMRUN_REBOOT_EXE overrides argv[0] and current_exe (both absolute and relative).
        let overridden_abs = resolve_reboot_exe(
            Some(v1.as_os_str()),
            Some(dir.path()),
            Some(override_bin.as_os_str()),
            Some(v1.clone()),
        );
        assert_eq!(overridden_abs, Some(override_bin.clone()));

        let overridden_rel = resolve_reboot_exe(
            Some(v1.as_os_str()),
            Some(dir.path()),
            Some(OsStr::new("override-bin")),
            Some(v1.clone()),
        );
        assert_eq!(overridden_rel, Some(override_bin));

        // 6. Empty or nonexistent DMRUN_REBOOT_EXE falls back cleanly.
        let empty_override = resolve_reboot_exe(
            Some(v1.as_os_str()),
            Some(dir.path()),
            Some(OsStr::new("")),
            Some(v2.clone()),
        );
        assert_eq!(empty_override, Some(v1.clone()));

        let missing_override = resolve_reboot_exe(
            Some(OsStr::new("dmrun")),
            Some(dir.path()),
            Some(OsStr::new("/nonexistent/dmrun-binary")),
            Some(v2.clone()),
        );
        assert_eq!(missing_override, Some(v2));
    }

    #[test]
    fn staged_binary_pending_detects_symlink_swap_and_override() {
        use std::ffi::OsStr;

        let dir = tempfile::tempdir().unwrap();
        let v1 = dir.path().join("dmrun-v1");
        let v2 = dir.path().join("dmrun-v2");
        let override_bin = dir.path().join("dmrun-override");
        std::fs::write(&v1, b"v1").unwrap();
        std::fs::write(&v2, b"v2").unwrap();
        std::fs::write(&override_bin, b"override").unwrap();

        let boot_canon = std::fs::canonicalize(&v1).unwrap();
        assert!(!staged_binary_pending_for(None, Some(&v1)));
        assert!(!staged_binary_pending_for(Some(&boot_canon), None));
        assert!(!staged_binary_pending_for(Some(&boot_canon), Some(&v1)));
        assert!(!staged_binary_pending_for(
            Some(&boot_canon),
            Some(&dir.path().join("does-not-exist")),
        ));

        #[cfg(unix)]
        {
            let link = dir.path().join("dmrun");
            std::os::unix::fs::symlink(&v1, &link).unwrap();

            // Unchanged symlink pointing to boot binary -> false.
            let target = resolve_reboot_exe(None, Some(dir.path()), None, Some(link.clone()));
            assert!(!staged_binary_pending_for(Some(&boot_canon), target.as_deref()));

            // Flip symlink from v1 -> v2 -> true.
            std::fs::remove_file(&link).unwrap();
            std::os::unix::fs::symlink(&v2, &link).unwrap();
            let target = resolve_reboot_exe(None, Some(dir.path()), None, Some(link.clone()));
            assert!(staged_binary_pending_for(Some(&boot_canon), target.as_deref()));

            // Broken symlink pointing to non-existent target -> false.
            std::fs::remove_file(&link).unwrap();
            std::os::unix::fs::symlink(dir.path().join("missing-v3"), &link).unwrap();
            assert!(!staged_binary_pending_for(Some(&boot_canon), Some(&link)));

            // Flip symlink back to v1 -> false.
            std::fs::remove_file(&link).unwrap();
            std::os::unix::fs::symlink(&v1, &link).unwrap();
            assert!(!staged_binary_pending_for(Some(&boot_canon), Some(&link)));
        }

        // DMRUN_REBOOT_EXE override to a different existing binary -> true.
        let override_target = resolve_reboot_exe(
            None,
            Some(dir.path()),
            Some(override_bin.as_os_str()),
            Some(v1.clone()),
        );
        assert!(staged_binary_pending_for(
            Some(&boot_canon),
            override_target.as_deref(),
        ));

        // Non-existent override falls back to unchanged v1 -> false.
        let missing_override = resolve_reboot_exe(
            None,
            Some(dir.path()),
            Some(OsStr::new("/nonexistent/dmrun-staged")),
            Some(v1),
        );
        assert!(!staged_binary_pending_for(
            Some(&boot_canon),
            missing_override.as_deref(),
        ));
    }

    #[test]
    fn auto_reboot_idle_flag_and_status_visibility() {
        let args = |xs: &[&str]| xs.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();

        assert_eq!(parse_auto_reboot_idle_secs(&args(&["dmrun", "run", "w.dme"]), None).unwrap(), 0);
        assert_eq!(parse_auto_reboot_idle_secs(&args(&["dmrun", "run", "w.dme"]), Some("120")).unwrap(), 120);
        assert_eq!(parse_auto_reboot_idle_secs(&args(&["dmrun", "run", "w.dme"]), Some("invalid")).unwrap(), 0);
        assert_eq!(
            parse_auto_reboot_idle_secs(&args(&["dmrun", "run", "--auto-reboot-idle", "300", "w.dme"]), Some("60")).unwrap(),
            300
        );
        assert_eq!(
            parse_auto_reboot_idle_secs(&args(&["dmrun", "run", "--auto-reboot-idle=0", "w.dme"]), Some("60")).unwrap(),
            0
        );
        assert!(parse_auto_reboot_idle_secs(&args(&["dmrun", "run", "--auto-reboot-idle", "abc"]), None).is_err());
        assert!(parse_auto_reboot_idle_secs(&args(&["dmrun", "run", "--auto-reboot-idle"]), None).is_err());

        // Positional .dme detection must skip --auto-reboot-idle's value argument.
        assert_eq!(
            find_run_positional_dme(&args(&["dmrun", "run", "--auto-reboot-idle", "300", "tgstation.dme"])),
            Some(PathBuf::from("tgstation.dme"))
        );

        // Status JSON omits both flags when false and inserts them only when true.
        let mut base = serde_json::json!({"name": "Test", "players": 0, "boot": 1});
        apply_pending_reboot_status(&mut base, false, false);
        assert!(base.get("stagedBinaryPending").is_none());
        assert!(base.get("hotReloadNeedsReboot").is_none());

        apply_pending_reboot_status(&mut base, true, false);
        assert_eq!(base["stagedBinaryPending"], true);
        assert!(base.get("hotReloadNeedsReboot").is_none());

        let mut both = serde_json::json!({"name": "Test", "players": 0, "boot": 1});
        apply_pending_reboot_status(&mut both, true, true);
        assert_eq!(both["stagedBinaryPending"], true);
        assert_eq!(both["hotReloadNeedsReboot"], true);
    }

    #[test]
    fn cli_map_override_flag_supports_repeats_and_validates_files() {
        let args = |xs: &[&str]| xs.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        let dir = tempfile::tempdir().unwrap();
        let dme_dir = dir.path().join("project");
        std::fs::create_dir_all(&dme_dir).unwrap();
        let m1 = dme_dir.join("station_a.dmm");
        let m2 = dme_dir.join("station_b.dmm");
        let not_dmm = dme_dir.join("readme.txt");
        std::fs::write(&m1, "// map a\n").unwrap();
        std::fs::write(&m2, "// map b\n").unwrap();
        std::fs::write(&not_dmm, "text").unwrap();

        // Positional DME skips `--map <path>` value.
        assert_eq!(
            find_run_positional_dme(&args(&[
                "dmrun",
                "run",
                "--map",
                "station_a.dmm",
                "world.dme",
            ])),
            Some(PathBuf::from("world.dme"))
        );

        let parsed = parse_cli_flag_list(
            &args(&[
                "dmrun",
                "run",
                "world.dme",
                "--map",
                m1.to_str().unwrap(),
                &format!("--map={}", m2.to_str().unwrap()),
            ]),
            "--map",
        )
        .unwrap();
        assert_eq!(parsed.len(), 2);
        let resolved = resolve_cli_map_overrides(&parsed, dir.path(), &dme_dir).unwrap();
        assert_eq!(
            resolved,
            vec![std::path::absolute(&m1).unwrap(), std::path::absolute(&m2).unwrap()]
        );

        // Relative path falls back to dme_dir when not in cwd.
        let rel_resolved =
            resolve_cli_map_overrides(&["station_a.dmm".into()], dir.path(), &dme_dir).unwrap();
        assert_eq!(rel_resolved, vec![std::path::absolute(&m1).unwrap()]);

        // Missing file and non-.dmm extension are rejected.
        assert!(resolve_cli_map_overrides(&["missing.dmm".into()], dir.path(), &dme_dir).is_err());
        assert!(
            resolve_cli_map_overrides(&[not_dmm.to_str().unwrap().into()], dir.path(), &dme_dir)
                .is_err()
        );
        assert!(parse_cli_flag_list(&args(&["dmrun", "run", "--map"]), "--map").is_err());
    }
}
