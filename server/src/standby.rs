//! Only the listener/control baton crosses threads. VM addresses must stay stable
//! for the lifetime of suspended corosensei stacks.
use crate::{interp::Vm, metrics, net, replay, snapshot, value::Value};
use anyhow::{Context, Result};
use dm::dependencies::{Dependencies, FileStamp};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    fs,
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::*},
        mpsc, Arc, OnceLock, RwLock,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    Auto,
    Snapshot,
    Live,
    /// Production-safe on-demand live prewarm triggered automatically on shuttle return,
    /// map-vote completion, or round-end countdown (and manually via Studio/DM), running
    /// inside an isolated Copy-on-Write filesystem & SQL sandbox overlay.
    RoundEnd,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Auto => "auto",
            Mode::Snapshot => "snapshot",
            Mode::Live => "live",
            Mode::RoundEnd => "round-end",
        }
    }
}

/// Declarative `[warm_standby]` configuration from `dmrun.toml` / `config.toml`.
/// Environment variables (`DMRUN_WARM_*` / `DMRUN_REBOOT_EXIT_CODE`) override TOML values,
/// and CLI flags (`--warm-next-round`) take highest precedence.
#[derive(serde::Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct TomlConfig {
    /// Standby mode: `off` | `auto` | `snapshot` | `live` | `round-end`
    pub mode: Option<String>,
    /// Declarative read-only VM global/member rules that trigger prewarm in `round-end` mode.
    /// Syntax per rule: `[label@]GLOBAL[.member...][(=|!=|>=|<=|>|<)VALUE]`
    pub trigger_when: Vec<String>,
    /// Optional rules that pause prewarm (state `waiting_vote`) while e.g. a map vote is active.
    pub wait_when: Vec<String>,
    /// Optional rules that end `wait_when` immediately (e.g. map vote finished).
    pub wait_until: Vec<String>,
    /// Maximum seconds to wait under `wait_when` before starting prewarm anyway (default 75).
    pub wait_limit_secs: Option<u64>,
    /// Optional round-selector / next-map file to watch for invalidation and re-prewarm
    /// (e.g. `data/next_map.json` for tgstation-family games).
    pub watch_file: Option<String>,
    /// Optional SQL table names/suffixes permitted for single-statement `INSERT`/`UPDATE`
    /// during `round-end` prewarm (empty = strictly read-only SQL).
    pub sql_allow_tables: Vec<String>,
    /// Optional URL prefixes permitted for read-only `GET`/`HEAD` `rust_g` HTTP requests
    /// during `round-end` prewarm (e.g. `["http://127.0.0.1:5002"]` for a local TTS server).
    pub http_allow_get: Vec<String>,
    /// Optional extra volatile runtime paths/prefixes excluded from boot-read invalidation.
    pub volatile_paths: Vec<String>,
    /// Optional non-zero exit code (`1..=125`) used on process reboot so an external supervisor
    /// (such as systemd `Restart=always` / `Restart=on-failure`) restarts with fresh CLI/env.
    pub reboot_exit_code: Option<i32>,
}

#[derive(Clone, Debug, PartialEq)]
enum WarmCmp {
    Truthy,
    Eq(String),
    Ne(String),
    Ge(f64),
    Le(f64),
    Gt(f64),
    Lt(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WarmExpr {
    label: String,
    path: Vec<String>,
    cmp: WarmCmp,
}

impl WarmExpr {
    fn parse(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        anyhow::ensure!(!trimmed.is_empty(), "empty warm trigger expression");
        let (explicit_label, body) = match trimmed.split_once('@') {
            Some((lbl, rest)) if !lbl.trim().is_empty() && !rest.trim().is_empty() => {
                (Some(lbl.trim().to_string()), rest.trim())
            }
            _ => (None, trimmed),
        };
        let (lhs, cmp) = if let Some((l, r)) = body.split_once(">=") {
            let v = r.trim().parse::<f64>().with_context(|| format!("invalid number in '{trimmed}'"))?;
            (l.trim(), WarmCmp::Ge(v))
        } else if let Some((l, r)) = body.split_once("<=") {
            let v = r.trim().parse::<f64>().with_context(|| format!("invalid number in '{trimmed}'"))?;
            (l.trim(), WarmCmp::Le(v))
        } else if let Some((l, r)) = body.split_once("!=") {
            (l.trim(), WarmCmp::Ne(r.trim().to_string()))
        } else if let Some((l, r)) = body.split_once('=') {
            (l.trim(), WarmCmp::Eq(r.trim().to_string()))
        } else if let Some((l, r)) = body.split_once('>') {
            let v = r.trim().parse::<f64>().with_context(|| format!("invalid number in '{trimmed}'"))?;
            (l.trim(), WarmCmp::Gt(v))
        } else if let Some((l, r)) = body.split_once('<') {
            let v = r.trim().parse::<f64>().with_context(|| format!("invalid number in '{trimmed}'"))?;
            (l.trim(), WarmCmp::Lt(v))
        } else {
            (body, WarmCmp::Truthy)
        };
        let path: Vec<String> = lhs
            .split('.')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        anyhow::ensure!(
            !path.is_empty()
                && path.iter().all(|seg| {
                    let mut bytes = seg.bytes();
                    matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
                        && bytes.all(|c| c == b'_' || c.is_ascii_alphanumeric())
                }),
            "invalid global/member path in warm standby rule '{trimmed}'"
        );
        let label = explicit_label.unwrap_or_else(|| body.to_string());
        Ok(Self { label, path, cmp })
    }

    fn eval(&self, vm: &Vm) -> bool {
        let val = read_global_chain_owned(vm, &self.path);
        match &self.cmp {
            WarmCmp::Truthy => val.is_some_and(|v| !matches!(v, Value::Null) && v.truthy()),
            WarmCmp::Eq(rhs) => val.is_some_and(|v| value_matches_eq(v, rhs)),
            WarmCmp::Ne(rhs) => val.is_some_and(|v| !value_matches_eq(v, rhs)),
            WarmCmp::Ge(rhs) => matches!(val, Some(Value::Num(n)) if f64::from(*n) >= *rhs),
            WarmCmp::Le(rhs) => matches!(val, Some(Value::Num(n)) if f64::from(*n) <= *rhs),
            WarmCmp::Gt(rhs) => matches!(val, Some(Value::Num(n)) if f64::from(*n) > *rhs),
            WarmCmp::Lt(rhs) => matches!(val, Some(Value::Num(n)) if f64::from(*n) < *rhs),
        }
    }
}

fn value_matches_eq(v: &Value, rhs: &str) -> bool {
    if rhs.eq_ignore_ascii_case("null") {
        return matches!(v, Value::Null);
    }
    match v {
        Value::Num(n) => rhs
            .parse::<f64>()
            .ok()
            .is_some_and(|r| (f64::from(*n) - r).abs() < 1e-6),
        Value::Text(t) => t.flat().eq_ignore_ascii_case(rhs),
        _ => false,
    }
}

#[derive(Clone, Debug)]
struct Policy {
    trigger_when: Vec<WarmExpr>,
    wait_when: Vec<WarmExpr>,
    wait_until: Vec<WarmExpr>,
    wait_limit: Duration,
    watch_file: Option<PathBuf>,
    sql_allow_tables: Vec<String>,
    http_allow_get: Vec<String>,
    volatile_paths: Vec<String>,
    reboot_exit_code: Option<i32>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            trigger_when: Vec::new(),
            wait_when: Vec::new(),
            wait_until: Vec::new(),
            wait_limit: Duration::from_secs(75),
            watch_file: None,
            sql_allow_tables: Vec::new(),
            http_allow_get: Vec::new(),
            volatile_paths: Vec::new(),
            reboot_exit_code: None,
        }
    }
}

static MODE: OnceLock<Mode> = OnceLock::new();
static POLICY: OnceLock<Policy> = OnceLock::new();
static ARM: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);
static SWAP_REQUESTED: AtomicBool = AtomicBool::new(false);
static ARM_REASON: OnceLock<RwLock<Option<String>>> = OnceLock::new();
static OVERLAY_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, Default)]
struct StandbyStatus {
    mode: String,
    /// 0=idle, 1=warming, 2=snapshot_ready, 3=live_ready, 4=waiting_vote
    state_code: u64,
    state: String,
    map_name: Option<String>,
    reason: Option<String>,
    build_ms: u64,
    bytes: u64,
    last_error: Option<String>,
}

static STATUS: OnceLock<RwLock<StandbyStatus>> = OnceLock::new();

fn status_cell() -> &'static RwLock<StandbyStatus> {
    STATUS.get_or_init(|| {
        RwLock::new(StandbyStatus {
            mode: current_mode().as_str().to_string(),
            state_code: 0,
            state: "idle".to_string(),
            ..Default::default()
        })
    })
}

fn arm_reason_cell() -> &'static RwLock<Option<String>> {
    ARM_REASON.get_or_init(|| RwLock::new(None))
}

fn update_status(f: impl FnOnce(&mut StandbyStatus)) {
    if let Ok(mut g) = status_cell().write() {
        f(&mut g);
    }
}

