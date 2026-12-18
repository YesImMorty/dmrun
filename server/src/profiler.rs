//! Built-in low-overhead live profiler with Folded Stacks, Chrome Trace
//! (Perfetto) JSON, and structured JSON summary export.
//!
//! When profiling is inactive, every hot-path hook is gated by a single
//! `AtomicBool::load(Ordering::Relaxed)` so normal execution pays zero
//! allocations, zero mutex locks, and zero `Instant::now()` calls.
//!
//! VM calls carry their task identity. Each yield closes the current trace
//! slices and saves their stack on that coroutine. Resuming opens new slices
//! for the same calls, excluding work performed by other tasks during sleep.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

use dm::objtree::NodeIndex;
use serde_json::{json, Value};

use crate::fast::HashMap;
use crate::interp::Vm;
use crate::metrics::{sample_proc_self, ProcSample};

pub const MAX_TICK_SAMPLES: usize = 20_000;
pub const MAX_SPAN_EVENTS: usize = 100_000;
const MAX_VM_LABELS: usize = 16_384;
const TOP_N_LIMIT: usize = 50;
const CHROME_SUMMARY_LIMIT: usize = 100;
const VM_SYNC_INTERVAL_TICKS: u32 = 4;

static ACTIVE: AtomicBool = AtomicBool::new(false);
static VM_HOOK_ACTIVE: AtomicBool = AtomicBool::new(false);

// Unit tests run independent worlds concurrently. Only the VM in the
// profiling test may spend its session's tick budget. The real server
// accepts start requests from a separate HTTP worker.
#[cfg(test)]
static TEST_VM_OWNER: Mutex<Option<std::thread::ThreadId>> = Mutex::new(None);

/// Fast lock-free check whether profiling is currently recording.
#[inline(always)]
pub fn is_active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// Fast check used by `Vm::tick()` so the tick loop enters profiler sync only
/// while recording or when restoring `vm.profile.enabled` after an HTTP stop.
#[inline(always)]
pub(crate) fn vm_hook_active() -> bool {
    if !VM_HOOK_ACTIVE.load(Ordering::Relaxed) { return false; }
    #[cfg(test)]
    if *TEST_VM_OWNER.lock().unwrap() != Some(std::thread::current().id()) { return false; }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Json,
    Folded,
    Chrome,
}

impl ExportFormat {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "json" | "summary" => Some(Self::Json),
            "folded" | "flamegraph" | "speedscope" => Some(Self::Folded),
            "chrome" | "perfetto" | "trace" => Some(Self::Chrome),
            _ => None,
        }
    }

    pub fn from_path(path: &Path) -> Self {
        let lower = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if lower.ends_with(".folded") || lower.ends_with(".txt") {
            Self::Folded
        } else if lower.ends_with(".chrome.json")
            || lower.ends_with(".trace.json")
            || lower.ends_with(".perfetto.json")
        {
            Self::Chrome
        } else {
            Self::Json
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Folded => "folded",
            Self::Chrome => "chrome",
        }
    }

    pub const fn content_type(self) -> &'static str {
        match self {
            Self::Json | Self::Chrome => "application/json",
            Self::Folded => "text/plain; charset=utf-8",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ProfileConfig {
    pub max_ticks: Option<u64>,
    pub max_seconds: Option<f64>,
}

/// Per-tick phase breakdown in microseconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct TickPhaseSample {
    pub tick: u64,
    pub total_us: u64,
    pub budget_us: u64,
    pub hot_reload_us: u64,
    pub input_us: u64,
    pub vm_us: u64,
    pub gc_us: u64,
    pub view_us: u64,
    pub clients: u32,
}

#[derive(Clone, Copy, Debug)]
struct RecordedTick {
    ts_us: u64,
    sample: TickPhaseSample,
}

#[derive(Debug)]
struct TraceLabel {
    raw: Cow<'static, str>,
    escaped: Option<Box<str>>,
}

impl TraceLabel {
    fn new(raw: Cow<'static, str>) -> Arc<Self> {
        let escaped = (raw.is_empty() || raw.trim() != raw || raw.contains([';', '\n', '\r']))
            .then(|| sanitize_frame(&raw).into_boxed_str());
        Arc::new(Self { raw, escaped })
    }

    fn folded(&self) -> &str {
        self.escaped.as_deref().unwrap_or(&self.raw)
    }
}

#[derive(Clone, Debug)]
struct SpanEvent {
    label: Arc<TraceLabel>,
    cat: &'static str,
    ts_us: u64,
    dur_us: u64,
}

#[derive(Clone, Copy, Debug, Default)]
struct ProcAggregate {
    calls: u64,
    self_ns: u64,
    total_ns: u64,
}

#[derive(Clone, Copy, Debug, Default)]
struct NativeAggregate {
    calls: u64,
    total_ns: u64,
}

#[derive(Clone, Copy, Debug, Default)]
struct PhaseAccum {
    total_us: u64,
    max_us: u64,
}

impl PhaseAccum {
    fn add(&mut self, us: u64) {
        self.total_us = self.total_us.saturating_add(us);
        if us > self.max_us {
            self.max_us = us;
        }
    }
}

/// Core profiler capture buffer and exporter. Instantiable standalone for
/// isolated unit tests and backed by a process-wide singleton at runtime.
pub struct Profiler {
    active: bool,
    auto_stopped: bool,
    session_id: u64,
    started_at: Option<Instant>,
    stopped_at: Option<Instant>,
    config: ProfileConfig,
    start_proc: ProcSample,
    end_proc: Option<ProcSample>,
    vm_attached: bool,
    flush_requested: bool,
    flush_completed_seq: u64,

    ticks_total: u64,
    tick_latency: PhaseAccum,
    ticks_overruns: u64,
    ticks_dropped: u64,
    ticks: VecDeque<RecordedTick>,
    tick_capacity: usize,

    phase_hot_reload: PhaseAccum,
    phase_input: PhaseAccum,
    phase_vm: PhaseAccum,
    phase_gc: PhaseAccum,
    phase_view: PhaseAccum,

    spans_total: u64,
    spans_dropped: u64,
    spans: VecDeque<SpanEvent>,
    span_capacity: usize,

    /// Folded stack samples in nanoseconds (`stack -> self_ns`).
    folded_stacks: HashMap<String, u64>,
    /// Per-session labels shared by stack frames and the bounded Chrome ring.
    /// Key by text, never by a type index that can change across VM reloads.
    vm_labels: HashMap<(&'static str, &'static str), Arc<TraceLabel>>,
    /// Direct span-based proc aggregates (`enter_proc` / `record_proc_duration`).
    span_procs: HashMap<String, ProcAggregate>,
    /// Snapshot-based VM proc aggregates (`world.Profile()` / `proc_stats`).
    vm_procs: HashMap<String, ProcAggregate>,
    /// Native builtin aggregates (`native_stats` / `record_native_aggregate`).
    natives: BTreeMap<String, NativeAggregate>,
}

impl Default for Profiler {
    fn default() -> Self {
        Self::with_capacities(MAX_TICK_SAMPLES, MAX_SPAN_EVENTS)
    }
}

impl Profiler {
    pub fn with_capacities(tick_capacity: usize, span_capacity: usize) -> Self {
        Self {
            active: false,
            auto_stopped: false,
            session_id: 0,
            started_at: None,
            stopped_at: None,
            config: ProfileConfig::default(),
            start_proc: ProcSample::default(),
            end_proc: None,
            vm_attached: false,
            flush_requested: false,
            flush_completed_seq: 0,
            ticks_total: 0,
            tick_latency: PhaseAccum::default(),
            ticks_overruns: 0,
            ticks_dropped: 0,
            ticks: VecDeque::new(),
            tick_capacity: tick_capacity.max(1),
            phase_hot_reload: PhaseAccum::default(),
            phase_input: PhaseAccum::default(),
            phase_vm: PhaseAccum::default(),
            phase_gc: PhaseAccum::default(),
            phase_view: PhaseAccum::default(),
            spans_total: 0,
            spans_dropped: 0,
            spans: VecDeque::new(),
            span_capacity: span_capacity.max(1),
            folded_stacks: HashMap::default(),
            vm_labels: HashMap::default(),
            span_procs: HashMap::default(),
            vm_procs: HashMap::default(),
            natives: BTreeMap::new(),
        }
    }

    pub fn start(&mut self, config: ProfileConfig) -> u64 {
        self.session_id = self.session_id.wrapping_add(1).max(1);
        self.active = true;
        self.auto_stopped = false;
        self.started_at = Some(Instant::now());
        self.stopped_at = None;
        self.config = config;
        self.start_proc = sample_proc_self();
        self.end_proc = None;
        self.flush_requested = false;
        self.ticks_total = 0;
        self.tick_latency = PhaseAccum::default();
        self.ticks_overruns = 0;
        self.ticks_dropped = 0;
        self.ticks.clear();
        self.phase_hot_reload = PhaseAccum::default();
        self.phase_input = PhaseAccum::default();
        self.phase_vm = PhaseAccum::default();
        self.phase_gc = PhaseAccum::default();
        self.phase_view = PhaseAccum::default();
        self.spans_total = 0;
        self.spans_dropped = 0;
        self.spans.clear();
        self.folded_stacks = HashMap::default();
        self.vm_labels = HashMap::default();
        self.span_procs = HashMap::default();
        self.vm_procs = HashMap::default();
        self.natives.clear();
        self.session_id
    }

    pub fn stop(&mut self) {
        if self.active {
            self.active = false;
            self.stopped_at = Some(Instant::now());
            self.end_proc = Some(sample_proc_self());
            self.vm_labels = HashMap::default();
            self.flush_requested = false;
        }
    }

