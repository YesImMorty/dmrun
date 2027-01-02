pub use dmrun_core::{fast, persistence, settings, shutdown, sym};
pub use dmrun_media::{rustg_cave, rustg_git, rustg_sound, rustg_sql};
pub use dmrun_ops::{accounts, auth, host_ops, hub, metrics, sync};
pub use dmrun_protocol::{
    byond, byond_auth, byond_client, byond_media, byond_resources, byond_ui, skin,
};

/// Return freed arena/heap pages back to the OS immediately (e.g. right after
/// dropping a finished round VM and clearing thread-local round caches).
/// Returns `true` if the active allocator reported a successful purge/trim.
pub(crate) fn purge_allocator() -> bool {
    #[cfg(all(target_os = "linux", feature = "jemalloc"))]
    {
        // Keep `tikv-jemallocator` (and `tikv-jemalloc-sys`) linked in library
        // and test targets where `main.rs` is not compiled.
        let _ = tikv_jemallocator::Jemalloc;
        // `tikv-jemalloc-sys` builds prefixed on Linux unless `unprefixed_malloc_on_supported_platforms`
        // is enabled, exporting `_rjem_mallctl`. `MALLCTL_ARENAS_ALL == 4096`.
        extern "C" {
            fn _rjem_mallctl(
                name: *const libc::c_char,
                oldp: *mut libc::c_void,
                oldlenp: *mut libc::size_t,
                newp: *mut libc::c_void,
                newlen: libc::size_t,
            ) -> libc::c_int;
        }
        unsafe {
            let flush_rc = _rjem_mallctl(
                c"thread.tcache.flush".as_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            );
            let purge_rc = _rjem_mallctl(
                c"arena.4096.purge".as_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            );
            flush_rc == 0 && purge_rc == 0
        }
    }
    #[cfg(all(target_os = "linux", target_env = "gnu", not(feature = "jemalloc")))]
    {
        extern "C" {
            fn malloc_trim(pad: libc::size_t) -> libc::c_int;
        }
        unsafe { malloc_trim(0) != 0 }
    }
    #[cfg(not(any(
        all(target_os = "linux", feature = "jemalloc"),
        all(target_os = "linux", target_env = "gnu", not(feature = "jemalloc"))
    )))]
    {
        false
    }
}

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
mod debugger;
mod gags;
pub mod flight_recorder;
mod gc;
mod generator;
mod hot_reload;
mod i18n;
mod icons;
mod interp;
mod natives;
mod net;
pub mod ops_guards;
mod perf_census;
pub mod profiler;
mod prompt_upload;
pub mod replay;
pub mod replay_visual;
mod standby;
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
    /// Immediate control events (such as `NetEvent::Turn` for the native BYOND
    /// listener accept gate) that must never wait behind 70 players' `Input` lanes.
    priority: VecDeque<(Instant, net::NetEvent)>,
    lanes: HashMap<Option<u64>, InputLane>,
    ready: VecDeque<Option<u64>>,
    last_overflow_log: Option<Instant>,
}

#[derive(Default)]
struct InputLane {
    /// Interactive / movement / click / command inputs (FIFO, prioritized over topics).
    events: VecDeque<(Instant, net::NetEvent)>,
    /// Deferred `topic` (TGUI/HTML link) inputs kept FIFO relative to each other
    /// so a bursty TGUI storm can never starve this player's movement or clicks.
    topics: VecDeque<(Instant, net::NetEvent)>,
    out: Option<net::WsOut>,
    input_bytes: usize,
    closing: bool,
}

impl InputLane {
    #[inline]
    fn is_empty(&self) -> bool {
        self.events.is_empty() && self.topics.is_empty()
    }

    #[inline]
    fn total_len(&self) -> usize {
        self.events.len() + self.topics.len()
    }
}

#[inline]
fn is_topic_input(text: &str) -> bool {
    let t = text.trim_start();
    t.starts_with("{\"t\":\"topic\"") || (t.contains("\"t\":\"topic\"") && {
        #[derive(serde::Deserialize)]
        struct Tag<'a> {
            #[serde(borrow)]
            t: std::borrow::Cow<'a, str>,
        }
        serde_json::from_str::<Tag<'_>>(t).is_ok_and(|m| m.t == "topic")
    })
}

/// Let each ready lane take a turn before spending the rest of the soft
/// budget on repeats. The hard deadline still leaves time to tick the world.
struct InputSlice {
    turns: usize,
    processed: usize,
    topics_processed: usize,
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
            topics_processed: 0,
            max_input_wait: Duration::ZERO,
            limit: (clients * 2).max(turns).max(64),
            soft_deadline: start + budget / 5,
            hard_deadline: start + budget / 3,
        }
    }

    fn permits(&self, now: Instant) -> bool {
        if self.processed == 0 {
            return true;
        }
        if self.processed >= self.limit || now >= self.hard_deadline {
            return false;
        }
        self.processed < self.turns || now < self.soft_deadline
    }

    #[inline]
    fn permits_topic(&self, now: Instant) -> bool {
        // Reserve room in the tick budget so bursty 70-player TGUI topic storms
        // never exhaust the slice before interactive movement/click inputs run.
        self.topics_processed < 16 || now < self.soft_deadline
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PointerUpdateKind {
    WebMove,
    NativeHover,
    NativeDrag,
}

fn pointer_update_kind(out: &net::WsOut, text: &str) -> Option<PointerUpdateKind> {
    if !out.is_native() {
        return net::is_pointer_update(text).then_some(PointerUpdateKind::WebMove);
    }
    if !text.contains("\"t\":\"native_mouse_hover\"")
        && !text.contains("\"t\":\"native_mouse_drag\"")
    {
        return None;
    }
    #[derive(serde::Deserialize)]
    struct Kind<'a> {
        #[serde(borrow)]
        t: std::borrow::Cow<'a, str>,
    }
    match serde_json::from_str::<Kind<'_>>(text).ok()?.t.as_ref() {
        "native_mouse_hover" => Some(PointerUpdateKind::NativeHover),
        "native_mouse_drag" => Some(PointerUpdateKind::NativeDrag),
        _ => None,
    }
}