pub fn status_json() -> serde_json::Value {
    let m = metrics::global();
    let g = status_cell()
        .read()
        .map(|s| s.clone())
        .unwrap_or_default();
    let mode = if g.mode.is_empty() {
        current_mode().as_str().to_string()
    } else {
        g.mode
    };
    let state = if g.state.is_empty() {
        "idle".to_string()
    } else {
        g.state
    };
    serde_json::json!({
        "mode": mode,
        "state": state,
        "state_code": g.state_code,
        "ready": matches!(g.state_code, 2 | 3),
        "map_name": g.map_name,
        "reason": g.reason,
        "build_ms": g.build_ms,
        "bytes": g.bytes,
        "last_error": g.last_error,
        "swaps_total": m.warm_standby_swaps_total.load(Relaxed),
        "invalidations_total": m.warm_standby_invalidations_total.load(Relaxed),
    })
}

pub fn current_mode() -> Mode {
    MODE.get().copied().unwrap_or(Mode::Auto)
}

pub fn arm() {
    arm_with_reason("manual");
}

pub fn arm_with_reason(reason: &str) {
    CANCEL.store(false, Release);
    if let Ok(mut g) = arm_reason_cell().write() {
        *g = Some(reason.to_string());
    }
    ARM.store(true, Release);
}

/// Cancel any armed or in-progress standby candidate (used by DM hooks or admin overrides).
pub fn cancel() {
    ARM.store(false, Release);
    SWAP_REQUESTED.store(false, Release);
    CANCEL.store(true, Release);
}

/// True if a warm standby candidate (snapshot or live world) is currently ready to swap.
pub fn is_ready() -> bool {
    matches!(metrics::global().warm_standby_state.load(Acquire), 2 | 3)
}

/// Request an immediate round swap (via `WorldReboot`) on the next simulation tick.
pub fn request_swap() {
    SWAP_REQUESTED.store(true, Release);
}

/// Consume a pending manual swap request on the simulation thread.
pub fn take_swap_request() -> bool {
    SWAP_REQUESTED.swap(false, AcqRel)
}

pub fn configured_reboot_exit_code() -> Option<i32> {
    POLICY
        .get()
        .and_then(|p| p.reboot_exit_code)
        .or_else(|| parse_reboot_exit_code_env().ok().flatten())
}

fn parse_reboot_exit_code_env() -> Result<Option<i32>> {
    let Some(raw) = crate::settings::env_var("DMRUN_REBOOT_EXIT_CODE")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    else {
        return Ok(None);
    };
    let code = raw
        .parse::<i32>()
        .with_context(|| format!("invalid DMRUN_REBOOT_EXIT_CODE='{raw}'"))?;
    anyhow::ensure!(
        (1..=125).contains(&code),
        "DMRUN_REBOOT_EXIT_CODE must be between 1 and 125 (got {code})"
    );
    Ok(Some(code))
}

