//! Production operational guards and DreamDaemon security/CLI parity.
//!
//! All new guards default to OFF / backwards-compatible behavior unless
//! explicitly enabled via CLI flags or environment variables:
//! - Security modes: `--ultrasafe`/`-ultrasafe`, `--safe`/`-safe` (default),
//!   `--trusted`/`-trusted` (env fallback: `DMRUN_SECURITY_MODE`).
//! - Outbound export block: `--no-export-net`/`-no-export-net`
//!   (env fallback: `DMRUN_NO_EXPORT_NET`).
//! - `world.log` rate limiting and file mirroring:
//!   `--worldlog-rate <N>`/`-worldlog-rate <N>` (`DMRUN_WORLDLOG_RATE`),
//!   `--log <file>`/`-log <file>` (`DMRUN_WORLDLOG_FILE`).
//! - RSS memory limit guard:
//!   `--memlimit <auto|NN%|SIZE|off>`/`-memlimit ...` (`DMRUN_MEMLIMIT`).
//! - DreamDaemon CLI aliases:
//!   `--once`/`-once`, `--invisible`/`-invisible`, `--params <str>`/`-params <str>`
//!   (`DMRUN_PARAMS`).

use std::cell::{Cell, RefCell};
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::Context as _;

use crate::value::{DmList, ListCell, Value};

/// Clean non-zero exit code used when `--memlimit` hard threshold is breached
/// after flushing savefiles and finalizing recordings gracefully.
pub const MEMLIMIT_EXIT_CODE: i32 = 73;

const MEMLIMIT_SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
const MEMLIMIT_SOFT_COOLDOWN: Duration = Duration::from_secs(30);
const WORLDLOG_SUMMARY_INTERVAL: Duration = Duration::from_secs(1);

/// DreamDaemon-compatible runtime security mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecurityMode {
    /// Strictest sandbox: blocks `shell()`, `startup()`, `load_ext()`/`call_ext()`,
    /// filesystem writes (`fdel`, `text2file`, `fcopy`), path traversal outside
    /// the world directory, and outbound `world.Export()`.
    Ultrasafe,
    /// Default DreamDaemon mode: blocks `shell()`/`startup()`, restricts sensitive
    /// filesystem writes to the world directory, allows `world.Export()` unless
    /// `--no-export-net` is enabled.
    Safe,
    /// Unrestricted mode (DreamDaemon `-trusted`): permits `shell()`, `startup()`,
    /// and unrestricted filesystem access.
    Trusted,
}

impl SecurityMode {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ultrasafe" => Some(Self::Ultrasafe),
            "safe" => Some(Self::Safe),
            "trusted" => Some(Self::Trusted),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ultrasafe => "ultrasafe",
            Self::Safe => "safe",
            Self::Trusted => "trusted",
        }
    }
}

#[derive(Clone, Debug)]
pub struct OpsConfig {
    pub security_mode: SecurityMode,
    pub no_export_net: bool,
    pub worldlog_rate: u32,
    pub worldlog_file: Option<PathBuf>,
    pub memlimit_bytes: Option<u64>,
    pub once: bool,
    pub invisible: bool,
    pub params: Option<String>,
}

impl Default for OpsConfig {
    fn default() -> Self {
        Self {
            security_mode: SecurityMode::Safe,
            no_export_net: false,
            worldlog_rate: 0,
            worldlog_file: None,
            memlimit_bytes: None,
            once: false,
            invisible: false,
            params: None,
        }
    }
}

static GLOBAL_CONFIG: OnceLock<OpsConfig> = OnceLock::new();
static GLOBAL_WORLDLOG_LIMITER: OnceLock<Mutex<WorldLogLimiter>> = OnceLock::new();
static GLOBAL_WORLDLOG_FILE: Mutex<Option<(PathBuf, BufWriter<File>)>> = Mutex::new(None);
static GLOBAL_MEMLIMIT_TRACKER: OnceLock<Mutex<MemlimitTracker>> = OnceLock::new();

thread_local! {
    static SECURITY_MODE_OVERRIDE: Cell<Option<SecurityMode>> = const { Cell::new(None) };
    static NO_EXPORT_NET_OVERRIDE: Cell<Option<bool>> = const { Cell::new(None) };
    static WORLDLOG_RATE_OVERRIDE: Cell<Option<u32>> = const { Cell::new(None) };
    static WORLDLOG_LIMITER_OVERRIDE: RefCell<Option<WorldLogLimiter>> = const { RefCell::new(None) };
    static WORLDLOG_FILE_OVERRIDE: RefCell<Option<Option<PathBuf>>> = const { RefCell::new(None) };
    static MEMLIMIT_OVERRIDE: Cell<Option<Option<u64>>> = const { Cell::new(None) };
    static ONCE_OVERRIDE: Cell<Option<bool>> = const { Cell::new(None) };
    static INVISIBLE_OVERRIDE: Cell<Option<bool>> = const { Cell::new(None) };
    static PARAMS_OVERRIDE: RefCell<Option<Option<String>>> = const { RefCell::new(None) };
}

fn parse_env_truthy(raw: Option<&str>) -> bool {
    raw.map(str::trim).is_some_and(|v| {
        v == "1"
            || v.eq_ignore_ascii_case("true")
            || v.eq_ignore_ascii_case("yes")
            || v.eq_ignore_ascii_case("on")
    })
}

/// Extract the last value passed to any flag alias (`--flag val`, `--flag=val`, `-flag val`, `-flag=val`).
fn parse_flag_value_any(args: &[String], names: &[&str]) -> anyhow::Result<Option<String>> {
    let mut found = None;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let mut matched = false;
        for &name in names {
            if arg == name {
                let val = args
                    .get(i + 1)
                    .with_context(|| format!("{name} requires a value"))?;
                found = Some(val.clone());
                i += 2;
                matched = true;
                break;
            }
            if let Some(rest) = arg.strip_prefix(name).and_then(|s| s.strip_prefix('=')) {
                anyhow::ensure!(!rest.is_empty(), "{name} requires a non-empty value");
                found = Some(rest.to_owned());
                i += 1;
                matched = true;
                break;
            }
        }
        if !matched {
            i += 1;
        }
    }
    Ok(found)
}

/// Extract all values passed to `--params` / `-params`, joining multiple occurrences with `&`.
pub(crate) fn parse_params_flag(
    args: &[String],
    env_value: Option<&str>,
) -> anyhow::Result<Option<String>> {
    let mut parts = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if matches!(arg, "--params" | "-params") {
            let val = args
                .get(i + 1)
                .with_context(|| format!("{arg} requires a query string value"))?;
            if !val.is_empty() {
                parts.push(val.clone());
            }
            i += 2;
            continue;
        }
        if let Some(rest) = arg
            .strip_prefix("--params=")
            .or_else(|| arg.strip_prefix("-params="))
        {
            if !rest.is_empty() {
                parts.push(rest.to_owned());
            }
            i += 1;
            continue;
        }
        i += 1;
    }
    if !parts.is_empty() {
        return Ok(Some(parts.join("&")));
    }
    Ok(env_value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned))
}