    pub fn is_recording(&self) -> bool {
        self.active
    }

    pub fn session_id(&self) -> u64 {
        self.session_id
    }

    fn elapsed_since_start(&self) -> Duration {
        match (self.started_at, self.stopped_at) {
            (Some(s), Some(e)) => e.saturating_duration_since(s),
            (Some(s), None) => s.elapsed(),
            _ => Duration::ZERO,
        }
    }

    fn current_ts_us(&self) -> u64 {
        self.started_at
            .map(|s| s.elapsed().as_micros().min(u64::MAX as u128) as u64)
            .unwrap_or(0)
    }

    /// Record a completed tick and check `max_ticks` / `max_seconds` limits.
    /// Returns `true` if this tick triggered an automatic stop.
    pub fn record_tick(&mut self, sample: TickPhaseSample) -> bool {
        if !self.active {
            return false;
        }
        let end_ts = self.current_ts_us();
        let phase_sum = sample
            .hot_reload_us
            .saturating_add(sample.input_us)
            .saturating_add(sample.vm_us)
            .saturating_add(sample.gc_us)
            .saturating_add(sample.view_us);
        let dur_us = sample.total_us.max(phase_sum);
        let mut ts_us = end_ts.saturating_sub(dur_us);
        if let Some(prev) = self.ticks.back() {
            let prev_dur = prev.sample.total_us.max(
                prev.sample
                    .hot_reload_us
                    .saturating_add(prev.sample.input_us)
                    .saturating_add(prev.sample.vm_us)
                    .saturating_add(prev.sample.gc_us)
                    .saturating_add(prev.sample.view_us),
            );
            let prev_end = prev.ts_us.saturating_add(prev_dur);
            if ts_us < prev_end {
                ts_us = prev_end;
            }
        }
        self.ticks_total += 1;
        self.tick_latency.add(sample.total_us);
        if sample.budget_us > 0 && sample.total_us > sample.budget_us {
            self.ticks_overruns += 1;
        }
        self.phase_hot_reload.add(sample.hot_reload_us);
        self.phase_input.add(sample.input_us);
        self.phase_vm.add(sample.vm_us);
        self.phase_gc.add(sample.gc_us);
        self.phase_view.add(sample.view_us);

        if self.ticks.len() >= self.tick_capacity {
            self.ticks.pop_front();
            self.ticks_dropped += 1;
        }
        self.ticks.push_back(RecordedTick { ts_us, sample });

        let reached_ticks = self
            .config
            .max_ticks
            .is_some_and(|limit| limit > 0 && self.ticks_total >= limit);
        let reached_time = self.config.max_seconds.is_some_and(|secs| {
            secs > 0.0 && self.elapsed_since_start().as_secs_f64() >= secs
        });
        if reached_ticks || reached_time {
            self.active = false;
            self.auto_stopped = true;
            self.stopped_at = Some(Instant::now());
            self.end_proc = Some(sample_proc_self());
            self.vm_labels = HashMap::default();
            return true;
        }
        false
    }

    pub fn record_span(
        &mut self,
        name: Cow<'static, str>,
        cat: &'static str,
        stack: &str,
        ts_us: u64,
        self_ns: u64,
        total_ns: u64,
    ) {
        if !self.active {
            return;
        }
        let event = SpanEvent {
            label: TraceLabel::new(name),
            cat,
            ts_us,
            dur_us: ns_to_us_nonzero(total_ns),
        };
        self.record_segment(event, stack, self_ns, total_ns, true);
    }

    fn record_segment(&mut self, event: SpanEvent, stack: &str, self_ns: u64, total_ns: u64, first: bool) {
        self.spans_total += 1;
        if self.spans.len() >= self.span_capacity {
            self.spans.pop_front();
            self.spans_dropped += 1;
        }
        if !stack.is_empty() && self_ns > 0 {
            if let Some(ns) = self.folded_stacks.get_mut(stack) {
                *ns = ns.saturating_add(self_ns);
            } else {
                self.folded_stacks.insert(stack.to_owned(), self_ns);
            }
        }
        if event.cat == "proc" {
            let entry = match self.span_procs.get_mut(event.label.raw.as_ref()) {
                Some(entry) => entry,
                None => self.span_procs.entry(event.label.raw.to_string()).or_default(),
            };
            entry.calls += u64::from(first);
            entry.self_ns = entry.self_ns.saturating_add(self_ns);
            entry.total_ns = entry.total_ns.saturating_add(total_ns);
        }
        self.spans.push_back(event);
    }

    pub fn record_proc_duration(&mut self, name: &str, duration: Duration) {
        if !self.active {
            return;
        }
        let ns = duration.as_nanos().min(u64::MAX as u128) as u64;
        let dur_us = ns_to_us_nonzero(ns);
        let end_ts = self.current_ts_us();
        let ts_us = end_ts.saturating_sub(dur_us);
        let stack = format!("tick;vm;{}", sanitize_frame(name));
        self.record_span(Cow::Owned(name.to_owned()), "proc", &stack, ts_us, ns, ns);
    }

    pub fn record_proc_aggregate(&mut self, name: &str, calls: u64, self_ns: u64, total_ns: u64) {
        if !self.active || (calls == 0 && self_ns == 0 && total_ns == 0) {
            return;
        }
        let entry = self.vm_procs.entry(name.to_owned()).or_default();
        entry.calls = entry.calls.saturating_add(calls);
        entry.self_ns = entry.self_ns.saturating_add(self_ns);
        entry.total_ns = entry.total_ns.saturating_add(total_ns);
    }

    pub fn record_native_aggregate(&mut self, name: &str, calls: u64, total_ns: u64) {
        if !self.active || (calls == 0 && total_ns == 0) {
            return;
        }
        let entry = self.natives.entry(name.to_owned()).or_default();
        entry.calls = entry.calls.saturating_add(calls);
        entry.total_ns = entry.total_ns.saturating_add(total_ns);
    }

    fn vm_label(&mut self, owner: &'static str, name: &'static str) -> Arc<TraceLabel> {
        if let Some(label) = self.vm_labels.get(&(owner, name)) {
            return label.clone();
        }
        let path = if owner.is_empty() { "/proc" } else { owner };
        let label = TraceLabel::new(Cow::Owned(format!("{path}/{name}")));
        if self.vm_labels.len() < MAX_VM_LABELS {
            self.vm_labels.insert((owner, name), label.clone());
        }
        label
    }

    fn effective_procs(&self) -> &HashMap<String, ProcAggregate> {
        if !self.span_procs.is_empty() {
            &self.span_procs
        } else {
            &self.vm_procs
        }
    }

    pub fn status_json(&self) -> Value {
        json!({
            "ok": true,
            "active": self.active,
            "auto_stopped": self.auto_stopped,
            "session_id": self.session_id,
            "elapsed_ms": round3(self.elapsed_since_start().as_secs_f64() * 1000.0),
            "max_ticks": self.config.max_ticks,
            "max_seconds": self.config.max_seconds,
            "captured_ticks": self.ticks_total,
            "captured_spans": self.spans_total,
            "captured_procs": self.effective_procs().len(),
            "captured_natives": self.natives.len(),
            "ring": {
                "tick_capacity": self.tick_capacity,
                "ticks_buffered": self.ticks.len(),
                "ticks_dropped": self.ticks_dropped,
                "span_capacity": self.span_capacity,
                "spans_buffered": self.spans.len(),
                "spans_dropped": self.spans_dropped,
            }
        })
    }

    /// Export folded stacks (`stack count_us\n`), directly consumable by
    /// `flamegraph.pl`, `inferno`, and `https://www.speedscope.app/`.
    pub fn export_folded(&self) -> String {
        let mut stacks: BTreeMap<String, u64> = BTreeMap::new();

        if self.ticks_total > 0 {
            add_folded(&mut stacks, "tick;hot_reload", self.phase_hot_reload.total_us);
            add_folded(&mut stacks, "tick;input", self.phase_input.total_us);
            add_folded(&mut stacks, "tick;gc", self.phase_gc.total_us);
            add_folded(&mut stacks, "tick;view", self.phase_view.total_us);

            let mut vm_attributed_us = 0u64;
            if !self.folded_stacks.is_empty() {
                for (stack, &ns) in &self.folded_stacks {
                    let us = ns_to_us_nonzero(ns);
                    add_folded(&mut stacks, stack, us);
                    if stack.starts_with("tick;vm;") {
                        vm_attributed_us = vm_attributed_us.saturating_add(us);
                    }
                }
            } else if !self.vm_procs.is_empty() {
                for (name, agg) in &self.vm_procs {
                    let us = ns_to_us_nonzero(agg.self_ns);
                    if us > 0 {
                        let key = format!("tick;vm;{}", sanitize_frame(name));
                        add_folded(&mut stacks, &key, us);
                        vm_attributed_us = vm_attributed_us.saturating_add(us);
                    }
                }
            }
            for (name, agg) in &self.natives {
                let us = ns_to_us_nonzero(agg.total_ns);
                if us > 0 {
                    let key = format!("tick;vm;native;{}", sanitize_frame(name));
                    add_folded(&mut stacks, &key, us);
                    vm_attributed_us = vm_attributed_us.saturating_add(us);
                }
            }
            if self.phase_vm.total_us > vm_attributed_us {
                let unattributed = self.phase_vm.total_us - vm_attributed_us;
                let key = if vm_attributed_us == 0 {
                    "tick;vm"
                } else {
                    "tick;vm;(vm_overhead)"
                };
                add_folded(&mut stacks, key, unattributed);
            }
        } else {
            for (stack, &ns) in &self.folded_stacks {
                add_folded(&mut stacks, stack, ns_to_us_nonzero(ns));
            }
            if self.folded_stacks.is_empty() {
                for (name, agg) in &self.vm_procs {
                    let key = format!("proc;{}", sanitize_frame(name));
                    add_folded(&mut stacks, &key, ns_to_us_nonzero(agg.self_ns));
                }
            }
            for (name, agg) in &self.natives {
                let key = format!("native;{}", sanitize_frame(name));
                add_folded(&mut stacks, &key, ns_to_us_nonzero(agg.total_ns));
            }
        }

        let mut out = String::with_capacity(stacks.len() * 48);
        for (stack, us) in stacks {
            if us > 0 {
                let _ = writeln!(out, "{stack} {us}");
            }
        }
        out
    }

