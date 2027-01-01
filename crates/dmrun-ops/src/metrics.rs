//! Lock-free runtime telemetry and Prometheus text exposition (`GET /metrics`).
//!
//! Hot-path counters and gauges (ticks, HTTP requests, WebSocket/native
//! sessions, runtime errors) use relaxed atomics so the VM tick loop never
//! blocks on locks or `/proc` I/O. Process-level Linux stats (`/proc/self/*`)
//! are sampled on demand inside the HTTP worker serving `/metrics`.

use std::fmt::Write as _;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tiny_http::{Header, Method, Request, Response};

pub const PROMETHEUS_CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";
const TICK_RING_LEN: usize = 1024;

mod round;
pub use round::{RoundMetrics, RoundPhase, RoundTick, Startup};

/// Lock-free runtime metrics registry.
pub struct Metrics {
    pub round: RoundMetrics,
    pub flight_recorder_incidents_total: AtomicU64,
    pub flight_recorder_dropped_total: AtomicU64,
    pub round_number:AtomicU64,
    pub warm_standby_state:AtomicU64,
    pub warm_standby_bytes:AtomicU64,
    pub warm_standby_build_ms:AtomicU64,
    pub warm_standby_swap_ms:AtomicU64,
    pub warm_standby_swaps_total:AtomicU64,
    pub warm_standby_invalidations_total:AtomicU64,
    up: AtomicU64,
    boot_epoch_ms: AtomicU64,
    started_at: Instant,
    ticks_total: AtomicU64,
    tick_overruns_total: AtomicU64,
    tick_last_us: AtomicU64,
    tick_ring: [AtomicU64; TICK_RING_LEN],
    tick_ring_write: AtomicU64,
    tick_ring_count: AtomicU64,
    players_online: AtomicU64,
    ws_connections_active: AtomicU64,
    byond_native_sessions_active: AtomicU64,
    http_requests_total: AtomicU64,
    runtime_errors_total: AtomicU64,
    vm_defects_total: AtomicU64,
    worldlog_suppressed_total: AtomicU64,
    memlimit_breaches_total: AtomicU64,
    binary_savefile_warnings_total: AtomicU64,
}

static GLOBAL: OnceLock<Metrics> = OnceLock::new();

pub fn global() -> &'static Metrics {
    GLOBAL.get_or_init(Metrics::new)
}

/// Record the server's boot timestamp in milliseconds since Unix epoch.
pub fn init_boot(boot_epoch_ms: u64) {
    let m = global();
    if boot_epoch_ms > 0 {
        m.boot_epoch_ms.store(boot_epoch_ms, Ordering::Relaxed);
    }
}

/// RAII guard tracking an active WebSocket connection in `dmrun_ws_connections_active`.
pub struct WsConnGuard {
    metrics: &'static Metrics,
}

impl WsConnGuard {
    pub fn new() -> Self {
        let metrics = global();
        metrics.ws_connections_active.fetch_add(1, Ordering::Relaxed);
        Self { metrics }
    }
}