/// Parse `SecurityMode` from CLI flags (last flag wins) and env fallback `DMRUN_SECURITY_MODE`.
pub fn parse_security_mode(
    args: &[String],
    env_value: Option<&str>,
) -> anyhow::Result<SecurityMode> {
    let mut cli_mode = None;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--ultrasafe" | "-ultrasafe" => cli_mode = Some(SecurityMode::Ultrasafe),
            "--safe" | "-safe" => cli_mode = Some(SecurityMode::Safe),
            "--trusted" | "-trusted" => cli_mode = Some(SecurityMode::Trusted),
            // Skip values of flags that take an arbitrary string argument so e.g.
            // `--params -trusted` is not mistaken for a security-mode switch.
            "--params" | "-params" | "--log" | "-log" | "--memlimit" | "-memlimit"
            | "--worldlog-rate" | "-worldlog-rate" => {
                i += 2;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    if let Some(mode) = cli_mode {
        return Ok(mode);
    }
    if let Some(raw) = env_value.map(str::trim).filter(|s| !s.is_empty()) {
        return SecurityMode::parse(raw).with_context(|| {
            format!("invalid DMRUN_SECURITY_MODE '{raw}' (expected ultrasafe, safe, or trusted)")
        });
    }
    Ok(SecurityMode::Safe)
}

pub fn parse_worldlog_rate(
    args: &[String],
    env_value: Option<&str>,
) -> anyhow::Result<u32> {
    if let Some(raw) = parse_flag_value_any(args, &["--worldlog-rate", "-worldlog-rate"])? {
        return raw.trim().parse::<u32>().with_context(|| {
            format!("--worldlog-rate requires a non-negative integer (got '{raw}')")
        });
    }
    if let Some(raw) = env_value.map(str::trim).filter(|s| !s.is_empty()) {
        return raw.parse::<u32>().with_context(|| {
            format!("DMRUN_WORLDLOG_RATE requires a non-negative integer (got '{raw}')")
        });
    }
    Ok(0)
}

pub fn parse_worldlog_file(
    args: &[String],
    env_value: Option<&str>,
) -> anyhow::Result<Option<PathBuf>> {
    if let Some(raw) = parse_flag_value_any(args, &["--log", "-log"])? {
        let trimmed = raw.trim();
        anyhow::ensure!(!trimmed.is_empty(), "--log requires a non-empty file path");
        return Ok(Some(PathBuf::from(trimmed)));
    }
    Ok(env_value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from))
}

pub fn parse_once_flag(args: &[String], env_value: Option<&str>) -> bool {
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--once" | "-once" => return true,
            "--params" | "-params" | "--log" | "-log" | "--memlimit" | "-memlimit"
            | "--worldlog-rate" | "-worldlog-rate" => {
                i += 2;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    parse_env_truthy(env_value)
}

pub fn parse_invisible_flag(args: &[String], env_value: Option<&str>) -> bool {
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--invisible" | "-invisible" => return true,
            "--params" | "-params" | "--log" | "-log" | "--memlimit" | "-memlimit"
            | "--worldlog-rate" | "-worldlog-rate" => {
                i += 2;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    parse_env_truthy(env_value)
}

pub fn parse_no_export_net_flag(args: &[String], env_value: Option<&str>) -> bool {
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--no-export-net" | "-no-export-net" => return true,
            "--params" | "-params" | "--log" | "-log" | "--memlimit" | "-memlimit"
            | "--worldlog-rate" | "-worldlog-rate" => {
                i += 2;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    parse_env_truthy(env_value)
}

/// Parse `--memlimit <auto|NN%|SIZE|off>` against a supplied effective system memory total.
pub fn parse_memlimit_spec(raw: &str, system_mem_bytes: Option<u64>) -> anyhow::Result<Option<u64>> {
    let trimmed = raw.trim();
    anyhow::ensure!(!trimmed.is_empty(), "--memlimit requires a value");
    let lower = trimmed.to_ascii_lowercase();
    if matches!(lower.as_str(), "off" | "0" | "none") {
        return Ok(None);
    }
    if lower == "auto" {
        let total = system_mem_bytes
            .filter(|&n| n > 0)
            .context("--memlimit auto: unable to determine system memory limit")?;
        let bytes = ((u128::from(total) * 80) / 100).max(1) as u64;
        return Ok(Some(bytes));
    }
    if let Some(pct_str) = lower.strip_suffix('%') {
        let pct = pct_str
            .trim()
            .parse::<u64>()
            .with_context(|| format!("invalid --memlimit percentage '{raw}'"))?;
        anyhow::ensure!(
            (1..=99).contains(&pct),
            "--memlimit percentage must be between 1% and 99% (got '{raw}')"
        );
        let total = system_mem_bytes
            .filter(|&n| n > 0)
            .context("--memlimit NN%: unable to determine system memory limit")?;
        let bytes = ((u128::from(total) * u128::from(pct)) / 100).max(1) as u64;
        return Ok(Some(bytes));
    }

    let split = lower
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(lower.len());
    let (num_part, unit_part) = lower.split_at(split);
    anyhow::ensure!(
        !num_part.is_empty(),
        "invalid --memlimit value '{raw}' (expected off, auto, NN%, or byte size like 512M / 4G)"
    );
    let value = num_part
        .parse::<u64>()
        .with_context(|| format!("invalid --memlimit size '{raw}'"))?;
    anyhow::ensure!(
        value > 0,
        "invalid --memlimit size '{raw}' (use 'off' or '0' to disable)"
    );
    let multiplier: u64 = match unit_part.trim() {
        "" | "b" => 1,
        "k" | "kb" | "kib" => 1024,
        "m" | "mb" | "mib" => 1024 * 1024,
        "g" | "gb" | "gib" => 1024 * 1024 * 1024,
        "t" | "tb" | "tib" => 1024 * 1024 * 1024 * 1024,
        _ => anyhow::bail!(
            "invalid --memlimit unit in '{raw}' (supported suffixes: B, K/KB/KiB, M/MB/MiB, G/GB/GiB)"
        ),
    };
    let bytes = value
        .checked_mul(multiplier)
        .with_context(|| format!("--memlimit value '{raw}' overflows u64 bytes"))?;
    Ok(Some(bytes))
}

pub fn parse_memlimit_flag(
    args: &[String],
    env_value: Option<&str>,
    system_mem_bytes: Option<u64>,
) -> anyhow::Result<Option<u64>> {
    if let Some(raw) = parse_flag_value_any(args, &["--memlimit", "-memlimit"])? {
        return parse_memlimit_spec(&raw, system_mem_bytes);
    }
    if let Some(raw) = env_value.map(str::trim).filter(|s| !s.is_empty()) {
        return parse_memlimit_spec(raw, system_mem_bytes);
    }
    Ok(None)
}

#[cfg(any(test, target_os = "linux"))]
fn parse_meminfo_total(meminfo: &str) -> Option<u64> {
    meminfo.lines().find_map(|line| {
        let rest = line.strip_prefix("MemTotal:")?;
        let kb = rest.split_ascii_whitespace().next()?.parse::<u64>().ok()?;
        kb.checked_mul(1024)
    })
}

#[cfg(any(test, target_os = "linux"))]
fn parse_cgroup_limit(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("max") {
        return None;
    }
    let val = trimmed.parse::<u64>().ok()?;
    // Ignore sentinel "unlimited" values (Linux cgroup v1 PAGE_COUNTER_MAX is ~9e18).
    if val == 0 || val >= (1u64 << 60) {
        return None;
    }
    Some(val)
}

/// Effective system memory limit in bytes, respecting Linux cgroup v2/v1 caps
/// alongside `/proc/meminfo` (or `GlobalMemoryStatusEx` on Windows).
pub fn effective_system_memory_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let meminfo_total = std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|s| parse_meminfo_total(&s));
        let cgroup_v2 = std::fs::read_to_string("/sys/fs/cgroup/memory.max")
            .ok()
            .and_then(|s| parse_cgroup_limit(&s));
        let cgroup_v1 = if cgroup_v2.is_none() {
            std::fs::read_to_string("/sys/fs/cgroup/memory/memory.limit_in_bytes")
                .ok()
                .and_then(|s| parse_cgroup_limit(&s))
        } else {
            None
        };
        let cgroup = cgroup_v2.or(cgroup_v1);
        match (meminfo_total, cgroup) {
            (Some(host), Some(cg)) => Some(host.min(cg)),
            (Some(host), None) => Some(host),
            (None, Some(cg)) => Some(cg),
            (None, None) => None,
        }
    }
    #[cfg(windows)]
    {
        #[repr(C)]
        struct MemoryStatusEx {
            length: u32,
            memory_load: u32,
            total_phys: u64,
            avail_phys: u64,
            total_page_file: u64,
            avail_page_file: u64,
            total_virtual: u64,
            avail_virtual: u64,
            avail_extended_virtual: u64,
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GlobalMemoryStatusEx(buf: *mut MemoryStatusEx) -> i32;
        }
        let mut status = MemoryStatusEx {
            length: std::mem::size_of::<MemoryStatusEx>() as u32,
            memory_load: 0,
            total_phys: 0,
            avail_phys: 0,
            total_page_file: 0,
            avail_page_file: 0,
            total_virtual: 0,
            avail_virtual: 0,
            avail_extended_virtual: 0,
        };
        // SAFETY: `status` is properly initialized with its struct size.
        let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
        (ok != 0 && status.total_phys > 0).then_some(status.total_phys)
    }
    #[cfg(target_os = "macos")]
    {
        let mut memsize: u64 = 0;
        let mut len = std::mem::size_of::<u64>();
        // SAFETY: sysctlbyname writes a u64 into memsize when rc == 0.
        let rc = unsafe {
            libc::sysctlbyname(
                c"hw.memsize".as_ptr(),
                (&mut memsize as *mut u64).cast(),
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        (rc == 0 && memsize > 0).then_some(memsize)
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        None
    }
}

#[cfg(any(test, target_os = "linux"))]
fn parse_statm_rss_bytes(statm: &str, page_size: u64) -> Option<u64> {
    let resident_pages = statm.split_ascii_whitespace().nth(1)?.parse::<u64>().ok()?;
    resident_pages.checked_mul(page_size).filter(|&b| b > 0)
}

/// Cross-platform current process RSS in bytes.
pub fn current_rss_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        let page_size = if page_size > 0 { page_size as u64 } else { 4096 };
        let text = std::fs::read_to_string("/proc/self/statm").ok()?;
        parse_statm_rss_bytes(&text, page_size)
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::RawHandle;
        #[repr(C)]
        #[derive(Default)]
        struct ProcessMemoryCounters {
            cb: u32,
            page_fault_count: u32,
            peak_working_set_size: usize,
            working_set_size: usize,
            quota_and_pagefile: [usize; 6],
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> RawHandle;
            fn K32GetProcessMemoryInfo(
                process: RawHandle,
                counters: *mut ProcessMemoryCounters,
                cb: u32,
            ) -> i32;
        }
        let cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
        let mut info = ProcessMemoryCounters {
            cb,
            ..Default::default()
        };
        // SAFETY: borrowed process pseudo-handle and initialized output struct.
        let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut info, cb) };
        (ok != 0 && info.working_set_size > 0).then_some(info.working_set_size as u64)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    if bytes as f64 >= GIB {
        format!("{:.2}GiB ({bytes}B)", bytes as f64 / GIB)
    } else if bytes as f64 >= MIB {
        format!("{:.1}MiB ({bytes}B)", bytes as f64 / MIB)
    } else {
        format!("{bytes}B")
    }
}