    /// Export Chrome Trace Event JSON (`{"traceEvents":[...]}`) compatible
    /// with `ui.perfetto.dev` and `chrome://tracing`.
    pub fn export_chrome_trace(&self) -> Value {
        let pid = std::process::id();
        let mut events: Vec<Value> = Vec::with_capacity(
            4 + self.ticks.len() * 6 + self.spans.len().min(MAX_SPAN_EVENTS),
        );
        events.push(json!({"name": "process_name", "ph": "M", "pid": pid, "tid": 0, "args": {"name": "dmrun"}}));
        events.push(json!({"name": "thread_name", "ph": "M", "pid": pid, "tid": 1, "args": {"name": "world-tick"}}));
        events.push(json!({"name": "thread_name", "ph": "M", "pid": pid, "tid": 2, "args": {"name": "dm-procs"}}));
        events.push(json!({"name": "thread_name", "ph": "M", "pid": pid, "tid": 3, "args": {"name": "dm-natives"}}));

        for rec in &self.ticks {
            let s = rec.sample;
            let phase_sum = s
                .hot_reload_us
                .saturating_add(s.input_us)
                .saturating_add(s.vm_us)
                .saturating_add(s.gc_us)
                .saturating_add(s.view_us);
            let tick_dur = s.total_us.max(phase_sum);
            let overrun = s.budget_us > 0 && s.total_us > s.budget_us;
            events.push(json!({
                "name": "tick",
                "cat": "tick",
                "ph": "X",
                "ts": rec.ts_us,
                "dur": tick_dur,
                "pid": pid,
                "tid": 1,
                "args": {
                    "tick": s.tick,
                    "clients": s.clients,
                    "budget_us": s.budget_us,
                    "overrun": overrun,
                }
            }));
            let mut cursor = rec.ts_us;
            for (phase_name, dur) in [
                ("hot_reload", s.hot_reload_us),
                ("input", s.input_us),
                ("vm", s.vm_us),
                ("gc", s.gc_us),
                ("view", s.view_us),
            ] {
                if dur > 0 {
                    events.push(json!({
                        "name": phase_name,
                        "cat": "phase",
                        "ph": "X",
                        "ts": cursor,
                        "dur": dur,
                        "pid": pid,
                        "tid": 1,
                    }));
                    cursor = cursor.saturating_add(dur);
                }
            }
        }

        if !self.spans.is_empty() {
            for span in &self.spans {
                events.push(json!({
                    "name": span.label.raw.as_ref(),
                    "cat": span.cat,
                    "ph": "X",
                    "ts": span.ts_us,
                    "dur": span.dur_us,
                    "pid": pid,
                    "tid": 2,
                }));
            }
        } else if !self.vm_procs.is_empty() {
            let mut procs: Vec<_> = self.vm_procs.iter().collect();
            procs.sort_unstable_by(|a, b| b.1.self_ns.cmp(&a.1.self_ns).then_with(|| a.0.cmp(b.0)));
            let mut cursor = self.ticks.front().map_or(0, |t| t.ts_us);
            for (name, agg) in procs.into_iter().take(CHROME_SUMMARY_LIMIT) {
                let dur_us = ns_to_us_nonzero(agg.self_ns);
                if dur_us == 0 {
                    continue;
                }
                events.push(json!({
                    "name": name,
                    "cat": "proc",
                    "ph": "X",
                    "ts": cursor,
                    "dur": dur_us,
                    "pid": pid,
                    "tid": 2,
                    "args": {
                        "calls": agg.calls,
                        "self_us": dur_us,
                        "total_us": ns_to_us_nonzero(agg.total_ns),
                    }
                }));
                cursor = cursor.saturating_add(dur_us);
            }
        }

        if !self.natives.is_empty() {
            let mut natives: Vec<_> = self.natives.iter().collect();
            natives.sort_unstable_by(|a, b| b.1.total_ns.cmp(&a.1.total_ns).then_with(|| a.0.cmp(b.0)));
            let mut cursor = self.ticks.front().map_or(0, |t| t.ts_us);
            for (name, agg) in natives.into_iter().take(CHROME_SUMMARY_LIMIT) {
                let dur_us = ns_to_us_nonzero(agg.total_ns);
                if dur_us == 0 {
                    continue;
                }
                events.push(json!({
                    "name": name,
                    "cat": "native",
                    "ph": "X",
                    "ts": cursor,
                    "dur": dur_us,
                    "pid": pid,
                    "tid": 3,
                    "args": {
                        "calls": agg.calls,
                        "total_us": dur_us,
                    }
                }));
                cursor = cursor.saturating_add(dur_us);
            }
        }

        json!({
            "traceEvents": events,
            "displayTimeUnit": "ms",
            "metadata": {
                "engine": "dmrun",
                "pid": pid,
                "session_id": self.session_id,
                "ticks_captured": self.ticks_total,
                "ticks_dropped": self.ticks_dropped,
                "spans_captured": self.spans_total,
                "spans_dropped": self.spans_dropped,
            }
        })
    }

    /// Export structured JSON summary with tick latency percentiles, phase
    /// breakdown, top-N slow procs/natives, and RSS/FD deltas.
    /// The legacy flat tick counters cover the session, but their latency
    /// fields only cover the retained tail. Keep both intact for consumers.
    /// New readers should use ticks.session (same scope as phases_ms) and
    /// ticks.window (exact percentiles over retained samples only).
    pub fn export_json_summary(&self) -> Value {
        let mut tick_us: Vec<u64> = self.ticks.iter().map(|t| t.sample.total_us).collect();
        tick_us.sort_unstable();
        let n = tick_us.len();
        let window_overruns = self
            .ticks
            .iter()
            .filter(|t| t.sample.budget_us > 0 && t.sample.total_us > t.sample.budget_us)
            .count();
        let (mean_ms, p50_ms, p95_ms, p99_ms, max_ms) = if n == 0 {
            (0.0, 0.0, 0.0, 0.0, 0.0)
        } else {
            let sum: u128 = tick_us.iter().map(|&v| v as u128).sum();
            let mean = (sum as f64 / n as f64) / 1000.0;
            (
                round3(mean),
                round3(percentile(&tick_us, 50) as f64 / 1000.0),
                round3(percentile(&tick_us, 95) as f64 / 1000.0),
                round3(percentile(&tick_us, 99) as f64 / 1000.0),
                round3(tick_us[n - 1] as f64 / 1000.0),
            )
        };

        let phase_total_sum = self
            .phase_hot_reload
            .total_us
            .saturating_add(self.phase_input.total_us)
            .saturating_add(self.phase_vm.total_us)
            .saturating_add(self.phase_gc.total_us)
            .saturating_add(self.phase_view.total_us);
        let ticks_div = self.ticks_total.max(1) as f64;
        let phase_entry = |acc: PhaseAccum| {
            let pct = if phase_total_sum > 0 {
                acc.total_us as f64 * 100.0 / phase_total_sum as f64
            } else {
                0.0
            };
            json!({
                "total_ms": round3(acc.total_us as f64 / 1000.0),
                "mean_ms": round3((acc.total_us as f64 / ticks_div) / 1000.0),
                "max_ms": round3(acc.max_us as f64 / 1000.0),
                "pct": round2(pct),
            })
        };

        let procs_map = self.effective_procs();
        let total_proc_self_ns: u128 = procs_map.values().map(|a| a.self_ns as u128).sum();
        let mut procs: Vec<_> = procs_map.iter().collect();
        procs.sort_unstable_by(|a, b| b.1.self_ns.cmp(&a.1.self_ns).then_with(|| a.0.cmp(b.0)));
        let top_procs: Vec<Value> = procs
            .into_iter()
            .take(TOP_N_LIMIT)
            .map(|(name, agg)| {
                let share = if total_proc_self_ns > 0 {
                    agg.self_ns as f64 * 100.0 / total_proc_self_ns as f64
                } else {
                    0.0
                };
                let avg_self_us = if agg.calls > 0 {
                    (agg.self_ns as f64 / agg.calls as f64) / 1000.0
                } else {
                    0.0
                };
                json!({
                    "name": name,
                    "calls": agg.calls,
                    "self_ms": round3(agg.self_ns as f64 / 1e6),
                    "total_ms": round3(agg.total_ns as f64 / 1e6),
                    "avg_self_us": round3(avg_self_us),
                    "share_pct": round2(share),
                })
            })
            .collect();

        let total_native_ns: u128 = self.natives.values().map(|a| a.total_ns as u128).sum();
        let mut natives: Vec<_> = self.natives.iter().collect();
        natives.sort_unstable_by(|a, b| b.1.total_ns.cmp(&a.1.total_ns).then_with(|| a.0.cmp(b.0)));
        let top_natives: Vec<Value> = natives
            .into_iter()
            .take(TOP_N_LIMIT)
            .map(|(name, agg)| {
                let share = if total_native_ns > 0 {
                    agg.total_ns as f64 * 100.0 / total_native_ns as f64
                } else {
                    0.0
                };
                let avg_us = if agg.calls > 0 {
                    (agg.total_ns as f64 / agg.calls as f64) / 1000.0
                } else {
                    0.0
                };
                json!({
                    "name": name,
                    "calls": agg.calls,
                    "total_ms": round3(agg.total_ns as f64 / 1e6),
                    "avg_us": round3(avg_us),
                    "share_pct": round2(share),
                })
            })
            .collect();

        let end_proc = self.end_proc.unwrap_or_else(sample_proc_self);
        let rss_delta = end_proc.rss_bytes as i64 - self.start_proc.rss_bytes as i64;
        let fd_delta = end_proc.open_fds as i64 - self.start_proc.open_fds as i64;

        json!({
            "ok": true,
            "active": self.active,
            "auto_stopped": self.auto_stopped,
            "session_id": self.session_id,
            "duration_ms": round3(self.elapsed_since_start().as_secs_f64() * 1000.0),
            "ticks": {
                "count": self.ticks_total,
                "buffered": self.ticks.len(),
                "dropped": self.ticks_dropped,
                "overruns": self.ticks_overruns,
                "mean_ms": mean_ms,
                "p50_ms": p50_ms,
                "p95_ms": p95_ms,
                "p99_ms": p99_ms,
                "max_ms": max_ms,
                "session": {
                    "count": self.ticks_total,
                    "overruns": self.ticks_overruns,
                    "total_ms": round3(self.tick_latency.total_us as f64 / 1000.0),
                    "mean_ms": round3((self.tick_latency.total_us as f64 / ticks_div) / 1000.0),
                    "max_ms": round3(self.tick_latency.max_us as f64 / 1000.0),
                },
                "window": {
                    "count": n,
                    "overruns": window_overruns,
                    "mean_ms": mean_ms,
                    "p50_ms": p50_ms,
                    "p95_ms": p95_ms,
                    "p99_ms": p99_ms,
                    "max_ms": max_ms,
                },
            },
            "phases_ms": {
                "hot_reload": phase_entry(self.phase_hot_reload),
                "input": phase_entry(self.phase_input),
                "vm": phase_entry(self.phase_vm),
                "gc": phase_entry(self.phase_gc),
                "view": phase_entry(self.phase_view),
            },
            "top_procs": top_procs,
            "top_natives": top_natives,
            "process": {
                "pid": std::process::id(),
                "start_rss_bytes": self.start_proc.rss_bytes,
                "end_rss_bytes": end_proc.rss_bytes,
                "rss_delta_bytes": rss_delta,
                "start_open_fds": self.start_proc.open_fds,
                "end_open_fds": end_proc.open_fds,
                "open_fds_delta": fd_delta,
            },
            "ring": {
                "tick_capacity": self.tick_capacity,
                "ticks_buffered": self.ticks.len(),
                "ticks_dropped": self.ticks_dropped,
                "span_capacity": self.span_capacity,
                "spans_buffered": self.spans.len(),
                "spans_dropped": self.spans_dropped,
            }
        })
    }

