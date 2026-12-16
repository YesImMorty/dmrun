//! Only the listener/control baton crosses threads. VM addresses must stay stable
//! for the lifetime of suspended corosensei stacks.
use crate::{interp::Vm, metrics, net, replay, snapshot};
use anyhow::{Context, Result};
use dm::dependencies::{Dependencies, FileStamp};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering::*},
        mpsc, Arc, OnceLock, RwLock,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Mode {
    Off,
    Auto,
    Snapshot,
    Live,
}
static MODE: OnceLock<Mode> = OnceLock::new();
static ARM: AtomicBool = AtomicBool::new(false);
pub fn arm() {
    ARM.store(true, Release);
}
pub fn configure(args: &[String]) -> Result<Mode> {
    let raw = crate::parse_cli_flag_str(args, "--warm-next-round")?
        .or_else(|| crate::settings::env_var("DMRUN_WARM_NEXT_ROUND").ok());
    let mode = match raw.as_deref().unwrap_or("auto") {
        "off" => Mode::Off,
        "auto" => Mode::Auto,
        "snapshot" => Mode::Snapshot,
        "live" => Mode::Live,
        _ => anyhow::bail!("--warm-next-round expects auto|snapshot|live|off"),
    };
    let _ = MODE.set(mode);
    Ok(mode)
}
pub fn enabled() -> bool {
    MODE.get().is_some_and(|m| *m != Mode::Off)
}
pub struct WorldReboot;
pub fn request_reboot() -> ! {
    std::panic::resume_unwind(Box::new(WorldReboot))
}

type Initial = Arc<RwLock<Arc<Vec<u8>>>>;
static INITIAL: OnceLock<Initial> = OnceLock::new();
pub fn native_view(view: Vec<u8>) -> Initial {
    INITIAL.get_or_init(|| Arc::new(RwLock::new(Arc::new(view)))).clone()
}

#[derive(Default, Clone)]
pub struct BootReadTracker(HashMap<PathBuf, Option<FileStamp>>);
thread_local! {
    static READS: RefCell<Option<BootReadTracker>>=const{RefCell::new(None)};
    static DEPS: RefCell<Option<Arc<Dependencies>>>=const{RefCell::new(None)};
}
pub fn remember(d: Arc<Dependencies>) {
    if enabled() {
        DEPS.set(Some(d));
    }
}
pub fn stamp(path: &Path) -> Option<FileStamp> {
    FileStamp::from_metadata(&path.metadata().ok()?)
}
pub fn opened(path: &Path) {
    READS.with_borrow_mut(|r| {
        if let Some(r) = r {
            r.record(path);
        }
    });
}
impl BootReadTracker {
    pub fn record(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        self.0.entry(path.clone()).or_insert_with(|| stamp(&path));
    }
    pub fn begin() {
        if enabled() {
            READS.set(Some(Self::default()));
        }
    }
    pub fn finish() -> Self {
        READS.take().unwrap_or_default()
    }
    fn current(&self) -> bool {
        self.0.iter().all(|(p, s)| stamp(p) == *s)
    }
}
pub struct Sources {
    stamps: BootReadTracker,
    _deps: Option<Arc<Dependencies>>,
}
impl Sources {
    pub fn new(dme: &Path, toml: Option<&Path>, ctx: &dm::Context) -> Self {
        let mut stamps = BootReadTracker::default();
        let deps = DEPS.take();
        if let Some(d) = &deps {
            for p in d.included_files() {
                stamps.record(p);
            }
            for (_, p) in d.resolved_resources() {
                if let Some(path) = p {
                    stamps.record(path);
                }
            }
        }
        ctx.clone_file_list().for_each(|p| {
            if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dm")) {
                stamps.record(p);
            }
        });
        stamps.record(dme);
        if let Some(t) = toml {
            stamps.record(t);
        }
        for name in ["dmrun.toml", "dmrun.json"] {
            stamps.record(&dme.with_file_name(name));
        }
        Self { stamps, _deps: deps }
    }
    fn valid(&self) -> bool {
        self.stamps.current() && !crate::staged_binary_pending()
    }
}