impl OpsConfig {
    pub fn from_args_and_env(
        args: &[String],
        mut lookup_env: impl FnMut(&str) -> Option<String>,
    ) -> anyhow::Result<Self> {
        let security_mode =
            parse_security_mode(args, lookup_env("DMRUN_SECURITY_MODE").as_deref())?;
        let no_export_net =
            parse_no_export_net_flag(args, lookup_env("DMRUN_NO_EXPORT_NET").as_deref());
        let worldlog_rate =
            parse_worldlog_rate(args, lookup_env("DMRUN_WORLDLOG_RATE").as_deref())?;
        let worldlog_file =
            parse_worldlog_file(args, lookup_env("DMRUN_WORLDLOG_FILE").as_deref())?;
        let memlimit_bytes = parse_memlimit_flag(
            args,
            lookup_env("DMRUN_MEMLIMIT").as_deref(),
            effective_system_memory_bytes(),
        )?;
        let once = parse_once_flag(args, lookup_env("DMRUN_ONCE").as_deref());
        let invisible = parse_invisible_flag(args, lookup_env("DMRUN_INVISIBLE").as_deref());
        let params = parse_params_flag(args, lookup_env("DMRUN_PARAMS").as_deref())?;
        Ok(Self {
            security_mode,
            no_export_net,
            worldlog_rate,
            worldlog_file,
            memlimit_bytes,
            once,
            invisible,
            params,
        })
    }
}

/// Explicitly parse and install process-wide ops guards at CLI startup.
pub fn init_from_args(args: &[String]) -> anyhow::Result<&'static OpsConfig> {
    let cfg = OpsConfig::from_args_and_env(args, |k| crate::settings::env_var(k).ok())?;
    if cfg.security_mode != SecurityMode::Safe {
        eprintln!("[dmrun] security mode: {}", cfg.security_mode.as_str());
    }
    if cfg.no_export_net {
        eprintln!("[dmrun] outbound world.Export() network disabled (--no-export-net)");
    }
    if cfg.worldlog_rate > 0 {
        eprintln!("[dmrun] world.log rate limit: {} lines/s", cfg.worldlog_rate);
    }
    if let Some(ref path) = cfg.worldlog_file {
        eprintln!("[dmrun] mirroring world.log to {}", path.display());
    }
    if let Some(limit) = cfg.memlimit_bytes {
        eprintln!("[dmrun] memlimit guard active: hard={}", format_bytes(limit));
    }
    let _ = GLOBAL_CONFIG.set(cfg);
    Ok(global_config())
}

fn global_config() -> &'static OpsConfig {
    GLOBAL_CONFIG.get_or_init(|| {
        let args: Vec<String> = std::env::args().collect();
        OpsConfig::from_args_and_env(&args, |k| crate::settings::env_var(k).ok())
            .unwrap_or_default()
    })
}

#[inline]
pub fn security_mode() -> SecurityMode {
    if let Some(mode) = SECURITY_MODE_OVERRIDE.with(Cell::get) {
        return mode;
    }
    if let Some(trusted) = crate::trusted_override() {
        return if trusted {
            SecurityMode::Trusted
        } else {
            SecurityMode::Safe
        };
    }
    global_config().security_mode
}

#[inline]
pub fn no_export_net() -> bool {
    if let Some(v) = NO_EXPORT_NET_OVERRIDE.with(Cell::get) {
        return v;
    }
    global_config().no_export_net
}

#[inline]
pub fn export_net_blocked() -> bool {
    no_export_net() || security_mode() == SecurityMode::Ultrasafe
}

#[inline]
pub fn export_net_block_reason() -> &'static str {
    if security_mode() == SecurityMode::Ultrasafe {
        "world.Export() is blocked in --ultrasafe mode"
    } else {
        "world.Export() outbound network is blocked by --no-export-net"
    }
}

#[inline]
pub fn worldlog_rate() -> u32 {
    if let Some(v) = WORLDLOG_RATE_OVERRIDE.with(Cell::get) {
        return v;
    }
    global_config().worldlog_rate
}

pub fn worldlog_file() -> Option<PathBuf> {
    let over = WORLDLOG_FILE_OVERRIDE.with(|c| c.borrow().clone());
    if let Some(v) = over {
        return v;
    }
    global_config().worldlog_file.clone()
}

#[inline]
pub fn memlimit_bytes() -> Option<u64> {
    if let Some(v) = MEMLIMIT_OVERRIDE.with(Cell::get) {
        return v;
    }
    global_config().memlimit_bytes
}

#[inline]
pub fn once_mode() -> bool {
    if let Some(v) = ONCE_OVERRIDE.with(Cell::get) {
        return v;
    }
    global_config().once
}

#[inline]
pub fn invisible_mode() -> bool {
    if let Some(v) = INVISIBLE_OVERRIDE.with(Cell::get) {
        return v;
    }
    global_config().invisible
}