    pub fn export(&self, format: ExportFormat) -> String {
        match format {
            ExportFormat::Folded => self.export_folded(),
            ExportFormat::Chrome => self.export_chrome_trace().to_string(),
            ExportFormat::Json => self.export_json_summary().to_string(),
        }
    }
}

struct GlobalProfiler {
    state: Mutex<Profiler>,
    flushed_cv: Condvar,
}

static GLOBAL: LazyLock<GlobalProfiler> = LazyLock::new(|| GlobalProfiler {
    state: Mutex::new(Profiler::default()),
    flushed_cv: Condvar::new(),
});

// Reuse counters already accumulated by the live profiler. Never wait for an
// admin export, stop a session, or copy its tick/span rings during a spike.
#[derive(Default)]
pub(crate) struct FlightProfile {
    procs: Vec<(String, ProcAggregate)>,
    folded: Vec<(String, u64)>,
}
pub(crate) fn flight_profile() -> FlightProfile {
    if !is_active() { return FlightProfile::default(); }
    let Ok(state) = GLOBAL.state.try_lock() else { return FlightProfile::default() };
    state.flight_profile()
}
impl Profiler {
    fn flight_profile(&self) -> FlightProfile {
        use std::{cmp::Reverse, collections::BinaryHeap};
        let counters = self.effective_procs();
        let mut hottest = BinaryHeap::with_capacity(21);
        for (name, agg) in counters {
            if name.len() > 1024 { continue; }
            let entry = Reverse((agg.self_ns, name));
            if hottest.len() < 20 || hottest.peek().is_some_and(|min| entry < *min) {
                hottest.push(entry);
                if hottest.len() > 20 { hottest.pop(); }
            }
        }
        let procs = hottest.into_sorted_vec().into_iter()
            .map(|Reverse((_, name))| (name.clone(), counters[name])).collect();
        let mut budget: usize = 512 << 10;
        let folded = self.folded_stacks.iter().take(4096).filter_map(|(stack,&ns)| {
            budget = budget.checked_sub(stack.len() + 32)?;
            Some((stack.clone(),ns))
        }).collect();
        FlightProfile { procs, folded }
    }
}
impl FlightProfile {
    pub(crate) fn is_empty(&self) -> bool {
        self.procs.is_empty()
    }

    pub(crate) fn render(self) -> (Vec<Value>, String) {
        let mut stacks = String::new();
        for (stack,ns) in self.folded {
            let _ = writeln!(stacks,"{stack} {}",ns_to_us_nonzero(ns));
        }
        let fallback = stacks.is_empty();
        let procs = self.procs.into_iter().map(|(name,a)| {
            if fallback {
                let _ = writeln!(stacks,"tick;vm;{} {}",sanitize_frame(&name),ns_to_us_nonzero(a.self_ns));
            }
            json!({"name":name,"calls":a.calls,"self_ms":a.self_ns as f64/1e6,"total_ms":a.total_ns as f64/1e6})
        }).collect();
        (procs,stacks)
    }
}

/// Start a new global live profiling session.
pub fn start(config: ProfileConfig) -> Value {
    let mut state = GLOBAL.state.lock().unwrap();
    let session_id = state.start(config);
    #[cfg(test)]
    { *TEST_VM_OWNER.lock().unwrap() = Some(std::thread::current().id()); }
    VM_HOOK_ACTIVE.store(true, Ordering::Release);
    ACTIVE.store(true, Ordering::Release);
    json!({
        "ok": true,
        "active": true,
        "session_id": session_id,
        "max_ticks": config.max_ticks,
        "max_seconds": config.max_seconds,
    })
}

/// Stop the active profiling session (if running) and return the rendered
/// output in the requested format. If a world tick loop is attached, briefly
/// waits for one tick flush so final VM proc/native counters are captured.
pub fn stop_and_export(format: ExportFormat) -> String {
    let mut state = GLOBAL.state.lock().unwrap();
    if state.active && state.vm_attached {
        let target_seq = state.flush_completed_seq.wrapping_add(1);
        state.flush_requested = true;
        let deadline = Instant::now() + Duration::from_millis(150);
        while state.active && state.flush_completed_seq < target_seq {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let (guard, timeout) = GLOBAL.flushed_cv.wait_timeout(state, remaining).unwrap();
            state = guard;
            if timeout.timed_out() {
                break;
            }
        }
    }
    ACTIVE.store(false, Ordering::Release);
    state.stop();
    if !state.vm_attached {
        VM_HOOK_ACTIVE.store(false, Ordering::Release);
    }
    state.export(format)
}

/// Return current global profiler status without stopping recording.
pub fn status_json() -> Value {
    GLOBAL.state.lock().unwrap().status_json()
}

/// Record a tick phase sample into the global profiler. No-op when disabled.
#[inline]
pub fn record_tick_phases(sample: TickPhaseSample) {
    if !is_active() {
        return;
    }
    let mut state = GLOBAL.state.lock().unwrap();
    if state.record_tick(sample) {
        ACTIVE.store(false, Ordering::Release);
    }
}

/// Record a single proc execution duration into the global profiler. No-op when disabled.
#[inline]
pub fn record_proc_duration(name: &str, duration: Duration) {
    if !is_active() {
        return;
    }
    GLOBAL.state.lock().unwrap().record_proc_duration(name, duration);
}

/// Record an aggregated proc timing delta into the global profiler. No-op when disabled.
#[inline]
pub fn record_proc_aggregate(name: &str, calls: u64, self_ns: u64, total_ns: u64) {
    if !is_active() {
        return;
    }
    GLOBAL
        .state
        .lock()
        .unwrap()
        .record_proc_aggregate(name, calls, self_ns, total_ns);
}

/// Record an aggregated native builtin timing delta into the global profiler. No-op when disabled.
#[inline]
pub fn record_native_aggregate(name: &str, calls: u64, total_ns: u64) {
    if !is_active() {
        return;
    }
    GLOBAL
        .state
        .lock()
        .unwrap()
        .record_native_aggregate(name, calls, total_ns);
}

struct StackFrame {
    session_id: u64,
    label: Arc<TraceLabel>,
    start: Instant,
    ts_us: u64,
    child_ns: u64,
    task: Option<u64>,
    first: bool,
    path_start: usize,
    restore_len: usize,
}

// A single reusable path avoids formatting every ancestor on every return.
// A profile that starts while an older frame is alive has its own prefix.
struct TraceStack {
    frames: Vec<StackFrame>,
    path: String,
}