impl InputQueue {
    fn clear_for_new_round(&mut self) {
        for lane in self.lanes.values() {
            if let Some(out) = &lane.out {
                if out.is_native() {
                    let _ = out.send(r#"{"t":"reboot"}"#.to_owned());
                } else {
                    out.close_with_reason("reboot");
                }
            }
        }
        *self = Self::default();
    }
    fn receive(incoming: Receiver<net::NetEvent>) -> std::io::Result<Arc<Mutex<Self>>> {
        let queue = Arc::new(Mutex::new(Self::default()));
        let receiver_queue = Arc::downgrade(&queue);
        std::thread::Builder::new().name("dmrun-input".into()).spawn(move || {
            while let Ok(event) = incoming.recv() {
                let queued = Instant::now();
                let Some(queue) = receiver_queue.upgrade() else { break };
                let mut pending = queue.lock().unwrap();
                pending.push(queued, event);
                for event in incoming.try_iter().take(31) { pending.push(queued, event); }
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
        #[cfg(unix)]
        if matches!(event, Turn(_)) {
            self.priority.push_back((queued, event));
            return;
        }
        // Keep native setup and input together until NativeReady identifies
        // the attached client. Standalone world.Topic also uses this lane.
        let key = match &event {
            Connect { conn, .. } => Some(*conn),
            Admission { conn, .. } | Input { conn, .. } | Disconnect { conn }
                if self.lanes.contains_key(&Some(*conn)) => Some(*conn),
            _ => None,
        };
        let lane = self.lanes.entry(key).or_default();
        let was_empty = lane.is_empty();
        let mut is_topic = false;
        match &event {
            Connect { out, .. } => lane.out = Some(out.clone()),
            Input { text, .. } if key.is_some() => {
                if lane.closing {
                    return;
                }
                // Coalesce adjacent pointer updates only. Mouse enter/exit
                // and every command, move, click and reply retain FIFO order.
                let out = lane.out.as_ref().unwrap();
                let pointer = pointer_update_kind(out, text);
                if let Some(kind) = pointer {
                    if let Some((_, Input { text: prior, .. })) = lane.events.back() {
                        if pointer_update_kind(out, prior) == Some(kind) {
                            let bytes = lane.input_bytes - prior.capacity() + text.capacity();
                            if bytes <= MAX_PENDING_INPUT_BYTES {
                                lane.input_bytes = bytes;
                                *lane.events.back_mut().unwrap() = (queued, event);
                            }
                            return;
                        }
                    }
                } else {
                    is_topic = is_topic_input(text);
                }
                if lane.total_len() >= MAX_PENDING_INPUTS
                    || text.capacity() > MAX_PENDING_INPUT_BYTES - lane.input_bytes
                {
                    if pointer.is_none() {
                        lane.closing = true;
                        let conn = key.unwrap();
                        let len = lane.total_len();
                        let bytes = lane.input_bytes;
                        let msg_bytes = text.capacity();
                        out.close_with_reason("input_queue_overflow");
                        let should_log = self.last_overflow_log.is_none_or(|last| {
                            queued.saturating_duration_since(last) >= Duration::from_secs(5)
                        });
                        if should_log {
                            self.last_overflow_log = Some(queued);
                            eprintln!(
                                "[ws-input-overflow] conn={conn} len={len} bytes={bytes} msg_bytes={msg_bytes}"
                            );
                        }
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
        if is_topic {
            lane.topics.push_back((queued, event));
        } else {
            lane.events.push_back((queued, event));
        }
    }

    fn pop(&mut self, slice: &mut InputSlice, now: Instant) -> Option<net::NetEvent> {
        if let Some((_, event)) = self.priority.pop_front() {
            // Accept-gate Turn handshakes are sub-microsecond and must never starve behind player inputs.
            return Some(event);
        }
        if !slice.permits(now) {
            return None;
        }
        let allow_topic = slice.permits_topic(now);
        let ready_len = self.ready.len();
        for _ in 0..ready_len {
            let key = self.ready.pop_front()?;
            let lane = self.lanes.get_mut(&key).unwrap();
            let popped = if let Some(ev) = lane.events.pop_front() {
                Some((ev, false))
            } else if allow_topic {
                lane.topics.pop_front().map(|ev| (ev, true))
            } else {
                None
            };
            let Some(((queued, event), from_topic)) = popped else {
                // This lane only has deferred topics while topic budget is exhausted; keep it queued for next tick.
                self.ready.push_back(key);
                continue;
            };
            if matches!(event, net::NetEvent::Input { .. }) {
                slice.max_input_wait = slice.max_input_wait.max(now.saturating_duration_since(queued));
            }
            if from_topic {
                slice.topics_processed += 1;
            }
            if key.is_some() {
                if let net::NetEvent::Input { text, .. } = &event {
                    lane.input_bytes -= text.capacity();
                }
            }
            if key.is_some() && matches!(event, net::NetEvent::Disconnect { .. }) {
                // A late admission reply cannot log in a closed connection.
                self.lanes.remove(&key);
            } else if !lane.is_empty() {
                self.ready.push_back(key);
            }
            slice.processed += 1;
            return Some(event);
        }
        None
    }

    fn oldest_input(&self, now: Instant) -> Duration {
        self.ready.iter().filter_map(|key| {
            let lane = &self.lanes[key];
            lane.events.iter().chain(lane.topics.iter()).find_map(|(queued, event)| {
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

#[cfg(windows)]
fn thread_usage() -> Option<(u64, u64)> {
    use std::os::windows::io::RawHandle;
    type FileTime = [u32; 2];
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThread() -> RawHandle;
        fn GetThreadTimes(
            thread: RawHandle,
            created: *mut FileTime,
            exited: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
    }
    let [mut created, mut exited, mut kernel, mut user] = [[0; 2]; 4];
    // SAFETY: borrowed pseudo-handle and four distinct writable FILETIMEs.
    let ok = unsafe { GetThreadTimes(GetCurrentThread(), &mut created, &mut exited, &mut kernel, &mut user) };
    let micros = |[lo, hi]: FileTime| ((u64::from(hi) << 32) | u64::from(lo)) / 10;
    (ok != 0).then(|| (micros(user), micros(kernel)))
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

pub(crate) fn trusted_override() -> Option<bool> {
    TRUSTED_OVERRIDE.with(|c| c.get())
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
    pp.set_compact_tokens(true);
    for (k, v) in &defines {
        pp.define(k, v);
    }
    let mut declared_resources = Vec::new();
    let (fatal, mut tree) = {
        let mut seen = fast::HashSet::default();
        let stream = pp.by_ref().inspect(|token| {
            if let dm::lexer::Token::Resource(path) = &token.token {
                if !seen.contains(path.as_str()) {
                    seen.insert(path.clone());
                    declared_resources.push(path.clone());
                }
            }
        });
        let indents = dm::indents::IndentProcessor::new(ctx, stream);
        let mut parser = dm::parser::Parser::new(ctx, indents);
        parser.enable_procs();
        parser.parse_object_tree_2()
    };
    pp.by_ref().for_each(drop);
    let outputs = pp.take_outputs();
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
        let name = value::ResourceName::from(path.as_str());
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
            if payload.is::<standby::WorldReboot>() {
                Ok(HeadlessResult { exit_code: 0, world_log, error: None })
            } else if let Some(stopped) = payload.downcast_ref::<WorldStopped>() {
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
                standby::remember(hit.dependencies);
                if let Some(history) = history { *history = hit.history; }
                if let Some(resources) = resources { resources.extend(hit.resources); }
                let errors = ctx.errors().iter().filter(|e| e.severity() == dm::Severity::Error).count();
                if errors > 0 { eprintln!("[parse] {errors} errors (continuing with best-effort tree)"); }
                eprintln!("[cache] hit");
                let leaked = compiled_cache::leak_and_register_prunable_tree(Box::new(hit.tree));
                return Ok((ctx, leaked, hit.outputs));
            }
            Err(err) if cache.path().exists() => {
                eprintln!("[cache] miss: {err:#}");
            }
            Err(_) => {}
        }
    }
    let trace = settings::env_var_os("DMRUN_STARTUP_PROFILE").is_some();
    let parse_start = Instant::now();
    let mut pp = dm::preprocessor::Preprocessor::with_dependencies(ctx, dme.to_path_buf(), cache.is_some() || history.is_some())
        .with_context(|| format!("open {}", dme.display()))?;
    pp.set_compact_tokens(true);
    if history.is_some() { pp.record_history(); }
    for (k, v) in defines { pp.define(k, v); }
    let mut declared = Vec::new();
    let collect_resources = resources.is_some() || cache.is_some();
    let (fatal, mut tree) = {
        let mut seen = fast::HashSet::default();
        let stream = pp.by_ref().inspect(|token| {
            if collect_resources {
                if let dm::lexer::Token::Resource(path) = &token.token {
                    if !seen.contains(path.as_str()) {
                        seen.insert(path.clone());
                        declared.push(path.clone());
                    }
                }
            }
        });
        let indents = dm::indents::IndentProcessor::new(ctx, stream);
        let mut parser = dm::parser::Parser::new(ctx, indents);
        parser.enable_procs();
        parser.parse_object_tree_2()
    };
    pp.by_ref().for_each(drop);
    let parse_dur = parse_start.elapsed();
    let dependencies = pp.take_dependencies();
    let journal = pp.take_history();
    let outputs = pp.take_outputs();
    let errors = ctx.errors().iter().filter(|e| e.severity() == dm::Severity::Error).count();
    if fatal {
        anyhow::bail!("fatal parse error");
    }
    if errors > 0 {
        if !allow_parse_errors { anyhow::bail!("world failed to parse ({errors} diagnostics)"); }
        eprintln!("[parse] {errors} errors (continuing with best-effort tree)");
    }
    let compact_start = Instant::now();
    tree.compact_runtime_initializers();
    compiled_cache::strip_unused_tree_metadata(&mut tree);
    let compact_dur = compact_start.elapsed();
    let mut cached_journal = None;
    let dependencies=dependencies.map(Arc::new);
    if let Some(deps)=&dependencies {standby::remember(deps.clone());}
    let cache_write_start = Instant::now();
    if let (Some(cache), Some(deps)) = (cache, dependencies) {
        match cache.write(&deps, ctx, &tree, &outputs, &declared, journal.as_ref()) {
            Ok(saved) => { cached_journal = saved; eprintln!("[cache] stored"); }
            Err(e) => eprintln!("[cache] skipped: {e}"),
        }
    }
    if trace {
        eprintln!("[parse-profile] parse={parse_dur:.2?} compact={compact_dur:.2?} cache_write={:.2?} total={:.2?}",
            cache_write_start.elapsed(), parse_start.elapsed());
    }
    if let Some(history) = history {
        *history = cached_journal.or_else(|| journal.map(|j| compiled_cache::BootHistory::Ready(Arc::new(j))));
    }
    if let Some(resources) = resources { resources.extend(declared); }
    let leaked = compiled_cache::leak_and_register_prunable_tree(Box::new(tree));
    Ok((ctx, leaked, outputs))
}

pub(crate) fn parse_tree_for_hot_reload(
    dme: &Path,
    defines: &[(String, String)],
) -> anyhow::Result<
    Result<
        (
            dm::Context,
            dm::objtree::ObjectTree,
            dm::preprocessor::MacroHistory,
        ),
        Vec<hot_reload::Diagnostic>,
    >,
> {
    let ctx = dm::Context::default();
    let dme_dir = dme
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let dme_rel = dme
        .strip_prefix(dme_dir)
        .unwrap_or(dme)
        .to_string_lossy()
        .replace('\\', "/");
    let mut pp = dm::preprocessor::Preprocessor::with_dependencies(&ctx, dme.to_path_buf(), true)
        .with_context(|| format!("open {}", dme.display()))?;
    pp.set_compact_tokens(true);
    pp.record_history();
    for (k, v) in defines {
        pp.define(k, v);
    }
    let (fatal, mut tree) = {
        let indents = dm::indents::IndentProcessor::new(&ctx, pp.by_ref());
        let mut parser = dm::parser::Parser::new(&ctx, indents);
        parser.enable_procs();
        parser.parse_object_tree_2()
    };
    pp.by_ref().for_each(drop);
    let journal = pp.take_history();
    let outputs = pp.take_outputs();

    let map_errors = |ctx: &dm::Context, ts: u64| -> Vec<hot_reload::Diagnostic> {
        ctx.take_errors()
            .into_iter()
            .filter(|e| e.severity() == dm::Severity::Error)
            .map(|e| {
                let loc = e.location();
                let file = if loc.file.is_valid_source() {
                    let raw = ctx.file_path(loc.file);
                    raw.strip_prefix(dme_dir)
                        .unwrap_or(&raw)
                        .to_string_lossy()
                        .replace('\\', "/")
                } else {
                    dme_rel.clone()
                };
                hot_reload::Diagnostic {
                    file,
                    line: loc.line,
                    column: loc.column,
                    message: e.description().to_owned(),
                    timestamp_ms: ts,
                }
            })
            .collect()
    };

    if !outputs.missing_includes.is_empty() {
        let ts = hot_reload::now_epoch_ms();
        let mut diagnostics = map_errors(&ctx, ts);
        if diagnostics.is_empty() {
            for missing in &outputs.missing_includes {
                diagnostics.push(hot_reload::Diagnostic {
                    file: dme_rel.clone(),
                    line: 0,
                    column: 0,
                    message: format!("failed to find #include {:?}", missing),
                    timestamp_ms: ts,
                });
            }
        }
        return Ok(Err(diagnostics));
    }

    let ts = hot_reload::now_epoch_ms();
    let mut diagnostics = map_errors(&ctx, ts);
    if fatal || !diagnostics.is_empty() {
        if diagnostics.is_empty() {
            diagnostics.push(hot_reload::Diagnostic {
                file: dme_rel,
                line: 0,
                column: 0,
                message: "fatal parse error".into(),
                timestamp_ms: ts,
            });
        }
        return Ok(Err(diagnostics));
    }

    tree.compact_runtime_initializers();
    compiled_cache::strip_unused_tree_metadata(&mut tree);
    let journal = journal.context("missing hot-reload directive journal")?;
    Ok(Ok((ctx, tree, journal)))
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
#[derive(serde::Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct DmrunTomlConfig {
    pub flight_recorder: flight_recorder::Config,
    pub replay:replay_visual::Config,
    pub warm_standby: standby::TomlConfig,
    pub server: ServerTomlSection,
    pub hub: HubTomlSection,
    pub byond_hub: ByondHubTomlSection,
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
    pub banner_urls: Vec<String>,
    pub banner_rotate_secs: Option<u64>,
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

#[derive(serde::Deserialize, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub struct ByondHubTomlSection {
    pub hub: Option<String>,
    pub password: Option<String>,
    pub password_file: Option<String>,
    pub visibility: Option<String>,
    pub address: Option<String>,
}

impl std::fmt::Debug for ByondHubTomlSection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ByondHubTomlSection")
            .field("hub", &self.hub)
            .field(
                "password",
                &self
                    .password
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(|_| "<redacted>"),
            )
            .field("password_file", &self.password_file)
            .field("visibility", &self.visibility)
            .field("address", &self.address)
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ByondHubVisibility {
    #[default]
    Auto,
    Visible,
    Hidden,
}

impl ByondHubVisibility {
    pub(crate) fn parse(raw: &str) -> anyhow::Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "visible" => Ok(Self::Visible),
            "hidden" => Ok(Self::Hidden),
            other => anyhow::bail!(
                "invalid BYOND Hub visibility '{other}' (expected auto, visible, or hidden)"
            ),
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct ByondHubConfig {
    pub hub: Option<String>,
    pub password: Option<String>,
    pub visibility: ByondHubVisibility,
    pub address: Option<String>,
}

impl std::fmt::Debug for ByondHubConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ByondHubConfig")
            .field("hub", &self.hub)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("visibility", &self.visibility)
            .field("address", &self.address)
            .finish()
    }
}

/// Extract optional host and optional port from a BYOND Hub address override
/// such as `play.example.com:8382`, `play.example.com`, `[2001:db8::1]:8382`, or `:8382`.
pub(crate) fn parse_byond_hub_address(raw: &str) -> (Option<&str>, Option<u16>) {
    let mut s = raw.trim();
    if let Some(rest) = s.strip_prefix("byond://").or_else(|| s.strip_prefix("BYOND://")) {
        s = rest;
    }
    s = s.trim_end_matches('/');
    if s.is_empty() {
        return (None, None);
    }
    if let Some(rest) = s.strip_prefix('[') {
        if let Some((host, after)) = rest.split_once(']') {
            let port = after
                .strip_prefix(':')
                .and_then(|p| p.parse::<u16>().ok())
                .filter(|&p| p > 0);
            let host = (!host.is_empty()).then_some(host);
            return (host, port);
        }
    }
    if let Some((host, port_str)) = s.rsplit_once(':') {
        if !host.contains(':') {
            if let Ok(port) = port_str.parse::<u16>() {
                let host = (!host.is_empty()).then_some(host);
                return (host, (port > 0).then_some(port));
            }
        }
    }
    (Some(s), None)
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
    byond_hub: ByondHubConfig,
    ss14: Option<net::ss14::Ss14CliConfig>,
    server_name: Option<String>,
    lenient: bool,
    extra_defines: Vec<String>,
    max_players: Option<u64>,
    behind_proxy: bool,
}

fn is_run_value_flag(flag: &str) -> bool {
    matches!(
        flag,
        "--config"
            | "--admin-token"
            | "--bind"
            | "--http"
            | "--ws"
            | "--byond-topic"
            | "--byond-native"
            | "--byond-rsc"
            | "--byond-hub"
            | "--byond-hub-visibility"
            | "--byond-hub-password-file"
            | "--byond-hub-address"
            | "--ss14"
            | "--ss14-port"
            | "--ss14-client-pack"
            | "--ss14-auth"
            | "--ss14-ckey-policy"
            | "--ss14-auth-url"
            | "--ss14-hub"
            | "--ss14-public-address"
            | "--ss14-data"
            | "--ss14-tag"
            | "--ss14-desc"
            | "--asset-cdn-url"
            | "--hot-reload-interval"
            | "--hot-reload-reboot-types"
            | "--hot-reload-post-proc"
            | "--hot-reload-rollback-window-ms"
            | "--hot-reload-rollback-threshold"
            | "--hot-reload-rollback-burst-ms"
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
            | "--warm-next-round"
            | "--replay-dir"
            | "--record-replay"
            | "--replay"
            | "--replay-checkpoint-interval"
            | "--save-snapshot"
            | "--load-snapshot"
            | "--replay-inspect"
            | "--snapshot-inspect"
            | "--ticks"
            | "--timeout"
            | "--max-runtime-errors"
            | "--map"
            | "--worldlog-rate"
            | "-worldlog-rate"
            | "--log"
            | "-log"
            | "--memlimit"
            | "-memlimit"
            | "--params"
            | "-params"
    )
}

fn validate_run_cli_flags(args: &[String]) -> anyhow::Result<()> {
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
        if arg.starts_with('-') && arg.len() > 1 {
            let (name, has_eq) = match arg.split_once('=') {
                Some((k, _)) => (k, true),
                None => (arg, false),
            };
            if is_run_value_flag(name) {
                i += if has_eq { 1 } else { 2 };
                continue;
            }
            if arg.starts_with("--") {
                let is_known_bool = matches!(
                    name,
                    "--headless"
                        | "--fast"
                        | "--fast-init"
                        | "--no-fast-init"
                        | "--lenient"
                        | "--no-lenient"
                        | "--hot-reload"
                        | "--no-hot-reload"
                        | "--hot-reload-reboot-on-new-vars"
                        | "--no-hot-reload-reboot-on-new-vars"
                        | "--allow-parse-errors"
                        | "--allow-snapshot-fallback"
                        | "--behind-proxy"
                        | "--no-localhost-trust"
                        | "--no-cache"
                        | "--no-hub"
                        | "--hub"
                        | "--byond-hub-visible"
                        | "--no-byond-hub"
                        | "--ss14-preload-rsc"
                        | "--no-ss14-preload-rsc"
                        | "--ultrasafe"
                        | "--safe"
                        | "--trusted"
                        | "--no-export-net"
                        | "--once"
                        | "--invisible"
                        | "--start-paused"
                        | "--watch"
                        | "--vm"
                        | "--gc-verify"
                        | "--dump-tasks"
                        | "--quiet"
                        | "--json"
                        | "--exact"
                        | "--replay-verify"
                        | "--help"
                        | "--version"
                );
                anyhow::ensure!(
                    is_known_bool,
                    "unrecognized flag '{name}' for `dmrun run` (run `dmrun run --help` for supported options)"
                );
            } else {
                let is_known_single = matches!(
                    name,
                    "-ultrasafe"
                        | "-safe"
                        | "-trusted"
                        | "-no-export-net"
                        | "-once"
                        | "-invisible"
                        | "-h"
                        | "-V"
                );
                anyhow::ensure!(
                    is_known_single,
                    "unrecognized flag '{name}' for `dmrun run` (run `dmrun run --help` for supported options)"
                );
            }
        }
        i += 1;
    }
    Ok(())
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
        anyhow::ensure!(!trimmed.is_empty(), "--map requires a .dmm or .dmp file path");
        let p = Path::new(trimmed);
        let is_map = p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("dmm") || e.eq_ignore_ascii_case("dmp"));
        anyhow::ensure!(is_map, "--map file must have a .dmm or .dmp extension: {trimmed}");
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

fn read_secret_file(raw_path: &str, base_dir: &Path, source: &str) -> anyhow::Result<Option<String>> {
    let trimmed = raw_path.trim();
    anyhow::ensure!(!trimmed.is_empty(), "{source} requires a file path");
    let path = Path::new(trimmed);
    let resolved = if path.is_absolute() {
        path.to_path_buf()
    } else {
        base_dir.join(path)
    };
    let content = std::fs::read_to_string(&resolved)
        .with_context(|| format!("read {source} {}", resolved.display()))?;
    let secret = content.trim_end_matches(['\r', '\n']).to_string();
    Ok((!secret.is_empty()).then_some(secret))
}

fn parse_cli_byond_hub_visibility(args: &[String]) -> anyhow::Result<Option<ByondHubVisibility>> {
    let mut found = None;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--byond-hub-visibility" {
            let val = args
                .get(i + 1)
                .filter(|v| !v.starts_with("--"))
                .context("--byond-hub-visibility requires a value (auto, visible, or hidden)")?;
            found = Some(ByondHubVisibility::parse(val)?);
            i += 2;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--byond-hub-visibility=") {
            found = Some(ByondHubVisibility::parse(val)?);
        } else if arg == "--byond-hub-visible" {
            found = Some(ByondHubVisibility::Visible);
        } else if matches!(arg, "--no-byond-hub" | "--invisible" | "-invisible") {
            found = Some(ByondHubVisibility::Hidden);
        }
        i += 1;
    }
    Ok(found)
}

fn resolve_byond_hub_config(
    args: &[String],
    cwd: &Path,
    toml: &LoadedTomlConfig,
    lookup_env: &mut impl FnMut(&str) -> Option<String>,
) -> anyhow::Result<ByondHubConfig> {
    let clean = |v: Option<String>| {
        v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    };
    let bh = &toml.config.byond_hub;
    let toml_base = toml
        .path
        .as_deref()
        .and_then(Path::parent)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(cwd);

    let hub = clean(parse_cli_flag_str(args, "--byond-hub")?)
        .or_else(|| clean(lookup_env("DMRUN_BYOND_HUB")))
        .or_else(|| clean(bh.hub.clone()));

    let visibility = if let Some(v) = parse_cli_byond_hub_visibility(args)? {
        v
    } else if let Some(env_vis) = clean(lookup_env("DMRUN_BYOND_HUB_VISIBILITY")) {
        ByondHubVisibility::parse(&env_vis)?
    } else if let Some(toml_vis) = clean(bh.visibility.clone()) {
        ByondHubVisibility::parse(&toml_vis)?
    } else {
        ByondHubVisibility::Auto
    };

    let password = if let Some(path) = parse_cli_flag_str(args, "--byond-hub-password-file")? {
        read_secret_file(&path, cwd, "--byond-hub-password-file")?
    } else if let Some(env_pw) = lookup_env("DMRUN_BYOND_HUB_PASSWORD").filter(|s| !s.is_empty()) {
        Some(env_pw)
    } else if let Some(env_file) = clean(lookup_env("DMRUN_BYOND_HUB_PASSWORD_FILE")) {
        read_secret_file(&env_file, cwd, "DMRUN_BYOND_HUB_PASSWORD_FILE")?
    } else if let Some(toml_pw) = bh.password.as_deref().filter(|s| !s.is_empty()) {
        Some(toml_pw.to_string())
    } else if let Some(toml_file) = clean(bh.password_file.clone()) {
        read_secret_file(&toml_file, toml_base, "[byond_hub].password_file")?
    } else {
        None
    };

    let address = clean(parse_cli_flag_str(args, "--byond-hub-address")?)
        .or_else(|| clean(lookup_env("DMRUN_BYOND_HUB_ADDRESS")))
        .or_else(|| clean(bh.address.clone()));

    Ok(ByondHubConfig {
        hub,
        password,
        visibility,
        address,
    })
}

fn resolve_ss14_config(
    args: &[String],
    cwd: &Path,
    dme: &Path,
    lookup_env: &mut impl FnMut(&str) -> Option<String>,
) -> anyhow::Result<Option<net::ss14::Ss14CliConfig>> {
    let clean = |v: Option<String>| v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let env_port = clean(lookup_env("DMRUN_SS14_PORT"))
        .map(|raw| {
            raw.parse::<u16>()
                .with_context(|| format!("DMRUN_SS14_PORT requires a valid port number (got '{raw}')"))
        })
        .transpose()?
        .filter(|&p| p != 0);
    let cli_port = parse_cli_u16_flag(args, "--ss14-port")?
        .or(parse_cli_u16_flag(args, "--ss14")?);
    let Some(port) = cli_port.or(env_port) else {
        return Ok(None);
    };

    let resolve_path = |raw: &str| -> PathBuf {
        let p = Path::new(raw);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            cwd.join(p)
        }
    };

    let abs_dme = if dme.is_absolute() {
        dme.to_path_buf()
    } else {
        cwd.join(dme)
    };
    let dme_dir = abs_dme
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(cwd);

    let client_pack = clean(parse_cli_flag_str(args, "--ss14-client-pack")?)
        .or_else(|| clean(lookup_env("DMRUN_SS14_CLIENT_PACK")))
        .map(|raw| resolve_path(&raw))
        .unwrap_or_else(|| {
            let from_dme = net::ss14::default_client_pack_path(dme_dir);
            if from_dme.exists() {
                from_dme
            } else {
                let from_cwd = cwd.join("tools/ss14-client-pack/dist/Content.Client.zip");
                if from_cwd.exists() {
                    from_cwd
                } else {
                    from_dme
                }
            }
        });

    let auth_mode = match clean(parse_cli_flag_str(args, "--ss14-auth")?)
        .or_else(|| clean(lookup_env("DMRUN_SS14_AUTH")))
    {
        Some(raw) => net::ss14::parse_auth_mode(&raw)?,
        None => dmrun_ss14::http::AuthMode::Optional,
    };

    let ckey_policy = match clean(parse_cli_flag_str(args, "--ss14-ckey-policy")?)
        .or_else(|| clean(lookup_env("DMRUN_SS14_CKEY_POLICY")))
    {
        Some(raw) => net::ss14::parse_ckey_policy(&raw)?,
        None => net::ss14::Ss14CkeyPolicy::Namespace,
    };

    let auth_server_url = clean(parse_cli_flag_str(args, "--ss14-auth-url")?)
        .or_else(|| clean(lookup_env("DMRUN_SS14_AUTH_URL")))
        .unwrap_or_else(|| net::ss14::default_auth_url().to_string());

    let mut hub_urls = parse_cli_flag_list(args, "--ss14-hub")?;
    if hub_urls.is_empty() {
        if let Some(env_hubs) = clean(lookup_env("DMRUN_SS14_HUB")) {
            hub_urls.extend(
                env_hubs
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned),
            );
        }
    }

    let public_address = clean(parse_cli_flag_str(args, "--ss14-public-address")?)
        .or_else(|| clean(lookup_env("DMRUN_SS14_PUBLIC_ADDRESS")));

    let data_dir = clean(parse_cli_flag_str(args, "--ss14-data")?)
        .or_else(|| clean(lookup_env("DMRUN_SS14_DATA")))
        .map(|raw| resolve_path(&raw));

    let mut preload_rsc: Option<bool> = None;
    for arg in args {
        match arg.as_str() {
            "--ss14-preload-rsc" => preload_rsc = Some(true),
            "--no-ss14-preload-rsc" => preload_rsc = Some(false),
            _ => {}
        }
    }
    let preload_rsc = preload_rsc
        .or_else(|| parse_env_bool(lookup_env("DMRUN_SS14_PRELOAD_RSC").as_deref()))
        .unwrap_or(true);

    let mut tags = Vec::new();
    let cli_tags = parse_cli_flag_list(args, "--ss14-tag")?;
    let raw_tags: Vec<String> = if !cli_tags.is_empty() {
        cli_tags
    } else if let Some(env_tags) = clean(lookup_env("DMRUN_SS14_TAGS")) {
        vec![env_tags]
    } else {
        Vec::new()
    };
    for raw in raw_tags {
        for part in raw.split(',') {
            let tag = part.trim();
            if !tag.is_empty() && !tags.iter().any(|existing: &String| existing == tag) {
                tags.push(tag.to_owned());
            }
        }
    }

    let desc = clean(parse_cli_flag_str(args, "--ss14-desc")?)
        .or_else(|| clean(lookup_env("DMRUN_SS14_DESC")))
        .unwrap_or_default();

    Ok(Some(net::ss14::Ss14CliConfig {
        port,
        client_pack,
        auth_mode,
        ckey_policy,
        auth_server_url,
        hub_urls,
        public_address,
        data_dir,
        preload_rsc,
        tags,
        desc,
    }))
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

    let byond_hub = resolve_byond_hub_config(args, cwd, &toml, &mut lookup_env)?;

    let ss14 = resolve_ss14_config(args, cwd, &dme, &mut lookup_env)?;

    let clean_name = |v: Option<String>| v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let server_name = clean_name(parse_cli_flag_str(args, "--server-name")?)
        .or_else(|| clean_name(lookup_env("DMRUN_SERVER_NAME")))
        .or_else(|| clean_name(toml.config.server.name.clone()));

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
        byond_hub,
        ss14,
        server_name,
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
    let (banner_url, banner_urls) =
        net::normalize_banner_urls(non_empty(&server.banner_url), server.banner_urls.clone());
    net::ServerBranding {
        name: non_empty(&server.name),
        tagline: non_empty(&server.tagline),
        banner_url,
        banner_urls,
        banner_rotate_secs: server.banner_rotate_secs.filter(|&n| n > 0),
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
# Optional rotating cover banners (up to 12 public http(s):// image URLs):
# banner_urls = ["https://play.example.com/banner-1.webp", "https://play.example.com/banner-2.webp"]
# Optional server-side rotation interval (seconds) for legacy single-banner clients:
# banner_rotate_secs = 300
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
#   or `@ss14` (e.g. `alice@ss14 = Host`) for unlinked SS14 Launcher accounts
#   (`--ss14-ckey-policy namespace`, default), or link the account!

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

# [byond_hub]
# Optional BYOND Hub (hub.byond.com) live listing overrides (requires byond_native).
# hub = "Exadv1.SpaceStation13"
# visibility = "auto"   # auto | visible | hidden
# password_file = "secrets/byond-hub-password.txt"
# address = "play.example.com:8382"

[sso]
# Optional community SSO provider settings (env vars override these).
# provider_id = "community-sso"
# label = "Community SSO"
# label_en = "Community SSO"
# url = "http://127.0.0.1:8791/feedback/api/auth/me"
# secret = ""

[warm_standby]
# On-demand next-round warm standby (zero game hardcoding in the engine).
# Any DM game can trigger prewarm directly from DM code with zero config via:
#   world.SetConfig("dmrun", "prewarm_next_round", "1")
#   world.SetConfig("dmrun", "prewarm_next_round", "0")   // cancel
#
# mode = "auto"   # off | auto | snapshot | live | round-end
#
# ---------------------------------------------------------------------------
# Preset A: tgstation / NovaSector / SPLURT / /tg/-based SS13 servers
# (Uncomment to prewarm automatically during emergency shuttle escape /
#  map vote completion / 5-minute round-end countdown, while isolating tmp/
#  and logs in a CoW overlay and restricting SQL to read-only + round init.)
# ---------------------------------------------------------------------------
# mode = "round-end"
# trigger_when = [
#   "shuttle_escape@SSshuttle.emergency.mode=escape",
#   "shuttle_endgame@SSshuttle.emergency.mode=endgame: game over",
#   "round_end_countdown@SSticker.current_state>=4",
#   "reboot_timer@SSticker.reboot_timer",
# ]
# wait_when = [
#   "SSvote.active_vote",
#   "SSshuttle.emergency.mode=escape",
# ]
# wait_until = [
#   "SSmap_vote.already_voted",
#   "SSticker.current_state>=4",
#   "SSticker.reboot_timer",
# ]
# wait_limit_secs = 75
# watch_file = "data/next_map.json"
# sql_allow_tables = ["round", "discord_links", "achievement_metadata", "legacy_population"]
# Optional read-only HTTP GET/HEAD URL prefixes allowed during standby prewarm (e.g. local TTS voice discovery):
# http_allow_get = ["http://127.0.0.1:5002"]
# volatile_paths = [
#   "data/spritesheets",
#   "data/map_vote_cache.json",
#   "data/cached_tts_voices.json",
#   "data/cached_tts_voice_info.json",
#   "data/last_round_lobby_music.txt",
#   "data/previous_title.dat",
#   # Round-end persistence files saved right before world.Reboot():
#   "data/RecentMaps.json",
#   "data/RandomizedChemRecipes.json",
#   "data/bunker_passthrough.json",
#   "data/custom_outfits.json",
#   "data/message_bottles.json",
#   "data/paintings.json",
#   "data/paintings",
#   "data/photo_albums.json",
#   "data/photo_frames.json",
#   "data/piggy_banks.json",
#   "data/rounds_since_delamination.txt",
#   "data/delamination_highscore.txt",
#   "data/tram_hits_last_round.txt",
#   "data/tram_data",
#   "data/trophy_items.json",
#   "data/trophy_fishes.json",
#   "data/storyteller_last_round.txt",
#   "data/npc_saves",
#   "data/engravings",
#   "data/progress_cache.json",
#   "data/server_last_roundend_report.html",
# ]
#
# ---------------------------------------------------------------------------
# Preset B: Ratwood / Roguetown / non-shuttle round-based DM servers
# (No SSshuttle or next_map.json required; triggers on round-end countdown,
#  or simply call world.SetConfig("dmrun", "prewarm_next_round", "1") in DM.)
# ---------------------------------------------------------------------------
# mode = "round-end"
# trigger_when = [
#   "round_end_countdown@SSticker.current_state>=4",
#   "reboot_timer@SSticker.reboot_timer",
# ]
#
# Optional: exit with a non-zero status code (1..=125) on process reboot so an
# external supervisor (e.g. systemd Restart=always / Restart=on-failure) spawns
# a fresh process with the latest ExecStart flags, EnvironmentFile, and binary.
# reboot_exit_code = 75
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

/// Isolated pre-drain / pre-flip startup verification: compiles the world, validates
/// startup maps/skins/readiness, installs a disposable Copy-on-Write filesystem & read-only
/// SQL sandbox (`StandbyOverlay`), executes `world/New()` until readiness + N ticks, and
/// discards all overlay writes on exit.
///
/// Exit codes:
/// - `0`: startup reached ready + target ticks within budget with `runtime_errors <= max`
///   and `save_warnings == 0`.
/// - `1`: parse/map/skin failure, panic, timeout, startup reboot, or runtime/save errors.
/// - `2`: world hit a read-only sandbox side-effect boundary (e.g. live SQL write or
///   external `world.Export`) with zero errors observed up to that point.
fn shadow_boot(settings: ResolvedRunSettings, args: &[String]) -> anyhow::Result<i32> {
    let t0 = Instant::now();
    let timeout_secs = parse_cli_flag_str(args, "--timeout")?
        .map(|v| {
            v.parse::<u64>()
                .ok()
                .filter(|&s| (1..=600).contains(&s))
                .context("--timeout requires an integer between 1 and 600 seconds")
        })
        .transpose()?
        .unwrap_or(90);
    let target_ticks = parse_cli_flag_str(args, "--ticks")?
        .map(|v| {
            v.parse::<u64>()
                .ok()
                .filter(|&n| n <= 50)
                .context("--ticks requires an integer between 0 and 50")
        })
        .transpose()?
        .unwrap_or(2);
    let max_runtime_errors = parse_cli_flag_str(args, "--max-runtime-errors")?
        .map(|v| {
            v.parse::<u64>()
                .ok()
                .context("--max-runtime-errors requires a non-negative integer")
        })
        .transpose()?
        .unwrap_or(0);
    let timeout = Duration::from_secs(timeout_secs);

    let dme = settings.dme.as_path();
    let dme_dir = dme
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    let config = compat::load_config(&dme_dir)?;
    let defines = build_predefines(&config.defines, &settings.extra_defines);
    let allow_parse_errors = args.iter().any(|arg| arg == "--allow-parse-errors");
    let mut declared_resources = Vec::new();
    let (ctx, tree, outputs) = load_with_history(
        dme,
        &defines,
        allow_parse_errors,
        settings.lenient,
        Some(&mut declared_resources),
        None,
    )?;
    readiness::preflight(tree)?;
    require_includes(&outputs)?;
    let skins = outputs
        .skins
        .iter()
        .map(std::path::absolute)
        .collect::<std::io::Result<Vec<_>>>()?;
    let skin_source = if skins.is_empty() {
        None
    } else {
        Some(skin::read_interfaces(&skins)?)
    };
    let skin_fonts = serde_json::json!(skin::fonts(&declared_resources));
    let skin_json = skin_source
        .as_deref()
        .map(|text| {
            let mut skin = skin::parse(text)
                .map_err(anyhow::Error::msg)
                .context("invalid startup interface")?;
            skin["fonts"] = skin_fonts.clone();
            Ok::<_, anyhow::Error>(skin)
        })
        .transpose()?;
    world::check_startup_maps(&outputs.maps)?;

    std::env::set_current_dir(&dme_dir)?;
    standby::configure_shadow_policy(&settings.toml.config.warm_standby);
    let _overlay = standby::install_shadow_overlay()?;

    let catalogs = i18n::load_dir(&dme_dir.join("i18n"));
    let mut vm = Box::new(interp::Vm::new(ctx, tree, dme_dir.clone(), catalogs));
    let error_samples = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    vm.standby_mode = true;
    vm.shadow_boot_errors = Some(Arc::clone(&error_samples));

    let shell = runtime::boot::VmShell {
        headless: true,
        gags_cache: None,
        config: &config,
        settings: &settings,
        skin: skin_json.as_ref(),
        capture_logs: false,
    };
    shell.install(&mut vm, &declared_resources, None)?;
    let ready = readiness::Signal::configured(&vm)?;
    let maps = outputs.maps;

    let boot_start = Instant::now();
    let run_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || -> anyhow::Result<u64> {
        let mut ticks = 0u64;
        let mut ready_ticks = 0u64;
        vm.boot(&maps)?;
        let check_errors = |errors: &Arc<std::sync::Mutex<Vec<String>>>| -> anyhow::Result<()> {
            let rt_errs = metrics::global().runtime_errors();
            let vm_defects = metrics::global().vm_defects();
            let save_warns = metrics::global().binary_savefile_warnings();
            if rt_errs > max_runtime_errors || vm_defects > 0 || save_warns > 0 {
                let sample = errors
                    .lock()
                    .ok()
                    .and_then(|v| v.first().cloned())
                    .unwrap_or_default();
                let detail = if sample.is_empty() {
                    String::new()
                } else {
                    format!(": {sample}")
                };
                anyhow::bail!(
                    "runtime_errors={rt_errs} vm_defects={vm_defects} save_warnings={save_warns}{detail}"
                );
            }
            Ok(())
        };
        check_errors(&error_samples)?;

        let mut burst = FastInitBurst::new(true, false, boot_start, timeout);
        vm.set_fast_init_tick_budget_scale(FAST_INIT_TICK_BUDGET_SCALE);
        loop {
            if boot_start.elapsed() >= timeout {
                anyhow::bail!("timed out after {timeout_secs}s waiting for readiness");
            }
            let busy = vm.startup_maps.pending()?
                || vm.continuing_pass()
                || world::mapping_mode::world_subsystems_initializing(&vm)
                || ready.as_ref().is_some_and(|r| !r.satisfied(&vm));
            let now = Instant::now();
            vm.tick_start = now;
            vm.gc_exhausted_tick = 0;
            vm.tick();
            ticks += 1;
            check_errors(&error_samples)?;
            let ready_after = !vm.startup_maps.pending()?
                && !vm.continuing_pass()
                && !world::mapping_mode::world_subsystems_initializing(&vm)
                && ready.as_ref().is_none_or(|r| r.satisfied(&vm));
            if ready_after {
                ready_ticks += 1;
                if ready_ticks >= target_ticks {
                    break;
                }
            } else {
                ready_ticks = 0;
            }
            if burst
                .on_tick(
                    Instant::now(),
                    now.elapsed(),
                    busy || !ready_after,
                    false,
                    !vm.tasks.is_empty(),
                    !vm.ext.jobs.is_empty(),
                )
                .is_some_and(|s| matches!(s.reason, FastInitExitReason::Timeout))
            {
                anyhow::bail!("timed out after {timeout_secs}s waiting for readiness");
            }
            if !vm.ext.jobs.is_empty() {
                std::thread::sleep(Duration::from_millis(2));
            } else {
                std::thread::yield_now();
            }
        }
        vm.set_fast_init_tick_budget_scale(1.0);
        natives::rust_g::reset_round();
        Ok(ticks)
    }));
    natives::rust_g::reset_round();

    let rt_errs = metrics::global().runtime_errors();
    let vm_defects = metrics::global().vm_defects();
    let save_warns = metrics::global().binary_savefile_warnings();
    match run_result {
        Ok(Ok(ticks)) => {
            if rt_errs > max_runtime_errors || vm_defects > 0 || save_warns > 0 {
                eprintln!(
                    "[shadow-boot] FAIL runtime_errors={rt_errs} vm_defects={vm_defects} save_warnings={save_warns}"
                );
                return Ok(1);
            }
            eprintln!(
                "[shadow-boot] PASS elapsed_ms={} ticks={ticks} runtime_errors={rt_errs} vm_defects={vm_defects} save_warnings={save_warns}",
                t0.elapsed().as_millis()
            );
            Ok(0)
        }
        Ok(Err(err)) => {
            eprintln!(
                "[shadow-boot] FAIL runtime_errors={rt_errs} vm_defects={vm_defects} save_warnings={save_warns}: {err:#}"
            );
            Ok(1)
        }
        Err(payload) => {
            if payload.is::<standby::WorldReboot>() {
                if let Some(reason) = standby::take_last_abort_reason() {
                    if rt_errs > max_runtime_errors || vm_defects > 0 || save_warns > 0 {
                        eprintln!(
                            "[shadow-boot] FAIL runtime_errors={rt_errs} vm_defects={vm_defects} save_warnings={save_warns} before sandbox_boundary={reason}"
                        );
                        return Ok(1);
                    }
                    eprintln!(
                        "[shadow-boot] SKIPPED sandbox_boundary={reason} elapsed_ms={} runtime_errors={rt_errs} vm_defects={vm_defects} save_warnings={save_warns}",
                        t0.elapsed().as_millis()
                    );
                    return Ok(2);
                }
                eprintln!(
                    "[shadow-boot] FAIL runtime_errors={rt_errs} vm_defects={vm_defects} save_warnings={save_warns}: world requested reboot during startup"
                );
                return Ok(1);
            }
            let msg = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("shadow-boot panicked");
            eprintln!("[shadow-boot] PANIC: {msg}");
            Ok(1)
        }
    }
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

mod runtime;
use runtime::run;

static START_EXE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
static DRAINED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static MEMLIMIT_EXCEEDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Canonical path of the binary that booted this process (for staged-upgrade detection).
static BOOT_EXE_CANONICAL: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
/// The working directory dmrun started in (run() changes to the game's directory).
static START_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
/// The world being run (startup(null) runs it again).
pub static START_DME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
/// Set when serving players: world.Reboot() then restarts the process.
static SERVING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Round identity in Unix milliseconds. Strictly advances on warm promotion.
pub static BOOT_TIME: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub fn advance_boot_time() -> u64 {
    use std::sync::atomic::Ordering::*;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let prev = BOOT_TIME
        .try_update(AcqRel, Acquire, |v| Some(now.max(v.saturating_add(1))))
        .unwrap();
    let boot = now.max(prev.saturating_add(1));
    metrics::init_boot(boot);
    boot
}

/// `--trusted`: like DreamDaemon's -trusted, the game may run shell() and startup().
pub fn trusted() -> bool {
    ops_guards::security_mode() == ops_guards::SecurityMode::Trusted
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
        return rollout::round_end_drain_armed();
    }
    if rollout::round_end_drain_armed() {
        return true;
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
        byond_native::listener::handover::prepare(&mut command);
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
        if ops_guards::once_mode() {
            eprintln!("[dmrun] world.Reboot(): --once set, exiting cleanly");
            exit_world(0, None);
        }
        eprintln!("[dmrun] world.Reboot(): restarting");
        if rollout::round_end_drain_armed()
            && metrics::global().binary_savefile_warnings() == 0
        {
            eprintln!("[dmrun] world.Reboot(): handing off to Studio for armed round-end upgrade");
            rollout::notify_draining_round_end();
            std::process::exit(dmrun_core::deployment::DRAINED);
        }
        #[cfg(windows)]
        if rollout::studio_logs() {
            use dmrun_core::deployment::{REBOOT_CHANNEL, REBOOT_PROTOCOL, REBOOT_REQUESTED};
            if std::env::var(REBOOT_CHANNEL).as_deref() == Ok(REBOOT_PROTOCOL) {
                // A held candidate that exits before verification is rejected.
                // Only Studio can continue an accepted generation.
                std::process::exit(REBOOT_REQUESTED);
            }
        }
        if let Some(code) = standby::configured_reboot_exit_code() {
            eprintln!("[dmrun] exiting with code {code} for supervisor restart (DMRUN_REBOOT_EXIT_CODE)");
            std::process::exit(code);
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
    BOOT_TIME.store(boot_time,std::sync::atomic::Ordering::Release);
    metrics::init_boot(boot_time);
    let args: Vec<String> = std::env::args().collect();
    #[cfg(feature = "view-quic")]
    if args.get(1).is_some_and(|arg| arg == "view-quic-proxy") { return net::view_rescue_quic::proxy(); }
    if args.iter().skip(1).any(|arg| arg == "--help" || arg == "-h") {
        println!("{}", usage(Some(&args[1])));
        return Ok(());
    }
    if args.get(1).is_some_and(|arg| arg == "--version" || arg == "-V") {
        println!("dmrun {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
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
        (Some("shadow-boot"), _) => {
            ops_guards::init_from_args(&args)?;
            let cwd = std::env::current_dir()?;
            let settings = resolve_run_settings(&args, &cwd, |k| crate::settings::env_var(k).ok())?;
            let code = shadow_boot(settings, &args)?;
            if code != 0 {
                std::process::exit(code);
            }
            Ok(())
        }
        (Some("run"), _) => {
            #[cfg(unix)]
            byond_native::listener::handover::adopt_on_startup();
            validate_run_cli_flags(&args)?;
            ops_guards::init_from_args(&args)?;
            if let Some(admin_tok) = parse_cli_flag_str(&args, "--admin-token")? {
                std::env::set_var("DMRUN_ADMIN_TOKEN", admin_tok);
            }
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
            if MEMLIMIT_EXCEEDED.load(std::sync::atomic::Ordering::Acquire) {
                std::process::exit(ops_guards::MEMLIMIT_EXIT_CODE);
            }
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
            let workspace_readonly = has_flag("--workspace-readonly")
                || crate::settings::env_var("DMRUN_STUDIO_WORKSPACE_READONLY")
                    .ok()
                    .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"));
            let data_dir = PathBuf::from(arg_value("--data").unwrap_or_else(|| "data/dmrun-studio".into()));
            let web_dir = PathBuf::from(arg_value("--web").unwrap_or_else(|| "studio/dist".into()));
            let token = arg_value("--token").or_else(|| {
                crate::settings::env_var("DMRUN_STUDIO_TOKEN")
                    .ok()
                    .filter(|s| !s.is_empty())
            });
            let no_auth = has_flag("--no-auth");
            let reboot_exe = arg_value("--reboot-exe")
                .or_else(|| {
                    crate::settings::env_var("DMRUN_STUDIO_REBOOT_EXE")
                        .ok()
                        .filter(|s| !s.trim().is_empty())
                })
                .map(PathBuf::from);
            let auto_restart_idle_secs = arg_value("--auto-restart-idle")
                .or_else(|| crate::settings::env_var("DMRUN_STUDIO_AUTO_RESTART_IDLE").ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0);
            let auto_restart_on_round_swap = has_flag("--auto-restart-on-round-swap")
                || crate::settings::env_var("DMRUN_STUDIO_AUTO_RESTART_ON_ROUND_SWAP")
                    .ok()
                    .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"));
            let reboot_exit_code = match arg_value("--reboot-exit-code")
                .or_else(|| crate::settings::env_var("DMRUN_STUDIO_REBOOT_EXIT_CODE").ok())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                Some(raw) => {
                    let code = raw
                        .parse::<i32>()
                        .with_context(|| format!("invalid --reboot-exit-code '{raw}'"))?;
                    anyhow::ensure!(
                        (1..=125).contains(&code),
                        "--reboot-exit-code must be between 1 and 125 (got {code})"
                    );
                    Some(code)
                }
                None => None,
            };
            let preserve_children_on_restart = if has_flag("--preserve-children-on-restart") {
                Some(true)
            } else if has_flag("--no-preserve-children-on-restart") {
                Some(false)
            } else {
                match crate::settings::env_var("DMRUN_STUDIO_PRESERVE_CHILDREN") {
                    Ok(v) => match v.trim().to_ascii_lowercase().as_str() {
                        "1" | "true" | "yes" | "on" => Some(true),
                        "0" | "false" | "no" | "off" => Some(false),
                        _ => None,
                    },
                    Err(_) => None,
                }
            };
            let env_bool = |name: &str, default: bool| -> bool {
                match crate::settings::env_var(name) {
                    Ok(v) => match v.trim().to_ascii_lowercase().as_str() {
                        "1" | "true" | "yes" | "on" => true,
                        "0" | "false" | "no" | "off" => false,
                        _ => default,
                    },
                    Err(_) => default,
                }
            };
            let update_channel_raw = arg_value("--update-channel")
                .or_else(|| crate::settings::env_var("DMRUN_STUDIO_UPDATE_CHANNEL").ok())
                .unwrap_or_default();
            let update_channel =
                dmrun_studio::platform_update::UpdateChannel::parse(&update_channel_raw)?;
            let update_manifest_urls: Vec<String> = arg_value("--update-manifest-url")
                .or_else(|| crate::settings::env_var("DMRUN_STUDIO_UPDATE_MANIFEST_URL").ok())
                .map(|raw| {
                    raw.split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let update_poll_secs = arg_value("--update-poll-secs")
                .or_else(|| crate::settings::env_var("DMRUN_STUDIO_UPDATE_POLL_SECS").ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(120);
            let update_auto_web_client = if has_flag("--no-update-auto-web-client") {
                false
            } else if has_flag("--update-auto-web-client") {
                true
            } else {
                env_bool("DMRUN_STUDIO_UPDATE_AUTO_WEB_CLIENT", true)
            };
            let update_auto_engine = if has_flag("--no-update-auto-engine") {
                false
            } else if has_flag("--update-auto-engine") {
                true
            } else {
                env_bool("DMRUN_STUDIO_UPDATE_AUTO_ENGINE", true)
            };
            let client_dir = arg_value("--client-dir")
                .or_else(|| {
                    crate::settings::env_var("DMRUN_STUDIO_CLIENT_DIR")
                        .ok()
                        .filter(|s| !s.trim().is_empty())
                })
                .map(PathBuf::from);
            let client_verify_url = arg_value("--client-verify-url").or_else(|| {
                crate::settings::env_var("DMRUN_STUDIO_CLIENT_VERIFY_URL")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            });
            let releases_dir = arg_value("--releases-dir")
                .or_else(|| {
                    crate::settings::env_var("DMRUN_STUDIO_RELEASES_DIR")
                        .ok()
                        .filter(|s| !s.trim().is_empty())
                })
                .map(PathBuf::from);
            let game_active_link = arg_value("--game-active-link")
                .or_else(|| {
                    crate::settings::env_var("DMRUN_STUDIO_GAME_ACTIVE_LINK")
                        .ok()
                        .filter(|s| !s.trim().is_empty())
                })
                .map(PathBuf::from);
            let studio_active_link = arg_value("--studio-active-link")
                .or_else(|| {
                    crate::settings::env_var("DMRUN_STUDIO_STUDIO_ACTIVE_LINK")
                        .ok()
                        .filter(|s| !s.trim().is_empty())
                })
                .map(PathBuf::from);
            let update_keep_releases = arg_value("--update-keep-releases")
                .or_else(|| crate::settings::env_var("DMRUN_STUDIO_UPDATE_KEEP_RELEASES").ok())
                .and_then(|s| s.trim().parse::<usize>().ok())
                .unwrap_or(5);
            let update_auth_token = arg_value("--update-auth-token").or_else(|| {
                crate::settings::env_var("DMRUN_STUDIO_UPDATE_TOKEN")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            });
            let update_webhook_secret = arg_value("--update-webhook-secret").or_else(|| {
                crate::settings::env_var("DMRUN_STUDIO_UPDATE_WEBHOOK_SECRET")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            });
            let dmrun_bin = arg_value("--dmrun-bin")
                .map(PathBuf::from)
                .or_else(|| {
                    game_active_link
                        .as_ref()
                        .map(|dir| {
                            dir.join(if cfg!(windows) { "dmrun.exe" } else { "dmrun" })
                        })
                        .filter(|p| p.is_file())
                })
                .or_else(|| std::env::current_exe().ok());
            dmrun_studio::run(dmrun_studio::StudioConfig {
                bind,
                http_port,
                data_dir,
                workspace_root,
                workspace_readonly,
                web_dir,
                token,
                no_auth,
                dmrun_bin,
                atelier_handler: None,
                self_update: dmrun_studio::self_update::SelfUpdateConfig {
                    reboot_exe,
                    auto_restart_idle_secs,
                    auto_restart_on_round_swap,
                    reboot_exit_code,
                    preserve_children_on_restart,
                },
                platform_update: dmrun_studio::platform_update::PlatformUpdateConfig {
                    channel: update_channel,
                    manifest_urls: update_manifest_urls,
                    poll_interval_secs: update_poll_secs,
                    auto_apply_web_client: update_auto_web_client,
                    auto_apply_engine: update_auto_engine,
                    client_dir,
                    client_verify_url,
                    releases_dir,
                    game_active_link,
                    studio_active_link,
                    keep_releases: update_keep_releases,
                    auth_token: update_auth_token,
                    webhook_secret: update_webhook_secret,
                    platform_override: None,
                },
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
            eprintln!("DMRun\n{}", usage(None));
            std::process::exit(2);
        }
    }
}

/// The usage lines of one command, or all of them when it has none of its own.
fn usage(command: Option<&str>) -> String {
    let own: Vec<&str> = USAGE.iter().filter(|line| line.split(' ').nth(1) == command).copied().collect();
    let lines = if own.is_empty() { USAGE } else { &own };
    format!("usage: {}", lines.join("\n       "))
}

const USAGE: &[&str] = &[
    "dmrun init [path] [--force]",
    "dmrun atelier-index file.dme [--config <dmrun.toml>] [--lenient] [-D <define>]",
    "dmrun prewarm [file.dme] [--config <dmrun.toml>] [--lenient] [-D <define>]",
    "dmrun shadow-boot [file.dme] [--config <dmrun.toml>] [--lenient] [--allow-parse-errors] [-D <define>] [--timeout <secs>] [--ticks <n>] [--max-runtime-errors <n>]",
    "dmrun run [file.dme] [--config <dmrun.toml>] [--http 8380] [--ws <legacy-port>] [--byond-topic <port>] [--byond-native <port>] [--byond-rsc <file>] [--byond-hub <hub>] [--byond-hub-visibility auto|visible|hidden] [--byond-hub-visible|--no-byond-hub] [--byond-hub-password-file <path>] [--byond-hub-address <host:port>] [--ss14 <port>|--ss14-port <port>] [--ss14-client-pack <path>] [--ss14-auth optional|required|disabled] [--ss14-ckey-policy namespace|raw] [--ss14-auth-url <url>] [--ss14-hub <url>]... [--ss14-public-address <url>] [--ss14-data <dir>] [--ss14-tag <tag>]... [--ss14-desc <text>] [--ss14-preload-rsc|--no-ss14-preload-rsc] [--ultrasafe|--safe|--trusted] [--no-export-net] [--worldlog-rate N] [--log <file>] [--memlimit <auto|NN%|SIZE|off>] [--once] [--invisible] [--params <str>] [--allow-parse-errors] [--no-cache] [--fast-init|--no-fast-init] [--hot-reload|--watch] [--hot-reload-interval MS] [--hot-reload-reboot-types PATH[,PATH...]] [--hot-reload-reboot-on-new-vars] [--hot-reload-post-proc PROC] [--hot-reload-rollback-window-ms MS] [--hot-reload-rollback-threshold N] [--hot-reload-rollback-burst-ms MS] [--auto-reboot-idle SECS] [--behind-proxy] [--auth-mode legacy|email|email-verify|pubkey] [--asset-cdn-url <https-url>] [--hub [url|auto]]... [--hub-token <secret>] [--hub-token-file <path>] [--server-id <id>] [--server-name <name>] [--public-url <url>] [--web-url <url>] [--max-players N] [--max-conns-per-ip N] [--prune-icons-days DAYS] [--warm-next-round auto|snapshot|live|round-end|off] [--replay-dir <dir>] [--replay-checkpoint-interval N] [--record-replay <file.dmreplay>] [--replay <file.dmreplay> [--replay-verify]] [--save-snapshot <file.dmsnap>] [--load-snapshot <file.dmsnap> [--allow-snapshot-fallback]] [--map <file.dmm>]... [--start-paused]",
    "dmrun --replay-inspect <file.dmreplay>",
    "dmrun --snapshot-inspect <file.dmsnap>",
    "dmrun batch-diff [--dir tests/diff] [--manifest <file>] [--vm both|on|off] [--gc-verify] [--jobs N] [--ticks 5000] [--json] [--quiet] [names...]",
    "dmrun bridge <byond://host:port> (--auth <file> | --auth-profiles <manifest> | --guest | --named) [--bind <ip>] [--http 8380] [--ws <port>] [--preload-rsc <url>]",
    "dmrun sync [--http 8392]  (requires DMRUN_SYNC_TOKEN)",
    "dmrun studio [--bind 127.0.0.1] [--port 8400] [--workspace .] [--workspace-readonly] [--data data/dmrun-studio] [--web studio/dist] [--token <secret>|--no-auth] [--reboot-exe <path>] [--auto-restart-idle <secs>] [--auto-restart-on-round-swap] [--reboot-exit-code <1..125>] [--update-channel off|main|stable] [--update-manifest-url <url[,url...]>] [--update-poll-secs <secs>] [--client-dir <dir>] [--client-verify-url <url>] [--releases-dir <dir>] [--game-active-link <path>] [--studio-active-link <path>]",
    "dmrun hub [--bind 127.0.0.1] [--http 8385] [--data <dir>] [--web <dir>] [--servers <json>] [--byond-url <byond://host:port>]",
    "dmrun coverage <file.dme>",
];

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
            let expected_oldest = match tick % 5 {
                0 => Duration::from_millis(49),
                1 => Duration::from_millis(99),
                _ => Duration::ZERO,
            };
            assert_eq!(oldest, expected_oldest);
            let mut dispatch = now;
            while let Some(NetEvent::Input { conn, text }) = queue.pop(&mut slice, dispatch) {
                let seq = serde_json::from_str::<serde_json::Value>(&text).unwrap()["seq"].as_u64().unwrap();
                assert_eq!(seq, delivered[conn as usize]);
                assert!(oldest + (dispatch - now) < Duration::from_millis(120));
                delivered[conn as usize] += 1;
                dispatch += Duration::from_micros(250);
            }
            assert!(dispatch - now <= TICK / 3 + Duration::from_micros(250));
            if tick % 5 != 0 {
                assert!(queue.ready.is_empty(), "pending input after tick {tick}");
            }
        }
        assert_eq!(delivered, [64; CLIENTS]);
    }

    #[test]
    fn input_slice_enforces_tightened_deadlines_and_round_robin_fairness() {
        let start = Instant::now();
        let mut slice = InputSlice::new(start, TICK, 33, 33);
        assert_eq!(slice.soft_deadline, start + TICK / 5);
        assert_eq!(slice.hard_deadline, start + TICK / 3);

        // First event always makes forward progress, even past the hard deadline.
        assert!(slice.permits(start + TICK));

        // While processed < turns, hard_deadline bounds the first-turn pass (~16.7ms).
        slice.processed = 1;
        assert!(slice.permits(start + Duration::from_millis(15)));
        assert!(!slice.permits(start + Duration::from_millis(17)));

        // Repeats (processed >= turns) stop at the soft deadline (10ms).
        slice.processed = 33;
        assert!(slice.permits(start + Duration::from_millis(9)));
        assert!(!slice.permits(start + Duration::from_millis(10)));

        // 33 clients taking 1ms each split cleanly across two ticks in round-robin order.
        let mut queue = connected_queue(start);
        for conn in 0..33u64 {
            queue.push(start, NetEvent::Input { conn, text: r#"{"t":"move","dir":1}"#.into() });
        }
        let mut tick1 = InputSlice::new(start, TICK, 33, queue.ready.len());
        let mut t = start;
        let mut seen = Vec::new();
        while let Some(NetEvent::Input { conn, .. }) = queue.pop(&mut tick1, t) {
            seen.push(conn);
            t += Duration::from_millis(1);
        }
        assert_eq!(seen.len(), 17);
        assert_eq!(seen.first().copied(), Some(0));
        assert_eq!(seen.last().copied(), Some(16));

        let tick2_start = start + TICK;
        let mut tick2 = InputSlice::new(tick2_start, TICK, 33, queue.ready.len());
        let mut t2 = tick2_start;
        while let Some(NetEvent::Input { conn, .. }) = queue.pop(&mut tick2, t2) {
            seen.push(conn);
            t2 += Duration::from_millis(1);
        }
        assert_eq!(seen, (0..33u64).collect::<Vec<_>>());
        assert!(queue.ready.is_empty());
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
    fn native_mouse_hover_and_drag_coalesce_without_kicking_or_coalescing_clicks() {
        let now = Instant::now();
        let mut queue = InputQueue::default();
        let (tx, rx) = channel();
        queue.register_native(42, WsOut::from_native_channel(tx));
        let push = |queue: &mut InputQueue, text: &str| {
            queue.push(now, NetEvent::Input { conn: 42, text: text.to_owned() });
        };

        // 1000 rapid native_mouse_hover events coalesce to 1 and never close/kick DreamSeeker.
        for i in 0..1000 {
            push(&mut queue, &serde_json::json!({
                "t": "native_mouse_hover",
                "control": "mapwindow.map",
                "ix": i,
            }).to_string());
        }
        assert!(rx.try_recv().is_err(), "hover flood must not kick native client");
        assert_eq!(queue.lanes[&Some(42)].events.len(), 1);

        // Non-pointer native events are NEVER coalesced and keep strict FIFO order.
        let non_coalesced = [
            r#"{"t":"native_mouse_down","control":"mapwindow.map"}"#,
            r#"{"t":"native_click","control":"mapwindow.map"}"#,
            r#"{"t":"native_mouse_up","control":"mapwindow.map"}"#,
            r#"{"t":"native_mouse_drop","src_control":"mapwindow.map"}"#,
            r#"{"t":"native_mouse_left"}"#,
            r#"{"t":"command","text":"say {\"t\":\"native_mouse_hover\"}"}"#,
            r#"{"t":"native_verb","id":16,"args":[]}"#,
        ];
        for ev in non_coalesced {
            push(&mut queue, ev);
        }
        // Adjacent native_mouse_drag events coalesce onto each other, never onto prior verb.
        for i in 0..500 {
            push(&mut queue, &serde_json::json!({
                "t": "native_mouse_drag",
                "ix": i,
            }).to_string());
        }
        // A hover after drag does not coalesce across kinds.
        push(&mut queue, r#"{"t":"native_mouse_hover","ix":7}"#);
        assert!(rx.try_recv().is_err(), "drag+hover burst must not kick native client");

        let mut slice = InputSlice::new(now, TICK, 1, 1);
        let mut drained = Vec::new();
        while let Some(NetEvent::Input { text, .. }) = queue.pop(&mut slice, now) {
            drained.push(text);
        }
        assert_eq!(drained.len(), 1 + non_coalesced.len() + 2);
        let first: serde_json::Value = serde_json::from_str(&drained[0]).unwrap();
        assert_eq!((first["t"].as_str(), first["ix"].as_i64()), (Some("native_mouse_hover"), Some(999)));
        for (i, expected) in non_coalesced.iter().enumerate() {
            assert_eq!(drained[1 + i], *expected);
        }
        let drag: serde_json::Value = serde_json::from_str(&drained[1 + non_coalesced.len()]).unwrap();
        assert_eq!((drag["t"].as_str(), drag["ix"].as_i64()), (Some("native_mouse_drag"), Some(499)));
        let last: serde_json::Value = serde_json::from_str(&drained[2 + non_coalesced.len()]).unwrap();
        assert_eq!((last["t"].as_str(), last["ix"].as_i64()), (Some("native_mouse_hover"), Some(7)));

        // Even when the queue is full of real events, extra pointer updates drop silently without kicking.
        for _ in 0..MAX_PENDING_INPUTS {
            push(&mut queue, r#"{"t":"move","dir":1}"#);
        }
        push(&mut queue, r#"{"t":"native_mouse_hover","ix":1}"#);
        push(&mut queue, r#"{"t":"native_mouse_drag","ix":2}"#);
        assert!(rx.try_recv().is_err(), "pointer updates at queue cap must drop without kicking");
        assert!(!queue.lanes[&Some(42)].closing);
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
    fn fast_init_stays_active_during_master_init_gap_and_subsystem_init() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("master_init.dme");
        std::fs::write(
            &dme,
            r#"
/datum/controller/master
    var/current_initializing_subsystem = null
/datum/controller/subsystem
    var/initialized = 1
var/global/datum/controller/master/Master = new()
var/global/datum/controller/subsystem/SSatoms = new()
var/global/datum/controller/subsystem/SSmapping = new()
"#,
        )
        .unwrap();
        let (ctx, tree, _) = load(&dme, false, None).unwrap();
        let mut vm = interp::Vm::new(ctx, tree, dir.path().into(), HashMap::default());
        vm.boot(&[]).unwrap();

        assert!(!world::mapping_mode::world_subsystems_initializing(&vm));

        let master_sym = vm.sym_opt("Master").unwrap();
        let ssatoms_sym = vm.sym_opt("SSatoms").unwrap();
        let master = vm.globals.get(&master_sym).unwrap().clone();
        let ssatoms = vm.globals.get(&ssatoms_sym).unwrap().clone();
        vm.set_var(&master, "current_initializing_subsystem", ssatoms).unwrap();
        assert!(world::mapping_mode::world_subsystems_initializing(&vm));

        // While startup is still initializing, light idle ticks (e.g. Master.Initialize(10) gap)
        // must not prematurely terminate fast-init.
        let t0 = Instant::now();
        let mut burst = FastInitBurst::new(true, false, t0, Duration::from_secs(120));
        for i in 1..=40 {
            let keep = world::mapping_mode::world_subsystems_initializing(&vm);
            assert!(keep);
            assert_eq!(
                burst.on_tick(
                    t0 + Duration::from_millis(i),
                    Duration::from_millis(1),
                    keep,
                    false,
                    true,
                    false,
                ),
                None
            );
        }
        assert!(burst.is_active());

        // Clearing current_initializing_subsystem lets fast-init exit cleanly once idle.
        vm.set_var(&master, "current_initializing_subsystem", value::Value::Null).unwrap();
        assert!(!world::mapping_mode::world_subsystems_initializing(&vm));
        let mut exited = false;
        for i in 41..=80 {
            if let Some(summary) = burst.on_tick(
                t0 + Duration::from_millis(i),
                Duration::from_millis(1),
                false,
                false,
                true,
                false,
            ) {
                assert_eq!(summary.reason, FastInitExitReason::Idle);
                exited = true;
                break;
            }
        }
        assert!(exited && !burst.is_active());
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
        let m2 = dme_dir.join("station_b.dmp");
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

    #[test]
    fn purge_allocator_succeeds_without_panicking() {
        let ok = purge_allocator();
        #[cfg(all(target_os = "linux", feature = "jemalloc"))]
        assert!(ok, "jemalloc _rjem_mallctl tcache flush & arena purge should succeed");
        #[cfg(not(all(target_os = "linux", feature = "jemalloc")))]
        let _ = ok;
    }

    #[test]
    fn byond_hub_config_precedence_secret_file_validation_and_address_parsing() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path().join("cwd");
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::write(cwd.join("world.dme"), "").unwrap();
        std::fs::write(cwd.join("toml-pw.txt"), "toml-file-secret\n").unwrap();
        std::fs::write(cwd.join("cli-pw.txt"), "cli-file-secret\r\n").unwrap();
        std::fs::write(
            cwd.join("dmrun.toml"),
            r#"
[server]
dme = "world.dme"

[byond_hub]
hub = "Toml.Hub"
password_file = "toml-pw.txt"
visibility = "visible"
address = "toml.example.com:8382"
"#,
        )
        .unwrap();

        let args = |xs: &[&str]| xs.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();

        // 1. TOML values apply when CLI and env are unset; Debug masks password.
        let from_toml = resolve_run_settings(&args(&["dmrun", "run"]), &cwd, |_| None).unwrap();
        assert_eq!(from_toml.byond_hub.hub.as_deref(), Some("Toml.Hub"));
        assert_eq!(from_toml.byond_hub.password.as_deref(), Some("toml-file-secret"));
        assert_eq!(from_toml.byond_hub.visibility, ByondHubVisibility::Visible);
        assert_eq!(from_toml.byond_hub.address.as_deref(), Some("toml.example.com:8382"));
        assert!(!format!("{:?}", from_toml.byond_hub).contains("toml-file-secret"));

        // 2. Env overrides TOML.
        let from_env = resolve_run_settings(&args(&["dmrun", "run"]), &cwd, |k| match k {
            "DMRUN_BYOND_HUB" => Some("Env.Hub".into()),
            "DMRUN_BYOND_HUB_VISIBILITY" => Some("hidden".into()),
            "DMRUN_BYOND_HUB_PASSWORD" => Some("env-secret".into()),
            "DMRUN_BYOND_HUB_ADDRESS" => Some("env.example.com:9000".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(from_env.byond_hub.hub.as_deref(), Some("Env.Hub"));
        assert_eq!(from_env.byond_hub.password.as_deref(), Some("env-secret"));
        assert_eq!(from_env.byond_hub.visibility, ByondHubVisibility::Hidden);
        assert_eq!(from_env.byond_hub.address.as_deref(), Some("env.example.com:9000"));

        // 3. CLI overrides Env and TOML; positional DME skips BYOND hub flag values.
        let cli_args = args(&[
            "dmrun",
            "run",
            "--byond-hub",
            "Exadv1/SpaceStation13",
            "--byond-hub-visible",
            "--byond-hub-password-file",
            "cli-pw.txt",
            "--byond-hub-address",
            "cli.example.com:7777",
            "world.dme",
        ]);
        validate_run_cli_flags(&cli_args).unwrap();
        assert_eq!(find_run_positional_dme(&cli_args), Some(PathBuf::from("world.dme")));
        let from_cli = resolve_run_settings(&cli_args, &cwd, |k| match k {
            "DMRUN_BYOND_HUB" => Some("Env.Hub".into()),
            "DMRUN_BYOND_HUB_VISIBILITY" => Some("hidden".into()),
            "DMRUN_BYOND_HUB_PASSWORD" => Some("env-secret".into()),
            "DMRUN_BYOND_HUB_ADDRESS" => Some("env.example.com:9000".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(from_cli.byond_hub.hub.as_deref(), Some("Exadv1/SpaceStation13"));
        assert_eq!(from_cli.byond_hub.password.as_deref(), Some("cli-file-secret"));
        assert_eq!(from_cli.byond_hub.visibility, ByondHubVisibility::Visible);
        assert_eq!(from_cli.byond_hub.address.as_deref(), Some("cli.example.com:7777"));

        // 4. --no-byond-hub forces Hidden; plaintext --byond-hub-password CLI flag is rejected.
        let hidden_args = args(&["dmrun", "run", "--byond-hub-visible", "--no-byond-hub", "world.dme"]);
        validate_run_cli_flags(&hidden_args).unwrap();
        let hidden = resolve_run_settings(&hidden_args, &cwd, |_| None).unwrap();
        assert_eq!(hidden.byond_hub.visibility, ByondHubVisibility::Hidden);
        assert!(validate_run_cli_flags(&args(&["dmrun", "run", "--byond-hub-password", "leak"])).is_err());

        // 5. Invalid visibility rejected.
        assert!(
            resolve_run_settings(
                &args(&["dmrun", "run", "--byond-hub-visibility", "bogus"]),
                &cwd,
                |_| None,
            )
            .is_err()
        );

        // 6. Address parser handles IPv4, hostname, IPv6, port-only, and byond:// prefix.
        assert_eq!(parse_byond_hub_address("play.example.com:8382"), (Some("play.example.com"), Some(8382)));
        assert_eq!(parse_byond_hub_address("play.example.com"), (Some("play.example.com"), None));
        assert_eq!(parse_byond_hub_address("[2001:db8::1]:8382"), (Some("2001:db8::1"), Some(8382)));
        assert_eq!(parse_byond_hub_address("byond://1.2.3.4:7777/"), (Some("1.2.3.4"), Some(7777)));
        assert_eq!(parse_byond_hub_address(":8382"), (None, Some(8382)));
        assert_eq!(parse_byond_hub_address(""), (None, None));
    }

    #[test]
    fn input_queue_prioritizes_turn_and_moves_over_topic_storm() {
        let mut q = InputQueue::default();
        let now = Instant::now();
        for conn in 1..=70u64 {
            let out = net::WsOut::test_browser_ext2();
            q.push(now, net::NetEvent::Connect {
                conn,
                login: net::Login {
                    key: format!("Crew_{conn}"),
                    locale: "zh-Hans".into(),
                    address: "127.0.0.1".into(),
                    cid: format!("{conn}"),
                    token: String::new(),
                    view_delta: true,
                },
                out,
            });
        }
        let mut drain_slice = InputSlice::new(now, Duration::from_secs(1), 70, 70);
        while q.pop(&mut drain_slice, now).is_some() {}

        for conn in 1..=20u64 {
            for k in 0..20 {
                q.push(now, net::NetEvent::Input {
                    conn,
                    text: format!(r#"{{"t":"topic","href":"?src=0x1;action=slider;val={k}"}}"#),
                });
            }
            q.push(now, net::NetEvent::Input { conn, text: r#"{"t":"move","dir":1}"#.into() });
        }
        for conn in 21..=70u64 {
            q.push(now, net::NetEvent::Input { conn, text: r#"{"t":"move","dir":4}"#.into() });
        }
        #[cfg(unix)]
        {
            let (turn_tx, _turn_rx) = std::sync::mpsc::channel();
            q.push(now, net::NetEvent::Turn(turn_tx));
        }

        let mut slice = InputSlice::new(now, Duration::from_millis(50), 70, 70);
        let mut sim_now = now;
        #[cfg(unix)]
        let mut turn_pop_idx: Option<usize> = None;
        let mut moves_served = 0usize;
        let mut topics_served = 0usize;
        #[cfg_attr(not(unix), allow(unused_variables, unused_assignments))]
        let mut pops = 0usize;
        while let Some(ev) = q.pop(&mut slice, sim_now) {
            pops += 1;
            match ev {
                #[cfg(unix)]
                net::NetEvent::Turn(_) => turn_pop_idx = Some(pops),
                net::NetEvent::Input { text, .. } if text.contains("\"t\":\"topic\"") => {
                    topics_served += 1;
                    sim_now += Duration::from_micros(600);
                }
                net::NetEvent::Input { text, .. } if text.contains("\"t\":\"move\"") => {
                    moves_served += 1;
                    sim_now += Duration::from_micros(40);
                }
                _ => {}
            }
        }
        #[cfg(unix)]
        assert_eq!(turn_pop_idx, Some(1), "NetEvent::Turn accept gate must pop before player lanes");
        assert_eq!(moves_served, 70, "all 70 player moves must be served without topic-storm starvation");
        assert!(topics_served > 0 && topics_served <= 16);
    }

    #[test]
    fn ss14_cli_flags_default_off_and_resolve_all_options() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path().to_path_buf();
        let dme = cwd.join("world.dme");
        std::fs::write(&dme, "").unwrap();
        let args = |slice: &[&str]| slice.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();

        // 1. Default OFF when no --ss14 / --ss14-port / DMRUN_SS14_PORT provided.
        let bare = args(&["dmrun", "run", "world.dme"]);
        validate_run_cli_flags(&bare).unwrap();
        let resolved_off = resolve_run_settings(&bare, &cwd, |_| None).unwrap();
        assert!(resolved_off.ss14.is_none());

        // 2. Full CLI flags including repeatable --ss14-hub and --no-ss14-preload-rsc.
        let full = args(&[
            "dmrun",
            "run",
            "world.dme",
            "--ss14",
            "1212",
            "--ss14-client-pack",
            "pack/Content.Client.zip",
            "--ss14-auth",
            "required",
            "--ss14-ckey-policy",
            "raw",
            "--ss14-auth-url",
            "https://auth.example.com/",
            "--ss14-hub",
            "https://hub1.example.com/",
            "--ss14-hub",
            "https://hub2.example.com/",
            "--ss14-public-address",
            "ss14://play.example.com:1212/",
            "--ss14-data",
            "ss14_state",
            "--ss14-tag",
            "lang:zh-Hans",
            "--ss14-tag",
            "rp:med",
            "--ss14-desc",
            "TianGuan13 Live SS14 Server",
            "--server-name",
            "TianGuan13 SS14 Live Test",
            "--no-ss14-preload-rsc",
        ]);
        validate_run_cli_flags(&full).unwrap();
        let resolved = resolve_run_settings(&full, &cwd, |_| None).unwrap();
        assert_eq!(
            resolved.server_name.as_deref(),
            Some("TianGuan13 SS14 Live Test")
        );
        let cfg = resolved.ss14.expect("ss14 enabled");
        assert_eq!(cfg.port, 1212);
        assert_eq!(cfg.client_pack, cwd.join("pack/Content.Client.zip"));
        assert_eq!(cfg.auth_mode, dmrun_ss14::http::AuthMode::Required);
        assert_eq!(cfg.ckey_policy, net::ss14::Ss14CkeyPolicy::Raw);
        assert_eq!(cfg.auth_server_url, "https://auth.example.com/");
        assert_eq!(
            cfg.hub_urls,
            vec!["https://hub1.example.com/", "https://hub2.example.com/"]
        );
        assert_eq!(
            cfg.public_address.as_deref(),
            Some("ss14://play.example.com:1212/")
        );
        assert_eq!(cfg.data_dir, Some(cwd.join("ss14_state")));
        assert_eq!(cfg.tags, vec!["lang:zh-Hans", "rp:med"]);
        assert_eq!(cfg.desc, "TianGuan13 Live SS14 Server");
        assert!(!cfg.preload_rsc);

        // 3. Env var fallback + --ss14-preload-rsc override.
        let env_args = args(&["dmrun", "run", "world.dme", "--ss14-preload-rsc"]);
        validate_run_cli_flags(&env_args).unwrap();
        let from_env = resolve_run_settings(&env_args, &cwd, |k| match k {
            "DMRUN_SS14_PORT" => Some("1215".into()),
            "DMRUN_SS14_AUTH" => Some("disabled".into()),
            "DMRUN_SS14_HUB" => Some("https://h1.test/,https://h2.test/".into()),
            "DMRUN_SS14_TAGS" => Some("lang:zh-Hans, rp:med, lang:zh-Hans".into()),
            "DMRUN_SS14_DESC" => Some("Env SS14 description".into()),
            "DMRUN_SS14_PRELOAD_RSC" => Some("0".into()),
            "DMRUN_SERVER_NAME" => Some("Env SS14 Server".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(from_env.server_name.as_deref(), Some("Env SS14 Server"));
        let env_cfg = from_env.ss14.expect("ss14 from env");
        assert_eq!(env_cfg.port, 1215);
        assert_eq!(env_cfg.auth_mode, dmrun_ss14::http::AuthMode::Disabled);
        assert_eq!(env_cfg.ckey_policy, net::ss14::Ss14CkeyPolicy::Namespace);
        assert_eq!(env_cfg.hub_urls, vec!["https://h1.test/", "https://h2.test/"]);
        assert_eq!(env_cfg.tags, vec!["lang:zh-Hans", "rp:med"]);
        assert_eq!(env_cfg.desc, "Env SS14 description");
        assert!(env_cfg.preload_rsc, "explicit CLI --ss14-preload-rsc overrides env");
    }
}