pub fn world_params_raw() -> Option<String> {
    let over = PARAMS_OVERRIDE.with(|c| c.borrow().clone());
    if let Some(v) = over {
        return v;
    }
    global_config().params.clone()
}

// ---------------------------------------------------------------------------
// World params (`params2list` semantics)
// ---------------------------------------------------------------------------

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn decode_query_component(raw: &str) -> String {
    if !raw.contains(['%', '+']) {
        return raw.to_owned();
    }
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parse a DreamDaemon `-params` / `--params` query string into a DM associative
/// `list` matching BYOND's `params2list` semantics.
pub(crate) fn parse_world_params_list(text: &str) -> Value {
    let mut list = DmList::default();
    if text.is_empty() {
        return Value::List(ListCell::new_rc(list));
    }
    for pair in text.split_terminator(['&', ';']) {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = Value::str(&decode_query_component(k));
        let value = Value::str(&decode_query_component(v));
        let kkey = key.key();
        if let Some(existing) = list.assoc.get(&kkey) {
            if let Value::List(values) = existing {
                values.borrow_mut().items.push(value);
            } else {
                let first = existing.clone();
                list.assoc.insert(kkey, Value::list(vec![first, value]));
            }
        } else {
            list.items.push(key);
            list.assoc.insert(kkey, value);
        }
    }
    Value::List(ListCell::new_rc(list))
}

/// Build the initial `world.params` list from `--params` / `-params` / `DMRUN_PARAMS`.
pub(crate) fn world_params_value() -> Value {
    match world_params_raw() {
        Some(raw) if !raw.is_empty() => parse_world_params_list(&raw),
        _ => Value::list(Vec::new()),
    }
}

// ---------------------------------------------------------------------------
// World-directory path containment (for `--safe` and `--ultrasafe`)
// ---------------------------------------------------------------------------

fn path_within_root(path: &Path, root: &Path, follow_leaf: bool, allow_root: bool) -> bool {
    if path.as_os_str().is_empty() {
        return false;
    }
    let Ok(canon_root) = std::fs::canonicalize(root) else {
        return false;
    };
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        canon_root.join(path)
    };
    let mut cleaned = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::CurDir => {}
            other => cleaned.push(other.as_os_str()),
        }
    }
    if cleaned.as_os_str().is_empty() {
        return false;
    }

    let check = |resolved: &Path| -> bool {
        if !resolved.starts_with(&canon_root) {
            return false;
        }
        allow_root || resolved != canon_root
    };

    if follow_leaf {
        if let Ok(canon) = std::fs::canonicalize(&cleaned) {
            return check(&canon);
        }
    } else if std::fs::symlink_metadata(&cleaned).is_ok() {
        // When deleting (`fdel`), inspect the parent directory instead of
        // following a symlink leaf so removing a link inside the world dir is
        // allowed while traversing through a symlink to outside is blocked.
        if let Some(parent) = cleaned.parent() {
            if let Ok(canon_parent) = std::fs::canonicalize(parent) {
                if let Some(name) = cleaned.file_name() {
                    return check(&canon_parent.join(name));
                }
            }
        }
    }

    // Walk upwards until an existing ancestor canonicalizes; `file_name()` returns
    // `None` for unresolved `..`, rejecting traversal through nonexistent parents.
    let mut tail = Vec::new();
    let mut cur = cleaned.as_path();
    while let Some(name) = cur.file_name() {
        tail.push(name);
        let Some(parent) = cur.parent() else {
            return false;
        };
        cur = parent;
        if let Ok(canon) = std::fs::canonicalize(cur) {
            let mut resolved = canon;
            for part in tail.into_iter().rev() {
                resolved.push(part);
            }
            return check(&resolved);
        }
    }
    false
}

fn path_allowed_against_world(raw: &str, rsc_root: &Path, follow_leaf: bool, allow_root: bool) -> bool {
    if raw.is_empty() || raw.contains('\0') {
        return false;
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        if path_within_root(path, rsc_root, follow_leaf, allow_root) {
            return true;
        }
        if let Ok(cwd) = std::env::current_dir() {
            if cwd != rsc_root && path_within_root(path, &cwd, follow_leaf, allow_root) {
                return true;
            }
        }
        false
    } else {
        // Relative paths are opened relative to the process CWD in `std::fs`;
        // in `dmrun run`, CWD == `rsc_root`. Checking CWD (and `rsc_root` if
        // CWD differs) prevents `..` escapes in both live runs and unit tests.
        let cwd_ok = std::env::current_dir()
            .ok()
            .is_some_and(|cwd| path_within_root(path, &cwd, follow_leaf, allow_root));
        if !cwd_ok {
            return false;
        }
        if !rsc_root.as_os_str().is_empty() {
            path_within_root(path, rsc_root, follow_leaf, allow_root)
        } else {
            true
        }
    }
}

/// Returns `true` when writing/deleting `raw` is permitted under the active `SecurityMode`.
pub(crate) fn write_path_allowed(raw: &str, rsc_root: &Path, follow_leaf: bool) -> bool {
    match security_mode() {
        SecurityMode::Trusted => true,
        SecurityMode::Ultrasafe => false,
        SecurityMode::Safe => path_allowed_against_world(raw, rsc_root, follow_leaf, false),
    }
}

/// Returns `true` when reading/listing `raw` is permitted under `--ultrasafe`.
/// (`Safe` and `Trusted` leave reads unrestricted for backwards compatibility.)
pub(crate) fn read_path_allowed(raw: &str, rsc_root: &Path) -> bool {
    match security_mode() {
        SecurityMode::Ultrasafe => path_allowed_against_world(raw, rsc_root, true, true),
        SecurityMode::Safe | SecurityMode::Trusted => true,
    }
}

// ---------------------------------------------------------------------------
// `world.log` token-bucket rate limiter & `--log <file>` mirroring
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorldLogDecision {
    pub emit_line: bool,
    /// When `> 0`, emit one summary line reporting this many suppressed lines
    /// before emitting (or skipping) the current line.
    pub summary_suppressed: u64,
}

#[derive(Debug)]
pub struct WorldLogLimiter {
    rate_per_sec: u32,
    tokens: f64,
    burst: f64,
    last_refill: Instant,
    suppressed_since_report: u64,
    last_summary_at: Option<Instant>,
}

impl WorldLogLimiter {
    pub fn new(rate_per_sec: u32, now: Instant) -> Self {
        let burst = f64::from(rate_per_sec.max(1));
        Self {
            rate_per_sec,
            tokens: burst,
            burst,
            last_refill: now,
            suppressed_since_report: 0,
            last_summary_at: None,
        }
    }

    pub fn check(&mut self, now: Instant) -> WorldLogDecision {
        if self.rate_per_sec == 0 {
            return WorldLogDecision {
                emit_line: true,
                summary_suppressed: 0,
            };
        }
        let elapsed = now.saturating_duration_since(self.last_refill).as_secs_f64();
        if elapsed > 0.0 {
            self.tokens = (self.tokens + elapsed * f64::from(self.rate_per_sec)).min(self.burst);
            self.last_refill = now;
        }

        let summary_due = self.suppressed_since_report > 0
            && (self.tokens >= 1.0
                || self
                    .last_summary_at
                    .is_some_and(|t| now.saturating_duration_since(t) >= WORLDLOG_SUMMARY_INTERVAL));
        let summary_suppressed = if summary_due {
            self.last_summary_at = Some(now);
            std::mem::take(&mut self.suppressed_since_report)
        } else {
            0
        };

        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            WorldLogDecision {
                emit_line: true,
                summary_suppressed,
            }
        } else {
            self.suppressed_since_report += 1;
            if self.last_summary_at.is_none() {
                self.last_summary_at = Some(now);
            }
            WorldLogDecision {
                emit_line: false,
                summary_suppressed,
            }
        }
    }
}