impl TraceStack {
    fn push(&mut self, mut entry: StackFrame) {
        entry.restore_len = self.path.len();
        entry.path_start = match self.frames.last() {
            Some(parent) if entry.session_id == parent.session_id => parent.path_start,
            _ => {
                self.path.push_str("tick;vm");
                entry.restore_len
            }
        };
        self.path.push(';');
        self.path.push_str(entry.label.folded());
        self.frames.push(entry);
    }

    fn finish(&mut self, end: Instant, park: bool) -> Option<StackFrame> {
        let entry = self.frames.pop()?;
        let elapsed = end.saturating_duration_since(entry.start).as_nanos().min(u64::MAX as u128) as u64;
        let own = elapsed.saturating_sub(entry.child_ns);
        if let Some(parent) = self.frames.last_mut().filter(|p| p.session_id == entry.session_id) {
            parent.child_ns = parent.child_ns.saturating_add(elapsed);
        }
        if is_active() {
            let mut state = GLOBAL.state.lock().unwrap();
            if state.active && state.session_id == entry.session_id {
                let event = SpanEvent {
                    label: entry.label.clone(),
                    cat: "proc",
                    ts_us: entry.ts_us,
                    dur_us: ns_to_us_nonzero(elapsed),
                };
                state.record_segment(event, &self.path[entry.path_start..], own, elapsed, entry.first);
            }
        }
        self.path.truncate(entry.restore_len);
        park.then_some(entry)
    }
}

thread_local! {
    static CALL_STACK: RefCell<TraceStack> = const {
        RefCell::new(TraceStack { frames: Vec::new(), path: String::new() })
    };
    static PENDING_HOST_PHASES: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
    static TICK_GC_NS: Cell<u64> = const { Cell::new(0) };
    static PENDING_INPUT_GC_NS: Cell<u64> = const { Cell::new(0) };
    static VM_BRIDGE: RefCell<VmProfileBridge> = RefCell::new(VmProfileBridge::default());
}

/// Zero-overhead RAII span guard for DM proc entry/exit.
/// When profiling is disabled this is a 1-byte no-op with zero allocations.
pub struct ProcGuard {
    active: bool,
}

/// Enter a profiled proc span using a static proc name.
#[inline(always)]
pub fn enter_proc(name: &'static str) -> ProcGuard {
    if !is_active() {
        return ProcGuard { active: false };
    }
    enter_proc_slow(|_| TraceLabel::new(Cow::Borrowed(name)), None)
}

/// Enter a profiled proc span with lazy name formatting; `name_fn` is never
/// evaluated when profiling is inactive.
#[inline(always)]
pub fn enter_proc_with(name_fn: impl FnOnce() -> String) -> ProcGuard {
    if !is_active() {
        return ProcGuard { active: false };
    }
    let name = name_fn();
    enter_proc_slow(|_| TraceLabel::new(Cow::Owned(name)), None)
}

#[cold]
pub(crate) fn enter_vm_proc(vm: &Vm, ty: NodeIndex, name: &'static str) -> ProcGuard {
    if !is_active() || vm.standby_mode || !vm_hook_active() {
        return ProcGuard { active: false };
    }
    let owner = vm.type_path(ty).trim_end_matches('/');
    let task = vm.yielders.last().map(|ctx| ctx.identity());
    enter_proc_slow(|state| state.vm_label(owner, name), task)
}

#[cold]
fn enter_proc_slow(
    label: impl FnOnce(&mut Profiler) -> Arc<TraceLabel>,
    task: Option<u64>,
) -> ProcGuard {
    let (label, session_id, ts_us) = {
        let mut state = GLOBAL.state.lock().unwrap();
        if !state.active {
            return ProcGuard { active: false };
        }
        (label(&mut state), state.session_id, state.current_ts_us())
    };
    CALL_STACK.with(|stack| {
        stack.borrow_mut().push(StackFrame {
            session_id,
            label,
            start: Instant::now(),
            ts_us,
            child_ns: 0,
            task,
            first: true,
            path_start: 0,
            restore_len: 0,
        });
    });
    ProcGuard { active: true }
}

#[cold]
fn exit_proc_slow() {
    CALL_STACK.with(|stack| {
        stack.borrow_mut().finish(Instant::now(), false);
    });
}

// Park only the yielding task. For a nested waitfor=FALSE the caller
// continues on this same thread and must keep its own trace open. This
// scope also restores the frames on forced coroutine unwinding.
pub(crate) struct ParkedProcs(Vec<StackFrame>);

pub(crate) fn park_procs(task: u64) -> ParkedProcs {
    let mut parked = Vec::new();
    CALL_STACK.with(|stack| {
        let mut stack = stack.borrow_mut();
        if !stack.frames.last().is_some_and(|frame| frame.task == Some(task)) {
            return;
        }
        let end = Instant::now();
        while stack.frames.last().is_some_and(|frame| frame.task == Some(task)) {
            parked.push(stack.finish(end, true).unwrap());
        }
    });
    ParkedProcs(parked)
}

impl Drop for ParkedProcs {
    fn drop(&mut self) {
        if self.0.is_empty() {
            return;
        }
        CALL_STACK.with(|stack| {
            let mut stack = stack.borrow_mut();
            let now = Instant::now();
            for mut frame in self.0.drain(..).rev() {
                let gap = now.duration_since(frame.start).as_micros().min(u64::MAX as u128) as u64;
                frame.ts_us = frame.ts_us.saturating_add(gap);
                frame.start = now;
                frame.child_ns = 0;
                frame.first = false;
                stack.push(frame);
            }
        });
    }
}

impl Drop for ProcGuard {
    #[inline(always)]
    fn drop(&mut self) {
        if self.active {
            exit_proc_slow();
        }
    }
}

/// Zero-overhead RAII span guard for GC cycles.
pub struct GcGuard {
    start: Option<Instant>,
}

#[inline(always)]
pub fn enter_gc() -> GcGuard {
    if !is_active() && !crate::flight_recorder::enabled() {
        return GcGuard { start: None };
    }
    GcGuard {
        start: Some(Instant::now()),
    }
}

impl Drop for GcGuard {
    #[inline(always)]
    fn drop(&mut self) {
        if let Some(start) = self.start {
            let elapsed = start.elapsed();
            if crate::flight_recorder::enabled() {
                crate::flight_recorder::record_gc(elapsed);
            }
            record_gc_duration(elapsed);
        }
    }
}

#[inline]
pub fn record_gc_duration(duration: Duration) {
    if !is_active() {
        return;
    }
    let ns = duration.as_nanos().min(u64::MAX as u128) as u64;
    TICK_GC_NS.with(|c| c.set(c.get().saturating_add(ns)));
}

#[inline]
pub(crate) fn set_pending_host_phases(hot_reload: Duration, input: Duration) {
    let hr = hot_reload.as_micros().min(u64::MAX as u128) as u64;
    let inp = input.as_micros().min(u64::MAX as u128) as u64;
    // Separate input/host GC from VM-phase GC before `Vm::tick()` begins so
    // `on_vm_tick_end` never subtracts input-phase GC from `vm_dur`.
    let input_gc = TICK_GC_NS.with(|c| c.replace(0));
    PENDING_INPUT_GC_NS.with(|c| c.set(input_gc));
    PENDING_HOST_PHASES.with(|c| c.set((hr, inp)));
}

#[inline]
fn take_pending_host_phases() -> (u64, u64) {
    PENDING_HOST_PHASES.with(|c| c.replace((0, 0)))
}

#[inline]
fn take_tick_gc_us() -> (u64, u64) {
    let vm_gc_ns = TICK_GC_NS.with(|c| c.replace(0));
    let input_gc_ns = PENDING_INPUT_GC_NS.with(|c| c.replace(0));
    (
        ns_to_us_nonzero(vm_gc_ns),
        ns_to_us_nonzero(vm_gc_ns.saturating_add(input_gc_ns)),
    )
}

#[derive(Default)]
struct VmProfileBridge {
    session_id: u64,
    enabled_vm_profile: bool,
    ticks_since_sync: u32,
    last_world_profile: HashMap<String, (u64, u64, u64)>,
    last_proc_stats: HashMap<(NodeIndex, &'static str), (u64, u64)>,
    last_native_stats: HashMap<String, (u64, u64)>,
}

impl VmProfileBridge {
    fn snapshot_world_profile(vm: &mut Vm) -> HashMap<String, (u64, u64, u64)> {
        let mut out = HashMap::default();
        if !vm.profile.enabled {
            return out;
        }
        let val = vm.world_profile(&[
            crate::value::Value::Num(0.0),
            crate::value::Value::str("json"),
        ]);
        let crate::value::Value::Text(text) = val else {
            return out;
        };
        let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(text.flat().as_ref()) else {
            return out;
        };
        for row in rows {
            let Some(name) = row.get("name").and_then(Value::as_str) else {
                continue;
            };
            let calls = row.get("calls").and_then(Value::as_u64).unwrap_or(0);
            let self_ns = (row.get("self").and_then(Value::as_f64).unwrap_or(0.0) * 1e9)
                .max(0.0) as u64;
            let total_ns = (row.get("total").and_then(Value::as_f64).unwrap_or(0.0) * 1e9)
                .max(0.0) as u64;
            out.insert(name.to_owned(), (calls, self_ns, total_ns));
        }
        out
    }

    fn begin_session(&mut self, session_id: u64, vm: &mut Vm) {
        self.session_id = session_id;
        self.ticks_since_sync = 0;
        if !vm.profile.enabled {
            vm.profile.enabled = true;
            self.enabled_vm_profile = true;
        } else {
            self.enabled_vm_profile = false;
        }
        self.last_world_profile = Self::snapshot_world_profile(vm);
        self.last_proc_stats = vm.proc_stats.clone();
        self.last_native_stats = vm
            .native_stats
            .iter()
            .map(|(k, &(c, d))| (k.clone(), (c, d.as_nanos().min(u64::MAX as u128) as u64)))
            .collect();
    }