impl Drop for WsConnGuard {
    fn drop(&mut self) {
        self.metrics
            .ws_connections_active
            .fetch_sub(1, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProcSample {
    pub rss_bytes: u64,
    pub open_fds: u64,
    pub threads: u64,
}

impl Metrics {
    pub fn begin_new_round(&self){
        self.round.reset();
        self.round_number.fetch_add(1,Ordering::Relaxed);
        self.tick_ring_count.store(0,Ordering::Relaxed);
        self.tick_ring_write.store(0,Ordering::Relaxed);
        self.tick_last_us.store(0,Ordering::Relaxed);
        self.set_sessions(0,0);
    }

    pub fn new() -> Self {
        let boot_epoch_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        Self::with_boot_epoch_ms(boot_epoch_ms)
    }

    pub fn with_boot_epoch_ms(boot_epoch_ms: u64) -> Self {
        Self {
            round: RoundMetrics::default(),
            flight_recorder_incidents_total: Default::default(),
            flight_recorder_dropped_total: Default::default(),
            round_number:AtomicU64::new(1),
            warm_standby_state:Default::default(),
            warm_standby_bytes:Default::default(),
            warm_standby_build_ms:Default::default(),
            warm_standby_swap_ms:Default::default(),
            warm_standby_swaps_total:Default::default(),
            warm_standby_invalidations_total:Default::default(),
            up: AtomicU64::new(0),
            boot_epoch_ms: AtomicU64::new(boot_epoch_ms),
            started_at: Instant::now(),
            ticks_total: AtomicU64::new(0),
            tick_overruns_total: AtomicU64::new(0),
            tick_last_us: AtomicU64::new(0),
            tick_ring: std::array::from_fn(|_| AtomicU64::new(0)),
            tick_ring_write: AtomicU64::new(0),
            tick_ring_count: AtomicU64::new(0),
            players_online: AtomicU64::new(0),
            ws_connections_active: AtomicU64::new(0),
            byond_native_sessions_active: AtomicU64::new(0),
            http_requests_total: AtomicU64::new(0),
            runtime_errors_total: AtomicU64::new(0),
            vm_defects_total: AtomicU64::new(0),
            worldlog_suppressed_total: AtomicU64::new(0),
            memlimit_breaches_total: AtomicU64::new(0),
            binary_savefile_warnings_total: AtomicU64::new(0),
        }
    }

    #[inline]
    pub fn set_up(&self, up: bool) {
        self.up.store(u64::from(up), Ordering::Relaxed);
    }

    #[inline]
    pub fn record_tick(&self, duration: Duration, budget: Duration) {
        let us = duration.as_micros().min(u64::MAX as u128) as u64;
        self.ticks_total.fetch_add(1, Ordering::Relaxed);
        if duration > budget {
            self.tick_overruns_total.fetch_add(1, Ordering::Relaxed);
        }
        self.tick_last_us.store(us, Ordering::Relaxed);
        let slot = self.tick_ring_write.fetch_add(1, Ordering::Relaxed) as usize % TICK_RING_LEN;
        self.tick_ring[slot].store(us, Ordering::Relaxed);
        self.tick_ring_count.fetch_add(1, Ordering::Release);
    }

    #[inline]
    pub fn set_sessions(&self, players_online: u64, byond_native_sessions_active: u64) {
        self.players_online.store(players_online, Ordering::Relaxed);
        self.byond_native_sessions_active
            .store(byond_native_sessions_active, Ordering::Relaxed);
    }

    #[inline]
    pub fn inc_http_requests(&self) {
        self.http_requests_total.fetch_add(1, Ordering::Relaxed);
    }

    #[inline]
    pub fn inc_runtime_errors(&self) {
        self.runtime_errors_total.fetch_add(1, Ordering::Relaxed);
    }

    #[inline]
    pub fn inc_vm_defects(&self) {
        self.vm_defects_total.fetch_add(1, Ordering::Relaxed);
    }

    #[inline]
    pub fn inc_worldlog_suppressed(&self, count: u64) {
        if count > 0 {
            self.worldlog_suppressed_total
                .fetch_add(count, Ordering::Relaxed);
        }
    }

    #[inline]
    pub fn inc_memlimit_breaches(&self) {
        self.memlimit_breaches_total.fetch_add(1, Ordering::Relaxed);
    }

    pub fn inc_binary_savefile_warnings(&self) {
        self.binary_savefile_warnings_total.fetch_add(1, Ordering::Relaxed);
    }

    pub fn binary_savefile_warnings(&self) -> u64 {
        self.binary_savefile_warnings_total.load(Ordering::Relaxed)
    }

    pub fn runtime_errors(&self) -> u64 {
        self.runtime_errors_total.load(Ordering::Relaxed)
    }

    pub fn vm_defects(&self) -> u64 {
        self.vm_defects_total.load(Ordering::Relaxed)
    }

    pub fn worldlog_suppressed(&self) -> u64 {
        self.worldlog_suppressed_total.load(Ordering::Relaxed)
    }

    pub fn memlimit_breaches(&self) -> u64 {
        self.memlimit_breaches_total.load(Ordering::Relaxed)
    }

    /// Compute `(max_ms, p95_ms)` over the recent tick ring buffer.
    pub fn tick_ring_summary_ms(&self) -> (f64, f64) {
        let written = self.tick_ring_count.load(Ordering::Acquire);
        let len = written.min(TICK_RING_LEN as u64) as usize;
        if len == 0 {
            return (0.0, 0.0);
        }
        let mut samples = Vec::with_capacity(len);
        for slot in &self.tick_ring[..len] {
            samples.push(slot.load(Ordering::Relaxed));
        }
        samples.sort_unstable();
        let max_ms = samples[len - 1] as f64 / 1000.0;
        let p95_idx = ((len * 95 + 99) / 100).saturating_sub(1).min(len - 1);
        let p95_ms = samples[p95_idx] as f64 / 1000.0;
        (max_ms, p95_ms)
    }

    /// Render all metrics in Prometheus text exposition format (0.0.4).
    pub fn render_prometheus(&self) -> String {
        self.render_prometheus_with_proc(sample_proc_self())
    }

    pub fn render_prometheus_with_proc(&self, proc_sample: ProcSample) -> String {
        let up = self.up.load(Ordering::Relaxed);
        let uptime_secs = self.started_at.elapsed().as_secs_f64();
        let boot_secs = self.boot_epoch_ms.load(Ordering::Relaxed) as f64 / 1000.0;
        let ticks_total = self.ticks_total.load(Ordering::Relaxed);
        let tick_overruns = self.tick_overruns_total.load(Ordering::Relaxed);
        let tick_last_ms = self.tick_last_us.load(Ordering::Relaxed) as f64 / 1000.0;
        let (tick_max_ms, tick_p95_ms) = self.tick_ring_summary_ms();
        let players = self.players_online.load(Ordering::Relaxed);
        let ws_active = self.ws_connections_active.load(Ordering::Relaxed);
        let native_active = self.byond_native_sessions_active.load(Ordering::Relaxed);
        let http_requests = self.http_requests_total.load(Ordering::Relaxed);
        let runtime_errors = self.runtime_errors();
        let vm_defects = self.vm_defects();
        let worldlog_suppressed = self.worldlog_suppressed();
        let memlimit_breaches = self.memlimit_breaches();
        let save_warnings = self.binary_savefile_warnings();

        let mut out = String::with_capacity(2048);
        for (key,v) in [
            ("flight_recorder_incidents_total", &self.flight_recorder_incidents_total),
            ("flight_recorder_dropped_total", &self.flight_recorder_dropped_total),
            ("round_number",&self.round_number),("warm_standby_state",&self.warm_standby_state),
            ("warm_standby_bytes",&self.warm_standby_bytes),("warm_standby_build_ms",&self.warm_standby_build_ms),
            ("warm_standby_swap_ms",&self.warm_standby_swap_ms),("warm_standby_swaps_total",&self.warm_standby_swaps_total),
            ("warm_standby_invalidations_total",&self.warm_standby_invalidations_total)]{
            let kind=if key.ends_with("_total"){"counter"}else{"gauge"};
            let _=writeln!(out,"# TYPE dmrun_{key} {kind}\ndmrun_{key} {}",v.load(Ordering::Relaxed));
        }
        let _ = writeln!(out, "# HELP dmrun_up Whether the DMRun game server is up and serving (1 = up, 0 = stopping).");
        let _ = writeln!(out, "# TYPE dmrun_up gauge");
        let _ = writeln!(out, "dmrun_up {up}");

        let _ = writeln!(out, "# HELP dmrun_uptime_seconds Seconds elapsed since the DMRun process started.");
        let _ = writeln!(out, "# TYPE dmrun_uptime_seconds gauge");
        let _ = writeln!(out, "dmrun_uptime_seconds {uptime_secs:.3}");

        let _ = writeln!(out, "# HELP dmrun_boot_timestamp_seconds Unix timestamp in seconds when this DMRun process booted.");
        let _ = writeln!(out, "# TYPE dmrun_boot_timestamp_seconds gauge");
        let _ = writeln!(out, "dmrun_boot_timestamp_seconds {boot_secs:.3}");

        let _ = writeln!(out, "# HELP dmrun_ticks_total Total number of world ticks completed since boot.");
        let _ = writeln!(out, "# TYPE dmrun_ticks_total counter");
        let _ = writeln!(out, "dmrun_ticks_total {ticks_total}");

        let _ = writeln!(out, "# HELP dmrun_tick_overruns_total Total number of ticks whose work duration exceeded the tick budget.");
        let _ = writeln!(out, "# TYPE dmrun_tick_overruns_total counter");
        let _ = writeln!(out, "dmrun_tick_overruns_total {tick_overruns}");

        let _ = writeln!(out, "# HELP dmrun_tick_duration_ms_last Work duration of the most recent tick in milliseconds.");
        let _ = writeln!(out, "# TYPE dmrun_tick_duration_ms_last gauge");
        let _ = writeln!(out, "dmrun_tick_duration_ms_last {tick_last_ms:.3}");

        let _ = writeln!(out, "# HELP dmrun_tick_duration_ms_max Maximum tick work duration in milliseconds over the recent ring buffer.");
        let _ = writeln!(out, "# TYPE dmrun_tick_duration_ms_max gauge");
        let _ = writeln!(out, "dmrun_tick_duration_ms_max {tick_max_ms:.3}");

        let _ = writeln!(out, "# HELP dmrun_tick_duration_ms_p95 95th percentile tick work duration in milliseconds over the recent ring buffer.");
        let _ = writeln!(out, "# TYPE dmrun_tick_duration_ms_p95 gauge");
        let _ = writeln!(out, "dmrun_tick_duration_ms_p95 {tick_p95_ms:.3}");

        let _ = writeln!(out, "# HELP dmrun_players_online Current number of players connected to the world.");
        let _ = writeln!(out, "# TYPE dmrun_players_online gauge");
        let _ = writeln!(out, "dmrun_players_online {players}");

        let _ = writeln!(out, "# HELP dmrun_ws_connections_active Current number of active browser WebSocket connections.");
        let _ = writeln!(out, "# TYPE dmrun_ws_connections_active gauge");
        let _ = writeln!(out, "dmrun_ws_connections_active {ws_active}");

        let _ = writeln!(out, "# HELP dmrun_byond_native_sessions_active Current number of active native BYOND DreamSeeker sessions.");
        let _ = writeln!(out, "# TYPE dmrun_byond_native_sessions_active gauge");
        let _ = writeln!(out, "dmrun_byond_native_sessions_active {native_active}");

        let _ = writeln!(out, "# HELP dmrun_process_rss_bytes Process resident set size in bytes.");
        let _ = writeln!(out, "# TYPE dmrun_process_rss_bytes gauge");
        let _ = writeln!(out, "dmrun_process_rss_bytes {}", proc_sample.rss_bytes);

        let _ = writeln!(out, "# HELP dmrun_process_open_fds Current number of open file descriptors.");
        let _ = writeln!(out, "# TYPE dmrun_process_open_fds gauge");
        let _ = writeln!(out, "dmrun_process_open_fds {}", proc_sample.open_fds);

        let _ = writeln!(out, "# HELP dmrun_process_threads Current number of OS threads in the process.");
        let _ = writeln!(out, "# TYPE dmrun_process_threads gauge");
        let _ = writeln!(out, "dmrun_process_threads {}", proc_sample.threads);

        let _ = writeln!(out, "# HELP dmrun_http_requests_total Total number of HTTP requests received by the server.");
        let _ = writeln!(out, "# TYPE dmrun_http_requests_total counter");
        let _ = writeln!(out, "dmrun_http_requests_total {http_requests}");

        let _ = writeln!(out, "# HELP dmrun_runtime_errors_total Uncaught DM proc errors since boot, including those routed to world/Error.");
        let _ = writeln!(out, "# TYPE dmrun_runtime_errors_total counter");
        let _ = writeln!(out, "dmrun_runtime_errors_total {runtime_errors}");

        let _ = writeln!(out, "# HELP dmrun_vm_defects_total Engine-internal VM defects or unsupported engine operations since boot.");
        let _ = writeln!(out, "# TYPE dmrun_vm_defects_total counter");
        let _ = writeln!(out, "dmrun_vm_defects_total {vm_defects}");

        let _ = writeln!(out, "# HELP dmrun_worldlog_suppressed_total Total world.log lines suppressed by the worldlog rate limiter since boot.");
        let _ = writeln!(out, "# TYPE dmrun_worldlog_suppressed_total counter");
        let _ = writeln!(out, "dmrun_worldlog_suppressed_total {worldlog_suppressed}");

        let _ = writeln!(out, "# HELP dmrun_memlimit_breaches_total Total hard memory limit breaches detected by the memlimit guard since boot.");
        let _ = writeln!(out, "# TYPE dmrun_memlimit_breaches_total counter");
        let _ = writeln!(out, "dmrun_memlimit_breaches_total {memlimit_breaches}");

        let _ = writeln!(out, "# HELP dmrun_binary_savefile_warnings_total First in-memory mutation of each loaded binary savefile tree since boot.");
        let _ = writeln!(out, "# TYPE dmrun_binary_savefile_warnings_total counter");
        let _ = writeln!(out, "dmrun_binary_savefile_warnings_total {save_warnings}");

        self.round.render(&mut out);
        out
    }
}

#[cfg(any(test, target_os = "linux"))]
fn parse_statm_rss(statm: &str, page_size: u64) -> Option<u64> {
    let resident_pages = statm.split_ascii_whitespace().nth(1)?.parse::<u64>().ok()?;
    resident_pages.checked_mul(page_size)
}

#[cfg(any(test, target_os = "linux"))]
fn parse_status_threads(status: &str) -> Option<u64> {
    status.lines().find_map(|line| {
        let rest = line.strip_prefix("Threads:")?;
        rest.trim().parse::<u64>().ok()
    })
}

/// Sample RSS, open FDs, and thread count from `/proc/self/*` on Linux.
/// Runs only on `/metrics` scrape worker threads so it never blocks the tick loop.
#[cfg(target_os = "linux")]
pub fn sample_proc_self() -> ProcSample {
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    let page_size = if page_size > 0 { page_size as u64 } else { 4096 };
    let rss_bytes = std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|text| parse_statm_rss(&text, page_size))
        .unwrap_or(0);
    // `read_dir` temporarily opens one descriptor for `/proc/self/fd` itself.
    let open_fds = std::fs::read_dir("/proc/self/fd")
        .ok()
        .map(|entries| (entries.count() as u64).saturating_sub(1))
        .unwrap_or(0);
    let threads = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| parse_status_threads(&text))
        .unwrap_or(0);
    ProcSample {
        rss_bytes,
        open_fds,
        threads,
    }
}

#[cfg(windows)]
pub fn sample_proc_self() -> ProcSample {
    use std::os::windows::io::RawHandle;
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        size: u32,
        faults: u32,
        peak_working_set: usize,
        working_set: usize,
        quota_and_pagefile: [usize; 6],
    }
    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(size_of::<Counters>() == 72);
    #[link(name = "psapi")]
    extern "system" {
        fn GetProcessMemoryInfo(process: RawHandle, info: *mut Counters, len: u32) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> RawHandle;
        fn GetProcessHandleCount(process: RawHandle, count: *mut u32) -> i32;
    }
    let size = std::mem::size_of::<Counters>() as u32;
    let mut info = Counters { size, ..Default::default() };
    let mut handles = 0;
    // SAFETY: borrowed process pseudo handle and initialized PROCESS_MEMORY_COUNTERS.
    unsafe {
        let process = GetCurrentProcess();
        GetProcessMemoryInfo(process, &mut info, size);
        GetProcessHandleCount(process, &mut handles);
    }
    let threads = dmrun_core::windows_threads::ids(std::process::id())
        .map_or(0, |ids| ids.len() as u64);
    ProcSample { rss_bytes: info.working_set as u64, open_fds: handles.into(), threads }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn sample_proc_self() -> ProcSample {
    ProcSample::default()
}

/// Check access control for `GET /metrics`:
/// - When `configured_token` is set (from `DMRUN_METRICS_TOKEN`), require a
///   matching `Authorization: Bearer <token>` header (constant-time SHA-256 compare).
/// - Otherwise, allow loopback socket peers only (and reject forwarded proxy
///   requests when `--behind-proxy` is enabled).
pub fn authorize_request(
    peer: Option<IpAddr>,
    auth_header: Option<&str>,
    has_forwarded_header: bool,
    behind_proxy: bool,
    configured_token: Option<&str>,
) -> Result<(), u16> {
    if let Some(expected) = configured_token.filter(|s| !s.is_empty()) {
        let Some(provided) = auth_header.and_then(|v| v.strip_prefix("Bearer ")) else {
            return Err(401);
        };
        let ok: bool = Sha256::digest(expected.as_bytes())
            .ct_eq(&Sha256::digest(provided.as_bytes()))
            .into();
        return if ok { Ok(()) } else { Err(401) };
    }
    let loopback = peer.is_some_and(|ip| ip.to_canonical().is_loopback());
    let _ = behind_proxy;
    if loopback && !has_forwarded_header {
        Ok(())
    } else {
        Err(403)
    }
}

fn is_loopback_host(host: Option<&str>) -> bool {
    let Some(raw) = host.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let hostname = if let Some(rest) = raw.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        raw.split(':').next().unwrap_or("")
    };
    hostname.eq_ignore_ascii_case("localhost")
        || hostname.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).unwrap()
}