fn mirror_worldlog_file(path: &Path, line: &str) {
    let Ok(mut slot) = GLOBAL_WORLDLOG_FILE.lock() else {
        return;
    };
    let needs_open = slot
        .as_ref()
        .is_none_or(|(open_path, _)| open_path.as_path() != path);
    if needs_open {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = std::fs::create_dir_all(parent);
        }
        match OpenOptions::new().create(true).append(true).open(path) {
            Ok(file) => *slot = Some((path.to_path_buf(), BufWriter::new(file))),
            Err(_) => {
                *slot = None;
                return;
            }
        }
    }
    if let Some((_, writer)) = slot.as_mut() {
        let _ = writeln!(writer, "{line}");
        let _ = writer.flush();
    }
}

fn eval_worldlog_decision(rate: u32, now: Instant) -> WorldLogDecision {
    if rate == 0 {
        return WorldLogDecision {
            emit_line: true,
            summary_suppressed: 0,
        };
    }
    if WORLDLOG_RATE_OVERRIDE.with(Cell::get).is_some() {
        return WORLDLOG_LIMITER_OVERRIDE.with(|cell| {
            let mut slot = cell.borrow_mut();
            let limiter = slot.get_or_insert_with(|| WorldLogLimiter::new(rate, now));
            if limiter.rate_per_sec != rate {
                *limiter = WorldLogLimiter::new(rate, now);
            }
            limiter.check(now)
        });
    }
    let mutex = GLOBAL_WORLDLOG_LIMITER.get_or_init(|| Mutex::new(WorldLogLimiter::new(rate, now)));
    match mutex.lock() {
        Ok(mut limiter) => limiter.check(now),
        Err(_) => WorldLogDecision {
            emit_line: true,
            summary_suppressed: 0,
        },
    }
}

/// Emit one `world.log` line with optional rate limiting and `--log <file>` mirroring.
/// Zero-allocation fast path when rate limiting and log mirroring are both disabled.
pub(crate) fn emit_world_log(sink: &Option<RefCell<Vec<String>>>, line: &str) {
    emit_world_log_at(sink, line, Instant::now());
}

fn emit_world_log_at(sink: &Option<RefCell<Vec<String>>>, line: &str, now: Instant) {
    let rate = worldlog_rate();
    let log_file = worldlog_file();
    if rate == 0 && log_file.is_none() {
        if let Some(buf) = sink {
            buf.borrow_mut().push(line.to_owned());
        } else {
            println!("[world.log] {line}");
        }
        return;
    }

    let decision = eval_worldlog_decision(rate, now);
    if !decision.emit_line {
        crate::metrics::global().inc_worldlog_suppressed(1);
    }
    if decision.summary_suppressed > 0 {
        let summary = format!(
            "[dmrun] world.log rate limit exceeded: suppressed {} lines",
            decision.summary_suppressed
        );
        if let Some(buf) = sink {
            buf.borrow_mut().push(summary.clone());
        } else {
            println!("{summary}");
        }
        if let Some(ref path) = log_file {
            mirror_worldlog_file(path, &summary);
        }
    }
    if decision.emit_line {
        if let Some(buf) = sink {
            buf.borrow_mut().push(line.to_owned());
        } else {
            println!("[world.log] {line}");
        }
        if let Some(ref path) = log_file {
            mirror_worldlog_file(path, line);
        }
    }
}

// ---------------------------------------------------------------------------
// `--memlimit` periodic tick guard state machine
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemlimitAction {
    Ok,
    Soft {
        rss_bytes: u64,
        limit_bytes: u64,
        soft_bytes: u64,
    },
    Hard {
        rss_bytes: u64,
        limit_bytes: u64,
    },
}

#[derive(Debug)]
pub struct MemlimitTracker {
    limit_bytes: Option<u64>,
    last_sample: Option<Instant>,
    last_soft_action: Option<Instant>,
    sample_interval: Duration,
    soft_cooldown: Duration,
}

impl MemlimitTracker {
    pub fn new(limit_bytes: Option<u64>) -> Self {
        Self::with_intervals(limit_bytes, MEMLIMIT_SAMPLE_INTERVAL, MEMLIMIT_SOFT_COOLDOWN)
    }

    pub fn with_intervals(
        limit_bytes: Option<u64>,
        sample_interval: Duration,
        soft_cooldown: Duration,
    ) -> Self {
        Self {
            limit_bytes,
            last_sample: None,
            last_soft_action: None,
            sample_interval,
            soft_cooldown,
        }
    }

    #[inline]
    pub fn soft_threshold_bytes(limit_bytes: u64) -> u64 {
        ((u128::from(limit_bytes) * 85) / 100).max(1) as u64
    }

    pub fn evaluate(
        &mut self,
        now: Instant,
        rss_reader: impl FnOnce() -> Option<u64>,
    ) -> MemlimitAction {
        let Some(limit_bytes) = self.limit_bytes else {
            return MemlimitAction::Ok;
        };
        if self
            .last_sample
            .is_some_and(|t| now.saturating_duration_since(t) < self.sample_interval)
        {
            return MemlimitAction::Ok;
        }
        self.last_sample = Some(now);
        let Some(rss_bytes) = rss_reader() else {
            return MemlimitAction::Ok;
        };
        if rss_bytes >= limit_bytes {
            return MemlimitAction::Hard {
                rss_bytes,
                limit_bytes,
            };
        }
        let soft_bytes = Self::soft_threshold_bytes(limit_bytes);
        if rss_bytes >= soft_bytes
            && self
                .last_soft_action
                .is_none_or(|t| now.saturating_duration_since(t) >= self.soft_cooldown)
        {
            self.last_soft_action = Some(now);
            return MemlimitAction::Soft {
                rss_bytes,
                limit_bytes,
                soft_bytes,
            };
        }
        MemlimitAction::Ok
    }
}

/// Sample RSS at most once per second and check soft (85%) / hard (100%) limits.
/// Returns `MemlimitAction::Ok` with zero locks/syscalls when `--memlimit` is disabled.
pub(crate) fn check_memlimit_tick(now: Instant) -> MemlimitAction {
    let Some(limit) = memlimit_bytes() else {
        return MemlimitAction::Ok;
    };
    let mutex = GLOBAL_MEMLIMIT_TRACKER.get_or_init(|| Mutex::new(MemlimitTracker::new(Some(limit))));
    match mutex.lock() {
        Ok(mut tracker) => {
            if tracker.limit_bytes != Some(limit) {
                tracker.limit_bytes = Some(limit);
            }
            tracker.evaluate(now, current_rss_bytes)
        }
        Err(_) => MemlimitAction::Ok,
    }
}

// ---------------------------------------------------------------------------
// Thread-local RAII test override guards
// ---------------------------------------------------------------------------

#[cfg(test)]
pub(crate) struct SecurityModeGuard(Option<SecurityMode>);

#[cfg(test)]
impl SecurityModeGuard {
    pub(crate) fn enter(mode: SecurityMode) -> Self {
        Self(SECURITY_MODE_OVERRIDE.with(|c| c.replace(Some(mode))))
    }
}

#[cfg(test)]
impl Drop for SecurityModeGuard {
    fn drop(&mut self) {
        SECURITY_MODE_OVERRIDE.with(|c| c.set(self.0));
    }
}

#[cfg(test)]
pub(crate) struct NoExportNetGuard(Option<bool>);

#[cfg(test)]
impl NoExportNetGuard {
    pub(crate) fn enter(blocked: bool) -> Self {
        Self(NO_EXPORT_NET_OVERRIDE.with(|c| c.replace(Some(blocked))))
    }
}

#[cfg(test)]
impl Drop for NoExportNetGuard {
    fn drop(&mut self) {
        NO_EXPORT_NET_OVERRIDE.with(|c| c.set(self.0));
    }
}