    fn restore_vm(&mut self, vm: &mut Vm) {
        if self.enabled_vm_profile {
            vm.profile.enabled = false;
            self.enabled_vm_profile = false;
        }
        self.session_id = 0;
        self.last_world_profile.clear();
        self.last_proc_stats.clear();
        self.last_native_stats.clear();
    }

    fn sync_due(&mut self) -> bool {
        let due = self.ticks_since_sync == 0;
        self.ticks_since_sync = (self.ticks_since_sync + 1) % VM_SYNC_INTERVAL_TICKS;
        due
    }

    fn ingest_deltas(&mut self, vm: &mut Vm, state: &mut Profiler) {
        // Once direct spans exist, effective_procs uses them for the rest
        // of this session. Avoid serializing and parsing world.Profile for
        // thousands of procedures just to throw away the fallback data.
        if state.span_procs.is_empty() {
            self.ingest_proc_deltas(vm, state);
        }
        self.ingest_native_deltas(vm, state);
    }

    fn ingest_proc_deltas(&mut self, vm: &mut Vm, state: &mut Profiler) {
        let mut got_world_profile = false;
        if vm.profile.enabled {
            let current = Self::snapshot_world_profile(vm);
            for (name, &(calls, self_ns, total_ns)) in &current {
                let (prev_calls, prev_self, prev_total) = self
                    .last_world_profile
                    .get(name)
                    .copied()
                    .unwrap_or((0, 0, 0));
                let dc = if calls >= prev_calls { calls - prev_calls } else { calls };
                let ds = if self_ns >= prev_self { self_ns - prev_self } else { self_ns };
                let dt = if total_ns >= prev_total { total_ns - prev_total } else { total_ns };
                if dc > 0 || ds > 0 || dt > 0 {
                    state.record_proc_aggregate(name, dc, ds, dt);
                    got_world_profile = true;
                }
            }
            self.last_world_profile = current;
        }

        if !got_world_profile && !vm.proc_stats.is_empty() {
            for (&(ty, pname), &(calls, self_ns)) in &vm.proc_stats {
                let (prev_calls, prev_self) = self
                    .last_proc_stats
                    .get(&(ty, pname))
                    .copied()
                    .unwrap_or((0, 0));
                let dc = if calls >= prev_calls { calls - prev_calls } else { calls };
                let ds = if self_ns >= prev_self { self_ns - prev_self } else { self_ns };
                if dc > 0 || ds > 0 {
                    let owner = vm.type_path(ty).trim_end_matches('/');
                    let full = if owner.is_empty() {
                        format!("/proc/{pname}")
                    } else {
                        format!("{owner}/{pname}")
                    };
                    state.record_proc_aggregate(&full, dc, ds, ds);
                }
            }
            self.last_proc_stats = vm.proc_stats.clone();
        }
    }