/// Serve `GET /metrics` (or `HEAD /metrics`) on an HTTP worker thread.
pub fn serve_http(req: Request, behind_proxy: bool) {
    let token = dmrun_core::settings::env_var("DMRUN_METRICS_TOKEN").ok();
    serve_http_with(req, global(), behind_proxy, token.as_deref());
}

pub fn serve_http_with(
    req: Request,
    metrics: &Metrics,
    behind_proxy: bool,
    configured_token: Option<&str>,
) {
    if !matches!(req.method(), Method::Get | Method::Head) {
        let resp = Response::from_string("method not allowed\n")
            .with_status_code(405)
            .with_header(header("Allow", "GET, HEAD"))
            .with_header(header("Cache-Control", "no-store"));
        let _ = req.respond(resp);
        return;
    }

    let peer = req.remote_addr().map(|a| a.ip());
    let auth_header = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Authorization"))
        .map(|h| h.value.as_str());
    let host_header = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Host"))
        .map(|h| h.value.as_str());
    let has_forwarded = req.headers().iter().any(|h| {
        h.field.equiv("X-Forwarded-For")
            || h.field.equiv("X-Real-IP")
            || h.field.equiv("Forwarded")
            || h.field.equiv("CF-Connecting-IP")
    });
    let host_ok = configured_token.is_some_and(|s| !s.is_empty()) || is_loopback_host(host_header);

    let auth_result = if !host_ok {
        Err(403)
    } else {
        authorize_request(peer, auth_header, has_forwarded, behind_proxy, configured_token)
    };
    if let Err(status) = auth_result {
        let msg = if status == 401 { "unauthorized\n" } else { "forbidden\n" };
        let mut resp = Response::from_string(msg)
            .with_status_code(status)
            .with_header(header("Cache-Control", "no-store"))
            .with_header(header("X-Content-Type-Options", "nosniff"));
        if status == 401 {
            resp = resp.with_header(header("WWW-Authenticate", "Bearer realm=\"dmrun-metrics\""));
        }
        let _ = req.respond(resp);
        return;
    }

    let body = metrics.render_prometheus();
    let payload = if req.method() == &Method::Head {
        String::new()
    } else {
        body
    };
    let resp = Response::from_string(payload)
        .with_status_code(200)
        .with_header(header("Content-Type", PROMETHEUS_CONTENT_TYPE))
        .with_header(header("Cache-Control", "no-store"))
        .with_header(header("X-Content-Type-Options", "nosniff"));
    let _ = req.respond(resp);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::{Ipv4Addr, Ipv6Addr};
    use std::thread;

    #[test]
    fn promotion_clears_round_samples_and_preserves_process_counters() {
        let m = Metrics::new();
        m.record_tick(Duration::from_millis(42), Duration::from_millis(10));
        m.set_sessions(200, 7);
        m.warm_standby_swaps_total.store(1, Ordering::Relaxed);
        m.round.mark(Startup::FirstView, Duration::from_secs(1));
        m.begin_new_round();
        let text = m.render_prometheus_with_proc(ProcSample::default());
        for line in [
            "dmrun_round_number 2", "dmrun_warm_standby_swaps_total 1",
            "dmrun_players_online 0", "dmrun_ticks_total 1",
        ] {
            assert!(text.lines().any(|s| s == line), "{line}");
        }
        assert_eq!(m.tick_ring_summary_ms(), (0., 0.));
        assert!(text.lines().any(|s| s.strip_prefix("dmrun_round_ms_to_first_view ")
            .is_some_and(|n| n.parse::<f64>() == Ok(0.))));
    }

    #[test]
    fn prometheus_exposition_contains_all_required_metrics_and_values() {
        let m = Metrics::with_boot_epoch_ms(1_700_000_000_500);
        m.set_up(true);
        // Record 100 ticks: 1ms..=100ms with a 50ms budget => 50 overruns, max=100ms, p95=95ms.
        let budget = Duration::from_millis(50);
        for ms in 1..=100u64 {
            m.record_tick(Duration::from_millis(ms), budget);
        }
        m.set_sessions(42, 7);
        m.ws_connections_active.store(35, Ordering::Relaxed);
        m.inc_http_requests();
        m.inc_http_requests();
        m.inc_runtime_errors();
        m.inc_binary_savefile_warnings();

        let text = m.render_prometheus_with_proc(ProcSample {
            rss_bytes: 128 * 1024 * 1024,
            open_fds: 64,
            threads: 12,
        });

        let required = [
            "# TYPE dmrun_up gauge\ndmrun_up 1\n",
            "# TYPE dmrun_uptime_seconds gauge\ndmrun_uptime_seconds ",
            "# TYPE dmrun_boot_timestamp_seconds gauge\ndmrun_boot_timestamp_seconds 1700000000.500\n",
            "# TYPE dmrun_ticks_total counter\ndmrun_ticks_total 100\n",
            "# TYPE dmrun_tick_overruns_total counter\ndmrun_tick_overruns_total 50\n",
            "# TYPE dmrun_tick_duration_ms_last gauge\ndmrun_tick_duration_ms_last 100.000\n",
            "# TYPE dmrun_tick_duration_ms_max gauge\ndmrun_tick_duration_ms_max 100.000\n",
            "# TYPE dmrun_tick_duration_ms_p95 gauge\ndmrun_tick_duration_ms_p95 95.000\n",
            "# TYPE dmrun_players_online gauge\ndmrun_players_online 42\n",
            "# TYPE dmrun_ws_connections_active gauge\ndmrun_ws_connections_active 35\n",
            "# TYPE dmrun_byond_native_sessions_active gauge\ndmrun_byond_native_sessions_active 7\n",
            "# TYPE dmrun_process_rss_bytes gauge\ndmrun_process_rss_bytes 134217728\n",
            "# TYPE dmrun_process_open_fds gauge\ndmrun_process_open_fds 64\n",
            "# TYPE dmrun_process_threads gauge\ndmrun_process_threads 12\n",
            "# TYPE dmrun_http_requests_total counter\ndmrun_http_requests_total 2\n",
            "# TYPE dmrun_runtime_errors_total counter\ndmrun_runtime_errors_total 1\n",
            "# TYPE dmrun_binary_savefile_warnings_total counter\ndmrun_binary_savefile_warnings_total 1\n",
        ];
        for snippet in required {
            assert!(text.contains(snippet), "missing expected snippet:\n{snippet}\nin:\n{text}");
        }
        // Every non-comment line must be `<metric_name> <number>`.
        for line in text.lines() {
            if line.starts_with('#') || line.is_empty() {
                continue;
            }
            let mut parts = line.split_ascii_whitespace();
            let name = parts.next().expect("metric name");
            let val = parts.next().expect("metric value");
            assert!(parts.next().is_none(), "unexpected trailing tokens in {line}");
            assert!(name.starts_with("dmrun_"), "unexpected metric name {name}");
            assert!(val.parse::<f64>().is_ok(), "non-numeric value in {line}");
        }
    }

    #[test]
    fn tick_ring_buffer_wraps_and_evicts_old_spikes() {
        let m = Metrics::new();
        let budget = Duration::from_millis(50);
        // Initial huge spike.
        m.record_tick(Duration::from_millis(500), budget);
        assert_eq!(m.tick_ring_summary_ms(), (500.0, 500.0));
        // Overwrite the entire 1024-slot ring with steady 10ms ticks.
        for _ in 0..TICK_RING_LEN {
            m.record_tick(Duration::from_millis(10), budget);
        }
        let (max_ms, p95_ms) = m.tick_ring_summary_ms();
        assert!((max_ms - 10.0).abs() < 0.001, "expected old spike evicted, got {max_ms}");
        assert!((p95_ms - 10.0).abs() < 0.001, "expected p95=10ms, got {p95_ms}");
        assert_eq!(m.ticks_total.load(Ordering::Relaxed), (TICK_RING_LEN + 1) as u64);
        assert_eq!(m.tick_overruns_total.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn metrics_authorization_matrix() {
        let lo4 = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
        let lo6 = Some(IpAddr::V6(Ipv6Addr::LOCALHOST));
        let remote = Some(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)));

        // Default (no token): loopback allowed, remote forbidden.
        assert_eq!(authorize_request(lo4, None, false, false, None), Ok(()));
        assert_eq!(authorize_request(lo6, None, false, false, None), Ok(()));
        assert_eq!(authorize_request(remote, None, false, false, None), Err(403));
        assert_eq!(authorize_request(None, None, false, false, None), Err(403));

        // Behind proxy without token: reject forwarded loopback requests.
        assert_eq!(authorize_request(lo4, None, true, true, None), Err(403));
        assert_eq!(authorize_request(lo4, None, false, true, None), Ok(()));

        // Token configured: Bearer token required even on loopback; valid token allowed from private net.
        assert_eq!(authorize_request(lo4, None, false, false, Some("secret-123")), Err(401));
        assert_eq!(authorize_request(remote, Some("Bearer wrong"), false, false, Some("secret-123")), Err(401));
        assert_eq!(authorize_request(remote, Some("Basic c2VjcmV0"), false, false, Some("secret-123")), Err(401));
        assert_eq!(authorize_request(remote, Some("Bearer secret-123"), true, true, Some("secret-123")), Ok(()));
        assert_eq!(authorize_request(lo4, Some("Bearer secret-123"), false, false, Some("secret-123")), Ok(()));
    }

    #[test]
    fn proc_parsers_and_sampling_work() {
        assert_eq!(parse_statm_rss("10000 2500 500 10 0 1200 0\n", 4096), Some(2500 * 4096));
        assert_eq!(parse_statm_rss("", 4096), None);
        assert_eq!(parse_status_threads("Name:\tdmrun\nThreads:\t17\nVmRSS:\t1024 kB\n"), Some(17));
        assert_eq!(parse_status_threads("Name:\tdmrun\n"), None);

        #[cfg(any(windows, target_os = "linux"))]
        {
            let sample = sample_proc_self();
            assert!(sample.rss_bytes > 0, "expected positive RSS");
            assert!(sample.open_fds > 0, "expected open descriptors or handles");
            assert!(sample.threads >= 1, "expected at least 1 thread");
        }
    }

    #[test]
    fn http_metrics_endpoint_enforces_token_and_content_type() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = server.server_addr().to_ip().unwrap();
        let m = std::sync::Arc::new(Metrics::with_boot_epoch_ms(1_700_000_123_000));
        m.set_up(true);
        m.record_tick(Duration::from_millis(12), Duration::from_millis(50));
        let worker_m = m.clone();
        let handle = thread::spawn(move || {
            for req in server.incoming_requests().take(3) {
                serve_http_with(req, &worker_m, false, Some("scrape-tok"));
            }
        });

        let url = format!("http://{addr}/metrics");
        // 1. Missing token => 401
        let err = ureq::get(&url).call().unwrap_err();
        let ureq::Error::Status(status, resp) = err else { panic!("expected HTTP status") };
        assert_eq!(status, 401);
        assert!(resp.header("WWW-Authenticate").unwrap_or("").starts_with("Bearer"));

        // 2. Valid Bearer token => 200 + Prometheus content type + metrics payload
        let resp = ureq::get(&url)
            .set("Authorization", "Bearer scrape-tok")
            .call()
            .unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.header("Content-Type"), Some(PROMETHEUS_CONTENT_TYPE));
        let mut body = String::new();
        resp.into_reader().read_to_string(&mut body).unwrap();
        assert!(body.contains("dmrun_up 1\n"));
        assert!(body.contains("dmrun_ticks_total 1\n"));
        assert!(body.contains("dmrun_tick_duration_ms_last 12.000\n"));

        // 3. POST => 405
        let err = ureq::post(&url)
            .set("Authorization", "Bearer scrape-tok")
            .call()
            .unwrap_err();
        let ureq::Error::Status(status, _) = err else { panic!("expected HTTP status") };
        assert_eq!(status, 405);

        handle.join().unwrap();
    }

    #[test]
    fn ops_guard_and_vm_defect_counters_render_in_prometheus() {
        let m = Metrics::new();
        assert_eq!(m.vm_defects(), 0);
        assert_eq!(m.worldlog_suppressed(), 0);
        assert_eq!(m.memlimit_breaches(), 0);

        m.inc_vm_defects();
        m.inc_vm_defects();
        m.inc_worldlog_suppressed(0);
        m.inc_worldlog_suppressed(17);
        m.inc_worldlog_suppressed(3);
        m.inc_memlimit_breaches();

        assert_eq!(m.vm_defects(), 2);
        assert_eq!(m.worldlog_suppressed(), 20);
        assert_eq!(m.memlimit_breaches(), 1);
        assert_eq!(m.runtime_errors(), 0);

        let text = m.render_prometheus_with_proc(ProcSample::default());
        for expected in [
            "# TYPE dmrun_vm_defects_total counter\ndmrun_vm_defects_total 2\n",
            "# TYPE dmrun_worldlog_suppressed_total counter\ndmrun_worldlog_suppressed_total 20\n",
            "# TYPE dmrun_memlimit_breaches_total counter\ndmrun_memlimit_breaches_total 1\n",
            "# TYPE dmrun_runtime_errors_total counter\ndmrun_runtime_errors_total 0\n",
        ] {
            assert!(text.contains(expected), "missing expected snippet:\n{expected}\nin:\n{text}");
        }
    }
}