#[cfg(test)]
pub(crate) struct WorldlogRateGuard(Option<u32>);

#[cfg(test)]
impl WorldlogRateGuard {
    pub(crate) fn enter(rate: u32) -> Self {
        WORLDLOG_LIMITER_OVERRIDE.with(|c| *c.borrow_mut() = None);
        Self(WORLDLOG_RATE_OVERRIDE.with(|c| c.replace(Some(rate))))
    }
}

#[cfg(test)]
impl Drop for WorldlogRateGuard {
    fn drop(&mut self) {
        WORLDLOG_LIMITER_OVERRIDE.with(|c| *c.borrow_mut() = None);
        WORLDLOG_RATE_OVERRIDE.with(|c| c.set(self.0));
    }
}

#[cfg(test)]
pub(crate) struct WorldlogFileGuard(Option<Option<PathBuf>>);

#[cfg(test)]
impl WorldlogFileGuard {
    pub(crate) fn enter(path: Option<PathBuf>) -> Self {
        Self(WORLDLOG_FILE_OVERRIDE.with(|c| c.borrow_mut().replace(path)))
    }
}

#[cfg(test)]
impl Drop for WorldlogFileGuard {
    fn drop(&mut self) {
        WORLDLOG_FILE_OVERRIDE.with(|c| *c.borrow_mut() = self.0.take());
    }
}

#[cfg(test)]
pub(crate) struct MemlimitGuard(Option<Option<u64>>);

#[cfg(test)]
impl MemlimitGuard {
    pub(crate) fn enter(limit: Option<u64>) -> Self {
        Self(MEMLIMIT_OVERRIDE.with(|c| c.replace(Some(limit))))
    }
}

#[cfg(test)]
impl Drop for MemlimitGuard {
    fn drop(&mut self) {
        MEMLIMIT_OVERRIDE.with(|c| c.set(self.0));
    }
}

#[cfg(test)]
pub(crate) struct OnceGuard(Option<bool>);

#[cfg(test)]
impl OnceGuard {
    pub(crate) fn enter(enabled: bool) -> Self {
        Self(ONCE_OVERRIDE.with(|c| c.replace(Some(enabled))))
    }
}

#[cfg(test)]
impl Drop for OnceGuard {
    fn drop(&mut self) {
        ONCE_OVERRIDE.with(|c| c.set(self.0));
    }
}

#[cfg(test)]
pub(crate) struct ParamsGuard(Option<Option<String>>);

#[cfg(test)]
impl ParamsGuard {
    pub(crate) fn enter(params: Option<String>) -> Self {
        Self(PARAMS_OVERRIDE.with(|c| c.borrow_mut().replace(params)))
    }
}