    fn ingest_native_deltas(&mut self, vm: &Vm, state: &mut Profiler) {
        if !vm.native_stats.is_empty() {
            let mut current_natives = HashMap::default();
            for (name, &(calls, dur)) in &vm.native_stats {
                let ns = dur.as_nanos().min(u64::MAX as u128) as u64;
                let (prev_calls, prev_ns) = self
                    .last_native_stats
                    .get(name)
                    .copied()
                    .unwrap_or((0, 0));
                let dc = if calls >= prev_calls { calls - prev_calls } else { calls };
                let dn = if ns >= prev_ns { ns - prev_ns } else { ns };
                if dc > 0 || dn > 0 {
                    state.record_native_aggregate(name, dc, dn);
                }
                current_natives.insert(name.clone(), (calls, ns));
            }
            self.last_native_stats = current_natives;
        }
    }
}

/// Forget object counters and procedure baselines before replacing the VM.
/// An active process-wide recording will attach to the next world on tick 1.
pub(crate) fn detach_round(vm: &mut Vm) {
    VM_BRIDGE.with_borrow_mut(|bridge| bridge.restore_vm(vm));
    TICK_GC_NS.with(|c| c.set(0));
    PENDING_INPUT_GC_NS.with(|c| c.set(0));
    let mut state = GLOBAL.state.lock().unwrap();
    state.vm_attached = false;
    VM_HOOK_ACTIVE.store(state.active, Ordering::Release);
}

/// Called at the start of `Vm::tick()` only when `vm_hook_active()` is true.
#[cold]
pub(crate) fn on_vm_tick_begin(vm: &mut Vm) {
    let mut state = GLOBAL.state.lock().unwrap();
    if !state.active {
        VM_BRIDGE.with(|b| b.borrow_mut().restore_vm(vm));
        state.vm_attached = false;
        VM_HOOK_ACTIVE.store(false, Ordering::Release);
        return;
    }
    state.vm_attached = true;
    let sid = state.session_id;
    drop(state);
    VM_BRIDGE.with(|b| {
        let mut bridge = b.borrow_mut();
        if bridge.session_id != sid {
            bridge.begin_session(sid, vm);
        }
    });
}

/// Called at the end of `Vm::tick()` only when `vm_hook_active()` is true.
#[cold]
pub(crate) fn on_vm_tick_end(vm: &mut Vm, vm_dur: Duration, view_dur: Duration, total_dur: Duration) {
    let (hot_reload_us, input_us) = take_pending_host_phases();
    let (vm_gc_us, gc_us) = take_tick_gc_us();
    let raw_vm_us = vm_dur.as_micros().min(u64::MAX as u128) as u64;
    let vm_us = raw_vm_us.saturating_sub(vm_gc_us);
    let view_us = view_dur.as_micros().min(u64::MAX as u128) as u64;
    let total_us = total_dur.as_micros().min(u64::MAX as u128) as u64;
    let budget_us = (f64::from(vm.tick_lag()) * 100_000.0).round().max(1.0) as u64;

    let sample = TickPhaseSample {
        tick: vm.tick_count,
        total_us,
        budget_us,
        hot_reload_us,
        input_us,
        vm_us,
        gc_us,
        view_us,
        clients: vm.clients.len().min(u32::MAX as usize) as u32,
    };

    let mut state = GLOBAL.state.lock().unwrap();
    if !state.active {
        VM_BRIDGE.with(|b| b.borrow_mut().restore_vm(vm));
        state.vm_attached = false;
        VM_HOOK_ACTIVE.store(false, Ordering::Release);
        return;
    }

    let flush_now = state.flush_requested;
    let will_hit_ticks = state
        .config
        .max_ticks
        .is_some_and(|limit| limit > 0 && state.ticks_total + 1 >= limit);
    let will_hit_time = state.config.max_seconds.is_some_and(|secs| {
        secs > 0.0 && state.elapsed_since_start().as_secs_f64() >= secs
    });

    let should_sync = flush_now
        || will_hit_ticks
        || will_hit_time
        || VM_BRIDGE.with(|b| b.borrow_mut().sync_due());

    if should_sync {
        VM_BRIDGE.with(|b| b.borrow_mut().ingest_deltas(vm, &mut state));
    }

    let auto_stopped = state.record_tick(sample);
    if flush_now || auto_stopped {
        if auto_stopped {
            ACTIVE.store(false, Ordering::Release);
        }
        VM_BRIDGE.with(|b| b.borrow_mut().restore_vm(vm));
        state.vm_attached = false;
        state.flush_requested = false;
        state.flush_completed_seq = state.flush_completed_seq.wrapping_add(1);
        if auto_stopped {
            VM_HOOK_ACTIVE.store(false, Ordering::Release);
        }
        GLOBAL.flushed_cv.notify_all();
    }
}

/// RAII handle for startup `DMRUN_PROFILE_OUT` profiling sessions.
pub struct EnvProfileGuard {
    path: PathBuf,
    format: ExportFormat,
    flushed: bool,
}

/// Enable startup profiling if `DMRUN_PROFILE_OUT` is configured in the environment.
pub fn init_from_env() -> Option<EnvProfileGuard> {
    let raw = crate::settings::env_var("DMRUN_PROFILE_OUT").ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = PathBuf::from(trimmed);
    let format = crate::settings::env_var("DMRUN_PROFILE_FORMAT")
        .ok()
        .and_then(|v| ExportFormat::parse(&v))
        .unwrap_or_else(|| ExportFormat::from_path(&path));
    start(ProfileConfig::default());
    eprintln!(
        "[profiler] startup recording active -> {} (format={})",
        path.display(),
        format.as_str()
    );
    Some(EnvProfileGuard {
        path,
        format,
        flushed: false,
    })
}

/// Flush final VM counters and write the `DMRUN_PROFILE_OUT` file cleanly.
pub fn finish_env_session(guard: &mut Option<EnvProfileGuard>, vm: &mut Vm) {
    let Some(g) = guard.as_mut() else {
        return;
    };
    if g.flushed {
        return;
    }
    {
        let mut state = GLOBAL.state.lock().unwrap();
        if state.active {
            VM_BRIDGE.with(|b| {
                let mut bridge = b.borrow_mut();
                if bridge.session_id == state.session_id {
                    bridge.ingest_deltas(vm, &mut state);
                }
                bridge.restore_vm(vm);
            });
            state.vm_attached = false;
        }
    }
    g.flush_now();
}

impl EnvProfileGuard {
    fn flush_now(&mut self) {
        if self.flushed {
            return;
        }
        self.flushed = true;
        let payload = stop_and_export(self.format);
        if let Some(parent) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::write(&self.path, &payload) {
            Ok(()) => eprintln!(
                "[profiler] wrote {} bytes ({}) to {}",
                payload.len(),
                self.format.as_str(),
                self.path.display()
            ),
            Err(err) => eprintln!(
                "[profiler] failed to write {}: {err}",
                self.path.display()
            ),
        }
    }
}

impl Drop for EnvProfileGuard {
    fn drop(&mut self) {
        self.flush_now();
    }
}

fn ns_to_us_nonzero(ns: u64) -> u64 {
    if ns == 0 {
        0
    } else {
        (ns / 1000).max(1)
    }
}

fn add_folded(map: &mut BTreeMap<String, u64>, key: &str, us: u64) {
    if us > 0 {
        *map.entry(key.to_owned()).or_default() += us;
    }
}

fn sanitize_frame(frame: &str) -> String {
    let mut out = String::with_capacity(frame.len());
    push_sanitized_frame(&mut out, frame);
    out
}

fn push_sanitized_frame(out: &mut String, frame: &str) {
    let trimmed = frame.trim();
    if trimmed.is_empty() {
        out.push_str("(anon)");
        return;
    }
    for ch in trimmed.chars() {
        match ch {
            ';' => out.push(','),
            '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
}

fn percentile(sorted: &[u64], pct: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() * pct + 99) / 100)
        .saturating_sub(1)
        .min(sorted.len() - 1);
    sorted[idx]
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

#[cfg(test)]
pub(crate) static TEST_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

#[cfg(test)]
mod tests {
    use super::*;
    use super::TEST_LOCK as GLOBAL_TEST_LOCK;

    #[test]
    fn disabled_path_does_not_allocate_or_evaluate_lazy_closure() {
        let _lock = GLOBAL_TEST_LOCK.lock().unwrap();
        let _ = stop_and_export(ExportFormat::Json);
        assert!(!is_active());
        assert_eq!(std::mem::size_of::<ProcGuard>(), 1);
        let mut called = false;
        {
            let _g1 = enter_proc("/proc/fast_path");
            let _g2 = enter_proc_with(|| {
                called = true;
                String::from("/proc/should_never_format")
            });
            let _gc = enter_gc();
        }
        assert!(!called, "lazy proc name closure must not execute when disabled");
    }

    #[test]
    fn incident_samples_are_bounded_and_leave_live_stacks_intact() {
        let mut p = Profiler::default();
        p.start(ProfileConfig::default());
        for i in 1..=30 {
            let proc = format!("/proc/work{i}");
            p.record_span(Cow::Owned(proc.clone()), "proc", &format!("tick;vm;{proc}"), 0, i*1000, i*1000);
        }
        let before = p.export_folded();
        let (top, stacks) = p.flight_profile().render();
        assert_eq!(top.len(), 20);
        assert_eq!(top[0]["name"], "/proc/work30");
        assert_eq!(top[19]["name"], "/proc/work11");
        assert!(stacks.contains("tick;vm;/proc/work30 30\n"));
        assert!(p.is_recording());
        assert_eq!(p.export_folded(), before);
    }

    #[test]
    fn folded_export_formats_phases_and_procs_for_flamegraph() {
        let mut p = Profiler::default();
        p.start(ProfileConfig::default());
        p.record_tick(TickPhaseSample {
            tick: 1,
            total_us: 1000,
            budget_us: 50_000,
            hot_reload_us: 10,
            input_us: 40,
            vm_us: 600,
            gc_us: 50,
            view_us: 300,
            clients: 3,
        });
        p.record_proc_aggregate("/mob/Life", 10, 400_000, 500_000);
        p.record_proc_aggregate("/datum/controller/fire", 2, 120_000, 120_000);
        p.record_native_aggregate("view", 5, 30_000);
        p.stop();

        let folded = p.export_folded();
        let lines: BTreeMap<String, u64> = folded
            .lines()
            .map(|line| {
                let (stack, count) = line.rsplit_once(' ').expect("valid folded line");
                (stack.to_owned(), count.parse::<u64>().unwrap())
            })
            .collect();
        assert_eq!(lines.get("tick;hot_reload"), Some(&10));
        assert_eq!(lines.get("tick;input"), Some(&40));
        assert_eq!(lines.get("tick;gc"), Some(&50));
        assert_eq!(lines.get("tick;view"), Some(&300));
        assert_eq!(lines.get("tick;vm;/mob/Life"), Some(&400));
        assert_eq!(lines.get("tick;vm;/datum/controller/fire"), Some(&120));
        assert_eq!(lines.get("tick;vm;native;view"), Some(&30));
        assert_eq!(lines.get("tick;vm;(vm_overhead)"), Some(&50));
    }

    #[test]
    fn chrome_trace_exports_valid_complete_events_and_nested_phases() {
        let mut p = Profiler::default();
        p.start(ProfileConfig::default());
        p.record_tick(TickPhaseSample {
            tick: 7,
            total_us: 2500,
            budget_us: 2000,
            hot_reload_us: 50,
            input_us: 100,
            vm_us: 1400,
            gc_us: 150,
            view_us: 800,
            clients: 4,
        });
        p.record_span(
            Cow::Borrowed("/mob/Move"),
            "proc",
            "tick;vm;/mob/Move",
            100,
            350_000,
            500_000,
        );
        p.record_native_aggregate("step", 8, 90_000);
        p.stop();

        let trace = p.export_chrome_trace();
        let events = trace["traceEvents"].as_array().expect("traceEvents array");
        assert!(events.iter().any(|e| e["ph"] == "M" && e["name"] == "thread_name"));

        let tick_ev = events
            .iter()
            .find(|e| e["ph"] == "X" && e["cat"] == "tick" && e["name"] == "tick")
            .expect("tick complete event");
        assert_eq!(tick_ev["args"]["tick"], 7);
        assert_eq!(tick_ev["args"]["overrun"], true);
        let tick_ts = tick_ev["ts"].as_u64().unwrap();
        let tick_end = tick_ts + tick_ev["dur"].as_u64().unwrap();

        let phases: Vec<_> = events
            .iter()
            .filter(|e| e["ph"] == "X" && e["cat"] == "phase")
            .collect();
        let phase_names: Vec<&str> = phases
            .iter()
            .map(|e| e["name"].as_str().unwrap())
            .collect();
        assert_eq!(phase_names, ["hot_reload", "input", "vm", "gc", "view"]);
        for ev in phases {
            let ts = ev["ts"].as_u64().unwrap();
            let dur = ev["dur"].as_u64().unwrap();
            assert!(ts >= tick_ts && ts + dur <= tick_end);
        }

        assert!(events
            .iter()
            .any(|e| e["ph"] == "X" && e["cat"] == "proc" && e["name"] == "/mob/Move"));
        assert!(events
            .iter()
            .any(|e| e["ph"] == "X" && e["cat"] == "native" && e["name"] == "step"));
    }

    #[test]
    fn labels_are_scoped_to_owner_and_session_and_exports_remain_ordered() {
        let mut p = Profiler::with_capacities(2, 2);
        p.start(ProfileConfig::default());
        let root = p.vm_label("", "work");
        assert!(Arc::ptr_eq(&root, &p.vm_label("", "work")));
        assert_eq!(root.raw, "/proc/work");
        let mob = p.vm_label("/mob", "work");
        assert_eq!(mob.raw, "/mob/work");
        let escaped = p.vm_label("/obj", "a;中\nb");
        assert_eq!(escaped.raw, "/obj/a;中\nb");
        assert_eq!(escaped.folded(), "/obj/a,中 b");
        for label in [&root, &mob, &escaped] {
            let event = SpanEvent {
                label: label.clone(),
                cat: "proc",
                ts_us: 1,
                dur_us: 1,
            };
            p.record_segment(
                event,
                &format!("tick;vm;{}", label.folded()),
                1000,
                1000,
                true,
            );
        }
        assert_eq!(
            p.export_folded(),
            "tick;vm;/mob/work 1\ntick;vm;/obj/a,中 b 1\ntick;vm;/proc/work 1\n"
        );
        let summary = p.export_json_summary();
        let names: Vec<_> = summary["top_procs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["/mob/work", "/obj/a;中\nb", "/proc/work"]);
        let chrome = p.export_chrome_trace();
        let retained: Vec<_> = chrome["traceEvents"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["cat"] == "proc")
            .map(|v| v["name"].as_str().unwrap())
            .collect();
        assert_eq!(retained, ["/mob/work", "/obj/a;中\nb"]);
        p.stop();
        assert_eq!(p.vm_labels.capacity(), 0);
        assert_eq!(p.export_chrome_trace(), chrome);
        p.start(ProfileConfig::default());
        assert!(p.vm_labels.is_empty());
        assert!(!Arc::ptr_eq(&root, &p.vm_label("", "work")));
    }

    #[test]
    fn vm_label_cache_is_bounded_and_auto_stop_releases_it() {
        const LETTERS: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_";
        let mut p = Profiler::with_capacities(2, 2);
        p.start(ProfileConfig {
            max_ticks: Some(1),
            ..Default::default()
        });
        for start in 0..LETTERS.len() {
            for end in start + 1..=LETTERS.len() {
                for n in 1..=9 {
                    p.vm_label(&LETTERS[start..end], &LETTERS[..n]);
                }
            }
        }
        assert_eq!(p.vm_labels.len(), MAX_VM_LABELS);
        assert_eq!(p.vm_label("/overflow", "work").raw, "/overflow/work");
        assert_eq!(p.vm_labels.len(), MAX_VM_LABELS);
        assert!(p.record_tick(TickPhaseSample::default()));
        assert_eq!(p.vm_labels.capacity(), 0);
    }

    #[test]
    fn json_summary_distinguishes_retained_tail_from_session_and_resets_both() {
        let mut p = Profiler::with_capacities(2, 1);
        p.start(ProfileConfig {
            max_ticks: Some(4),
            ..Default::default()
        });
        for (total_us, budget_us) in [
            (1_000_000, 50_000),
            (2_000, 2_000),
            (3_000, 0),
            (7_000, 5_000),
        ] {
            p.record_tick(TickPhaseSample {
                total_us,
                budget_us,
                vm_us: total_us,
                ..Default::default()
            });
        }
        let summary = p.export_json_summary();
        let t = &summary["ticks"];
        assert_eq!(
            t["session"],
            json!({
                "count": 4, "overruns": 2, "total_ms": 1012.0, "mean_ms": 253.0, "max_ms": 1000.0
            })
        );
        assert_eq!(t["session"]["max_ms"], summary["phases_ms"]["vm"]["max_ms"]);
        assert_eq!(
            t["window"],
            json!({
                "count": 2, "overruns": 1, "mean_ms": 5.0, "p50_ms": 3.0,
                "p95_ms": 7.0, "p99_ms": 7.0, "max_ms": 7.0
            })
        );
        for field in ["count", "overruns"] {
            assert_eq!(t[field], t["session"][field]);
        }
        for field in ["mean_ms", "p50_ms", "p95_ms", "p99_ms", "max_ms"] {
            assert_eq!(t[field], t["window"][field]);
        }
        p.start(ProfileConfig::default());
        let empty = p.export_json_summary();
        for scope in ["window", "session"] {
            assert_eq!(empty["ticks"][scope]["count"], 0);
            assert_eq!(empty["ticks"][scope]["overruns"], 0);
            assert_eq!(empty["ticks"][scope]["mean_ms"], 0.0);
            assert_eq!(empty["ticks"][scope]["max_ms"], 0.0);
        }
    }

    #[test]
    fn json_summary_computes_percentiles_overruns_and_top_n() {
        let mut p = Profiler::with_capacities(100, 100);
        p.start(ProfileConfig {
            max_ticks: Some(10),
            max_seconds: None,
        });
        for i in 1..=10u64 {
            let total_us = i * 10_000; // 10ms .. 100ms
            let stopped = p.record_tick(TickPhaseSample {
                tick: i,
                total_us,
                budget_us: 50_000, // 50ms budget => ticks 6..=10 overrun (5 overruns)
                hot_reload_us: 100,
                input_us: 400,
                vm_us: total_us - 1_500,
                gc_us: 200,
                view_us: 800,
                clients: 1,
            });
            assert_eq!(stopped, i == 10);
        }
        assert!(!p.is_recording());
        assert!(p.auto_stopped);
        p.active = true; // inject aggregates to check top-N ordering
        p.record_proc_aggregate("/proc/slow", 5, 9_000_000, 12_000_000);
        p.record_proc_aggregate("/proc/fast", 100, 1_000_000, 1_000_000);
        p.record_native_aggregate("oview", 20, 4_000_000);
        p.stop();

        let summary = p.export_json_summary();
        assert_eq!(summary["ticks"]["count"], 10);
        assert_eq!(summary["ticks"]["overruns"], 5);
        assert_eq!(summary["ticks"]["mean_ms"], 55.0);
        assert_eq!(summary["ticks"]["p50_ms"], 50.0);
        assert_eq!(summary["ticks"]["p95_ms"], 100.0);
        assert_eq!(summary["ticks"]["max_ms"], 100.0);

        let top_procs = summary["top_procs"].as_array().unwrap();
        assert_eq!(top_procs[0]["name"], "/proc/slow");
        assert_eq!(top_procs[0]["calls"], 5);
        assert_eq!(top_procs[0]["self_ms"], 9.0);
        assert_eq!(top_procs[0]["share_pct"], 90.0);
        assert_eq!(top_procs[1]["name"], "/proc/fast");

        let top_natives = summary["top_natives"].as_array().unwrap();
        assert_eq!(top_natives[0]["name"], "oview");
        assert_eq!(top_natives[0]["total_ms"], 4.0);
        assert!(summary["process"]["pid"].as_u64().unwrap() > 0);
    }

    #[test]
    fn nested_enter_proc_builds_hierarchical_folded_stacks() {
        let _lock = GLOBAL_TEST_LOCK.lock().unwrap();
        start(ProfileConfig::default());
        assert!(is_active());
        {
            let _outer = enter_proc("/mob/Life");
            std::thread::sleep(Duration::from_micros(50));
            {
                let _inner = enter_proc_with(|| "/datum/process".to_owned());
                std::thread::sleep(Duration::from_micros(50));
            }
        }
        let folded = stop_and_export(ExportFormat::Folded);
        assert!(!is_active());
        assert!(
            folded.contains("tick;vm;/mob/Life;/datum/process "),
            "expected nested folded stack, got:\n{folded}"
        );
        assert!(
            folded.contains("tick;vm;/mob/Life "),
            "expected outer folded stack, got:\n{folded}"
        );
    }

    #[test]
    fn sleeping_waitfor_calls_do_not_nest_unrelated_ticks() {
        // A suspended coroutine is still alive while other procs run on
        // the same OS thread. Neither the call count nor the stack should
        // depend on how many times it stops and resumes.
        let _lock = GLOBAL_TEST_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("suspend.dme");
        std::fs::write(
            &dme,
            r#"
/world
    maxx = 2
    maxy = 2
    maxz = 1
    fps = 10
var/started = 0
/proc/awake()
    return 5
/proc/pause_once()
    set waitfor = FALSE
    sleep(2)
    awake()
    sleep(2)
    awake()
/proc/parallel()
    return 7
/world/Tick()
    if(!started)
        started = 1
        pause_once()
    parallel()
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        start(ProfileConfig {
            max_ticks: Some(9),
            ..Default::default()
        });
        for _ in 0..9 {
            vm.tick_start = Instant::now();
            vm.tick();
        }

        let profile = GLOBAL.state.lock().unwrap();
        let folded = profile.export_folded();
        let counters = profile.span_procs.clone();
        let slices = profile.spans.iter().filter(|s| s.label.raw == "/proc/pause_once").count();
        drop(profile);
        assert!(!is_active());
        assert!(!folded.contains("/world/Tick;/world/Tick"), "{folded}");
        assert!(!folded.contains("/proc/pause_once;/proc/parallel"), "{folded}");
        assert!(folded.contains("tick;vm;/proc/pause_once;/proc/awake "), "{folded}");
        assert!(folded.contains("tick;vm;/world/Tick;/proc/parallel "), "{folded}");
        assert_eq!(counters["/proc/parallel"].calls, 9);
        assert_eq!(counters["/proc/pause_once"].calls, 1);
        assert_eq!(counters["/proc/awake"].calls, 2);
        assert_eq!(slices, 3, "trace must exclude both sleeps");
    }

    #[test]
    fn vm_snapshots_use_the_configured_interval() {
        let mut bridge = VmProfileBridge::default();
        let ticks: Vec<_> = (1..=10).filter(|_| bridge.sync_due()).collect();
        assert_eq!(ticks, [1, 5, 9]);
    }

    #[test]
    fn export_format_detects_extensions() {
        assert_eq!(ExportFormat::from_path(Path::new("/tmp/a.folded")), ExportFormat::Folded);
        assert_eq!(ExportFormat::from_path(Path::new("/tmp/a.chrome.json")), ExportFormat::Chrome);
        assert_eq!(ExportFormat::from_path(Path::new("/tmp/a.trace.json")), ExportFormat::Chrome);
        assert_eq!(ExportFormat::from_path(Path::new("/tmp/a.json")), ExportFormat::Json);
    }

    #[test]
    fn vm_tick_integration_captures_phases_and_procs_and_restores_vm_profile_flag() {
        let _lock = GLOBAL_TEST_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("prof.dme");
        std::fs::write(
            &dme,
            r#"
/world
    maxx = 2
    maxy = 2
    maxz = 1
    fps = 20
/proc/work(n)
    var/acc = 0
    for(var/i = 1 to n)
        acc += i
    return acc
/world/Tick()
    work(25)
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        assert!(!vm.profile.enabled);

        start(ProfileConfig {
            max_ticks: Some(3),
            max_seconds: None,
        });
        for _ in 0..4 {
            vm.tick_start = Instant::now();
            vm.tick();
        }
        assert!(!is_active(), "profiler should auto-stop after max_ticks=3");
        assert!(
            !vm.profile.enabled,
            "vm.profile.enabled must be restored to false after profiling stops"
        );

        let summary: Value = serde_json::from_str(&stop_and_export(ExportFormat::Json)).unwrap();
        assert_eq!(summary["ticks"]["count"], 3);
        let top_procs = summary["top_procs"].as_array().unwrap();
        assert!(
            top_procs
                .iter()
                .any(|p| p["name"].as_str().is_some_and(|n| n.ends_with("/work"))),
            "expected /proc/work in top_procs, got {top_procs:?}"
        );
    }

    #[test]
    fn host_phase_split_keeps_input_gc_separate_from_vm_gc() {
        TICK_GC_NS.with(|c| c.set(30_000_000));
        set_pending_host_phases(Duration::from_millis(1), Duration::from_millis(40));
        TICK_GC_NS.with(|c| c.set(5_000_000));
        assert_eq!(take_pending_host_phases(), (1_000, 40_000));
        assert_eq!(take_tick_gc_us(), (5_000, 35_000));
        assert_eq!(take_tick_gc_us(), (0, 0));
    }
}
