//! Tick-side work is bounded to counters, a time window and a nonblocking
//! handoff. Only the incident worker serializes, publishes and prunes files.
use crate::{interp::Vm, metrics, profiler};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    cell::Cell,
    collections::{BinaryHeap, VecDeque},
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering::*},
        mpsc::{self, SyncSender},
        OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub enabled: Option<bool>,
    pub history_secs: u64,
    pub overrun_ratio: f64,
    pub absolute_spike_ms: f64,
    pub cooldown_secs: u64,
    pub max_incidents: usize,
    pub max_disk_mib: u64,
    pub dir: Option<PathBuf>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: None,
            history_secs: 30,
            overrun_ratio: 2.,
            absolute_spike_ms: 150.,
            cooldown_secs: 60,
            max_incidents: 20,
            max_disk_mib: 256,
            dir: None,
        }
    }
}

static ENABLED: AtomicBool = AtomicBool::new(false);
static MANUAL: AtomicBool = AtomicBool::new(false);
static DIR: OnceLock<PathBuf> = OnceLock::new();
pub(crate) fn enabled() -> bool {
    ENABLED.load(Relaxed)
}

pub(crate) fn request() -> bool {
    enabled() && !MANUAL.swap(true, AcqRel)
}

thread_local! {
    static GC: Cell<(Duration,u64)> = const { Cell::new((Duration::ZERO,0)) };
}
pub(crate) fn record_gc(duration: Duration) {
    GC.with(|c| {
        let (time, n) = c.get();
        c.set((time.saturating_add(duration), n + 1));
    });
}

// Stable object IDs can leave millions of empty slots. Maintain an exact
// histogram alongside vm.objs, indexed by the compiled DM type index.
#[derive(Default)]
pub(crate) struct TypeCounts {
    counts: Vec<u32>,
    total: usize,
}
impl TypeCounts {
    pub(crate) fn add(&mut self, ty: usize) {
        if ty >= self.counts.len() {
            self.counts.resize(ty + 1, 0);
        }
        self.counts[ty] += 1;
        self.total += 1;
    }
    pub(crate) fn remove(&mut self, ty: usize) {
        self.counts[ty] -= 1;
        self.total -= 1;
    }
    fn top(&self, vm: &Vm) -> Vec<(&'static str, u32)> {
        use std::cmp::Reverse;
        let mut top = BinaryHeap::with_capacity(21);
        for (ty, &count) in self.counts.iter().enumerate() {
            if count == 0 || (top.len() == 20 && top.peek() <= Some(&Reverse((count, ty)))) {
                continue;
            }
            top.push(Reverse((count, ty)));
            if top.len() > 20 {
                top.pop();
            }
        }
        top.into_sorted_vec()
            .into_iter()
            .map(|Reverse((n, i))| (vm.type_path(dm::objtree::NodeIndex::new(i)), n))
            .collect()
    }
}