type Factory = Arc<dyn Fn() -> Result<Box<Vm>> + Send + Sync>;
type Drive = Box<dyn FnMut(&mut Vm, &mut Planner, Option<Instant>) -> Result<()> + Send>;
fn reboot_message(warm: bool, previous_boot: u64, count: usize) -> String {
    let mut notice = serde_json::json!({"t":"reboot","warm":warm,"previous_boot":previous_boot});
    if warm {
        notice["retry_after_ms"] = 40.into();
        notice["jitter_ms"] = count.saturating_mul(2).clamp(120, 600).into();
    }
    notice.to_string()
}

pub(crate) fn notify_reboot(outputs: impl ExactSizeIterator<Item = net::WsOut>, warm: bool) {
    let previous = crate::BOOT_TIME.load(Acquire);
    let msg = reboot_message(warm, previous, outputs.len());
    if warm {
        net::admission::announce_promotion(previous);
    }
    for out in outputs {
        let _ = out.send(msg.clone());
        let _ = out.send(net::CLOSE.into());
    }
}

pub struct WorldBaton {
    // Only transport handles, drained before the new boot ID is installed.
    closing: Vec<net::WsOut>,
    drive: Drive,
    planner: Planner,
    sources: Sources,
    input: Option<Arc<std::sync::Mutex<crate::InputQueue>>>,
    swap: Option<Instant>,
}
pub struct Planner {
    mode: Mode,
    make: Factory,
    maps: Vec<PathBuf>,
    reads: BootReadTracker,
    image: Option<snapshot::Golden>,
    live: Option<Candidate>,
    armed: bool,
    pub boot_seed: Option<u64>,
}
struct Candidate {
    ready: mpsc::Receiver<(BootReadTracker, Duration)>,
    baton: mpsc::Sender<WorldBaton>,
    worker: thread::JoinHandle<Result<Exit>>,
    built: Option<BootReadTracker>,
}
enum Exit {
    Done,
    Next(thread::JoinHandle<Result<Exit>>),
}
impl Planner {
    pub fn poll(&mut self) {
        let m = metrics::global();
        if self.mode == Mode::Off {
            return;
        }
        if ARM.swap(false, AcqRel) {
            self.armed = true;
        }
        if self.live.is_none()
            && (self.armed || self.mode == Mode::Live || (self.mode == Mode::Auto && self.image.is_none()))
        {
            self.armed = false;
            match self.spawn() {
                Ok(c) => {
                    self.live = Some(c);
                    m.warm_standby_state.store(1, Relaxed);
                }
                Err(e) => {
                    eprintln!("[standby] spawn failed: {e}");
                    self.mode = Mode::Snapshot;
                }
            }
        }
        if let Some(c) = &mut self.live {
            if c.built.is_none() {
                match c.ready.try_recv() {
                    Ok((reads, elapsed)) => {
                        c.built = Some(reads);
                        m.warm_standby_state.store(3, Relaxed);
                        m.warm_standby_build_ms.store(elapsed.as_millis() as u64, Relaxed);
                        eprintln!("[standby] live ready in {elapsed:?}");
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.live = None;
                        self.mode = Mode::Snapshot;
                        m.warm_standby_state
                            .store(if self.image.is_some() { 2 } else { 0 }, Relaxed);
                        eprintln!("[standby] candidate aborted");
                    }
                    _ => {}
                }
            }
        }
    }
    fn spawn(&self) -> Result<Candidate> {
        let make = self.make.clone();
        let maps = self.maps.clone();
        let (tx, ready) = mpsc::channel();
        let (baton, rx) = mpsc::channel::<WorldBaton>();
        let generation = metrics::global().round_number.load(Relaxed) + 1;
        let worker = thread::Builder::new()
            .name(format!("dmrun-world-gen-{generation}"))
            .stack_size(16 << 20)
            .spawn(move || {
                let start = Instant::now();
                BootReadTracker::begin();
                let mut vm = make()?;
                vm.standby_mode = true;
                replay::seed_rng(replay::generate_seed());
                let build = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
                    vm.boot(&maps)?;
                    let ready = crate::readiness::Signal::configured(&vm)?;
                    let mut burst = crate::FastInitBurst::new(true, false, start, Duration::from_secs(90));
                    vm.set_fast_init_tick_budget_scale(crate::FAST_INIT_TICK_BUDGET_SCALE);
                    while burst.is_active() {
                        let busy = vm.startup_maps.pending()?
                            || vm.continuing_pass()
                            || crate::world::mapping_mode::world_subsystems_initializing(&vm)
                            || ready.as_ref().is_some_and(|r| !r.satisfied(&vm));
                        // Sleeping controller loops are a parked lobby, not work to spin on.
                        if !busy && vm.ext.jobs.is_empty() {
                            break;
                        }
                        let now = Instant::now();
                        vm.tick_start = now;
                        vm.tick();
                        if burst
                            .on_tick(
                                Instant::now(),
                                now.elapsed(),
                                busy,
                                false,
                                !vm.tasks.is_empty(),
                                !vm.ext.jobs.is_empty(),
                            )
                            .is_some_and(|s| matches!(s.reason, crate::FastInitExitReason::Timeout))
                        {
                            anyhow::bail!("standby init timeout")
                        }
                        if !vm.ext.jobs.is_empty() {
                            thread::sleep(Duration::from_millis(1));
                        }
                    }
                    vm.set_fast_init_tick_budget_scale(1.);
                    Ok(())
                }));
                match build {
                    Ok(r) => r?,
                    Err(_) => return Ok(Exit::Done),
                }
                if tx.send((BootReadTracker::finish(), start.elapsed())).is_err() {
                    return Ok(Exit::Done);
                }
                let Ok(mut b) = rx.recv() else { return Ok(Exit::Done) };
                b.planner.boot_seed = replay::active_rng_seed();
                vm.standby_mode = false;
                replay::seed_rng(replay::generate_seed());
                b.drive(vm)
            })?;
        Ok(Candidate {
            ready,
            baton,
            worker,
            built: None,
        })
    }
}
/// Open the listener gate only after resetting the resource cache, status
/// document, replay checkpoints and per-round host state.
pub(crate) fn admit_promoted(vm: &Vm, start: Instant) {
    let m = metrics::global();
    let boot = crate::BOOT_TIME.load(Acquire);
    vm.ext.sf.io_flush_all();
    net::probe().set_ready(0, 0, f64::from(vm.tick_lag()) * 100.);
    net::admission::set_initializing(false);
    net::admission::finish_round_swap();
    let elapsed = start.elapsed();
    m.warm_standby_swaps_total.fetch_add(1, Relaxed);
    m.warm_standby_swap_ms.store(elapsed.as_millis() as u64, Relaxed);
    eprintln!(
        "[standby] promoted boot={boot} swap_us={} round={}",
        elapsed.as_micros(),
        m.round_number.load(Relaxed)
    );
}
impl WorldBaton {
    fn drive(mut self, mut vm: Box<Vm>) -> Result<Exit> {
        loop {
            let m = metrics::global();
            let promoted = self.swap.take();
            if promoted.is_some() {
                notify_reboot(self.closing.drain(..), true);
                net::admission::drain(Duration::from_millis(20));
                if let Some(q) = &self.input {
                    q.lock().unwrap().clear_for_new_round();
                }
                crate::advance_boot_time();
                m.begin_new_round();
                if let Some(initial) = INITIAL.get() {
                    let (rx, ry) = vm.world_view_extent();
                    let [x, y, w, h] = [vm.maxx, vm.maxy, rx, ry].map(|n| n.clamp(0, 65535) as u16);
                    *initial.write().unwrap() = Arc::new(crate::world::native_view::encode_view_resize(x, y, w, h, 1));
                }
                vm.tick_start = Instant::now();
            }
            self.planner.poll();
            let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                (self.drive)(&mut vm, &mut self.planner, promoted)
            }));
            match run {
                Ok(r) => {
                    r?;
                    return Ok(Exit::Done);
                }
                Err(p) if p.is::<WorldReboot>() => {}
                Err(p) => std::panic::resume_unwind(p),
            }
            self.swap = Some(Instant::now());
            net::admission::begin_round_swap();
            net::probe().reset_for_new_round();
            self.closing.extend(vm.clients.values().map(|c| c.out.clone()));
            replay::finish_for_reboot(&vm)?;
            crate::replay_visual::finish(&mut vm)?;
            vm.finish_world();
            vm.flush_extension_audit();
            vm.flush_savefiles_at_exit().map_err(|e| anyhow::anyhow!(e.msg))?;
            crate::profiler::detach_round(&mut vm);
            let resources = vm.compiled_resources.clone();
            let cache = vm.ext.rsc_cache.clone();
            let native = vm.ext.native_resources.clone();
            drop(vm);
            crate::world::topic::reset_round();
            crate::world::view::reset_round();
            crate::icons::reset_round();
            crate::natives::rust_g::reset_round();
            self.planner.poll();
            let p = &mut self.planner;
            let valid =
                p.mode != Mode::Off && !net::admission::verifying() && self.sources.valid() && p.reads.current();
            if valid {
                if let Some(c) = p
                    .live
                    .take()
                    .filter(|c| c.built.as_ref().is_some_and(BootReadTracker::current))
                {
                    let worker = c.worker;
                    match c.baton.send(self) {
                        Ok(()) => return Ok(Exit::Next(worker)),
                        Err(e) => self = e.0,
                    }
                    crate::begin_reboot();
                    notify_reboot(self.closing.into_iter(), false);
                    crate::reboot()
                }
                if let Some(image) = &p.image {
                    p.boot_seed = image.seed;
                    if let Ok(mut next) = (p.make)() {
                        next.ext.rsc_cache = cache;
                        next.ext.native_resources = native;
                        if snapshot::restore_in_memory(&mut next, image, resources, true).is_ok() {
                            vm = next;
                            continue;
                        }
                    }
                }
            }
            if p.mode != Mode::Off {
                m.warm_standby_invalidations_total.fetch_add(1, Relaxed);
                eprintln!("[standby] invalidated or unavailable, restarting process");
            }
            crate::begin_reboot();
            notify_reboot(self.closing.into_iter(), false);
            crate::reboot();
        }
    }
}