fn split_rule_list(raw: &str) -> Vec<String> {
    raw.split([';', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn split_item_list(raw: &str) -> Vec<String> {
    raw.split([',', ';', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn policy() -> &'static Policy {
    static DEFAULT: OnceLock<Policy> = OnceLock::new();
    POLICY.get().unwrap_or_else(|| DEFAULT.get_or_init(Policy::default))
}

pub fn configure(args: &[String], toml: &TomlConfig) -> Result<Mode> {
    let raw = crate::parse_cli_flag_str(args, "--warm-next-round")?
        .or_else(|| crate::settings::env_var("DMRUN_WARM_NEXT_ROUND").ok())
        .or_else(|| toml.mode.clone());
    let mode = match raw.as_deref().unwrap_or("auto") {
        "off" => Mode::Off,
        "auto" => Mode::Auto,
        "snapshot" => Mode::Snapshot,
        "live" => Mode::Live,
        "round-end" | "round_end" | "shuttle" => Mode::RoundEnd,
        _ => anyhow::bail!("--warm-next-round expects auto|snapshot|live|round-end|off"),
    };

    let trigger_raw = match crate::settings::env_var("DMRUN_WARM_TRIGGER_WHEN") {
        Ok(v) => split_rule_list(&v),
        Err(_) => toml.trigger_when.clone(),
    };
    let wait_raw = match crate::settings::env_var("DMRUN_WARM_WAIT_WHEN") {
        Ok(v) => split_rule_list(&v),
        Err(_) => toml.wait_when.clone(),
    };
    let until_raw = match crate::settings::env_var("DMRUN_WARM_WAIT_UNTIL") {
        Ok(v) => split_rule_list(&v),
        Err(_) => toml.wait_until.clone(),
    };

    let trigger_when = trigger_raw
        .iter()
        .map(|s| WarmExpr::parse(s))
        .collect::<Result<Vec<_>>>()?;
    let wait_when = wait_raw
        .iter()
        .map(|s| WarmExpr::parse(s))
        .collect::<Result<Vec<_>>>()?;
    let wait_until = until_raw
        .iter()
        .map(|s| WarmExpr::parse(s))
        .collect::<Result<Vec<_>>>()?;

    let wait_secs = crate::settings::env_var("DMRUN_WARM_WAIT_LIMIT_SECS")
        .or_else(|_| crate::settings::env_var("DMRUN_WARM_TRIGGER_WAIT_VOTE_SECS"))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .or(toml.wait_limit_secs)
        .unwrap_or(75)
        .clamp(5, 300);

    let watch_file = crate::settings::env_var("DMRUN_WARM_WATCH_FILE")
        .or_else(|_| crate::settings::env_var("DMRUN_WARM_MAP_FILE"))
        .ok()
        .or_else(|| toml.watch_file.clone())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let sql_allow_tables = match crate::settings::env_var("DMRUN_WARM_SQL_ALLOW_TABLES") {
        Ok(v) => split_item_list(&v),
        Err(_) => toml.sql_allow_tables.clone(),
    }
    .into_iter()
    .map(|t| t.trim().trim_matches('`').to_ascii_uppercase())
    .filter(|t| !t.is_empty())
    .collect::<Vec<_>>();

    let http_allow_get = match crate::settings::env_var("DMRUN_WARM_HTTP_ALLOW_GET") {
        Ok(v) => split_item_list(&v),
        Err(_) => toml.http_allow_get.clone(),
    }
    .into_iter()
    .map(|u| u.trim().trim_end_matches('/').to_string())
    .filter(|u| !u.is_empty())
    .collect::<Vec<_>>();

    let volatile_paths = match crate::settings::env_var("DMRUN_WARM_VOLATILE_PATHS") {
        Ok(v) => split_item_list(&v),
        Err(_) => toml.volatile_paths.clone(),
    }
    .into_iter()
    .map(|p| p.replace('\\', "/").trim_start_matches("./").trim_end_matches('/').to_string())
    .filter(|p| !p.is_empty())
    .collect::<Vec<_>>();

    let reboot_exit_code = match parse_reboot_exit_code_env()? {
        Some(c) => Some(c),
        None => match toml.reboot_exit_code {
            Some(0) | None => None,
            Some(c) if (1..=125).contains(&c) => Some(c),
            Some(c) => anyhow::bail!("[warm_standby].reboot_exit_code must be 0 or 1..=125 (got {c})"),
        },
    };

    let _ = POLICY.set(Policy {
        trigger_when,
        wait_when,
        wait_until,
        wait_limit: Duration::from_secs(wait_secs),
        watch_file,
        sql_allow_tables,
        http_allow_get,
        volatile_paths,
        reboot_exit_code,
    });
    let _ = MODE.set(mode);
    update_status(|s| {
        s.mode = mode.as_str().to_string();
        s.state_code = 0;
        s.state = if mode == Mode::Off { "off" } else { "idle" }.to_string();
        s.map_name = read_watched_selector_name();
    });
    Ok(mode)
}

pub fn enabled() -> bool {
    MODE.get().is_some_and(|m| *m != Mode::Off)
}

/// Optional `/world/proc/<name>()` hook invoked immediately after a warm-standby
/// round promotes to live (`vm.standby_mode == false`, overlay promoted).
pub(crate) const POST_PROMOTE_PROC: &str = "dmrun_on_warm_promote";

fn http_get_allowed_with_prefixes(method: &str, url: &str, prefixes: &[String]) -> bool {
    let m = method.trim();
    if !(m.eq_ignore_ascii_case("get") || m.eq_ignore_ascii_case("head")) {
        return false;
    }
    let u = url.trim();
    if u.is_empty() || u.bytes().any(|b| b <= b' ' || b == 0x7f) {
        return false;
    }
    prefixes.iter().any(|prefix| {
        let p = prefix.trim().trim_end_matches('/');
        if p.is_empty() {
            return false;
        }
        match u.strip_prefix(p) {
            Some("") => true,
            Some(rest) => matches!(rest.as_bytes().first(), Some(b'/' | b'?' | b'#')),
            None => false,
        }
    })
}

/// Whether a read-only `rust_g` HTTP `GET`/`HEAD` request is allowed during warm
/// standby prewarm per `[warm_standby].http_allow_get` / `DMRUN_WARM_HTTP_ALLOW_GET`.
pub(crate) fn http_get_allowed_in_standby(method: &str, url: &str) -> bool {
    http_get_allowed_with_prefixes(method, url, &policy().http_allow_get)
}

pub(crate) fn invoke_post_promote_hook(vm: &mut Vm) -> Option<String> {
    let world_ty = vm.obj(vm.world).map(|o| o.ty)?;
    let has_hook = vm.find_proc(world_ty, POST_PROMOTE_PROC).is_some_and(|(owner, idx)| {
        vm.active_proc_at(owner, idx, POST_PROMOTE_PROC)
            .is_some_and(|pv| pv.code.is_some() || !pv.location.is_builtins())
    });
    if !has_hook {
        return None;
    }
    let prev_budget = vm.budget;
    vm.budget = 0;
    let roots = crate::gc::TemporaryRoots::new(vm);
    let run_res = vm.run_task(|vm| {
        let world = Value::Ref(vm.world);
        vm.call_proc(world, POST_PROMOTE_PROC, Vec::new(), Value::Null)
    });
    drop(roots);
    vm.budget = prev_budget;
    if let Some(Err(err)) = run_res {
        eprintln!("[standby] post-promote hook {POST_PROMOTE_PROC} failed: {}", err.msg);
        return Some(err.msg);
    }
    None
}

pub struct WorldReboot;

pub fn request_reboot() -> ! {
    std::panic::resume_unwind(Box::new(WorldReboot))
}

/// Abort a standby prewarm candidate with a clear diagnostic reason (visible in logs & Studio).
pub fn abort_standby(reason: &str) -> ! {
    eprintln!("[standby] aborting candidate: {reason}");
    update_status(|s| {
        s.last_error = Some(reason.to_string());
    });
    request_reboot()
}

type Initial = Arc<RwLock<Arc<Vec<u8>>>>;
static INITIAL: OnceLock<Initial> = OnceLock::new();
pub fn native_view(view: Vec<u8>) -> Initial {
    INITIAL.get_or_init(|| Arc::new(RwLock::new(Arc::new(view)))).clone()
}

// ============================================================================
// Copy-on-Write Standby Overlay (isolates RoundEnd prewarm from live round I/O)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverlayRead {
    /// Path was deleted via `fdel()` inside the standby VM.
    Deleted,
    /// Path was written inside the standby VM; read from this staged path instead.
    Overlay(PathBuf),
    /// Path has not been modified in standby; read from the real filesystem.
    Real,
}

struct StandbyOverlay {
    root: PathBuf,
    written: HashSet<PathBuf>,
    written_dirs: HashSet<PathBuf>,
    deleted: HashSet<PathBuf>,
    deleted_prefixes: Vec<PathBuf>,
    promote_paths: Vec<PathBuf>,
}

impl StandbyOverlay {
    fn create(generation: u64) -> Result<Self> {
        let seq = OVERLAY_SEQ.fetch_add(1, Relaxed);
        let root = std::env::temp_dir().join(format!(
            "dmrun-standby-{}-{generation}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&root)
            .with_context(|| format!("create standby overlay {}", root.display()))?;
        Ok(Self {
            root,
            written: HashSet::new(),
            written_dirs: HashSet::new(),
            deleted: HashSet::new(),
            deleted_prefixes: Vec::new(),
            promote_paths: Vec::new(),
        })
    }

    fn normalize_rel(path: &Path) -> Option<PathBuf> {
        let raw = path.to_string_lossy().replace('\\', "/");
        let trimmed = raw.trim().trim_end_matches('/');
        if trimmed.is_empty() || trimmed.contains('\0') {
            return None;
        }
        let p = Path::new(trimmed);
        let rel_path = if p.is_absolute() {
            let cwd = std::env::current_dir().ok()?;
            p.strip_prefix(&cwd).ok()?.to_path_buf()
        } else {
            p.to_path_buf()
        };
        let mut clean = PathBuf::new();
        for comp in rel_path.components() {
            match comp {
                Component::Normal(seg) => clean.push(seg),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
            }
        }
        if clean.as_os_str().is_empty() {
            return None;
        }
        Some(clean)
    }

    fn is_deleted_rel(&self, rel: &Path) -> bool {
        if self.written.contains(rel) {
            return false;
        }
        if self.deleted.contains(rel) {
            return true;
        }
        self.deleted_prefixes.iter().any(|pref| rel.starts_with(pref))
    }

    fn read_path(&self, path: &Path) -> OverlayRead {
        let Some(rel) = Self::normalize_rel(path) else {
            return OverlayRead::Real;
        };
        if self.written.contains(&rel) {
            return OverlayRead::Overlay(self.root.join(&rel));
        }
        if self.written_dirs.iter().any(|dir| rel.starts_with(dir)) {
            let staged = self.root.join(&rel);
            if staged.is_file() {
                return OverlayRead::Overlay(staged);
            }
        }
        if self.is_deleted_rel(&rel) {
            return OverlayRead::Deleted;
        }
        OverlayRead::Real
    }

    fn write_path(&mut self, path: &Path) -> Option<PathBuf> {
        let rel = Self::normalize_rel(path)?;
        let staged = self.root.join(&rel);
        if let Some(parent) = staged.parent() {
            fs::create_dir_all(parent).ok()?;
        }
        self.deleted.remove(&rel);
        if self.written.insert(rel.clone()) && should_promote_rel(&rel) {
            self.promote_paths.push(rel);
        }
        Some(staged)
    }

    fn write_dir(&mut self, path: &Path) -> Option<PathBuf> {
        let rel = Self::normalize_rel(path)?;
        let staged = self.root.join(&rel);
        fs::create_dir_all(&staged).ok()?;
        self.deleted.remove(&rel);
        self.deleted_prefixes.retain(|p| p != &rel);
        self.written_dirs.insert(rel);
        Some(staged)
    }

    fn delete_path(&mut self, path: &Path) -> Option<bool> {
        let rel = Self::normalize_rel(path)?;
        let staged = self.root.join(&rel);
        let mut existed = false;
        if staged.is_dir() {
            existed = true;
            let _ = fs::remove_dir_all(&staged);
        } else if staged.exists() {
            existed = true;
            let _ = fs::remove_file(&staged);
        }
        if path.exists() && !self.is_deleted_rel(&rel) {
            existed = true;
        }
        self.written.retain(|p| !p.starts_with(&rel));
        self.promote_paths.retain(|p| !p.starts_with(&rel));
        let trailing_dir = path.to_string_lossy().ends_with('/') || path.is_dir();
        if trailing_dir {
            if !self.deleted_prefixes.iter().any(|p| p == &rel) {
                self.deleted_prefixes.push(rel.clone());
            }
        }
        self.deleted.insert(rel);
        Some(existed)
    }

    fn flist_merge(&self, dir: &Path, prefix: &str, real: Vec<String>) -> Vec<String> {
        let dir_rel = Self::normalize_rel(dir);
        let mut out: Vec<String> = real
            .into_iter()
            .filter(|name| {
                let Some(ref base) = dir_rel else {
                    return true;
                };
                let entry_rel = base.join(name.trim_end_matches('/'));
                !self.is_deleted_rel(&entry_rel)
            })
            .collect();
        let mut seen: HashSet<String> = out.iter().cloned().collect();
        if let Some(ref base) = dir_rel {
            let staged_dir = self.root.join(base);
            if let Ok(rd) = fs::read_dir(&staged_dir) {
                for entry in rd.flatten() {
                    let mut name = entry.file_name().to_string_lossy().into_owned();
                    if !name.starts_with(prefix) {
                        continue;
                    }
                    if entry.path().is_dir() {
                        name.push('/');
                    }
                    if seen.insert(name.clone()) {
                        out.push(name);
                    }
                }
            }
        }
        out
    }

    /// Promote safe staged files (round logs, generated tmp/rsc/spritesheet caches) to the real game
    /// directory once the previous round has exited cleanly, then clean up the overlay.
    fn promote(&mut self) {
        let mut promoted = 0usize;
        let mut skipped = 0usize;
        let mut seen = HashSet::new();
        let mut promote_one = |src: &Path, rel: &Path| {
            // Content-addressed resource caches never change for the same filename; skip
            // re-copying when an identical-sized file already exists in the live directory.
            if rel.starts_with("data/dmrun-rsc") {
                if let (Ok(sm), Ok(dm)) = (fs::metadata(src), fs::metadata(rel)) {
                    if dm.is_file() && dm.len() == sm.len() {
                        skipped += 1;
                        return;
                    }
                }
            }
            if let Some(parent) = rel.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if fs::rename(src, rel).is_ok() || fs::copy(src, rel).is_ok() {
                promoted += 1;
            }
        };
        for rel in std::mem::take(&mut self.promote_paths) {
            if !seen.insert(rel.clone()) {
                continue;
            }
            let src = self.root.join(&rel);
            if !src.is_file() {
                continue;
            }
            promote_one(&src, &rel);
        }
        for dir_rel in std::mem::take(&mut self.written_dirs) {
            if !should_promote_rel(&dir_rel) {
                continue;
            }
            let staged_dir = self.root.join(&dir_rel);
            let mut stack = vec![(staged_dir, dir_rel)];
            while let Some((src_dir, rel_dir)) = stack.pop() {
                let Ok(entries) = fs::read_dir(&src_dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let src = entry.path();
                    let rel = rel_dir.join(entry.file_name());
                    if src.is_dir() {
                        stack.push((src, rel));
                    } else if src.is_file() && seen.insert(rel.clone()) {
                        promote_one(&src, &rel);
                    }
                }
            }
        }
        if promoted > 0 || skipped > 0 {
            eprintln!(
                "[standby] promoted {promoted} staged overlay files to live round (skipped {skipped} existing cache files)"
            );
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Drop for StandbyOverlay {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn should_promote_rel(rel: &Path) -> bool {
    let s = rel.to_string_lossy().replace('\\', "/");
    s == "data/logs"
        || s.starts_with("data/logs/")
        || s == "tmp"
        || s.starts_with("tmp/")
        || s == "data/dmrun-rsc"
        || s.starts_with("data/dmrun-rsc/")
        || s == "data/spritesheets"
        || s.starts_with("data/spritesheets/")
}

struct OverlayGuard;
impl Drop for OverlayGuard {
    fn drop(&mut self) {
        STANDBY_OVERLAY.with(|cell| {
            let _ = cell.borrow_mut().take();
        });
    }
}

struct CancelFlagGuard;
impl CancelFlagGuard {
    fn install(flag: Arc<AtomicBool>) -> Self {
        CANCEL_FLAG.with(|cell| *cell.borrow_mut() = Some(flag));
        Self
    }
}
impl Drop for CancelFlagGuard {
    fn drop(&mut self) {
        CANCEL_FLAG.with(|cell| {
            let _ = cell.borrow_mut().take();
        });
    }
}

thread_local! {
    static READS: RefCell<Option<BootReadTracker>> = const { RefCell::new(None) };
    static DEPS: RefCell<Option<Arc<Dependencies>>> = const { RefCell::new(None) };
    static STANDBY_OVERLAY: RefCell<Option<StandbyOverlay>> = const { RefCell::new(None) };
    static CANCEL_FLAG: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

/// True when the current thread is warming a standby candidate that has been cancelled.
#[inline]
pub(crate) fn standby_cancelled() -> bool {
    CANCEL_FLAG.with(|c| c.borrow().as_ref().is_some_and(|flag| flag.load(Acquire)))
}

/// Clear all per-thread round caches and ask the allocator to return freed pages
/// back to the OS. Safe to call after the round VM on this thread is dropped.
fn reset_thread_round_caches() {
    crate::world::topic::reset_round();
    crate::world::view::reset_round();
    crate::icons::reset_round();
    crate::text::reset_round();
    crate::natives::rust_g::reset_round();
    let _ = crate::purge_allocator();
}

pub fn overlay_active() -> bool {
    STANDBY_OVERLAY.with(|c| c.borrow().is_some())
}

pub fn overlay_read_path(path: &Path) -> OverlayRead {
    STANDBY_OVERLAY.with(|c| match c.borrow().as_ref() {
        Some(ov) => ov.read_path(path),
        None => OverlayRead::Real,
    })
}

pub fn overlay_write_path(path: &Path) -> Option<PathBuf> {
    STANDBY_OVERLAY.with(|c| c.borrow_mut().as_mut().and_then(|ov| ov.write_path(path)))
}

pub fn overlay_write_dir(path: &Path) -> Option<PathBuf> {
    STANDBY_OVERLAY.with(|c| c.borrow_mut().as_mut().and_then(|ov| ov.write_dir(path)))
}

pub fn overlay_delete(path: &Path) -> Option<bool> {
    STANDBY_OVERLAY.with(|c| c.borrow_mut().as_mut().and_then(|ov| ov.delete_path(path)))
}

pub fn overlay_flist(dir: &Path, prefix: &str, real: Vec<String>) -> Vec<String> {
    STANDBY_OVERLAY.with(|c| match c.borrow().as_ref() {
        Some(ov) => ov.flist_merge(dir, prefix, real),
        None => real,
    })
}

fn promote_overlay_for_thread() {
    STANDBY_OVERLAY.with(|c| {
        if let Some(mut ov) = c.borrow_mut().take() {
            ov.promote();
        }
    });
}

/// Allow strictly read-only SQL queries during `Mode::RoundEnd` standby prewarm, plus
/// optional single-statement `INSERT`/`UPDATE ... WHERE` on tables explicitly listed in
/// `[warm_standby].sql_allow_tables` / `DMRUN_WARM_SQL_ALLOW_TABLES`.
pub fn sql_allowed_in_round_end(sql: &str) -> bool {
    sql_allowed_in_round_end_with(sql, &policy().sql_allow_tables)
}

fn table_matches_allowlist(bare_upper: &str, allow_tables: &[String]) -> bool {
    allow_tables.iter().any(|allowed| {
        !allowed.is_empty()
            && (bare_upper == allowed.as_str()
                || bare_upper
                    .strip_suffix(allowed.as_str())
                    .is_some_and(|prefix| prefix.ends_with('_')))
    })
}

fn sql_allowed_in_round_end_with(sql: &str, allow_tables: &[String]) -> bool {
    let mut s = sql.trim_start();
    // Strip leading SQL comments (`-- ...` or `/* ... */`).
    loop {
        if let Some(rest) = s.strip_prefix("--") {
            match rest.find('\n') {
                Some(idx) => s = rest[idx + 1..].trim_start(),
                None => return false,
            }
        } else if let Some(rest) = s.strip_prefix("/*") {
            match rest.find("*/") {
                Some(idx) => s = rest[idx + 2..].trim_start(),
                None => return false,
            }
        } else {
            break;
        }
    }
    if s.is_empty() {
        return false;
    }
    // Never allow multi-statement batches in standby.
    let trimmed_end = s.trim_end().trim_end_matches(';');
    if trimmed_end.contains(';') {
        return false;
    }

    // Collapse newlines/tabs/multiple spaces so multi-line DM `{"..."}` SQL
    // strings match consistently without changing identifier or clause tokens.
    let upper = trimmed_end
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_uppercase();
    if upper.starts_with("SELECT ")
        || upper == "SELECT"
        || upper.starts_with("SHOW ")
        || upper.starts_with("DESCRIBE ")
        || upper.starts_with("DESC ")
        || upper.starts_with("EXPLAIN ")
        || upper.starts_with("SET NAMES ")
        || upper.starts_with("SET SESSION ")
        || upper.starts_with("SET CHARACTER ")
        || upper.starts_with("WITH ")
    {
        // Guard against `WITH ... INSERT/UPDATE/DELETE` CTE mutations.
        if upper.starts_with("WITH ")
            && (upper.contains(" INSERT ") || upper.contains(" UPDATE ") || upper.contains(" DELETE "))
        {
            return false;
        }
        return true;
    }

    if allow_tables.is_empty() {
        return false;
    }

    // Allow `INSERT [IGNORE] INTO [prefix_]<allowed_table> (...) VALUES (...)`
    if let Some(after_insert) = upper
        .strip_prefix("INSERT INTO ")
        .or_else(|| upper.strip_prefix("INSERT IGNORE INTO "))
    {
        let table = after_insert
            .trim_start()
            .split(|c: char| c.is_ascii_whitespace() || c == '(')
            .next()
            .unwrap_or("")
            .trim_matches('`');
        let bare = table.rsplit('.').next().unwrap_or(table);
        if table_matches_allowlist(bare, allow_tables) {
            return true;
        }
    }

    // Allow targeted `UPDATE [prefix_]<allowed_table> SET ... WHERE ...`
    if let Some(after_update) = upper.strip_prefix("UPDATE ") {
        let mut parts = after_update.split_whitespace();
        let table = parts.next().unwrap_or("").trim_matches('`');
        let bare = table.rsplit('.').next().unwrap_or(table);
        if table_matches_allowlist(bare, allow_tables)
            && upper.contains(" SET ")
            && upper.contains(" WHERE ")
        {
            return true;
        }
    }

    // Allow targeted `DELETE FROM [prefix_]<allowed_table> WHERE ...`
    if let Some(after_delete) = upper.strip_prefix("DELETE FROM ") {
        let mut parts = after_delete.split_whitespace();
        let table = parts.next().unwrap_or("").trim_matches('`');
        let bare = table.rsplit('.').next().unwrap_or(table);
        if table_matches_allowlist(bare, allow_tables) && upper.contains(" WHERE ") {
            return true;
        }
    }

    false
}

/// Returns true for volatile runtime paths written continuously by the live round that
/// must not trigger spurious standby invalidations.
fn is_volatile_runtime_path(path: &Path) -> bool {
    is_volatile_runtime_path_with(path, &policy().volatile_paths)
}

fn is_volatile_runtime_path_with(path: &Path, extra_volatile: &[String]) -> bool {
    let norm = path.to_string_lossy().replace('\\', "/");
    let rel = if let Ok(cwd) = std::env::current_dir() {
        let cwd_s = cwd.to_string_lossy().replace('\\', "/");
        norm.strip_prefix(&cwd_s)
            .map(|r| r.trim_start_matches('/'))
            .unwrap_or(norm.as_str())
    } else {
        norm.as_str()
    };
    let rel = rel.trim_start_matches("./");
    // Generic engine-owned volatile runtime directories only.
    if rel.starts_with("data/logs/")
        || rel == "data/logs"
        || rel.starts_with("tmp/")
        || rel == "tmp"
        || rel.starts_with("data/replays/")
        || rel == "data/replays"
        || rel.starts_with("cache/")
        || rel == "cache"
        || rel.starts_with("data/dmrun-rsc/")
        || rel == "data/dmrun-rsc"
    {
        return true;
    }
    extra_volatile.iter().any(|entry| {
        rel == entry.as_str()
            || rel
                .strip_prefix(entry.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

fn watched_selector_path() -> Option<&'static Path> {
    policy().watch_file.as_deref()
}

fn watched_selector_stamp() -> Option<FileStamp> {
    watched_selector_path().and_then(stamp)
}

fn read_watched_selector_name() -> Option<String> {
    let path = watched_selector_path()?;
    let raw = fs::read_to_string(path).ok()?;
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
        for key in ["map_name", "map", "name", "next_map"] {
            if let Some(s) = val
                .get(key)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(s.to_string());
            }
        }
    }
    raw.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|s| s.chars().take(64).collect())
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

#[derive(Default, Clone)]
pub struct BootReadTracker(HashMap<PathBuf, Option<FileStamp>>);

impl BootReadTracker {
    pub fn record(&mut self, path: &Path) {
        if is_volatile_runtime_path(path) {
            return;
        }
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
    fn changed_paths(&self, limit: usize) -> Vec<PathBuf> {
        self.0
            .iter()
            .filter(|(p, s)| stamp(p) != **s)
            .map(|(p, _)| p.clone())
            .take(limit)
            .collect()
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

// ============================================================================
// Declarative Round-End Watcher (pure read-only global/member rules + watch_file)
// ============================================================================

fn read_global_chain_owned<'a>(vm: &'a Vm, path: &[String]) -> Option<&'a Value> {
    let first = vm.sym_opt(path.first()?.as_str())?;
    let mut cur = vm.globals.get(&first)?;
    for field in &path[1..] {
        let sym = vm.sym_opt(field.as_str())?;
        let obj = cur.as_ref().and_then(|id| vm.obj(id))?;
        cur = match vm.static_owner_sym(obj.ty, sym) {
            Some(owner) => vm.statics.get(&(owner, sym))?,
            None => obj.vars.get_sym(sym)?,
        };
    }
    Some(cur)
}

struct RoundEndWatcher {
    last_check: Instant,
    wait_started: Option<Instant>,
    wait_limit: Duration,
    initial_watch_stamp: Option<FileStamp>,
    candidate_watch_stamp: Option<FileStamp>,
    failed_this_round: bool,
}

impl Default for RoundEndWatcher {
    fn default() -> Self {
        Self {
            last_check: Instant::now() - Duration::from_secs(5),
            wait_started: None,
            wait_limit: policy().wait_limit,
            initial_watch_stamp: watched_selector_stamp(),
            candidate_watch_stamp: None,
            failed_this_round: false,
        }
    }
}

impl RoundEndWatcher {
    fn reset_for_new_round(&mut self) {
        self.wait_started = None;
        self.wait_limit = policy().wait_limit;
        self.initial_watch_stamp = watched_selector_stamp();
        self.candidate_watch_stamp = None;
        self.failed_this_round = false;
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
        out.close_with_reason("reboot");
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
    /// Cancelled standby worker threads still unwinding and dropping their VMs.
    /// No replacement candidate may spawn until every retiring worker has exited
    /// and been joined, preventing 3 VMs from ever coexisting in RAM.
    retiring: Vec<thread::JoinHandle<Result<Exit>>>,
    armed: bool,
    arm_reason: Option<String>,
    watcher: RoundEndWatcher,
    pub boot_seed: Option<u64>,
}

impl Drop for Planner {
    fn drop(&mut self) {
        if let Some(c) = self.live.take() {
            self.retire_candidate(c);
        }
        self.join_retiring();
    }
}

impl Planner {
    fn retire_candidate(&mut self, mut old: Candidate) {
        old.cancelled.store(true, Release);
        let worker = old.worker.take();
        // Drop `old.baton` and `old.ready` now so a parked standby thread wakes
        // immediately, drops its VM, cleans thread-local caches, and exits.
        drop(old);
        if let Some(worker) = worker {
            self.retiring.push(worker);
        }
    }

    fn reap_retiring(&mut self) {
        let mut idx = 0;
        while idx < self.retiring.len() {
            if self.retiring[idx].is_finished() {
                let handle = self.retiring.swap_remove(idx);
                let _ = handle.join();
            } else {
                idx += 1;
            }
        }
    }

    fn join_retiring(&mut self) {
        for handle in self.retiring.drain(..) {
            let _ = handle.join();
        }
    }
}

struct Candidate {
    ready: mpsc::Receiver<(BootReadTracker, Duration)>,
    baton: mpsc::Sender<WorldBaton>,
    worker: Option<thread::JoinHandle<Result<Exit>>>,
    built: Option<BootReadTracker>,
    map_name: Option<String>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Candidate {
    fn drop(&mut self) {
        if self.worker.is_some() {
            self.cancelled.store(true, Release);
        }
    }
}

enum Exit {
    Done,
    Next(thread::JoinHandle<Result<Exit>>),
}

impl Planner {
    pub fn poll(&mut self) {
        self.poll_inner(None);
    }

    /// Tick-loop poll with read-only access to the live VM for automatic shuttle/countdown
    /// and map-vote standby triggering.
    pub fn poll_with_vm(&mut self, vm: &Vm) {
        self.poll_inner(Some(vm));
    }

    fn poll_inner(&mut self, vm: Option<&Vm>) {
        self.reap_retiring();
        let m = metrics::global();
        if self.mode == Mode::Off {
            return;
        }
        if CANCEL.swap(false, AcqRel) {
            self.armed = false;
            self.arm_reason = None;
            if let Some(old) = self.live.take() {
                self.retire_candidate(old);
                m.warm_standby_invalidations_total.fetch_add(1, Relaxed);
            }
            let fallback_code = if self.image.is_some() { 2 } else { 0 };
            m.warm_standby_state.store(fallback_code, Relaxed);
            update_status(|s| {
                s.state_code = fallback_code;
                s.state = if fallback_code == 2 { "snapshot" } else { "idle" }.to_string();
                s.reason = Some("cancelled".to_string());
            });
            return;
        }
        if ARM.swap(false, AcqRel) {
            let reason = arm_reason_cell()
                .write()
                .ok()
                .and_then(|mut g| g.take())
                .or_else(|| Some("manual".to_string()));
            // Ignore duplicate arm requests when a standby candidate is already warming or ready
            // so `self.armed` does not remain latched and immediately spawn again after the swap.
            if self.live.is_none() {
                self.armed = true;
                self.watcher.failed_this_round = false;
                self.arm_reason = reason;
            }
        }

        // RoundEnd mode: evaluate declarative trigger_when / wait_when / wait_until rules and optional watch_file once per second.
        if self.mode == Mode::RoundEnd && self.watcher.last_check.elapsed() >= Duration::from_secs(1) {
            self.watcher.last_check = Instant::now();
            let pol = policy();
            let cur_watch_stamp = watched_selector_stamp();

            // If the configured watch_file changed while a candidate is warming or ready,
            // cancel the stale candidate and immediately re-prewarm for the updated selection.
            if self.live.is_some()
                && pol.watch_file.is_some()
                && cur_watch_stamp != self.watcher.candidate_watch_stamp
            {
                let new_map = read_watched_selector_name();
                eprintln!(
                    "[standby] {} changed -> discarding old standby and re-warming for {}",
                    pol.watch_file
                        .as_deref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| "watch_file".to_string()),
                    new_map.as_deref().unwrap_or("default")
                );
                if let Some(old) = self.live.take() {
                    self.retire_candidate(old);
                }
                self.reap_retiring();
                self.watcher.failed_this_round = false;
                self.armed = true;
                self.arm_reason = Some("map_changed".to_string());
                m.warm_standby_invalidations_total.fetch_add(1, Relaxed);
            } else if self.live.is_none()
                && !self.armed
                && !self.watcher.failed_this_round
                && !pol.trigger_when.is_empty()
            {
                if let Some(live_vm) = vm {
                    if let Some(matched) = pol.trigger_when.iter().find(|rule| rule.eval(live_vm)) {
                        let watch_updated = pol.watch_file.is_some()
                            && cur_watch_stamp != self.watcher.initial_watch_stamp;
                        let wait_satisfied = watch_updated
                            || pol.wait_until.iter().any(|rule| rule.eval(live_vm));
                        let should_wait = !wait_satisfied
                            && pol.wait_when.iter().any(|rule| rule.eval(live_vm));

                        if should_wait {
                            let started = *self
                                .watcher
                                .wait_started
                                .get_or_insert_with(Instant::now);
                            if started.elapsed() >= self.watcher.wait_limit {
                                self.armed = true;
                                self.arm_reason = Some(matched.label.clone());
                            } else {
                                m.warm_standby_state.store(4, Relaxed);
                                update_status(|s| {
                                    s.state_code = 4;
                                    s.state = "waiting_vote".to_string();
                                    s.map_name = read_watched_selector_name();
                                    s.reason = Some("waiting_map_vote".to_string());
                                });
                            }
                        } else {
                            self.armed = true;
                            self.arm_reason = Some(matched.label.clone());
                        }
                    }
                }
            }
        }

        let should_spawn = self.retiring.is_empty()
            && match self.mode {
                Mode::RoundEnd => self.live.is_none() && self.armed,
                Mode::Live => self.live.is_none(),
                Mode::Auto => self.live.is_none() && (self.armed || self.image.is_none()),
                Mode::Snapshot => self.live.is_none() && self.armed,
                Mode::Off => false,
            };

        if should_spawn {
            self.armed = false;
            let reason = self.arm_reason.clone().unwrap_or_else(|| "auto".to_string());
            let map_name = read_watched_selector_name();
            self.watcher.candidate_watch_stamp = watched_selector_stamp();
            match self.spawn(map_name.clone()) {
                Ok(c) => {
                    eprintln!(
                        "[standby] warming next round (mode={}, reason={}, map={})",
                        self.mode.as_str(),
                        reason,
                        map_name.as_deref().unwrap_or("default")
                    );
                    self.live = Some(c);
                    m.warm_standby_state.store(1, Relaxed);
                    update_status(|s| {
                        s.mode = self.mode.as_str().to_string();
                        s.state_code = 1;
                        s.state = "warming".to_string();
                        s.map_name = map_name;
                        s.reason = Some(reason);
                        s.last_error = None;
                    });
                }
                Err(e) => {
                    eprintln!("[standby] spawn failed: {e}");
                    if self.mode == Mode::RoundEnd {
                        self.watcher.failed_this_round = true;
                    } else {
                        self.mode = Mode::Snapshot;
                    }
                    update_status(|s| {
                        s.state_code = if self.image.is_some() { 2 } else { 0 };
                        s.state = if self.image.is_some() { "snapshot" } else { "idle" }.to_string();
                        s.last_error = Some(e.to_string());
                    });
                }
            }
        }

        if let Some(c) = &mut self.live {
            if c.built.is_none() {
                match c.ready.try_recv() {
                    Ok((reads, elapsed)) => {
                        let map_name = c.map_name.clone();
                        c.built = Some(reads);
                        let ms = elapsed.as_millis() as u64;
                        m.warm_standby_state.store(3, Relaxed);
                        m.warm_standby_build_ms.store(ms, Relaxed);
                        update_status(|s| {
                            s.state_code = 3;
                            s.state = "ready".to_string();
                            s.build_ms = ms;
                            s.map_name = map_name.clone();
                            s.last_error = None;
                        });
                        eprintln!(
                            "[standby] live ready in {elapsed:?} (map={})",
                            map_name.as_deref().unwrap_or("default")
                        );
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        if let Some(old) = self.live.take() {
                            self.retire_candidate(old);
                        }
                        self.reap_retiring();
                        if self.mode == Mode::RoundEnd {
                            self.watcher.failed_this_round = true;
                        } else {
                            self.mode = Mode::Snapshot;
                        }
                        let fallback_code = if self.image.is_some() { 2 } else { 0 };
                        m.warm_standby_state.store(fallback_code, Relaxed);
                        update_status(|s| {
                            s.state_code = fallback_code;
                            s.state = if fallback_code == 2 { "snapshot" } else { "idle" }.to_string();
                        });
                        eprintln!("[standby] candidate aborted");
                    }
                    _ => {}
                }
            }
        }
    }

    fn spawn(&self, map_name: Option<String>) -> Result<Candidate> {
        let make = self.make.clone();
        let maps = self.maps.clone();
        let use_overlay = self.mode == Mode::RoundEnd;
        let init_timeout = if use_overlay {
            Duration::from_secs(180)
        } else {
            Duration::from_secs(90)
        };
        let (tx, ready) = mpsc::channel();
        let (baton, rx) = mpsc::channel::<WorldBaton>();
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let generation = metrics::global().round_number.load(Relaxed) + 1;
        let worker = thread::Builder::new()
            .name(format!("dmrun-world-gen-{generation}"))
            .stack_size(16 << 20)
            .spawn(move || {
                // Use SCHED_BATCH while warming on Linux so the interactive live thread keeps
                // scheduling priority without permanently lowering a non-root service's `Nice=-5`.
                #[cfg(target_os = "linux")]
                if use_overlay {
                    unsafe {
                        let param = libc::sched_param { sched_priority: 0 };
                        let _ = libc::sched_setscheduler(0, libc::SCHED_BATCH, &param);
                    }
                }
                let _overlay_guard = if use_overlay {
                    let ov = StandbyOverlay::create(generation)?;
                    STANDBY_OVERLAY.with(|c| *c.borrow_mut() = Some(ov));
                    Some(OverlayGuard)
                } else {
                    None
                };
                let cancel_guard = CancelFlagGuard::install(Arc::clone(&worker_cancelled));

                let start = Instant::now();
                BootReadTracker::begin();
                // Track configured watch_file (if any) so map/round selector changes invalidate cleanly.
                if let Some(watch_file) = watched_selector_path() {
                    opened(watch_file);
                }
                if worker_cancelled.load(Acquire) {
                    let _ = BootReadTracker::finish();
                    reset_thread_round_caches();
                    return Ok(Exit::Done);
                }
                let mut vm = make()?;
                vm.standby_mode = true;
                replay::seed_rng(replay::generate_seed());
                let build = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
                    vm.boot(&maps)?;
                    if worker_cancelled.load(Acquire) {
                        return Ok(());
                    }
                    let ready = crate::readiness::Signal::configured(&vm)?;
                    let mut burst = crate::FastInitBurst::new(true, false, start, init_timeout);
                    vm.set_fast_init_tick_budget_scale(crate::FAST_INIT_TICK_BUDGET_SCALE);
                    while burst.is_active() {
                        if worker_cancelled.load(Acquire) {
                            return Ok(());
                        }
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
                        vm.gc_exhausted_tick = 0;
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
                            update_status(|s| s.last_error = Some("standby init timeout".into()));
                            anyhow::bail!("standby init timeout")
                        }
                        if !vm.ext.jobs.is_empty() {
                            thread::sleep(Duration::from_millis(2));
                        } else if use_overlay {
                            // Yield politely between ticks so the live round thread keeps full priority.
                            thread::yield_now();
                        }
                    }
                    vm.set_fast_init_tick_budget_scale(1.);
                    Ok(())
                }));
                if worker_cancelled.load(Acquire) {
                    let _ = BootReadTracker::finish();
                    drop(vm);
                    reset_thread_round_caches();
                    return Ok(Exit::Done);
                }
                match build {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => {
                        let _ = BootReadTracker::finish();
                        drop(vm);
                        reset_thread_round_caches();
                        update_status(|s| {
                            if s.last_error.is_none() {
                                s.last_error = Some(e.to_string());
                            }
                        });
                        return Err(e);
                    }
                    Err(p) => {
                        let _ = BootReadTracker::finish();
                        drop(vm);
                        reset_thread_round_caches();
                        if !p.is::<WorldReboot>() {
                            let msg = p
                                .downcast_ref::<&str>()
                                .copied()
                                .or_else(|| p.downcast_ref::<String>().map(String::as_str))
                                .unwrap_or("standby panicked");
                            update_status(|s| s.last_error = Some(msg.to_string()));
                            eprintln!("[standby] candidate panicked: {msg}");
                        }
                        return Ok(Exit::Done);
                    }
                }
                // Close any cached overlay log file handles before parking / promotion.
                crate::natives::rust_g::reset_round();
                if tx.send((BootReadTracker::finish(), start.elapsed())).is_err() {
                    drop(vm);
                    reset_thread_round_caches();
                    return Ok(Exit::Done);
                }
                let Ok(mut b) = rx.recv() else {
                    drop(vm);
                    reset_thread_round_caches();
                    return Ok(Exit::Done);
                };
                drop(cancel_guard);
                // Restore interactive scheduling policy now that this thread owns the live round.
                #[cfg(target_os = "linux")]
                if use_overlay {
                    unsafe {
                        let param = libc::sched_param { sched_priority: 0 };
                        let _ = libc::sched_setscheduler(0, libc::SCHED_OTHER, &param);
                    }
                }
                // Previous round VM has exited and been dropped; promote safe staged files now!
                vm.reset_world_bans_after_standby();
                promote_overlay_for_thread();
                b.planner.boot_seed = replay::active_rng_seed();
                b.planner.armed = false;
                b.planner.arm_reason = None;
                b.planner.watcher.reset_for_new_round();
                vm.standby_mode = false;
                replay::seed_rng(replay::generate_seed());
                b.drive(vm)
            })?;
        Ok(Candidate {
            ready,
            baton,
            worker: Some(worker),
            built: None,
            map_name,
            cancelled,
        })
    }
}

/// Open the listener gate only after resetting the resource cache, status
/// document, replay checkpoints and per-round host state.
pub(crate) fn admit_promoted(vm: &mut Vm, start: Instant) {
    let m = metrics::global();
    let boot = crate::BOOT_TIME.load(Acquire);
    vm.ext.sf.io_flush_all();
    net::probe().set_ready(0, 0, f64::from(vm.tick_lag()) * 100.);
    net::admission::set_initializing(false);
    net::admission::finish_round_swap();
    let elapsed = start.elapsed();
    m.warm_standby_swaps_total.fetch_add(1, Relaxed);
    m.warm_standby_swap_ms.store(elapsed.as_millis() as u64, Relaxed);
    m.warm_standby_state.store(0, Relaxed);
    update_status(|s| {
        s.state_code = 0;
        s.state = "idle".to_string();
        s.reason = None;
        s.map_name = read_watched_selector_name();
    });
    eprintln!(
        "[standby] promoted boot={boot} swap_us={} round={}",
        elapsed.as_micros(),
        m.round_number.load(Relaxed)
    );
    let _ = invoke_post_promote_hook(vm);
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
                    *initial.write().unwrap() = Arc::new(crate::world::native_view::encode_view_resize(x, y, w, h, [1; 4]));
                }
                vm.tick_start = Instant::now();
            }
            let ready_for_standby = !vm.startup_maps.pending().unwrap_or(false)
                && !crate::world::mapping_mode::world_subsystems_initializing(&vm)
                && crate::readiness::Signal::configured(&vm)
                    .ok()
                    .flatten()
                    .as_ref()
                    .is_none_or(|r| r.satisfied(&vm));
            if ready_for_standby {
                self.planner.poll_with_vm(&vm);
            }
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
            if let Err(e) = replay::finish_for_reboot(&vm) {
                eprintln!("[replay] deterministic finalize failed during reboot: {e:#}");
            }
            if let Err(e) = crate::replay_visual::finish(&mut vm) {
                eprintln!("[replay] visual finalize failed during reboot: {e:#}");
            }
            vm.finish_world();
            vm.flush_extension_audit();
            vm.flush_savefiles_at_exit().map_err(|e| anyhow::anyhow!(e.msg))?;
            crate::profiler::detach_round(&mut vm);
            let resources = vm.compiled_resources.clone();
            let cache = vm.ext.rsc_cache.clone();
            let native = vm.ext.native_resources.clone();
            drop(vm);
            reset_thread_round_caches();
            self.planner.poll();
            let p = &mut self.planner;
            let sources_ok = self.sources.valid();
            let base_valid = p.mode != Mode::Off && !net::admission::verifying() && sources_ok;
            if base_valid {
                // Live standby candidate carries its own fresh BootReadTracker (`c.built`),
                // so a map vote that changed `data/next_map.json` before prewarm stays 100% valid!
                if let Some(mut c) = p.live.take() {
                    match c.built.as_ref() {
                        Some(reads) if reads.current() => {
                            let worker = c.worker.take().expect("standby worker handle");
                            drop((resources, cache, native));
                            match c.baton.send(self) {
                                Ok(()) => {
                                    let _ = crate::purge_allocator();
                                    return Ok(Exit::Next(worker));
                                }
                                Err(e) => self = e.0,
                            }
                            crate::begin_reboot();
                            notify_reboot(self.closing.into_iter(), false);
                            crate::reboot()
                        }
                        Some(reads) => {
                            let changed: Vec<String> = reads
                                .changed_paths(5)
                                .into_iter()
                                .map(|path| path.display().to_string())
                                .collect();
                            eprintln!(
                                "[standby] ready candidate invalidated by modified boot files: {}",
                                changed.join(", ")
                            );
                            p.retire_candidate(c);
                        }
                        None => {
                            eprintln!("[standby] candidate was still warming during reboot; falling back");
                            p.retire_candidate(c);
                        }
                    }
                }
                // Ensure any discarded/cancelled standby VM has finished dropping before
                // restoring a snapshot VM on this thread.
                p.join_retiring();
                let _ = crate::purge_allocator();
                // Static snapshot requires the original round's boot reads (`p.reads`) to remain unchanged.
                if p.reads.current() {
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
            } else if p.mode != Mode::Off && !sources_ok {
                let changed: Vec<String> = self
                    .sources
                    .stamps
                    .changed_paths(5)
                    .into_iter()
                    .map(|path| path.display().to_string())
                    .collect();
                eprintln!(
                    "[standby] sources changed (staged_bin={}): {}",
                    crate::staged_binary_pending(),
                    changed.join(", ")
                );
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
        let ms = start.elapsed().as_millis() as u64;
        m.warm_standby_state.store(2, Relaxed);
        m.warm_standby_bytes.store(i.bytes.len() as u64, Relaxed);
        m.warm_standby_build_ms.store(ms, Relaxed);
        update_status(|s| {
            s.mode = mode.as_str().to_string();
            s.state_code = 2;
            s.state = "snapshot".to_string();
            s.bytes = i.bytes.len() as u64;
            s.build_ms = ms;
        });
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
            retiring: Vec::new(),
            armed: false,
            arm_reason: None,
            watcher: RoundEndWatcher::default(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warm_jitter_tracks_population_and_is_capped() {
        for (players, delay) in [(0, 120), (200, 400), (400, 600), (usize::MAX, 600)] {
            let notice: serde_json::Value =
                serde_json::from_str(&reboot_message(true, 7, players)).unwrap();
            assert_eq!(notice["jitter_ms"], delay);
        }
    }

    #[test]
    fn warm_expr_parses_all_operators_and_labels() {
        let e1 = WarmExpr::parse("shuttle_escape@SSshuttle.emergency.mode=escape").unwrap();
        assert_eq!(e1.label, "shuttle_escape");
        assert_eq!(e1.path, vec!["SSshuttle", "emergency", "mode"]);
        assert_eq!(e1.cmp, WarmCmp::Eq("escape".into()));

        let e2 = WarmExpr::parse("SSticker.current_state>=4").unwrap();
        assert_eq!(e2.label, "SSticker.current_state>=4");
        assert_eq!(e2.cmp, WarmCmp::Ge(4.0));

        let e3 = WarmExpr::parse("SSticker.reboot_timer").unwrap();
        assert_eq!(e3.cmp, WarmCmp::Truthy);

        let e4 = WarmExpr::parse("round_state!=0").unwrap();
        assert_eq!(e4.cmp, WarmCmp::Ne("0".into()));

        assert!(WarmExpr::parse("").is_err());
        assert!(WarmExpr::parse("123bad=1").is_err());
        assert!(WarmExpr::parse("SSticker.state>=notanumber").is_err());
    }

    #[test]
    fn round_end_sql_policy_defaults_to_read_only_and_respects_allowlist() {
        // Default (no allowlist): read-only queries allowed, all writes blocked.
        let none: Vec<String> = Vec::new();
        assert!(sql_allowed_in_round_end_with("SELECT * FROM erro_admin", &none));
        assert!(sql_allowed_in_round_end_with("/* check */ SELECT id FROM schema_revision;", &none));
        assert!(sql_allowed_in_round_end_with("SHOW TABLES", &none));
        assert!(!sql_allowed_in_round_end_with(
            "INSERT INTO erro_round (initialize_datetime) VALUES (Now())",
            &none
        ));

        // Explicit table allowlist (e.g. `sql_allow_tables = ["round"]`): permits single-statement
        // INSERT and targeted UPDATE ... WHERE on matching exact or `<prefix>_round` tables only.
        let allow_round = vec!["ROUND".to_string(), "DISCORD_LINKS".to_string()];
        assert!(sql_allowed_in_round_end_with(
            "INSERT INTO erro_round (initialize_datetime, server_name) VALUES (Now(), :s)",
            &allow_round
        ));
        assert!(sql_allowed_in_round_end_with(
            "INSERT IGNORE INTO erro_round (initialize_datetime) VALUES (Now())",
            &allow_round
        ));
        assert!(sql_allowed_in_round_end_with(
            "UPDATE `erro_round` SET map_name = :map WHERE id = :round_id",
            &allow_round
        ));
        assert!(sql_allowed_in_round_end_with(
            "\n\tUPDATE erro_round\n\tSET map_name = :map\n\tWHERE id = :round_id\n",
            &allow_round
        ));
        assert!(sql_allowed_in_round_end_with(
            "DELETE FROM discord_links WHERE discord_id IS NULL",
            &allow_round
        ));
        assert!(sql_allowed_in_round_end_with(
            "DELETE FROM `erro_discord_links` WHERE discord_id IS NULL",
            &allow_round
        ));
        // Forbidden mutations must still be blocked.
        assert!(!sql_allowed_in_round_end_with("DELETE FROM discord_links", &allow_round));
        assert!(!sql_allowed_in_round_end_with("DELETE FROM erro_ban WHERE id = 1", &allow_round));
        assert!(!sql_allowed_in_round_end_with("INSERT INTO erro_player (ckey) VALUES ('a')", &allow_round));
        assert!(!sql_allowed_in_round_end_with("UPDATE erro_player SET flags = 0 WHERE id = 1", &allow_round));
        assert!(!sql_allowed_in_round_end_with("UPDATE erro_round SET map_name = 'x'", &allow_round));
        assert!(!sql_allowed_in_round_end_with("DROP TABLE erro_round", &allow_round));
        assert!(!sql_allowed_in_round_end_with("SELECT 1; DELETE FROM erro_ban", &allow_round));
    }

    #[test]
    fn standby_overlay_isolates_writes_and_deletes_from_real_disk() {
        let mut ov = StandbyOverlay::create(99).unwrap();
        let p = Path::new("tmp/test_file.txt");
        let staged = ov.write_path(p).unwrap();
        fs::write(&staged, b"hello-standby").unwrap();
        assert_eq!(ov.read_path(p), OverlayRead::Overlay(staged.clone()));

        // Deleting `tmp/` tombstones paths inside standby without touching real cwd!
        assert_eq!(ov.delete_path(Path::new("tmp/")), Some(true));
        assert_eq!(ov.read_path(p), OverlayRead::Deleted);
        assert_eq!(ov.read_path(Path::new("tmp/other.txt")), OverlayRead::Deleted);

        // Recreating a file after deleting `tmp/` works cleanly.
        let staged2 = ov.write_path(Path::new("tmp/fresh.txt")).unwrap();
        fs::write(&staged2, b"fresh").unwrap();
        assert_eq!(ov.read_path(Path::new("tmp/fresh.txt")), OverlayRead::Overlay(staged2));
        // Path traversal is rejected.
        assert!(ov.write_path(Path::new("../escape.txt")).is_none());

        // Directory staging (e.g. iconforge_generate output dir) is readable through overlay.
        let staged_dir = ov.write_dir(Path::new("data/spritesheets/")).unwrap();
        let sheet = staged_dir.join("spritesheet_test_32x32.png");
        fs::write(&sheet, b"png-bytes").unwrap();
        assert_eq!(
            ov.read_path(Path::new("data/spritesheets/spritesheet_test_32x32.png")),
            OverlayRead::Overlay(sheet)
        );
    }

    #[test]
    fn volatile_runtime_paths_are_excluded_from_boot_read_invalidation() {
        let none: Vec<String> = Vec::new();
        assert!(is_volatile_runtime_path_with(
            Path::new("data/logs/2026/round-1/runtime.log"),
            &none
        ));
        assert!(is_volatile_runtime_path_with(Path::new("tmp/tts/init.txt"), &none));
        assert!(is_volatile_runtime_path_with(Path::new("data/replays/round.dmrec"), &none));
        assert!(!is_volatile_runtime_path_with(Path::new("data/next_map.json"), &none));
        assert!(!is_volatile_runtime_path_with(Path::new("config/config.txt"), &none));
        assert!(!is_volatile_runtime_path_with(Path::new("data/spritesheets/foo.png"), &none));

        // Game-specific volatile paths are configured declaratively rather than hardcoded.
        let extra = vec![
            "data/spritesheets".to_string(),
            "data/map_vote_cache.json".to_string(),
        ];
        assert!(is_volatile_runtime_path_with(
            Path::new("data/spritesheets/foo.png"),
            &extra
        ));
        assert!(is_volatile_runtime_path_with(
            Path::new("data/map_vote_cache.json"),
            &extra
        ));
        assert!(!is_volatile_runtime_path_with(Path::new("data/next_map.json"), &extra));
    }

    #[test]
    fn standby_cancel_flag_guard_scopes_thread_local() {
        assert!(!standby_cancelled());
        let flag = Arc::new(AtomicBool::new(false));
        {
            let _guard = CancelFlagGuard::install(Arc::clone(&flag));
            assert!(!standby_cancelled());
            flag.store(true, Release);
            assert!(standby_cancelled());
        }
        assert!(!standby_cancelled());
    }

    #[test]
    fn retiring_cancelled_worker_blocks_respawn_until_exited() {
        let spawns = Arc::new(AtomicU64::new(0));
        let spawns_factory = Arc::clone(&spawns);
        let make: Factory = Arc::new(move || {
            spawns_factory.fetch_add(1, Relaxed);
            anyhow::bail!("intentional test factory stop")
        });
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let worker_cancelled = Arc::new(AtomicBool::new(false));
        let worker_flag = Arc::clone(&worker_cancelled);
        let (ready_tx, ready_rx) = mpsc::channel();
        let (baton_tx, _baton_rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            let _ = release_rx.recv();
            assert!(worker_flag.load(Acquire));
            drop(ready_tx);
            Ok(Exit::Done)
        });
        let mut planner = Planner {
            mode: Mode::RoundEnd,
            make,
            maps: Vec::new(),
            reads: BootReadTracker::default(),
            image: None,
            live: Some(Candidate {
                ready: ready_rx,
                baton: baton_tx,
                worker: Some(worker),
                built: None,
                map_name: None,
                cancelled: worker_cancelled,
            }),
            retiring: Vec::new(),
            armed: true,
            arm_reason: Some("map_changed".into()),
            watcher: RoundEndWatcher::default(),
            boot_seed: None,
        };
        let old = planner.live.take().unwrap();
        planner.retire_candidate(old);
        assert_eq!(planner.retiring.len(), 1);
        // While the cancelled worker is still alive, poll must NOT spawn a replacement.
        planner.poll();
        assert_eq!(spawns.load(Relaxed), 0);
        assert!(planner.armed);
        // Once the cancelled worker exits, poll joins it and only then allows respawn.
        release_tx.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !planner.retiring.is_empty() && Instant::now() < deadline {
            planner.reap_retiring();
            thread::sleep(Duration::from_millis(5));
        }
        assert!(planner.retiring.is_empty());
        planner.poll();
        assert!(planner.live.is_some());
        // Wait for the spawned replacement worker to invoke `make` and finish cleanly.
        let deadline = Instant::now() + Duration::from_secs(5);
        while spawns.load(Relaxed) == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        drop(planner);
        assert_eq!(spawns.load(Relaxed), 1);
    }

    #[test]
    fn standby_http_allow_get_enforces_method_and_url_boundaries() {
        let prefixes = vec![
            "http://127.0.0.1:5002".to_string(),
            "http://localhost:8791/api/".to_string(),
        ];
        // Allowed GET/HEAD within exact, path, query, or fragment boundary.
        assert!(http_get_allowed_with_prefixes("get", "http://127.0.0.1:5002", &prefixes));
        assert!(http_get_allowed_with_prefixes("GET", "http://127.0.0.1:5002/tts-voices", &prefixes));
        assert!(http_get_allowed_with_prefixes("head", "http://127.0.0.1:5002?ping=1", &prefixes));
        assert!(http_get_allowed_with_prefixes("get", "http://localhost:8791/api/health", &prefixes));

        // Disallowed methods.
        assert!(!http_get_allowed_with_prefixes("post", "http://127.0.0.1:5002/tts-voices", &prefixes));
        assert!(!http_get_allowed_with_prefixes("put", "http://127.0.0.1:5002/tts-voices", &prefixes));
        assert!(!http_get_allowed_with_prefixes("delete", "http://127.0.0.1:5002/tts-voices", &prefixes));
        assert!(!http_get_allowed_with_prefixes("", "http://127.0.0.1:5002/tts-voices", &prefixes));

        // Prefix boundary spoofing (port extension, userinfo host hijack, unrelated host).
        assert!(!http_get_allowed_with_prefixes("get", "http://127.0.0.1:50020/tts-voices", &prefixes));
        assert!(!http_get_allowed_with_prefixes("get", "http://127.0.0.1:5002@evil.example/x", &prefixes));
        assert!(!http_get_allowed_with_prefixes("get", "http://localhost:8791/apiv2/health", &prefixes));
        assert!(!http_get_allowed_with_prefixes("get", "https://example.com/tts-voices", &prefixes));
        assert!(!http_get_allowed_with_prefixes("get", "http://127.0.0.1:5002/tts-voices", &[]));
    }

    #[test]
    fn post_promote_hook_invokes_world_proc_and_noops_when_absent() {
        let make_vm = |src: &str| -> (tempfile::TempDir, Vm) {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("test.dme");
            fs::write(dir.path().join("game.dm"), src).unwrap();
            fs::write(&dme, "#include \"game.dm\"\n").unwrap();
            let ctx: &'static mut dm::Context = Box::leak(Box::default());
            let mut pp = dm::preprocessor::Preprocessor::with_dependencies(ctx, dme, false).unwrap();
            let tokens: Vec<_> = pp.by_ref().collect();
            let indents = dm::indents::IndentProcessor::new(ctx, tokens);
            let mut parser = dm::parser::Parser::new(ctx, indents);
            parser.enable_procs();
            let (fatal, mut tree) = parser.parse_object_tree_2();
            assert!(!fatal);
            tree.compact_runtime_initializers();
            let tree: &'static dm::objtree::ObjectTree = Box::leak(Box::new(tree));
            let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
            vm.boot(&[]).unwrap();
            (dir, vm)
        };

        let (_dir1, mut vm1) = make_vm(
            "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
var/promoted_calls = 0
/world/proc/dmrun_on_warm_promote()
    promoted_calls += 1
",
        );
        assert_eq!(invoke_post_promote_hook(&mut vm1), None);
        let val = read_global_chain_owned(&vm1, &["promoted_calls".to_string()]);
        assert!(matches!(val, Some(Value::Num(n)) if (*n - 1.0).abs() < f32::EPSILON));

        let (_dir2, mut vm2) = make_vm(
            "\
/world
    maxx = 2
    maxy = 2
    maxz = 1
",
        );
        assert_eq!(invoke_post_promote_hook(&mut vm2), None);
    }
}