#[derive(Serialize, Clone, Copy, Default)]
struct Tick {
    tick: u64,
    world_time: f32,
    total_ms: f64,
    budget_ms: f64,
    input_ms: f64,
    vm_ms: f64,
    gc_ms: f64,
    view_ms: f64,
    client_count: usize,
    obj_count: usize,
}
#[derive(Serialize)]
struct HeapSummary {
    total_objs: usize,
    live_lists: usize,
    top_types: Vec<(&'static str, u32)>,
    gc_pending: usize,
    gc_collecting: usize,
    gc_runs: u64,
    gc_ms: f64,
    gc_census_current: bool,
}
struct Incident {
    reason: &'static str,
    captured_unix_ms: i64,
    ticks: Vec<Tick>,
    heap: HeapSummary,
    profile: profiler::FlightProfile,
    replay: Option<(String, u64)>,
}

struct History {
    ticks: VecDeque<(Instant, Tick)>,
    capacity: usize,
    last: Option<Instant>,
}
impl History {
    fn new(cfg: &Config) -> Self {
        // world.tick_lag has a 1 ms floor. Fast/headless simulations can
        // exceed real time, so also enforce a hard memory ceiling.
        let capacity = cfg.history_secs.saturating_mul(1000).clamp(1, 60000) as usize;
        Self {
            ticks: VecDeque::with_capacity(capacity),
            capacity,
            last: None,
        }
    }
    fn push(&mut self, cfg: &Config, now: Instant, tick: Tick, steady: bool, manual: bool) -> Option<&'static str> {
        while self
            .ticks
            .front()
            .is_some_and(|(t, _)| now.duration_since(*t) >= Duration::from_secs(cfg.history_secs))
            || self.ticks.len() >= self.capacity
        {
            self.ticks.pop_front();
        }
        self.ticks.push_back((now, tick));
        if manual {
            return Some("manual");
        }
        if !steady
            || tick.total_ms <= cfg.absolute_spike_ms.max(tick.budget_ms * cfg.overrun_ratio)
            || self
                .last
                .is_some_and(|last| now.duration_since(last) < Duration::from_secs(cfg.cooldown_secs))
        {
            return None;
        }
        self.last = Some(now);
        Some("lag_spike")
    }
}

pub(crate) struct Recorder {
    cfg: Config,
    history: History,
    tx: Option<SyncSender<Incident>>,
    worker: Option<thread::JoinHandle<()>>,
}

fn dropped() {
    metrics::global().flight_recorder_dropped_total.fetch_add(1, Relaxed);
}