#[cfg(test)]
impl Drop for ParamsGuard {
    fn drop(&mut self) {
        PARAMS_OVERRIDE.with(|c| *c.borrow_mut() = self.0.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interp::Vm;
    use crate::{run_headless_case, HeadlessConfig};

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn memlimit_parser_handles_disabled_auto_percent_sizes_and_invalid() {
        let gib = 1024u64 * 1024 * 1024;
        let sys_8g = Some(8 * gib);

        assert_eq!(parse_memlimit_spec("off", sys_8g).unwrap(), None);
        assert_eq!(parse_memlimit_spec("OFF", sys_8g).unwrap(), None);
        assert_eq!(parse_memlimit_spec("0", sys_8g).unwrap(), None);
        assert_eq!(parse_memlimit_spec("none", sys_8g).unwrap(), None);

        // auto = 80% of system limit
        assert_eq!(
            parse_memlimit_spec("auto", sys_8g).unwrap(),
            Some((8 * gib * 80) / 100)
        );
        assert!(parse_memlimit_spec("auto", None).is_err());

        // Percentage
        assert_eq!(parse_memlimit_spec("50%", sys_8g).unwrap(), Some(4 * gib));
        assert_eq!(parse_memlimit_spec("1%", sys_8g).unwrap(), Some((8 * gib) / 100));
        assert_eq!(parse_memlimit_spec("99%", sys_8g).unwrap(), Some((8 * gib * 99) / 100));
        assert!(parse_memlimit_spec("0%", sys_8g).is_err());
        assert!(parse_memlimit_spec("100%", sys_8g).is_err());
        assert!(parse_memlimit_spec("150%", sys_8g).is_err());

        // Explicit sizes (case-insensitive suffixes)
        assert_eq!(parse_memlimit_spec("4096", None).unwrap(), Some(4096));
        assert_eq!(parse_memlimit_spec("4096B", None).unwrap(), Some(4096));
        assert_eq!(parse_memlimit_spec("1024K", None).unwrap(), Some(1024 * 1024));
        assert_eq!(parse_memlimit_spec("2048KiB", None).unwrap(), Some(2048 * 1024));
        assert_eq!(parse_memlimit_spec("512M", None).unwrap(), Some(512 * 1024 * 1024));
        assert_eq!(parse_memlimit_spec("512mb", None).unwrap(), Some(512 * 1024 * 1024));
        assert_eq!(parse_memlimit_spec("2G", None).unwrap(), Some(2 * gib));
        assert_eq!(parse_memlimit_spec("2GiB", None).unwrap(), Some(2 * gib));

        // Invalid inputs
        for bad in ["", "   ", "-512M", "512X", "abc", "0M", "50%%", "M"] {
            assert!(
                parse_memlimit_spec(bad, sys_8g).is_err(),
                "expected error for memlimit '{bad}'"
            );
        }

        // Linux /proc/meminfo & cgroup parsers
        assert_eq!(
            parse_meminfo_total("MemTotal:       16384000 kB\nMemFree: 1000 kB\n"),
            Some(16_384_000 * 1024)
        );
        assert_eq!(parse_cgroup_limit("max\n"), None);
        assert_eq!(parse_cgroup_limit("0\n"), None);
        assert_eq!(parse_cgroup_limit("9223372036854771712\n"), None);
        assert_eq!(parse_cgroup_limit("4294967296\n"), Some(4 * gib));
        assert_eq!(parse_statm_rss_bytes("10000 2500 500 10 0 1200 0\n", 4096), Some(2500 * 4096));
    }

    #[test]
    fn memlimit_tracker_enforces_sampling_soft_cooldown_and_hard_breach() {
        let limit = 1000 * 1024 * 1024; // 1000 MiB
        let soft = MemlimitTracker::soft_threshold_bytes(limit);
        assert_eq!(soft, 850 * 1024 * 1024);

        let t0 = Instant::now();
        let mut tracker = MemlimitTracker::with_intervals(
            Some(limit),
            Duration::from_secs(1),
            Duration::from_secs(30),
        );

        // Below soft threshold -> Ok
        assert_eq!(tracker.evaluate(t0, || Some(700 * 1024 * 1024)), MemlimitAction::Ok);

        // Within 1s sample interval -> skipped without calling rss_reader
        let mut called = false;
        assert_eq!(
            tracker.evaluate(t0 + Duration::from_millis(500), || {
                called = true;
                Some(limit * 2)
            }),
            MemlimitAction::Ok
        );
        assert!(!called, "sampling interval must avoid reading RSS on every tick");

        // At +1s, RSS at 85% -> Soft action triggers once
        assert_eq!(
            tracker.evaluate(t0 + Duration::from_secs(1), || Some(soft)),
            MemlimitAction::Soft {
                rss_bytes: soft,
                limit_bytes: limit,
                soft_bytes: soft,
            }
        );

        // At +5s (inside 30s cooldown), RSS still at 90% -> suppressed to Ok
        assert_eq!(
            tracker.evaluate(t0 + Duration::from_secs(5), || Some(900 * 1024 * 1024)),
            MemlimitAction::Ok
        );

        // At +31s (cooldown elapsed), RSS at 90% -> Soft fires again
        assert_eq!(
            tracker.evaluate(t0 + Duration::from_secs(31), || Some(900 * 1024 * 1024)),
            MemlimitAction::Soft {
                rss_bytes: 900 * 1024 * 1024,
                limit_bytes: limit,
                soft_bytes: soft,
            }
        );

        // At +32s, RSS >= hard limit -> Hard breach immediately regardless of soft cooldown
        assert_eq!(
            tracker.evaluate(t0 + Duration::from_secs(32), || Some(limit)),
            MemlimitAction::Hard {
                rss_bytes: limit,
                limit_bytes: limit,
            }
        );

        // Disabled tracker never triggers
        let mut disabled = MemlimitTracker::new(None);
        assert_eq!(disabled.evaluate(t0, || Some(u64::MAX)), MemlimitAction::Ok);
    }

    #[test]
    fn worldlog_rate_limiter_enforces_burst_suppression_summary_and_refill() {
        let t0 = Instant::now();
        let mut limiter = WorldLogLimiter::new(5, t0);

        // Burst of 5 passes immediately.
        for _ in 0..5 {
            assert_eq!(
                limiter.check(t0),
                WorldLogDecision {
                    emit_line: true,
                    summary_suppressed: 0,
                }
            );
        }

        // Next 4 lines at the same instant are suppressed.
        for _ in 0..4 {
            assert_eq!(
                limiter.check(t0),
                WorldLogDecision {
                    emit_line: false,
                    summary_suppressed: 0,
                }
            );
        }

        // After 400ms at 5 lines/s, 2 tokens have refilled -> summary reports 4 suppressed,
        // and the new line emits.
        let t1 = t0 + Duration::from_millis(400);
        assert_eq!(
            limiter.check(t1),
            WorldLogDecision {
                emit_line: true,
                summary_suppressed: 4,
            }
        );
        // Second token from the 2-token refill emits cleanly with no duplicate summary.
        assert_eq!(
            limiter.check(t1),
            WorldLogDecision {
                emit_line: true,
                summary_suppressed: 0,
            }
        );
        // Next line at t1 is suppressed again.
        assert_eq!(
            limiter.check(t1),
            WorldLogDecision {
                emit_line: false,
                summary_suppressed: 0,
            }
        );

        // Unlimited (0) never suppresses.
        let mut unlimited = WorldLogLimiter::new(0, t0);
        for _ in 0..100 {
            assert_eq!(
                unlimited.check(t0),
                WorldLogDecision {
                    emit_line: true,
                    summary_suppressed: 0,
                }
            );
        }
    }

    #[test]
    fn emit_world_log_respects_rate_override_and_mirrors_to_file() {
        let tmp = tempfile::tempdir().unwrap();
        let log_path = tmp.path().join("world.log");
        let _rate = WorldlogRateGuard::enter(2);
        let _file = WorldlogFileGuard::enter(Some(log_path.clone()));

        let before_suppressed = crate::metrics::global().worldlog_suppressed();
        let sink = Some(RefCell::new(Vec::new()));
        let t0 = Instant::now();
        emit_world_log_at(&sink, "line-1", t0);
        emit_world_log_at(&sink, "line-2", t0);
        emit_world_log_at(&sink, "line-3", t0);
        emit_world_log_at(&sink, "line-4", t0);

        let captured = sink.as_ref().unwrap().borrow().clone();
        assert_eq!(captured, vec!["line-1", "line-2"]);
        assert!(
            crate::metrics::global().worldlog_suppressed() >= before_suppressed + 2,
            "expected suppressed metric counter to advance"
        );

        // After 1s tokens refill -> emits one summary line plus the new line.
        emit_world_log_at(&sink, "line-5", t0 + Duration::from_secs(1));
        let captured_after = sink.as_ref().unwrap().borrow().clone();
        assert_eq!(
            captured_after,
            vec![
                "line-1",
                "line-2",
                "[dmrun] world.log rate limit exceeded: suppressed 2 lines",
                "line-5",
            ]
        );
        let file_text = std::fs::read_to_string(&log_path).unwrap();
        assert_eq!(
            file_text,
            "line-1\nline-2\n[dmrun] world.log rate limit exceeded: suppressed 2 lines\nline-5\n"
        );
    }

    #[test]
    fn security_mode_precedence_and_dreamdaemon_cli_flags() {
        // Default is Safe.
        assert_eq!(parse_security_mode(&args(&["dmrun", "run"]), None).unwrap(), SecurityMode::Safe);

        // Env fallback works when no CLI flag is set.
        assert_eq!(
            parse_security_mode(&args(&["dmrun", "run"]), Some("trusted")).unwrap(),
            SecurityMode::Trusted
        );
        assert_eq!(
            parse_security_mode(&args(&["dmrun", "run"]), Some("ULTRASAFE")).unwrap(),
            SecurityMode::Ultrasafe
        );
        assert!(parse_security_mode(&args(&["dmrun", "run"]), Some("bogus")).is_err());

        // Last CLI flag wins and overrides env.
        assert_eq!(
            parse_security_mode(
                &args(&["dmrun", "run", "-trusted", "--safe", "-ultrasafe"]),
                Some("trusted"),
            )
            .unwrap(),
            SecurityMode::Ultrasafe
        );
        assert_eq!(
            parse_security_mode(
                &args(&["dmrun", "run", "--ultrasafe", "-trusted"]),
                Some("ultrasafe"),
            )
            .unwrap(),
            SecurityMode::Trusted
        );
        assert_eq!(
            parse_security_mode(
                &args(&["dmrun", "run", "--trusted", "-safe"]),
                Some("trusted"),
            )
            .unwrap(),
            SecurityMode::Safe
        );

        // --params value containing "-trusted" does not alter security mode.
        assert_eq!(
            parse_security_mode(
                &args(&["dmrun", "run", "--params", "-trusted"]),
                None,
            )
            .unwrap(),
            SecurityMode::Safe
        );

        // --once, --invisible, --params, --no-export-net, --worldlog-rate, --log
        let cli = args(&[
            "dmrun",
            "run",
            "-once",
            "-invisible",
            "-no-export-net",
            "-worldlog-rate",
            "50",
            "-log",
            "logs/world.log",
            "-params",
            "map=BoxStation&debug=1",
            "-memlimit",
            "512M",
            "world.dme",
        ]);
        crate::validate_run_cli_flags(&cli).unwrap();
        assert_eq!(crate::find_run_positional_dme(&cli), Some(PathBuf::from("world.dme")));
        let cfg = OpsConfig::from_args_and_env(&cli, |_| None).unwrap();
        assert!(cfg.once);
        assert!(cfg.invisible);
        assert!(cfg.no_export_net);
        assert_eq!(cfg.worldlog_rate, 50);
        assert_eq!(cfg.worldlog_file, Some(PathBuf::from("logs/world.log")));
        assert_eq!(cfg.params.as_deref(), Some("map=BoxStation&debug=1"));
        assert_eq!(cfg.memlimit_bytes, Some(512 * 1024 * 1024));

        // MemlimitGuard thread-local override works.
        let _mg = MemlimitGuard::enter(Some(128 * 1024 * 1024));
        assert_eq!(memlimit_bytes(), Some(128 * 1024 * 1024));

        // OnceGuard thread-local override works.
        let _og = OnceGuard::enter(true);
        assert!(once_mode());
    }

    #[test]
    fn ultrasafe_blocks_shell_call_ext_disk_writes_and_world_export() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("ultrasafe.dme");
        let target_file = dir.path().join("blocked.txt");
        let target_str = target_file.to_string_lossy().replace('\\', "/");
        std::fs::write(
            &dme,
            format!(
                r#"
/world/New()
    world.log << "shell_ok=[shell()]"
    world.log << "shell_run=[isnull(shell("echo hi"))]"
    var/ext = load_ext("rust_g", "uuid_v4")
    world.log << "load_ext_null=[isnull(ext)]"
    var/ce = call_ext("rust_g", "uuid_v4")()
    world.log << "call_ext_null=[isnull(ce)]"
    world.log << "t2f=[text2file("nope", "{target_str}")]"
    world.log << "fdel=[fdel("{target_str}")]"
    var/exp = world.Export("http://127.0.0.1:1/never")
    world.log << "export_null=[isnull(exp)]"
    del(world)
"#
            ),
        )
        .unwrap();

        let _mode = SecurityModeGuard::enter(SecurityMode::Ultrasafe);
        for vm_enabled in [true, false] {
            let res = run_headless_case(
                &dme,
                &HeadlessConfig {
                    vm_enabled,
                    max_ticks: 10,
                    trusted: true,
                    lenient: false,
                    ..HeadlessConfig::default()
                },
            )
            .unwrap();
            assert_eq!(
                res.world_log,
                vec![
                    "shell_ok=0",
                    "shell_run=1",
                    "load_ext_null=1",
                    "call_ext_null=1",
                    "t2f=0",
                    "fdel=0",
                    "export_null=1",
                ],
                "vm_enabled={vm_enabled}"
            );
        }
        assert!(!target_file.exists(), "ultrasafe must not create files on disk");
    }

    #[test]
    fn no_export_net_blocks_world_export_cleanly_in_safe_mode() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("no_export_net.dme");
        std::fs::write(&dme, "/world\n    maxx = 1\n    maxy = 1\n    maxz = 1\n").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let _mode = SecurityModeGuard::enter(SecurityMode::Safe);
        let _block = NoExportNetGuard::enter(true);
        let http_res = vm
            .world_export(&[Value::str("http://127.0.0.1:1/should-not-connect")])
            .unwrap();
        assert!(matches!(http_res, Value::Null));
        let byond_res = vm
            .world_export(&[Value::str("byond://127.0.0.1:1?ping")])
            .unwrap();
        assert!(matches!(byond_res, Value::Null));
    }