pub(super) fn serve(
    vm: Box<Vm>,
    mode: Mode,
    maps: Vec<PathBuf>,
    sources: Sources,
    reads: BootReadTracker,
    input: Option<Arc<std::sync::Mutex<crate::InputQueue>>>,
    make: Factory,
    drive: Drive,
) -> Result<()> {
    let m = metrics::global();
    let start = Instant::now();
    let ready = !vm.startup_maps.pending()?
        && !crate::world::mapping_mode::world_subsystems_initializing(&vm)
        && crate::readiness::Signal::configured(&vm)?
            .as_ref()
            .is_none_or(|r| r.satisfied(&vm));
    let image = if ready && matches!(mode, Mode::Snapshot | Mode::Auto) {
        match snapshot::capture_in_memory(&vm) {
            Ok(s) => Some(s),
            Err(e) => {
                eprintln!("[standby] snapshot unavailable: {e}");
                None
            }
        }
    } else {
        None
    };
    if let Some(i) = &image {
        m.warm_standby_state.store(2, Relaxed);
        m.warm_standby_bytes.store(i.bytes.len() as u64, Relaxed);
        m.warm_standby_build_ms
            .store(start.elapsed().as_millis() as u64, Relaxed);
        eprintln!("[standby] snapshot ready {} bytes", i.bytes.len());
    }
    let b = WorldBaton {
        closing: Vec::new(),
        drive,
        planner: Planner {
            mode,
            make,
            maps,
            reads,
            image,
            live: None,
            armed: false,
            boot_seed: None,
        },
        sources,
        input,
        swap: None,
    };
    let mut exit = b.drive(vm)?;
    while let Exit::Next(worker) = exit {
        exit = match worker.join() {
            Ok(r) => r.context("promoted world")?,
            Err(p) => std::panic::resume_unwind(p),
        };
    }
    Ok(())
}

#[test]
fn warm_jitter_tracks_population_and_is_capped() {
    for (players, delay) in [(0, 120), (200, 400), (400, 600), (usize::MAX, 600)] {
        let notice: serde_json::Value = serde_json::from_str(&reboot_message(true, 7, players)).unwrap();
        assert_eq!(notice["jitter_ms"], delay);
    }
}