impl Recorder {
    pub(crate) fn start(cfg: Config, root: &Path, headless: bool) -> Result<Option<Self>> {
        let dir = root.join(cfg.dir.as_deref().unwrap_or(Path::new("data/incidents")));
        let _ = DIR.set(dir.clone());
        let active = match crate::settings::env_var("DMRUN_FLIGHT_RECORDER").as_deref() {
            Ok("1") => true,
            Ok("0") => false,
            Ok(_) => anyhow::bail!("DMRUN_FLIGHT_RECORDER expects 1 or 0"),
            Err(_) => cfg.enabled.unwrap_or(!headless),
        };
        if !active {
            return Ok(None);
        }
        ensure!(
            cfg.overrun_ratio.is_finite()
                && cfg.overrun_ratio >= 0.
                && cfg.absolute_spike_ms.is_finite()
                && cfg.absolute_spike_ms >= 0.
                && cfg.history_secs > 0,
            "invalid flight recorder settings"
        );
        let (tx, rx) = mpsc::sync_channel::<Incident>(4);
        let limits = cfg.clone();
        let worker = thread::Builder::new().name("dmrun-incidents".into()).spawn(move || {
            if dir.is_dir() {
                prune(&dir, &limits);
            }
            for incident in rx {
                match publish(&dir, incident) {
                    Ok(()) => {
                        prune(&dir, &limits);
                        metrics::global().flight_recorder_incidents_total.fetch_add(1, Relaxed);
                    }
                    Err(e) => {
                        dropped();
                        eprintln!("[incidents] {e:#}");
                    }
                }
            }
        })?;
        ENABLED.store(true, Release);
        Ok(Some(Self {
            history: History::new(&cfg),
            cfg,
            tx: Some(tx),
            worker: Some(worker),
        }))
    }
    pub(crate) fn reset(&mut self) {
        self.history.ticks.clear();
        self.history.last = None;
        GC.set((Duration::ZERO, 0));
    }
    pub(crate) fn sample(&mut self, vm: &Vm, now: Instant, phases: &metrics::RoundTick, steady: bool) {
        let ms = |d: Duration| d.as_secs_f64() * 1000.;
        let (gc, runs) = GC.replace((Duration::ZERO, 0));
        let gc = gc.min(phases.vm);
        let Some(counts) = vm.flight_counts.as_ref() else {
            return;
        };
        let tick = Tick {
            tick: vm.tick_count,
            world_time: vm.time,
            total_ms: ms(phases.work),
            budget_ms: ms(phases.budget),
            input_ms: ms(phases.input),
            vm_ms: ms(phases.vm - gc),
            gc_ms: ms(gc),
            view_ms: ms(phases.views),
            client_count: vm.clients.len(),
            obj_count: counts.total,
        };
        let manual = MANUAL.swap(false, AcqRel);
        let Some(reason) = self.history.push(&self.cfg, now, tick, steady, manual) else {
            return;
        };
        let heap = HeapSummary {
            total_objs: counts.total,
            live_lists: vm.gc_lists.live,
            top_types: counts.top(vm),
            gc_pending: vm.gc_pending.len() + vm.gc_heap.len(),
            gc_collecting: vm.gc_collecting.len(),
            gc_runs: runs,
            gc_ms: tick.gc_ms,
            gc_census_current: vm.gc_counts.is_some(),
        };
        let incident = Incident {
            reason,
            captured_unix_ms: chrono::Utc::now().timestamp_millis(),
            ticks: self.history.ticks.iter().map(|(_, t)| *t).collect(),
            heap,
            profile: profiler::flight_profile(),
            replay: crate::replay_visual::latest_segment(),
        };
        if self.tx.as_ref().unwrap().try_send(incident).is_err() {
            dropped();
        }
    }
}
impl Drop for Recorder {
    fn drop(&mut self) {
        ENABLED.store(false, Release);
        self.tx.take();
        // The recorder belongs to the listener lifetime, across warm swaps.
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

const FILES: [&str; 4] = ["manifest.json", "ticks.json", "heap-summary.json", "stacks.folded"];
fn publish(root: &Path, incident: Incident) -> Result<()> {
    let last = incident.ticks.last().context("no ticks")?;
    let utc = chrono::DateTime::from_timestamp_millis(incident.captured_unix_ms).context("invalid timestamp")?;
    let id = format!("{}-tick{}", utc.format("%Y%m%dT%H%M%S%3fZ"), last.tick);
    fs::create_dir_all(root)?;
    let temp = tempfile::tempdir_in(root)?;
    let path = temp.path();
    use std::io::Write;
    let mut ticks = std::io::BufWriter::new(File::create(path.join(FILES[1]))?);
    serde_json::to_writer(&mut ticks, &incident.ticks)?;
    ticks.flush()?;
    drop(ticks);
    fs::write(path.join(FILES[2]), serde_json::to_vec(&incident.heap)?)?;
    let (procs, folded) = incident.profile.render();
    let mut files = &FILES[..3];
    if !folded.is_empty() {
        fs::write(path.join(FILES[3]), folded)?;
        files = &FILES[..];
    }
    let manifest = json!({"id":id,"captured_unix_ms":incident.captured_unix_ms,"trigger_reason":incident.reason,
        "tick":last.tick,"spike_ms":last.total_ms,"budget_ms":last.budget_ms,"client_count":last.client_count,
        "top_procs":procs,"files":files,"replay":incident.replay.map(|(id,segment)|json!({"round_id":id,"segment":segment}))});
    fs::write(path.join(FILES[0]), serde_json::to_vec(&manifest)?)?;
    fs::rename(path, root.join(id))?;
    Ok(())
}

fn valid_id(id: &str) -> bool {
    id.split_once("-tick").is_some_and(|(ts, n)| {
        ts.len() == 19
            && ts.bytes().enumerate().all(|(i, c)| match i {
                8 => c == b'T',
                18 => c == b'Z',
                _ => c.is_ascii_digit(),
            })
            && !n.is_empty()
            && n.len() <= 20
            && n.bytes().all(|b| b.is_ascii_digit())
    })
}
fn read(path: &Path, name: &str, limit: u64) -> Option<Vec<u8>> {
    let f = path.join(name);
    let m = f.symlink_metadata().ok()?;
    if !m.is_file() || m.len() > limit {
        return None;
    }
    fs::read(f).ok()
}
fn manifest(root: &Path, id: &str) -> Option<Value> {
    if !valid_id(id) {
        return None;
    }
    let path = root.join(id);
    if !path.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let m: Value = serde_json::from_slice(&read(&path, FILES[0], 1 << 20)?).ok()?;
    (m["id"] == id).then_some(m)
}
fn listing(root: &Path) -> Vec<Value> {
    let mut items: Vec<_> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| manifest(root, e.file_name().to_str()?))
        .collect();
    items.sort_by_key(|v| std::cmp::Reverse((v["captured_unix_ms"].as_i64(), v["tick"].as_u64())));
    items
}
pub(crate) fn list() -> Vec<Value> {
    DIR.get().map_or_else(Vec::new, |p| listing(p))
}
pub(crate) fn detail(id: &str) -> Option<Value> {
    let root = DIR.get()?;
    let m = manifest(root, id)?;
    let path = root.join(id);
    let ticks: Value = serde_json::from_slice(&read(&path, FILES[1], 32 << 20)?).ok()?;
    let heap: Value = serde_json::from_slice(&read(&path, FILES[2], 1 << 20)?).ok()?;
    let folded = String::from_utf8(read(&path, FILES[3], 1 << 20).unwrap_or_default()).ok()?;
    Some(json!({"manifest":m,"ticks":ticks,"heap_summary":heap,"stacks_folded":folded}))
}
fn prune(root: &Path, cfg: &Config) {
    let mut total = 0u64;
    let max = cfg.max_disk_mib.saturating_mul(1 << 20);
    for (i, item) in listing(root).iter().enumerate() {
        let path = root.join(item["id"].as_str().unwrap());
        for file in FILES {
            if let Ok(m) = path.join(file).symlink_metadata() {
                total = total.saturating_add(m.len());
            }
        }
        if i >= cfg.max_incidents || total > max {
            // Only delete our own known files, even with a misconfigured root.
            for file in FILES {
                let _ = fs::remove_file(path.join(file));
            }
            let _ = fs::remove_dir(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn injected_spike_excludes_cold_ticks_and_obeys_both_thresholds_and_cooldown() {
        let cfg = Config::default();
        let mut history = History::new(&cfg);
        let start = Instant::now();
        let mut sample = |sec, work, budget, steady, manual| {
            history.push(
                &cfg,
                start + Duration::from_secs(sec),
                Tick {
                    total_ms: work,
                    budget_ms: budget,
                    ..Default::default()
                },
                steady,
                manual,
            )
        };
        assert_eq!(sample(0, 600., 50., false, false), None);
        assert_eq!(sample(1, 150., 50., true, false), None);
        assert_eq!(sample(2, 200., 100., true, false), None);
        assert_eq!(sample(3, 201., 100., true, false), Some("lag_spike"));
        assert_eq!(sample(4, 900., 100., true, false), None);
        assert_eq!(sample(5, 1., 50., false, true), Some("manual"));
        assert_eq!(sample(62, 900., 100., true, false), None);
        assert_eq!(sample(63, 900., 100., true, false), Some("lag_spike"));
        assert_eq!(history.ticks.len(), 2);
    }

    #[test]
    fn disk_pruning_only_removes_recorder_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let config = Config {
            max_disk_mib: 1,
            ..Default::default()
        };
        let mut ids = Vec::new();
        for i in 1..=2 {
            let name = format!("20261216T000000000Z-tick{i}");
            let path = root.join(&name);
            fs::create_dir(&path).unwrap();
            fs::write(
                path.join("manifest.json"),
                json!({"id":name,"tick":i,"captured_unix_ms":i}).to_string(),
            )
            .unwrap();
            fs::write(path.join("ticks.json"), vec![0; 600000]).unwrap();
            ids.push(name);
        }
        fs::write(root.join("unrelated"), "keep").unwrap();
        prune(root, &config);
        assert!(!root.join(&ids[0]).exists());
        assert!(root.join(&ids[1]).exists());
        assert!(root.join("unrelated").exists());
        assert!(!valid_id("../20261216T000000000Z-tick2"));
    }
}