    #[test]
    fn safe_mode_blocks_path_traversal_writes_and_allows_world_dir_writes() {
        let parent = tempfile::tempdir().unwrap();
        let world_dir = parent.path().join("world");
        std::fs::create_dir_all(&world_dir).unwrap();
        let outside = parent.path().join("outside.txt");
        std::fs::write(&outside, "keep-me").unwrap();

        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            world_dir.clone(),
            Default::default(),
        );
        let _mode = SecurityModeGuard::enter(SecurityMode::Safe);

        // Absolute outside path is blocked for text2file and fdel.
        let outside_val = Value::str(&outside.to_string_lossy().replace('\\', "/"));
        assert!(
            !vm.ext_io("text2file", &[Value::str("hacked"), outside_val.clone()])
                .unwrap()
                .unwrap()
                .truthy()
        );
        assert!(
            !vm.ext_io("fdel", std::slice::from_ref(&outside_val))
                .unwrap()
                .unwrap()
                .truthy()
        );
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "keep-me");

        // Traversal via .. escaping world_dir is blocked.
        let traversal = Value::str(
            &world_dir
                .join("../outside.txt")
                .to_string_lossy()
                .replace('\\', "/"),
        );
        assert!(
            !vm.ext_io("text2file", &[Value::str("hacked"), traversal.clone()])
                .unwrap()
                .unwrap()
                .truthy()
        );
        assert!(
            !vm.ext_io("fdel", &[traversal])
                .unwrap()
                .unwrap()
                .truthy()
        );
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "keep-me");

        // Writing inside world_dir succeeds in Safe mode.
        let inside = world_dir.join("logs/safe.log");
        let inside_val = Value::str(&inside.to_string_lossy().replace('\\', "/"));
        assert!(
            vm.ext_io("text2file", &[Value::str("ok"), inside_val.clone()])
                .unwrap()
                .unwrap()
                .truthy()
        );
        assert!(
            vm.ext_io("fdel", &[inside_val])
                .unwrap()
                .unwrap()
                .truthy()
        );
    }

    #[test]
    fn world_params_initialized_from_cli_params_before_world_new() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("params.dme");
        std::fs::write(
            &dme,
            r#"
/world/New()
    world.log << "map=[world.params["map"]] msg=[world.params["msg"]] count=[length(world.params["tag"])]"
    del(world)
"#,
        )
        .unwrap();

        let _params = ParamsGuard::enter(Some(
            "map=BoxStation&msg=hello+world%21&tag=alpha&tag=beta".into(),
        ));
        let res = run_headless_case(
            &dme,
            &HeadlessConfig {
                vm_enabled: true,
                max_ticks: 10,
                trusted: true,
                lenient: false,
                ..HeadlessConfig::default()
            },
        )
        .unwrap();
        assert_eq!(res.world_log, vec!["map=BoxStation msg=hello world! count=2"]);
    }

    #[test]
    fn invisible_flag_hides_hub_visibility_unless_overridden_and_ultrasafe_blocks_read_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let world_dir = dir.path().join("world");
        std::fs::create_dir_all(&world_dir).unwrap();
        let dme = world_dir.join("game.dme");
        std::fs::write(&dme, "").unwrap();
        let inside = world_dir.join("inside.txt");
        let outside = dir.path().join("secret.txt");
        std::fs::write(&inside, "visible-inside").unwrap();
        std::fs::write(&outside, "secret-outside").unwrap();

        // --invisible / -invisible sets BYOND hub visibility to Hidden unless overridden later.
        let hidden = crate::resolve_run_settings(
            &args(&["dmrun", "run", "-invisible", "game.dme"]),
            &world_dir,
            |_| None,
        )
        .unwrap();
        assert_eq!(hidden.byond_hub.visibility, crate::ByondHubVisibility::Hidden);

        let overridden = crate::resolve_run_settings(
            &args(&["dmrun", "run", "--invisible", "--byond-hub-visible", "game.dme"]),
            &world_dir,
            |_| None,
        )
        .unwrap();
        assert_eq!(overridden.byond_hub.visibility, crate::ByondHubVisibility::Visible);

        // In --ultrasafe, reads inside world_dir work while reads & fcopy outside world_dir are blocked.
        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            world_dir.clone(),
            Default::default(),
        );
        let _mode = SecurityModeGuard::enter(SecurityMode::Ultrasafe);
        let inside_val = Value::str(&inside.to_string_lossy().replace('\\', "/"));
        let outside_val = Value::str(&outside.to_string_lossy().replace('\\', "/"));
        let copy_dest = Value::str(&world_dir.join("copy.txt").to_string_lossy().replace('\\', "/"));

        assert!(vm.ext_io("fexists", std::slice::from_ref(&inside_val)).unwrap().unwrap().truthy());
        let inside_text = vm.ext_io("file2text", std::slice::from_ref(&inside_val)).unwrap().unwrap();
        assert_eq!(vm.flat(&inside_text).as_ref(), "visible-inside");

        assert!(!vm.ext_io("fexists", std::slice::from_ref(&outside_val)).unwrap().unwrap().truthy());
        assert!(matches!(
            vm.ext_io("file2text", std::slice::from_ref(&outside_val)).unwrap().unwrap(),
            Value::Null
        ));
        assert!(matches!(
            vm.ext_io("ftime", std::slice::from_ref(&outside_val)).unwrap().unwrap(),
            Value::Null
        ));
        assert!(
            !vm.ext_io("fcopy", &[inside_val, copy_dest])
                .unwrap()
                .unwrap()
                .truthy()
        );
        assert!(!world_dir.join("copy.txt").exists());

        #[cfg(any(target_os = "linux", windows))]
        {
            assert!(current_rss_bytes().is_some_and(|n| n > 0));
            assert!(effective_system_memory_bytes().is_some_and(|n| n > 0));
        }
    }
}
