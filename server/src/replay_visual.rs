//! Visual full-round replay recorder (`.dmrec` / `DMRREC1`).
//!
//! The simulation owns the revision cursor. A failed `try_send` never advances
//! that cursor, so the next sample includes all unsent changes.
//! Captures dirty map chunks, mobs, public/admin chat (both plain `<<` and
//! decoded `browseroutput:update`), status panels (`statbrowser:update` and
//! legacy `Stat()`), sounds, flicks, and timeline markers.
use crate::{
    interp::{sym, Kind, Sym, Vm},
    value::{ObjId, Value},
    world,
};
use anyhow::{Context, Result};
use dmrun_protocol::replay_archive::*;
use serde_json::{json, Value as Json};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    fs::{self, File, OpenOptions},
    io::{Seek, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::*},
        mpsc::{self, SyncSender},
        Arc, Mutex, RwLock,
    },
    thread,
    time::{Duration, Instant},
};

fn default_true() -> bool {
    true
}

fn default_max_rounds() -> u32 {
    50
}

fn default_keyframe_secs() -> u32 {
    180
}

fn default_max_disk_mib() -> u64 {
    4096
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub enabled: bool,
    pub mode: String,
    pub dir: PathBuf,
    pub record_hz: u32,
    #[serde(default = "default_keyframe_secs")]
    pub keyframe_secs: u32,
    #[serde(default = "default_max_disk_mib")]
    pub max_disk_mib: u64,
    #[serde(default = "default_max_rounds")]
    pub max_rounds: u32,
    pub publish_after_round_end: bool,
    pub include_admin_track: bool,
    #[serde(default = "default_true")]
    pub include_chat: bool,
    #[serde(default = "default_true")]
    pub include_statpanel: bool,
    #[serde(default)]
    pub include_inputs: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: "visual".into(),
            dir: "data/replays".into(),
            record_hz: 2,
            keyframe_secs: default_keyframe_secs(),
            max_disk_mib: default_max_disk_mib(),
            max_rounds: default_max_rounds(),
            publish_after_round_end: false,
            include_admin_track: false,
            include_chat: true,
            include_statpanel: true,
            include_inputs: false,
        }
    }
}

/// Live runtime patch accepted by `POST /admin/replay/config`.
/// Directory is intentionally omitted so HTTP callers can never escape the configured root.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ConfigPatch {
    pub enabled: Option<bool>,
    pub mode: Option<String>,
    pub record_hz: Option<u32>,
    pub keyframe_secs: Option<u32>,
    pub max_disk_mib: Option<u64>,
    pub max_rounds: Option<u32>,
    pub publish_after_round_end: Option<bool>,
    pub include_admin_track: Option<bool>,
    pub include_chat: Option<bool>,
    pub include_statpanel: Option<bool>,
    pub include_inputs: Option<bool>,
    /// When `enabled` is toggled live, start/stop active capture immediately (default true).
    pub apply_now: Option<bool>,
}

static SOURCE: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();
pub fn set_source(maps: &[PathBuf], args: &[String]) {
    let map = maps
        .iter()
        .filter_map(|m| m.file_name()?.to_str())
        .collect::<Vec<_>>()
        .join(", ");
    // runtime validated the CDN base URL before this point.
    let url = args
        .windows(2)
        .find(|w| w[0] == "--asset-cdn-url")
        .map(|w| w[1].clone())
        .unwrap_or_default();
    let _ = SOURCE.set((map, url));
}

static CONFIG_STATE: RwLock<Option<Config>> = RwLock::new(None);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static INCLUDE_CHAT: AtomicBool = AtomicBool::new(true);
static INCLUDE_STATPANEL: AtomicBool = AtomicBool::new(true);
static INCLUDE_INPUTS: AtomicBool = AtomicBool::new(false);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static CURRENT_TICKS: AtomicU64 = AtomicU64::new(0);
static CURRENT_BYTES: AtomicU64 = AtomicU64::new(0);
static CURRENT_STARTED_MS: AtomicU64 = AtomicU64::new(0);
static CURRENT_CHAT_COUNT: AtomicU64 = AtomicU64::new(0);
static CURRENT_STAT_COUNT: AtomicU64 = AtomicU64::new(0);
static CURRENT_INPUT_COUNT: AtomicU64 = AtomicU64::new(0);
static COMMANDS: Mutex<VecDeque<Command>> = Mutex::new(VecDeque::new());
pub static DETERMINISTIC: AtomicBool = AtomicBool::new(false);

pub enum Command {
    Start,
    Stop,
    Bookmark(String),
}

pub fn current_config() -> Option<Config> {
    CONFIG_STATE.read().ok().and_then(|g| g.clone())
}

pub fn is_enabled() -> bool {
    current_config().is_some_and(|c| c.enabled)
}

#[inline]
pub fn include_chat_enabled() -> bool {
    INCLUDE_CHAT.load(Relaxed)
}

#[inline]
pub fn include_statpanel_enabled() -> bool {
    INCLUDE_STATPANEL.load(Relaxed)
}

#[inline]
pub fn include_inputs_enabled() -> bool {
    INCLUDE_INPUTS.load(Relaxed)
}

/// Lock-free fast-path check before constructing any anonymous client input telemetry.
#[inline]
pub fn capturing_inputs() -> bool {
    INCLUDE_INPUTS.load(Relaxed) && ACTIVE.load(Relaxed)
}

pub fn enqueue(cmd: Command) -> bool {
    let mut q = COMMANDS.lock().unwrap();
    if q.len() >= 64 {
        return false;
    }
    q.push_back(cmd);
    true
}

fn env_bool(name: &str) -> Option<bool> {
    let raw = crate::settings::env_var(name).ok()?;
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn env_u32(name: &str) -> Option<u32> {
    crate::settings::env_var(name).ok()?.trim().parse().ok()
}

fn env_u64(name: &str) -> Option<u64> {
    crate::settings::env_var(name).ok()?.trim().parse().ok()
}

fn validate_config(cfg: &Config) -> Result<()> {
    anyhow::ensure!(
        matches!(cfg.mode.as_str(), "both" | "visual" | "deterministic")
            && (1..=100).contains(&cfg.record_hz)
            && cfg.keyframe_secs > 0,
        "invalid replay settings"
    );
    Ok(())
}

pub fn update_config(patch: ConfigPatch) -> Result<Config> {
    let mut guard = CONFIG_STATE
        .write()
        .map_err(|_| anyhow::anyhow!("replay config lock poisoned"))?;
    let mut cfg = guard.clone().context("replay not configured")?;
    if let Some(enabled) = patch.enabled {
        cfg.enabled = enabled;
    }
    if let Some(mode) = patch.mode {
        cfg.mode = mode;
    }
    if let Some(hz) = patch.record_hz {
        cfg.record_hz = hz;
    }
    if let Some(kf) = patch.keyframe_secs {
        cfg.keyframe_secs = kf;
    }
    if let Some(mib) = patch.max_disk_mib {
        cfg.max_disk_mib = mib;
    }
    if let Some(rounds) = patch.max_rounds {
        cfg.max_rounds = rounds;
    }
    if let Some(publish) = patch.publish_after_round_end {
        cfg.publish_after_round_end = publish;
    }
    if let Some(admin) = patch.include_admin_track {
        cfg.include_admin_track = admin;
    }
    if let Some(chat) = patch.include_chat {
        cfg.include_chat = chat;
    }
    if let Some(stat) = patch.include_statpanel {
        cfg.include_statpanel = stat;
    }
    if let Some(inputs) = patch.include_inputs {
        cfg.include_inputs = inputs;
    }
    validate_config(&cfg)?;
    INCLUDE_CHAT.store(cfg.include_chat, Release);
    INCLUDE_STATPANEL.store(cfg.include_statpanel, Release);
    INCLUDE_INPUTS.store(cfg.include_inputs, Release);
    *guard = Some(cfg.clone());
    drop(guard);

    let apply_now = patch.apply_now.unwrap_or(true);
    if apply_now {
        if let Some(enabled) = patch.enabled {
            if enabled && cfg.mode != "deterministic" && !ACTIVE.load(Acquire) {
                enqueue(Command::Start);
            } else if !enabled && ACTIVE.load(Acquire) {
                enqueue(Command::Stop);
            }
        }
    }
    if patch.max_disk_mib.is_some() || patch.max_rounds.is_some() {
        prune(&cfg);
    }
    Ok(cfg)
}

#[cfg(unix)]
fn disk_space(path: &Path) -> Option<(u64, u64)> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let probe = if path.exists() {
        path
    } else {
        path.parent().filter(|p| p.exists()).unwrap_or(Path::new("/"))
    };
    let c_path = CString::new(probe.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    let frsize = if stat.f_frsize > 0 {
        stat.f_frsize as u64
    } else {
        stat.f_bsize as u64
    };
    let total = (stat.f_blocks as u64).saturating_mul(frsize);
    let avail = (stat.f_bavail as u64).saturating_mul(frsize);
    Some((total, avail))
}

#[cfg(not(unix))]
fn disk_space(_path: &Path) -> Option<(u64, u64)> {
    None
}

fn dir_files_stats(dir: &Path, suffix: &str) -> (u64, u64) {
    let mut count = 0u64;
    let mut bytes = 0u64;
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        if !e.file_type().is_ok_and(|k| k.is_file()) {
            continue;
        }
        let name = e.file_name();
        if !name.to_str().is_some_and(|s| s.ends_with(suffix)) {
            continue;
        }
        if let Ok(m) = e.metadata() {
            count += 1;
            bytes = bytes.saturating_add(m.len());
        }
    }
    (count, bytes)
}

pub fn storage_stats(cfg: &Config) -> Json {
    let (archive_count, archive_bytes) = dir_files_stats(&cfg.dir, ".dmrec");
    let (deterministic_count, deterministic_bytes) = dir_files_stats(&cfg.dir, ".dmreplay");
    let (pending_count, pending_bytes) = dir_files_stats(&cfg.dir.join(".pending"), ".partial");
    let (recovered_count, recovered_bytes) =
        dir_files_stats(&cfg.dir.join(".recovered"), ".recovered.dmrec");
    let total_bytes = archive_bytes
        .saturating_add(deterministic_bytes)
        .saturating_add(pending_bytes)
        .saturating_add(recovered_bytes);
    let (disk_total_bytes, disk_available_bytes) = disk_space(&cfg.dir)
        .map(|(t, a)| (Some(t), Some(a)))
        .unwrap_or((None, None));
    json!({
        "dir": cfg.dir.to_string_lossy(),
        "archive_count": archive_count,
        "archive_bytes": archive_bytes,
        "deterministic_count": deterministic_count,
        "deterministic_bytes": deterministic_bytes,
        "pending_count": pending_count,
        "pending_bytes": pending_bytes,
        "recovered_count": recovered_count,
        "recovered_bytes": recovered_bytes,
        "total_bytes": total_bytes,
        "max_disk_mib": cfg.max_disk_mib,
        "max_rounds": cfg.max_rounds,
        "disk_total_bytes": disk_total_bytes,
        "disk_available_bytes": disk_available_bytes,
    })
}

pub fn status() -> Json {
    let cfg = current_config();
    let recording = ACTIVE.load(Acquire);
    let started = CURRENT_STARTED_MS.load(Relaxed);
    let duration_ms = if recording && started > 0 {
        now().saturating_sub(started)
    } else {
        0
    };
    json!({
        "recovered": recovered(),
        "recording": recording,
        "dropped": DROPPED.load(Relaxed),
        "deterministic": DETERMINISTIC.load(Acquire),
        "boot": crate::BOOT_TIME.load(Acquire),
        "ticks": CURRENT_TICKS.load(Relaxed),
        "bytes": CURRENT_BYTES.load(Relaxed),
        "duration_ms": duration_ms,
        "chat_count": CURRENT_CHAT_COUNT.load(Relaxed),
        "stat_snapshots": CURRENT_STAT_COUNT.load(Relaxed),
        "input_count": CURRENT_INPUT_COUNT.load(Relaxed),
        "config": cfg.as_ref().map(|c| json!(c)),
        "storage": cfg.as_ref().map(storage_stats),
    })
}

pub fn valid_archive_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 160
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && !id.contains("..")
        && !id.starts_with('.')
        && !id.ends_with('.')
}

pub fn list_archives(include_admin: bool) -> Vec<Json> {
    let Some(cfg) = current_config() else {
        return Vec::new();
    };
    let mut list = Vec::new();
    let push_dir = |dir: &Path, suffix: &str, recovered_flag: bool, out: &mut Vec<Json>| {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            if !e.file_type().is_ok_and(|k| k.is_file()) {
                continue;
            }
            let name = e.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            if !name_str.ends_with(suffix) {
                continue;
            }
            let Some(id) = name_str.strip_suffix(".dmrec") else {
                continue;
            };
            if !valid_archive_id(id) {
                continue;
            }
            let Ok(file) = File::open(e.path()) else {
                continue;
            };
            let Ok(r) = ReplayArchiveReader::new(file) else {
                continue;
            };
            let is_admin = (r.flags & FLAG_HAS_ADMIN_TRACK) != 0;
            if is_admin && !include_admin {
                continue;
            }
            if r.header["ended_unix_ms"].as_u64().unwrap_or(0) == 0 {
                continue;
            }
            out.push(json!({
                "id": id,
                "filename": name_str,
                "admin_track": is_admin,
                "recovered": recovered_flag,
                "published": cfg.publish_after_round_end && !is_admin && !recovered_flag,
                "header": r.header,
                "byte_len": r.size,
                "size_bytes": r.size,
                "duration_ms": r.index["duration_ms"],
                "total_ticks": r.index["total_ticks"],
                "markers_count": r.index["markers"].as_array().map(|a| a.len()).unwrap_or(0),
                "mobs_count": r.index["mobs"].as_array().map(|a| a.len()).unwrap_or(0),
            }));
        }
    };
    push_dir(&cfg.dir, ".dmrec", false, &mut list);
    if include_admin {
        let rec_dir = cfg.dir.join(".recovered");
        if rec_dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            push_dir(&rec_dir, ".recovered.dmrec", true, &mut list);
        }
    }
    list.sort_by_key(|v| std::cmp::Reverse(v["header"]["started_unix_ms"].as_u64()));
    list
}

pub fn delete_archive(id: &str) -> Result<bool> {
    anyhow::ensure!(valid_archive_id(id), "invalid archive id");
    let cfg = current_config().context("replay not configured")?;
    let candidate = if id.ends_with(".recovered") {
        cfg.dir.join(".recovered").join(format!("{id}.dmrec"))
    } else {
        cfg.dir.join(format!("{id}.dmrec"))
    };
    if !candidate.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Ok(false);
    }
    fs::remove_file(&candidate)?;
    Ok(true)
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn stem() -> String {
    stamped(crate::BOOT_TIME.load(Acquire))
}

fn stamped(ms: u64) -> String {
    let utc = chrono::DateTime::from_timestamp_millis(ms as i64).unwrap();
    format!("{}-{}", crate::BOOT_TIME.load(Acquire), utc.format("%Y%m%dT%H%M%S%3fZ"))
}

pub fn configure(mut cfg: Config, args: &[String], root: &Path) -> Result<Config> {
    if let Some(enabled) = env_bool("DMRUN_REPLAY_ENABLED") {
        cfg.enabled = enabled;
    }
    if let Ok(dir) = crate::settings::env_var("DMRUN_REPLAY_DIR") {
        if !dir.trim().is_empty() {
            cfg.dir = PathBuf::from(dir.trim());
        }
    }
    if let Ok(mode) = crate::settings::env_var("DMRUN_REPLAY_MODE") {
        if !mode.trim().is_empty() {
            cfg.mode = mode.trim().to_owned();
        }
    }
    if let Some(publish) = env_bool("DMRUN_REPLAY_PUBLISH") {
        cfg.publish_after_round_end = publish;
    }
    if let Some(hz) = env_u32("DMRUN_REPLAY_HZ") {
        cfg.record_hz = hz;
    }
    if let Some(kf) = env_u32("DMRUN_REPLAY_KEYFRAME_SECS") {
        cfg.keyframe_secs = kf;
    }
    if let Some(mib) = env_u64("DMRUN_REPLAY_MAX_DISK_MIB") {
        cfg.max_disk_mib = mib;
    }
    if let Some(rounds) = env_u32("DMRUN_REPLAY_MAX_ROUNDS") {
        cfg.max_rounds = rounds;
    }
    if let Some(chat) = env_bool("DMRUN_REPLAY_CHAT") {
        cfg.include_chat = chat;
    }
    if let Some(stat) = env_bool("DMRUN_REPLAY_STATPANEL") {
        cfg.include_statpanel = stat;
    }
    if let Some(inputs) = env_bool("DMRUN_REPLAY_INPUTS") {
        cfg.include_inputs = inputs;
    }
    if let Some(admin) = env_bool("DMRUN_REPLAY_ADMIN_TRACK") {
        cfg.include_admin_track = admin;
    }
    if let Some(dir) = crate::parse_cli_flag_str(args, "--replay-dir")? {
        anyhow::ensure!(!dir.trim().is_empty(), "empty --replay-dir");
        cfg.dir = std::path::absolute(dir)?;
        if !cfg.enabled {
            cfg.enabled = true;
            cfg.mode = "both".into();
        }
    }
    validate_config(&cfg)?;
    cfg.dir = root.join(cfg.dir);
    INCLUDE_CHAT.store(cfg.include_chat, Release);
    INCLUDE_STATPANEL.store(cfg.include_statpanel, Release);
    INCLUDE_INPUTS.store(cfg.include_inputs, Release);
    if let Ok(mut guard) = CONFIG_STATE.write() {
        *guard = Some(cfg.clone());
    }
    Ok(cfg)
}

struct Chunk {
    i: (i32, i32, i32),
    rows: Vec<String>,
}

struct Sample {
    key: bool,
    prune_empty: bool,
    tick: u64,
    wt: f32,
    chunks: Vec<Chunk>,
    mobs: Vec<Json>,
    events: Vec<(&'static str, Json)>,
    inputs: Vec<Json>,
    statpanels: Option<Json>,
    z_levels: Option<Vec<ReplayZLevelMeta>>,
}

struct Capture {
    name: String,
    sealed: Arc<AtomicU64>,
    queued: Arc<AtomicU64>,
    tx: SyncSender<Sample>,
    terminal: SyncSender<Sample>,
    io: Worker,
    revisions: HashMap<(i32, i32, i32), u64>,
    row_cache: world::view::ReplayRowCache,
    stat_sym: Option<Sym>,
    active_z: BTreeSet<i32>,
    scan_cursor: usize,
    player_chunks: HashMap<ObjId, (i32, i32, i32)>,
    dead: HashSet<u32>,
    next: f32,
    key: f32,
    z_levels_captured: bool,
    z_levels_maxz: i32,
    station_z_seeded: bool,
}

const MAX_INPUTS_PER_SAMPLE: usize = 512;

thread_local! {
    static CAP: RefCell<Option<Capture>> = const { RefCell::new(None) };
    static EVENTS: RefCell<Vec<(&'static str, Json)>> = const { RefCell::new(Vec::new()) };
    static INPUTS: RefCell<Vec<Json>> = const { RefCell::new(Vec::new()) };
    static CHAT_DEDUP: RefCell<HashSet<(bool, String)>> = RefCell::new(HashSet::new());
    static LAST_STAT_KEY: RefCell<String> = const { RefCell::new(String::new()) };
    static LATEST_STAT: RefCell<Option<Json>> = const { RefCell::new(None) };
    static PENDING_STAT: RefCell<Option<Json>> = const { RefCell::new(None) };
    static FINISHING: RefCell<Vec<Worker>> = const { RefCell::new(Vec::new()) };
    static SEALED_UNTIL_ROUND_END: RefCell<Vec<Pending>> = const { RefCell::new(Vec::new()) };
}

// An unmodified spatial recipient list carries its origin into output().
// Private targets and edited lists are never inferred to be public.
type Origin = ((i32, i32, i32), std::rc::Rc<std::cell::Cell<bool>>);
thread_local! {
    static ORIGINS: RefCell<HashMap<usize, Origin>> = Default::default();
}

pub fn spatial(list: &Value, pos: (i32, i32, i32)) {
    let Value::List(list) = list else { return };
    let flag = std::rc::Rc::new(std::cell::Cell::new(true));
    list.borrow_mut().watch_items(&flag);
    ORIGINS.with_borrow_mut(|m| {
        if m.len() >= 1024 {
            m.retain(|_, (_, v)| v.get());
        }
        if m.len() < 1024 {
            m.insert(std::rc::Rc::as_ptr(list) as usize, (pos, flag));
        }
    });
}

pub fn origin(list: &Value) -> Option<(i32, i32, i32)> {
    let Value::List(list) = list else { return None };
    ORIGINS.with_borrow(|m| {
        let (pos, flag) = m.get(&(std::rc::Rc::as_ptr(list) as usize))?;
        flag.get().then_some(*pos)
    })
}

pub(crate) fn latest_segment() -> Option<(String, u64)> {
    CAP.with_borrow(|cap| {
        let c = cap.as_ref()?;
        Some((c.name.clone(), c.sealed.load(Acquire).checked_sub(1)?))
    })
}

pub fn recording() -> bool {
    CAP.with(|c| c.try_borrow().is_ok_and(|v| v.is_some()))
}

pub fn event(kind: &'static str, value: Json) {
    if !recording() {
        return;
    }
    EVENTS.with_borrow_mut(|q| {
        if q.len() < 2048 {
            q.push((kind, value));
        } else {
            DROPPED.fetch_add(1, Relaxed);
        }
    });
}

fn marker(kind: &str, label: &str) {
    event("markers", json!({"kind":kind,"label":label,"vis":"public"}));
}

fn sanitize_input_text(raw: &str, max_chars: usize) -> String {
    let stripped = crate::text::strip_markers(raw);
    stripped
        .chars()
        .filter(|&c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(max_chars)
        .collect()
}

fn is_sensitive_ui_or_admin(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    matches!(
        lower.as_str(),
        "browseroutput" | "statbrowser" | "tgui_say" | "tooltip" | "chat" | "ahelp" | "asay" | "msay"
    ) || lower.contains("admin")
        || lower.contains("ahelp")
        || lower.contains("ticket")
        || lower.contains("mentor")
        || lower.contains("tgui_say")
        || lower.contains("browseroutput")
        || lower.contains("statbrowser")
        || lower.contains("sdql")
        || lower.contains("view_var")
        || lower.contains("password")
        || lower.contains("secret")
        || lower.contains("ban_")
        || lower.contains("_ban")
        || lower == "ban"
        || lower == "vv"
        || lower == "debug"
}

fn is_internal_tgui_lifecycle_action(action: &str) -> bool {
    let lower = action.trim().to_ascii_lowercase();
    lower.is_empty()
        || matches!(
            lower.as_str(),
            "ready"
                | "ping"
                | "ping/reply"
                | "log"
                | "resize"
                | "drag"
                | "update"
                | "focus"
                | "blur"
                | "set-tab"
                | "update-verbs"
                | "open"
                | "close"
        )
        || lower.starts_with("asset/")
        || lower.starts_with("stat/")
        || lower.starts_with("chat/")
}

/// Strictly allowlist and canonicalize discrete gameplay verbs/hotkeys.
/// Never records chat (`say`/`whisper`/`ooc`/`me`), admin commands, movement keys,
/// or arbitrary user-supplied strings.
pub fn canonical_gameplay_verb(verb_raw: &str, first_arg: Option<&str>) -> Option<&'static str> {
    let norm: String = verb_raw
        .trim()
        .chars()
        .take(64)
        .map(|c| match c {
            '-' | ' ' => '_',
            _ => c.to_ascii_lowercase(),
        })
        .collect();
    if norm == "keydown" || norm == "key_down" {
        let key = first_arg?
            .trim()
            .trim_matches(|c| matches!(c, '"' | '\'' | ' '))
            .to_ascii_lowercase();
        return match key.as_str() {
            "q" => Some("drop"),
            "x" => Some("swap_hand"),
            "r" => Some("throw"),
            "z" => Some("wield"),
            "4" | "1" | "f" => Some("toggle_combat"),
            "b" => Some("resist"),
            "e" => Some("equip"),
            "c" => Some("rest"),
            _ => None,
        };
    }
    match norm.as_str() {
        "drop" | "drop_item" | "drop_active_hand" | "put_down" => Some("drop"),
        "swap" | "swap_hand" | "swap_hands" | "switch_hand" => Some("swap_hand"),
        "throw" | "throw_mode" | "toggle_throw" | "toggle_throw_mode" => Some("throw"),
        "toggle_combat"
        | "combat"
        | "combat_mode"
        | "toggle_combat_mode"
        | "enable_combat_mode"
        | "disable_combat_mode"
        | "a_intent"
        | "change_intent" => Some("toggle_combat"),
        "wield"
        | "activate_held"
        | "activate_held_object"
        | "use_held"
        | "use_hand"
        | "activate_in_hand"
        | "mode" => Some("wield"),
        "resist" => Some("resist"),
        "rest" | "toggle_rest" | "lay_down" => Some("rest"),
        "equip" | "quick_equip" => Some("equip"),
        "stop_pulling" | "stop_pull" => Some("stop_pulling"),
        "pull" => Some("pull"),
        "pickup" | "pick_up" => Some("pickup"),
        "reload" => Some("reload"),
        "point" => Some("point"),
        "examine" => Some("examine"),
        _ => None,
    }
}

fn push_input(item: Json) {
    INPUTS.with_borrow_mut(|q| {
        if q.len() < MAX_INPUTS_PER_SAMPLE {
            q.push(item);
            CURRENT_INPUT_COUNT.fetch_add(1, Relaxed);
        } else {
            DROPPED.fetch_add(1, Relaxed);
        }
    });
}

/// Record an anonymous client click event keyed solely by ephemeral in-round `mob_id`.
#[allow(clippy::too_many_arguments)]
pub fn record_input_click(
    tick_ms: u64,
    mob_id: u32,
    target_id: u32,
    button: &str,
    shift: bool,
    ctrl: bool,
    alt: bool,
    is_hud: bool,
    hud_name: &str,
    target_name: &str,
) {
    if !capturing_inputs() || !recording() {
        return;
    }
    let btn = match button {
        "right" => "right",
        "middle" => "middle",
        _ => "left",
    };
    let clean_target = sanitize_input_text(target_name, 64);
    let clean_hud = if is_hud {
        sanitize_input_text(hud_name, 64)
    } else {
        String::new()
    };
    push_input(json!({
        "t": tick_ms,
        "kind": "click",
        "mob_id": mob_id,
        "target_id": target_id,
        "button": btn,
        "shift": shift,
        "ctrl": ctrl,
        "alt": alt,
        "is_hud": is_hud,
        "hud_name": clean_hud,
        "target_name": clean_target,
    }));
}

/// Record an anonymous client drag-drop event (`MouseDrop`) keyed solely by `mob_id`.
pub fn record_input_drag(tick_ms: u64, mob_id: u32, from_id: u32, to_id: u32) {
    if !capturing_inputs() || !recording() {
        return;
    }
    push_input(json!({
        "t": tick_ms,
        "kind": "drag",
        "mob_id": mob_id,
        "from_id": from_id,
        "to_id": to_id,
    }));
}

/// Record an anonymous TGUI gameplay action without dumping arbitrary/private payload text.
pub fn record_input_tgui(
    tick_ms: u64,
    mob_id: u32,
    window_id: &str,
    interface: &str,
    action: &str,
) {
    if !capturing_inputs() || !recording() {
        return;
    }
    let clean_win = sanitize_input_text(window_id, 64);
    let clean_iface = sanitize_input_text(interface, 64);
    let clean_action = sanitize_input_text(action, 64);
    if is_internal_tgui_lifecycle_action(&clean_action)
        || is_sensitive_ui_or_admin(&clean_win)
        || is_sensitive_ui_or_admin(&clean_iface)
        || is_sensitive_ui_or_admin(&clean_action)
    {
        return;
    }
    push_input(json!({
        "t": tick_ms,
        "kind": "tgui",
        "mob_id": mob_id,
        "window_id": clean_win,
        "interface": clean_iface,
        "action": clean_action,
    }));
}

/// Record an anonymous allowlisted discrete gameplay verb/hotkey keyed solely by `mob_id`.
pub fn record_input_verb(
    tick_ms: u64,
    mob_id: u32,
    verb_raw: &str,
    first_arg: Option<&str>,
    target_id: Option<u32>,
) {
    if !capturing_inputs() || !recording() {
        return;
    }
    let Some(canonical) = canonical_gameplay_verb(verb_raw, first_arg) else {
        return;
    };
    let mut item = json!({
        "t": tick_ms,
        "kind": "verb",
        "mob_id": mob_id,
        "verb": canonical,
    });
    if let Some(tid) = target_id {
        item["target_id"] = tid.into();
    }
    push_input(item);
}

fn is_raw_tgui_ipc_payload(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return true;
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("%7b%22type%22%3a")
        || lower.starts_with("%7b%22t%22%3a")
        || lower.starts_with("%7b%22payload%22%3a")
    {
        return true;
    }
    if t.starts_with('{') && t.ends_with('}') {
        return lower.contains("\"type\":\"update_stat\"")
            || lower.contains("\"type\":\"ping/reply\"")
            || lower.contains("\"type\":\"update_split_admin_tabs\"")
            || lower.contains("\"type\":\"update_client_data\"")
            || lower.contains("\"type\":\"asset/")
            || lower.contains("\"type\":\"stat/");
    }
    false
}

fn is_admin_only_chat(msg_type: Option<&str>, text: &str) -> bool {
    if let Some(kind) = msg_type {
        let k = kind.to_ascii_lowercase();
        if matches!(
            k.as_str(),
            "adminchat"
                | "asay"
                | "msay"
                | "mentorchat"
                | "adminpm"
                | "ahelp"
                | "ticket"
                | "deadmin"
                | "adminlog"
                | "tadmin"
                | "prayer"
                | "pray"
                | "staff"
                | "staffwho"
                | "modsay"
                | "adminooc"
        ) || k.contains("admin")
            || k.contains("mentor")
            || k.contains("ahelp")
        {
            return true;
        }
    }
    let lower = text.to_ascii_lowercase();
    lower.contains("class=\"admin\"")
        || lower.contains("class='admin'")
        || lower.contains("class=\"adminsay\"")
        || lower.contains("class='adminsay'")
        || lower.contains("class=\"mentor\"")
        || lower.contains("class='mentor'")
        || lower.contains("class=\"asay\"")
        || lower.contains("class='asay'")
        || lower.contains("class=\"msay\"")
        || lower.contains("class='msay'")
        || lower.contains("class=\"ahelp\"")
        || lower.contains("class='ahelp'")
        || lower.contains("class=\"adminpm\"")
        || lower.contains("class='adminpm'")
        || lower.contains("class=\"prayer\"")
        || lower.contains("class='prayer'")
}

fn normalize_chat_category(msg_type: Option<&str>, text: &str) -> Option<&'static str> {
    if let Some(raw) = msg_type {
        let k = raw.trim().to_ascii_lowercase();
        if !k.is_empty() {
            if matches!(k.as_str(), "ooc" | "looc" | "dead" | "deadchat" | "dsay" | "ghost")
                || k.contains("ooc")
                || k.contains("deadchat")
            {
                return Some("ooc");
            }
            if matches!(
                k.as_str(),
                "radio"
                    | "common"
                    | "command"
                    | "security"
                    | "medical"
                    | "engineering"
                    | "science"
                    | "supply"
                    | "service"
                    | "syndicate"
                    | "centcom"
                    | "binary"
                    | "alien"
                    | "deptradio"
                    | "comradio"
                    | "secradio"
                    | "medradio"
                    | "engradio"
                    | "sciradio"
                    | "supradio"
                    | "srvradio"
                    | "syndradio"
            ) || k.contains("radio")
            {
                return Some("radio");
            }
            if matches!(
                k.as_str(),
                "combat" | "danger" | "userdanger" | "warning" | "harm" | "attack" | "damage"
            ) || k.contains("combat")
                || k.contains("danger")
            {
                return Some("combat");
            }
            if matches!(
                k.as_str(),
                "say" | "emote" | "me" | "whisper" | "subtle" | "speech" | "ic" | "local"
            ) || k.contains("say")
                || k.contains("emote")
                || k.contains("whisper")
            {
                return Some("say");
            }
            if matches!(
                k.as_str(),
                "system"
                    | "notice"
                    | "info"
                    | "announce"
                    | "announcement"
                    | "boldannounce"
                    | "server"
                    | "round"
                    | "event"
                    | "status"
            ) || k.contains("announce")
                || k.contains("system")
                || k.contains("notice")
            {
                return Some("system");
            }
        }
    }
    let lower = text.to_ascii_lowercase();
    if lower.contains("class=\"ooc\"")
        || lower.contains("class='ooc'")
        || lower.contains("class=\"looc\"")
        || lower.contains("class='looc'")
        || lower.contains("class=\"deadsay\"")
        || lower.contains("class='deadsay'")
    {
        return Some("ooc");
    }
    if lower.contains("radio\"")
        || lower.contains("radio'")
        || lower.contains("class=\"radio")
        || lower.contains("class='radio")
        || lower.contains("class=\"deptradio")
        || lower.contains("class=\"comradio")
        || lower.contains("class=\"secradio")
        || lower.contains("class=\"medradio")
        || lower.contains("class=\"engradio")
        || lower.contains("class=\"sciradio")
        || lower.contains("class=\"supradio")
        || lower.contains("class=\"srvradio")
        || lower.contains("class=\"syndradio")
    {
        return Some("radio");
    }
    if lower.contains("class=\"danger")
        || lower.contains("class='danger")
        || lower.contains("class=\"userdanger")
        || lower.contains("class='userdanger")
        || lower.contains("class=\"combat")
        || lower.contains("class='combat")
        || lower.contains("class=\"bolddanger")
        || lower.contains("class=\"warning")
    {
        return Some("combat");
    }
    if lower.contains("class=\"say")
        || lower.contains("class='say")
        || lower.contains("class=\"game say")
        || lower.contains("class='game say")
        || lower.contains("class=\"emote")
        || lower.contains("class='emote")
        || lower.contains("class=\"whisper")
        || lower.contains("class='whisper")
    {
        return Some("say");
    }
    if lower.contains("class=\"notice")
        || lower.contains("class='notice")
        || lower.contains("class=\"boldnotice")
        || lower.contains("class=\"info")
        || lower.contains("class=\"announce")
        || lower.contains("class=\"boldannounce")
    {
        return Some("system");
    }
    None
}

fn percent_decode_form(raw: &str) -> String {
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
                let hex = |b: u8| match b {
                    b'0'..=b'9' => Some(b - b'0'),
                    b'a'..=b'f' => Some(b - b'a' + 10),
                    b'A'..=b'F' => Some(b - b'A' + 10),
                    _ => None,
                };
                if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                    continue;
                }
                out.push(b'%');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn record_chat(text: &str, public: bool, pos: Option<(i32, i32, i32)>) {
    record_chat_with_cat(text, public, pos, None);
}

fn record_chat_with_cat(
    text: &str,
    public: bool,
    pos: Option<(i32, i32, i32)>,
    cat: Option<&str>,
) {
    if !recording() || !include_chat_enabled() {
        return;
    }
    let trimmed = text.trim();
    if trimmed.is_empty()
        || is_raw_tgui_ipc_payload(trimmed)
        || trimmed.contains("reload_tguipanel")
        || trimmed.contains("Failed to load fancy chat")
    {
        return;
    }
    let vis_public = public && !is_admin_only_chat(cat, trimmed);
    let inserted = CHAT_DEDUP.with_borrow_mut(|seen| {
        if seen.len() >= 1024 {
            return false;
        }
        seen.insert((vis_public, trimmed.to_owned()))
    });
    if !inserted {
        return;
    }
    let mut item = json!({
        "text": trimmed,
        "vis": if vis_public { "public" } else { "admin" },
    });
    if let Some(c) = normalize_chat_category(cat, trimmed) {
        item["cat"] = c.into();
    }
    if let Some((x, y, z)) = pos {
        item["x"] = x.into();
        item["y"] = y.into();
        item["z"] = z.into();
    }
    CURRENT_CHAT_COUNT.fetch_add(1, Relaxed);
    event("chat", item);
}

fn extract_chat_payload_entries(
    payload: &Json,
    inherited_type: Option<&str>,
    out: &mut Vec<(String, Option<String>)>,
    depth: u8,
) {
    if depth > 4 {
        return;
    }
    match payload {
        Json::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                return;
            }
            if (t.starts_with('{') && t.ends_with('}')) || (t.starts_with('[') && t.ends_with(']')) {
                if let Ok(parsed) = serde_json::from_str::<Json>(t) {
                    extract_chat_payload_entries(&parsed, inherited_type, out, depth + 1);
                    return;
                }
            }
            out.push((t.to_owned(), inherited_type.map(str::to_owned)));
        }
        Json::Array(arr) => {
            for elem in arr {
                extract_chat_payload_entries(elem, inherited_type, out, depth + 1);
            }
        }
        Json::Object(map) => {
            let own_type = map
                .get("type")
                .or_else(|| map.get("message_type"))
                .or_else(|| map.get("category"))
                .and_then(Json::as_str)
                .filter(|mt| {
                    !mt.eq_ignore_ascii_case("chat/message")
                        && !mt.eq_ignore_ascii_case("message")
                        && !mt.eq_ignore_ascii_case("chat")
                });
            let eff_type = own_type.or(inherited_type);
            if let Some(content) = map.get("content") {
                extract_chat_payload_entries(content, eff_type, out, depth + 1);
                return;
            }
            if let Some(text) = map
                .get("html")
                .or_else(|| map.get("text"))
                .or_else(|| map.get("message"))
                .and_then(Json::as_str)
            {
                let t = text.trim();
                if !t.is_empty() {
                    out.push((t.to_owned(), eff_type.map(str::to_owned)));
                }
            }
        }
        _ => {}
    }
}

fn append_statbrowser_entries(arr: &[Json], lines: &mut Vec<Json>) {
    for entry in arr {
        if let Some(s) = entry.as_str() {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some((k, v)) = trimmed.split_once(':') {
                lines.push(json!([format!("{}:", k.trim()), v.trim()]));
            } else {
                lines.push(json!(["", trimmed]));
            }
        } else if let Some(tuple) = entry.as_array() {
            let first = tuple.first().and_then(Json::as_str).unwrap_or("");
            let second = tuple.get(1).and_then(Json::as_str).unwrap_or("");
            if first == "same_line" {
                if let Some(last) = lines.last_mut().and_then(Json::as_array_mut) {
                    if !second.is_empty() {
                        if let Some(cur) = last.get(1).and_then(Json::as_str) {
                            let merged = format!("{cur}{second}");
                            last[1] = Json::String(merged);
                        }
                    }
                }
            } else {
                let combined = format!("{first}{second}");
                let trimmed = combined.trim();
                if !trimmed.is_empty() {
                    if let Some((k, v)) = trimmed.split_once(':') {
                        lines.push(json!([format!("{}:", k.trim()), v.trim()]));
                    } else {
                        lines.push(json!(["", trimmed]));
                    }
                }
            }
        }
    }
}

fn is_admin_stat_tab(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "mc" | "admin" | "admins" | "debug" | "tickets" | "secrets" | "sdql" | "profiler"
    ) || lower.contains("admin")
        || lower.contains("debug")
        || lower.contains("ticket")
}

/// Record a normalized `statpanels` snapshot (`状态栏`) if it changed since the previous sample.
pub fn record_stat_panels(active: Option<&str>, panels: Vec<(String, Vec<Json>)>) {
    if !recording() || !include_statpanel_enabled() {
        return;
    }
    let filtered: Vec<Json> = panels
        .into_iter()
        .filter(|(name, lines)| !lines.is_empty() && !is_admin_stat_tab(name))
        .take(8)
        .map(|(name, lines)| {
            let clean_lines: Vec<Json> = lines
                .into_iter()
                .take(128)
                .filter_map(|row| {
                    let arr = row.as_array()?;
                    let k = arr.first().and_then(Json::as_str).unwrap_or("");
                    let v = arr.get(1).and_then(Json::as_str).unwrap_or("");
                    if k.is_empty() && v.is_empty() {
                        return None;
                    }
                    Some(json!([k, v]))
                })
                .collect();
            json!({"name": name, "lines": clean_lines})
        })
        .filter(|p| p["lines"].as_array().is_some_and(|a| !a.is_empty()))
        .collect();
    if filtered.is_empty() {
        return;
    }
    let chosen_active = active
        .filter(|a| !is_admin_stat_tab(a))
        .map(str::to_owned)
        .or_else(|| filtered[0]["name"].as_str().map(str::to_owned));
    let snapshot = json!({
        "active": chosen_active,
        "panels": filtered,
    });
    let key = snapshot.to_string();
    let changed = LAST_STAT_KEY.with_borrow_mut(|last| {
        if *last == key {
            false
        } else {
            *last = key;
            true
        }
    });
    if changed {
        LATEST_STAT.set(Some(snapshot.clone()));
        PENDING_STAT.set(Some(snapshot));
        CURRENT_STAT_COUNT.fetch_add(1, Relaxed);
    }
}

/// Inspect `output(target, body, control)` directives for TG/SPLURT `browseroutput:update`
/// chat messages and `statbrowser:update` status panel snapshots.
pub fn record_output_directive(
    control: &str,
    body: &str,
    public: bool,
    pos: Option<(i32, i32, i32)>,
) {
    if !recording() {
        return;
    }
    let ctrl = control.trim();
    if let Some((target, _func)) = ctrl.split_once(':') {
        let target_lower = target.trim().to_ascii_lowercase();
        let leaf = target_lower.rsplit('.').next().unwrap_or(&target_lower);
        if (leaf == "browseroutput" || target_lower.contains("browseroutput")) && include_chat_enabled() {
            let trimmed = body.trim();
            let decoded = if trimmed.starts_with('{') || trimmed.starts_with('[') {
                std::borrow::Cow::Borrowed(trimmed)
            } else {
                std::borrow::Cow::Owned(percent_decode_form(trimmed))
            };
            let Ok(val) = serde_json::from_str::<Json>(&decoded) else {
                return;
            };
            let list = if let Some(arr) = val.as_array() {
                arr.as_slice()
            } else {
                std::slice::from_ref(&val)
            };
            let mut extracted = Vec::new();
            for item in list {
                let msg_type = item.get("type").and_then(Json::as_str);
                // Ignore non-chat browseroutput control packets (`chat/ping`, `asset/...`, etc.)
                if let Some(mt) = msg_type {
                    if !mt.eq_ignore_ascii_case("chat/message")
                        && !mt.eq_ignore_ascii_case("message")
                        && !mt.eq_ignore_ascii_case("chat")
                        && !mt.eq_ignore_ascii_case("output")
                    {
                        continue;
                    }
                }
                extracted.clear();
                let payload = item.get("payload").unwrap_or(item);
                extract_chat_payload_entries(payload, None, &mut extracted, 0);
                for (text, sub_type) in extracted.drain(..) {
                    let is_public = !is_admin_only_chat(sub_type.as_deref(), &text);
                    record_chat_with_cat(&text, is_public, pos, sub_type.as_deref());
                }
            }
            return;
        }
        if (leaf == "statbrowser" || target_lower.contains("statbrowser")) && include_statpanel_enabled() {
            let trimmed = body.trim();
            let decoded = if trimmed.starts_with('{') || trimmed.starts_with('[') {
                std::borrow::Cow::Borrowed(trimmed)
            } else {
                std::borrow::Cow::Owned(percent_decode_form(trimmed))
            };
            let Ok(val) = serde_json::from_str::<Json>(&decoded) else {
                return;
            };
            let list = if let Some(arr) = val.as_array() {
                arr.as_slice()
            } else {
                std::slice::from_ref(&val)
            };
            let mut lines = Vec::new();
            for item in list {
                if item.get("type").and_then(Json::as_str) != Some("update_stat") {
                    continue;
                }
                let Some(payload) = item.get("payload") else {
                    continue;
                };
                for field in ["global_data", "other_str"] {
                    if let Some(arr) = payload.get(field).and_then(Json::as_array) {
                        append_statbrowser_entries(arr, &mut lines);
                    }
                }
            }
            if !lines.is_empty() {
                record_stat_panels(Some("Status"), vec![("Status".to_owned(), lines)]);
            }
            return;
        }
        return;
    }

    if !include_chat_enabled() {
        return;
    }
    let lower = ctrl.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "" | "output" | "outputwindow.output" | "output_legacy.output" | "chat" | "mapwindow.output"
    ) {
        record_chat(body, public, pos);
    }
}

type Worker = thread::JoinHandle<Result<Vec<Pending>>>;

// The kernel lock also covers sealed tracks waiting for round-end publication.
// A failed or interrupted writer leaves the data file in place for salvage.
struct Lease {
    path: PathBuf,
    _lock: File,
}
impl Drop for Lease {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}
impl Lease {
    fn acquire(partial: &Path) -> Result<Option<Self>> {
        let path = partial.with_extension("partial.lock");
        if let Ok(m) = path.symlink_metadata() {
            anyhow::ensure!(m.is_file(), "invalid lock");
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)?;
        if file.try_lock().is_err() {
            return Ok(None);
        }
        if file.metadata()?.len() > 0 {
            anyhow::ensure!(file.metadata()?.len() <= 32, "invalid lock");
            if let Ok(pid) = fs::read_to_string(&path)?.trim().parse::<u32>() {
                if pid == std::process::id() {
                    return Ok(None);
                }
                #[cfg(unix)]
                // Signal zero only checks existence. EPERM also means alive.
                if (1..=i32::MAX as u32).contains(&pid)
                    && (unsafe { libc::kill(pid as i32, 0) } == 0
                        || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM))
                {
                    return Ok(None);
                }
            }
        }
        let mut lease = Self { path, _lock: file };
        lease._lock.set_len(0)?;
        writeln!(lease._lock, "{}", std::process::id())?;
        Ok(Some(lease))
    }
}

struct Pending {
    partial: PathBuf,
    path: PathBuf,
    _lease: Lease,
}

fn track(
    dir: &Path,
    name: &str,
    header: Json,
    admin: bool,
) -> Result<(Pending, ReplayArchiveWriter<File>)> {
    let pending = dir.join(".pending");
    fs::create_dir_all(&pending)?;
    anyhow::ensure!(
        pending.symlink_metadata()?.is_dir(),
        "invalid pending directory"
    );
    let filename = format!("{name}{}.dmrec", if admin { ".admin" } else { "" });
    let partial = pending.join(format!("{filename}.partial"));
    let lease = Lease::acquire(&partial)?.context("recording busy")?;
    let file = OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(&partial)?;
    let flags = FLAG_FULL_WORLD | if admin { FLAG_HAS_ADMIN_TRACK } else { 0 };
    let writer = ReplayArchiveWriter::new(file, flags, header)?;
    #[cfg(unix)]
    {
        File::open(&pending)?.sync_all()?;
        File::open(dir)?.sync_all()?;
    }
    Ok((
        Pending {
            partial,
            path: dir.join(filename),
            _lease: lease,
        },
        writer,
    ))
}

fn recovered() -> Vec<Json> {
    let mut list = Vec::new();
    let Some(cfg) = current_config() else {
        return list;
    };
    let dir = cfg.dir.join(".recovered");
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return list;
    }
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".recovered.dmrec") || !e.file_type().is_ok_and(|m| m.is_file()) {
            continue;
        }
        if let Some(r) = File::open(e.path())
            .ok()
            .and_then(|f| ReplayArchiveReader::new(f).ok())
        {
            list.push(json!({"name":name,"flags":r.flags,"byte_len":r.size,"header":r.header,
                "duration_ms":r.index["duration_ms"],"total_ticks":r.index["total_ticks"]}));
        }
    }
    list
}

/// Called before the game loop or from an authenticated HTTP worker only.
pub fn recover_pending() -> Result<Json> {
    let cfg = current_config().context("replay not configured")?;
    let pending = cfg.dir.join(".pending");
    let mut reports = Vec::new();
    let mut errors = Vec::new();
    let mut skipped = 0;
    if pending.try_exists()? {
        anyhow::ensure!(
            pending.symlink_metadata()?.is_dir(),
            "invalid pending directory"
        );
        for entry in fs::read_dir(&pending)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let filename = entry.file_name();
            let Some(name) = filename
                .to_str()
                .and_then(|s| s.strip_suffix(".dmrec.partial"))
            else {
                continue;
            };
            let src = entry.path();
            let recover = || -> Result<Option<Json>> {
                let Some(_lease) = Lease::acquire(&src)? else {
                    return Ok(None);
                };
                let dir = cfg.dir.join(".recovered");
                fs::create_dir_all(&dir)?;
                anyhow::ensure!(
                    dir.symlink_metadata()?.is_dir(),
                    "invalid recovery directory"
                );
                let output = format!("{name}.recovered.dmrec");
                let r = recover_archive(&src, &dir.join(&output))?;
                // Persist the .recovered directory entry before retiring the only
                // other name for the data after a first recovery.
                #[cfg(unix)]
                File::open(&cfg.dir)?.sync_all()?;
                fs::remove_file(&src)?;
                Ok(Some(json!({"name":output,"recovered_segments":r.recovered_segments,
                    "total_ticks":r.total_ticks,"duration_ms":r.duration_ms,
                    "discarded_tail_bytes":r.discarded_tail_bytes,"incomplete":r.incomplete})))
            };
            match recover() {
                Ok(Some(r)) => {
                    eprintln!("[replay] recovered {r}");
                    reports.push(r);
                }
                Ok(None) => skipped += 1,
                Err(e) => {
                    eprintln!("[replay] retained {name}: {e:#}");
                    errors.push(json!({"name":name,"error":e.to_string()}));
                }
            }
        }
    }
    if !reports.is_empty() {
        prune(&cfg);
    }
    Ok(json!({"recovered":reports,"skipped":skipped,"errors":errors}))
}

fn publish_pending_tracks(pending: Vec<Pending>) -> Result<()> {
    for file in pending {
        anyhow::ensure!(!file.path.try_exists()?, "archive already exists");
        fs::rename(&file.partial, &file.path)?;
        #[cfg(unix)]
        File::open(file.path.parent().unwrap())?.sync_all()?;
        eprintln!("[replay] saved {}", file.path.display());
    }
    Ok(())
}

fn finalize_worker(io: Worker) -> Result<Vec<Pending>> {
    io.join()
        .map_err(|_| anyhow::anyhow!("visual replay worker panicked"))?
}

fn drain_finished_workers() {
    FINISHING.with_borrow_mut(|workers| {
        let mut i = 0;
        while i < workers.len() {
            if workers[i].is_finished() {
                let io = workers.swap_remove(i);
                match finalize_worker(io) {
                    Ok(deferred) if !deferred.is_empty() => {
                        SEALED_UNTIL_ROUND_END.with_borrow_mut(|s| s.extend(deferred));
                    }
                    Ok(_) => {}
                    Err(e) => eprintln!("[replay] finalize failed: {e:#}"),
                }
            } else {
                i += 1;
            }
        }
    });
}

fn start(vm: &mut Vm) -> Result<()> {
    if recording() {
        return Ok(());
    }
    let cfg = current_config().context("replay not configured")?;
    static LAST: AtomicU64 = AtomicU64::new(0);
    let boot = crate::BOOT_TIME.load(Acquire);
    let last = LAST.load(Relaxed);
    let ms = if last < boot { boot } else { now().max(last + 1) };
    LAST.store(ms, Relaxed);
    let name = stamped(ms);
    let (file_map, cdn) = SOURCE.get().cloned().unwrap_or_default();
    let mut map = vm.world_string_var("map_name");
    if map.is_empty() {
        map = file_map;
    }
    let hash = vm
        .compiled_resources
        .as_ref()
        .map(|r| r.asset_hash.clone())
        .unwrap_or_default();
    let started_ms = now();
    let ready_at_start =
        vm.maxz >= 1 && !crate::world::mapping_mode::world_subsystems_initializing(vm);
    let initial_z_levels = if ready_at_start {
        collect_replay_z_levels(vm, None)
    } else {
        Vec::new()
    };
    let mut header = json!({
        "round_id": name,
        "world_name": vm.server_status()["name"],
        "map_name": map,
        "max_x": vm.maxx,
        "max_y": vm.maxy,
        "max_z": vm.maxz,
        "icon_size": vm.icon_size.0,
        "tick_lag": vm.tick_lag(),
        "record_hz": cfg.record_hz,
        "started_unix_ms": started_ms,
        "ended_unix_ms": 0,
        "asset_base_url": cdn,
        "asset_hash": hash,
        "include_chat": cfg.include_chat,
        "include_statpanel": cfg.include_statpanel,
    });
    if cfg.include_inputs {
        header["include_inputs"] = Json::Bool(true);
    }
    if !initial_z_levels.is_empty() {
        let zl_json = Json::Array(z_levels_to_json(&initial_z_levels));
        if serde_json::to_vec(&zl_json).is_ok_and(|b| b.len() <= 512 * 1024) {
            header["z_levels"] = zl_json;
        }
    }
    let z_levels_captured_at_start = ready_at_start && !initial_z_levels.is_empty();
    let z_levels_maxz_at_start = if z_levels_captured_at_start {
        vm.maxz
    } else {
        0
    };
    let (tx, rx) = mpsc::sync_channel::<Sample>(4);
    // A reserved single terminal slot lets an admin stop even when the sample
    // queue is full. The worker drains accepted samples before the terminal one.
    let (terminal, tail) = mpsc::sync_channel(1);
    let queued = Arc::new(AtomicU64::new(0));
    let pending = queued.clone();
    let sealed = Arc::new(AtomicU64::new(0));
    let progress = sealed.clone();
    let round = name.clone();
    let dir = cfg.dir.clone();
    let include_admin = cfg.include_admin_track;
    let initial_cfg_for_io = cfg.clone();
    CURRENT_TICKS.store(0, Relaxed);
    CURRENT_BYTES.store(0, Relaxed);
    CURRENT_STARTED_MS.store(started_ms, Relaxed);
    CURRENT_CHAT_COUNT.store(0, Relaxed);
    CURRENT_STAT_COUNT.store(0, Relaxed);
    CURRENT_INPUT_COUNT.store(0, Relaxed);
    LAST_STAT_KEY.with_borrow_mut(|s| s.clear());
    LATEST_STAT.set(None);
    PENDING_STAT.set(None);
    CHAT_DEDUP.with_borrow_mut(|s| s.clear());
    INPUTS.with_borrow_mut(|q| q.clear());
    INCLUDE_INPUTS.store(cfg.include_inputs, Release);
    let io = thread::Builder::new()
        .name("dmrun-replay-io".into())
        .spawn(move || {
            let result: Result<Vec<Pending>> = (|| {
                fs::create_dir_all(&dir)?;
                let mut tracks = vec![track(&dir, &name, header.clone(), false)?];
                if include_admin {
                    tracks.push(track(&dir, &name, header, true)?);
                }

                // Immutable first-seen chunk baseline + current per-atom row state.
                // Keyframes diff against `baseline` (`from_base: true`), while delta ticks
                // emit per-atom `put`/`del` patches and batch into ~15s segments.
                type RowMap = BTreeMap<u64, String>;
                struct DeltaBatch {
                    ticks_json: Vec<u8>,
                    tick_count: usize,
                    start_tick: u32,
                    end_tick: u32,
                    start_wt: f32,
                    end_wt: f32,
                    has_base: bool,
                    markers: Vec<Json>,
                    mobs: Vec<Json>,
                }
                impl DeltaBatch {
                    fn new() -> Self {
                        Self {
                            ticks_json: Vec::with_capacity(64 * 1024),
                            tick_count: 0,
                            start_tick: 0,
                            end_tick: 0,
                            start_wt: 0.0,
                            end_wt: 0.0,
                            has_base: false,
                            markers: Vec::new(),
                            mobs: Vec::new(),
                        }
                    }
                    fn clear(&mut self) {
                        self.ticks_json.clear();
                        self.tick_count = 0;
                        self.has_base = false;
                        self.markers.clear();
                        self.mobs.clear();
                    }
                    fn flush(
                        &mut self,
                        writer: &mut ReplayArchiveWriter<File>,
                        raw_buf: &mut Vec<u8>,
                    ) -> Result<()> {
                        if self.tick_count == 0 {
                            return Ok(());
                        }
                        raw_buf.clear();
                        write!(
                            raw_buf,
                            "{{\"keyframe\":false,\"world_time_start\":{},\"ticks\":[",
                            self.start_wt
                        )?;
                        raw_buf.extend_from_slice(&self.ticks_json);
                        raw_buf.extend_from_slice(b"]}");
                        writer.write_segment_raw_json(
                            false,
                            self.has_base,
                            self.start_tick,
                            self.end_tick,
                            self.start_wt,
                            self.end_wt,
                            &self.markers,
                            &self.mobs,
                            raw_buf,
                        )?;
                        self.clear();
                        Ok(())
                    }
                }

                fn row_atom_id(row: &str) -> Option<u64> {
                    let rest = row.strip_prefix('[')?;
                    let end = rest.find(',')?;
                    rest[..end].trim().parse::<u64>().ok()
                }

                fn rows_to_map(rows: Vec<String>) -> Option<RowMap> {
                    let mut map = RowMap::new();
                    for r in rows {
                        let id = row_atom_id(&r)?;
                        map.insert(id, r);
                    }
                    Some(map)
                }

                enum ChunkEmit<'a> {
                    BaseFull(&'a RowMap),
                    EmptyDelete,
                    Patch {
                        put: Vec<&'a str>,
                        del: Vec<u64>,
                    },
                }

                fn write_chunk_emit(
                    out: &mut Vec<u8>,
                    z: i32,
                    cx: i32,
                    cy: i32,
                    emit: &ChunkEmit<'_>,
                ) -> Result<()> {
                    match emit {
                        ChunkEmit::BaseFull(rows) => {
                            write!(out, "{{\"z\":{z},\"cx\":{cx},\"cy\":{cy},\"base\":true,\"rows\":[")?;
                            for (i, r) in rows.values().enumerate() {
                                if i > 0 {
                                    out.push(b',');
                                }
                                out.extend_from_slice(r.as_bytes());
                            }
                            out.extend_from_slice(b"]}");
                        }
                        ChunkEmit::EmptyDelete => {
                            write!(out, "{{\"z\":{z},\"cx\":{cx},\"cy\":{cy},\"rows\":[]}}")?;
                        }
                        ChunkEmit::Patch { put, del } => {
                            write!(out, "{{\"z\":{z},\"cx\":{cx},\"cy\":{cy}")?;
                            if !put.is_empty() {
                                out.extend_from_slice(b",\"put\":[");
                                for (i, r) in put.iter().enumerate() {
                                    if i > 0 {
                                        out.push(b',');
                                    }
                                    out.extend_from_slice(r.as_bytes());
                                }
                                out.push(b']');
                            }
                            if !del.is_empty() {
                                out.extend_from_slice(b",\"del\":[");
                                for (i, id) in del.iter().enumerate() {
                                    if i > 0 {
                                        out.push(b',');
                                    }
                                    write!(out, "{id}")?;
                                }
                                out.push(b']');
                            }
                            out.push(b'}');
                        }
                    }
                    Ok(())
                }

                fn diff_maps<'a>(prev: &RowMap, next: &'a RowMap) -> Option<ChunkEmit<'a>> {
                    if next.is_empty() {
                        return (!prev.is_empty()).then_some(ChunkEmit::EmptyDelete);
                    }
                    let mut put = Vec::new();
                    let mut del = Vec::new();
                    for (id, row) in next {
                        if prev.get(id).map(String::as_str) != Some(row.as_str()) {
                            put.push(row.as_str());
                        }
                    }
                    for id in prev.keys() {
                        if !next.contains_key(id) {
                            del.push(*id);
                        }
                    }
                    if put.is_empty() && del.is_empty() {
                        None
                    } else {
                        Some(ChunkEmit::Patch { put, del })
                    }
                }

                const MAX_SEGMENT_RAW_BYTES: usize = 64 << 20;
                const DELTA_BATCH_MAX_RAW_BYTES: usize = 2 << 20;
                const DELTA_BATCH_MAX_TICKS: usize = 30;
                const DELTA_BATCH_MAX_WT: f32 = 150.0; // 15 seconds in deciseconds
                const LIVE_PRUNE_STEP_BYTES: u64 = 32 << 20;

                let mut baseline: BTreeMap<(i32, i32, i32), RowMap> = BTreeMap::new();
                let mut latest: BTreeMap<(i32, i32, i32), RowMap> = BTreeMap::new();
                let mut latest_z_levels: Vec<ReplayZLevelMeta> = initial_z_levels;
                let mut batches: Vec<DeltaBatch> = (0..tracks.len()).map(|_| DeltaBatch::new()).collect();
                let mut last_mobs_json: Vec<Vec<u8>> = vec![Vec::new(); tracks.len()];
                let mut raw_buf: Vec<u8> = Vec::with_capacity(256 * 1024);
                let mut mobs_buf: Vec<u8> = Vec::with_capacity(16 * 1024);
                let mut tick_buf: Vec<u8> = Vec::with_capacity(32 * 1024);
                let mut has_written_keyframe = false;
                let mut last_prune_bytes = 0u64;

                for sample in rx.into_iter().chain(tail) {
                    pending.fetch_sub(1, Relaxed);
                    if let Some(zl) = sample.z_levels {
                        if !zl.is_empty() {
                            latest_z_levels = zl;
                        }
                    }
                    let mut delta_ops: Vec<((i32, i32, i32), bool, Option<RowMap>)> =
                        Vec::with_capacity(sample.chunks.len());
                    let mut newly_baselined: HashSet<(i32, i32, i32)> = HashSet::new();

                    for Chunk { i, rows } in sample.chunks {
                        let next_map = rows_to_map(rows).unwrap_or_default();
                        if sample.prune_empty && next_map.is_empty() {
                            if let Some(prev) = latest.remove(&i) {
                                delta_ops.push((i, false, Some(prev)));
                            }
                            continue;
                        }
                        let is_new_base = !next_map.is_empty() && !baseline.contains_key(&i);
                        if is_new_base {
                            baseline.insert(i, next_map.clone());
                            newly_baselined.insert(i);
                        }
                        let prev = latest.insert(i, next_map);
                        delta_ops.push((i, is_new_base, prev));
                    }

                    let tick_u32 = u32::try_from(sample.tick).unwrap_or(u32::MAX);
                    mobs_buf.clear();
                    serde_json::to_writer(&mut mobs_buf, &sample.mobs)?;

                    let mut written_bytes = 0u64;
                    if sample.key {
                        // Flush any accumulated delta batch before emitting the keyframe.
                        for (n, (_, writer)) in tracks.iter_mut().enumerate() {
                            batches[n].flush(writer, &mut raw_buf)?;
                        }
                        // Build keyframe diff entries against `baseline` (Segment 0 is the
                        // initial baseline itself; subsequent keyframes set `from_base: true`).
                        let from_base = has_written_keyframe;
                        let mut key_entries: Vec<((i32, i32, i32), bool)> = Vec::new();
                        if !from_base {
                            for (&i, rows) in &latest {
                                if sample.prune_empty && rows.is_empty() {
                                    continue;
                                }
                                key_entries.push((i, true));
                            }
                        } else {
                            // Emit newly discovered baseline chunks, deleted baseline chunks,
                            // and chunks that currently differ from `baseline`.
                            for &i in &newly_baselined {
                                if latest.get(&i).is_some_and(|r| !r.is_empty()) {
                                    key_entries.push((i, true));
                                }
                            }
                            for (&i, base_rows) in &baseline {
                                if newly_baselined.contains(&i) {
                                    continue;
                                }
                                match latest.get(&i) {
                                    None => key_entries.push((i, false)),
                                    Some(cur) if cur.is_empty() => key_entries.push((i, false)),
                                    Some(cur) if cur != base_rows => key_entries.push((i, false)),
                                    Some(_) => {}
                                }
                            }
                        }

                        for (n, (_, writer)) in tracks.iter_mut().enumerate() {
                            let mut grouped: BTreeMap<&'static str, Vec<&Json>> = BTreeMap::new();
                            let mut track_markers: Vec<Json> = Vec::new();
                            for (k, v) in &sample.events {
                                if (v["vis"] == "admin") != (n == 1) {
                                    continue;
                                }
                                if *k == "markers" {
                                    let mut m = v.clone();
                                    m["tick"] = tick_u32.into();
                                    m["wt"] = sample.wt.into();
                                    track_markers.push(m);
                                }
                                grouped.entry(*k).or_default().push(v);
                            }
                            let mut idx = 0usize;
                            let mut part = 0usize;
                            loop {
                                let is_first_part = part == 0;
                                let part_key = is_first_part;
                                let mut part_has_base = false;
                                raw_buf.clear();
                                if part_key && from_base {
                                    write!(
                                        raw_buf,
                                        "{{\"keyframe\":true,\"from_base\":true,\"world_time_start\":{},\"ticks\":[{{\"tick\":{},\"wt\":{},\"chunks\":[",
                                        sample.wt, sample.tick, sample.wt
                                    )?;
                                } else {
                                    write!(
                                        raw_buf,
                                        "{{\"keyframe\":{},\"world_time_start\":{},\"ticks\":[{{\"tick\":{},\"wt\":{},\"chunks\":[",
                                        if part_key { "true" } else { "false" },
                                        sample.wt,
                                        sample.tick,
                                        sample.wt
                                    )?;
                                }
                                let mut first_chunk = true;
                                let mut emitted = 0usize;
                                while idx < key_entries.len() {
                                    let (i @ (z, cx, cy), is_base) = key_entries[idx];
                                    let emit_opt = if is_base {
                                        latest.get(&i).and_then(|r| {
                                            if !r.is_empty() {
                                                Some(ChunkEmit::BaseFull(r))
                                            } else if !sample.prune_empty {
                                                Some(ChunkEmit::EmptyDelete)
                                            } else {
                                                None
                                            }
                                        })
                                    } else {
                                        match (baseline.get(&i), latest.get(&i)) {
                                            (Some(b), Some(cur)) => diff_maps(b, cur),
                                            (Some(_), None) => Some(ChunkEmit::EmptyDelete),
                                            (None, Some(cur)) if !cur.is_empty() => Some(ChunkEmit::BaseFull(cur)),
                                            _ => None,
                                        }
                                    };
                                    let Some(emit) = emit_opt else {
                                        idx += 1;
                                        continue;
                                    };
                                    if emitted > 0 && raw_buf.len() > MAX_SEGMENT_RAW_BYTES {
                                        break;
                                    }
                                    if matches!(emit, ChunkEmit::BaseFull(_)) {
                                        part_has_base = true;
                                    }
                                    if !first_chunk {
                                        raw_buf.push(b',');
                                    }
                                    first_chunk = false;
                                    write_chunk_emit(&mut raw_buf, z, cx, cy, &emit)?;
                                    emitted += 1;
                                    idx += 1;
                                }
                                if is_first_part {
                                    raw_buf.extend_from_slice(b"],\"mobs\":");
                                    raw_buf.extend_from_slice(&mobs_buf);
                                    last_mobs_json[n].clear();
                                    last_mobs_json[n].extend_from_slice(&mobs_buf);
                                    if let Some(stat) = sample.statpanels.as_ref() {
                                        raw_buf.extend_from_slice(b",\"statpanels\":");
                                        serde_json::to_writer(&mut raw_buf, stat)?;
                                    }
                                    if !sample.inputs.is_empty() {
                                        raw_buf.extend_from_slice(b",\"inputs\":");
                                        serde_json::to_writer(&mut raw_buf, &sample.inputs)?;
                                    }
                                    for (k, list) in &grouped {
                                        write!(raw_buf, ",\"{k}\":")?;
                                        serde_json::to_writer(&mut raw_buf, list)?;
                                    }
                                } else {
                                    raw_buf.extend_from_slice(b"]");
                                }
                                raw_buf.extend_from_slice(b"}]}");

                                writer.write_segment_raw_json(
                                    part_key,
                                    part_has_base,
                                    tick_u32,
                                    tick_u32,
                                    sample.wt,
                                    sample.wt,
                                    if is_first_part { &track_markers } else { &[] },
                                    if is_first_part { &sample.mobs } else { &[] },
                                    &raw_buf,
                                )?;
                                part += 1;
                                if idx >= key_entries.len() {
                                    break;
                                }
                            }
                            writer.output().sync_data()?;
                            if let Ok(pos) = writer.output().stream_position() {
                                written_bytes = written_bytes.saturating_add(pos);
                            }
                        }
                        has_written_keyframe = true;
                    } else {
                        // Delta tick: emit compact per-atom `put`/`del` patches and batch into
                        // multi-tick segments (~15s / 30 ticks / 2 MiB) for strong deflate ratio.
                        for (n, (_, writer)) in tracks.iter_mut().enumerate() {
                            let mut grouped: BTreeMap<&'static str, Vec<&Json>> = BTreeMap::new();
                            let mut track_markers: Vec<Json> = Vec::new();
                            for (k, v) in &sample.events {
                                if (v["vis"] == "admin") != (n == 1) {
                                    continue;
                                }
                                if *k == "markers" {
                                    let mut m = v.clone();
                                    m["tick"] = tick_u32.into();
                                    m["wt"] = sample.wt.into();
                                    track_markers.push(m);
                                }
                                grouped.entry(*k).or_default().push(v);
                            }
                            tick_buf.clear();
                            write!(tick_buf, "{{\"tick\":{},\"wt\":{}", sample.tick, sample.wt)?;

                            let mut tick_has_base = false;
                            let mut wrote_chunks_field = false;
                            for (i @ (z, cx, cy), is_new_base, prev_opt) in &delta_ops {
                                let emit_opt = if *is_new_base {
                                    latest.get(i).filter(|r| !r.is_empty()).map(ChunkEmit::BaseFull)
                                } else {
                                    match (prev_opt.as_ref(), latest.get(i)) {
                                        (Some(prev), Some(next)) => diff_maps(prev, next),
                                        (Some(_), None) => Some(ChunkEmit::EmptyDelete),
                                        (None, Some(next)) if !next.is_empty() => {
                                            Some(ChunkEmit::BaseFull(next))
                                        }
                                        _ => None,
                                    }
                                };
                                let Some(emit) = emit_opt else {
                                    continue;
                                };
                                if matches!(emit, ChunkEmit::BaseFull(_)) {
                                    tick_has_base = true;
                                }
                                if !wrote_chunks_field {
                                    tick_buf.extend_from_slice(b",\"chunks\":[");
                                    wrote_chunks_field = true;
                                } else {
                                    tick_buf.push(b',');
                                }
                                write_chunk_emit(&mut tick_buf, *z, *cx, *cy, &emit)?;
                            }
                            if wrote_chunks_field {
                                tick_buf.push(b']');
                            }

                            let mobs_changed = last_mobs_json[n] != mobs_buf;
                            if mobs_changed {
                                tick_buf.extend_from_slice(b",\"mobs\":");
                                tick_buf.extend_from_slice(&mobs_buf);
                                last_mobs_json[n].clear();
                                last_mobs_json[n].extend_from_slice(&mobs_buf);
                            }
                            if let Some(stat) = sample.statpanels.as_ref() {
                                tick_buf.extend_from_slice(b",\"statpanels\":");
                                serde_json::to_writer(&mut tick_buf, stat)?;
                            }
                            if !sample.inputs.is_empty() {
                                tick_buf.extend_from_slice(b",\"inputs\":");
                                serde_json::to_writer(&mut tick_buf, &sample.inputs)?;
                            }
                            for (k, list) in &grouped {
                                write!(tick_buf, ",\"{k}\":")?;
                                serde_json::to_writer(&mut tick_buf, list)?;
                            }
                            tick_buf.push(b'}');

                            let batch = &mut batches[n];
                            if batch.tick_count > 0
                                && batch.ticks_json.len().saturating_add(tick_buf.len())
                                    > DELTA_BATCH_MAX_RAW_BYTES
                            {
                                batch.flush(writer, &mut raw_buf)?;
                            }
                            if batch.tick_count == 0 {
                                batch.start_tick = tick_u32;
                                batch.start_wt = sample.wt;
                            } else {
                                batch.ticks_json.push(b',');
                            }
                            batch.ticks_json.extend_from_slice(&tick_buf);
                            batch.end_tick = tick_u32;
                            batch.end_wt = sample.wt;
                            batch.tick_count += 1;
                            if tick_has_base {
                                batch.has_base = true;
                            }
                            batch.markers.extend(track_markers);
                            if mobs_changed {
                                batch.mobs.clone_from(&sample.mobs);
                            }

                            let should_flush = batch.tick_count >= DELTA_BATCH_MAX_TICKS
                                || (batch.end_wt - batch.start_wt) >= DELTA_BATCH_MAX_WT
                                || batch.ticks_json.len() >= DELTA_BATCH_MAX_RAW_BYTES;
                            if should_flush {
                                batch.flush(writer, &mut raw_buf)?;
                            }
                            if let Ok(pos) = writer.output().stream_position() {
                                written_bytes = written_bytes.saturating_add(pos);
                            }
                        }
                    }

                    CURRENT_TICKS.store(sample.tick, Relaxed);
                    CURRENT_BYTES.store(written_bytes, Relaxed);
                    progress.fetch_add(1, Release);

                    // Enforce disk quota live during recording: prune old archives/recovered
                    // files first, and seal cleanly if this single round alone fills the quota.
                    if sample.key || written_bytes >= last_prune_bytes.saturating_add(LIVE_PRUNE_STEP_BYTES) {
                        last_prune_bytes = written_bytes;
                        let live_cfg = current_config().unwrap_or_else(|| initial_cfg_for_io.clone());
                        if live_cfg.max_disk_mib > 0 {
                            prune(&live_cfg);
                            let max_bytes = live_cfg.max_disk_mib.saturating_mul(1 << 20);
                            if written_bytes >= max_bytes {
                                eprintln!(
                                    "[replay] active recording reached disk quota ({} MiB); sealing round cleanly",
                                    live_cfg.max_disk_mib
                                );
                                ACTIVE.store(false, Release);
                                break;
                            }
                        }
                    }
                }
                for (n, (_, writer)) in tracks.iter_mut().enumerate() {
                    batches[n].flush(writer, &mut raw_buf)?;
                }
                if !latest_z_levels.is_empty() {
                    let recorded_zs: HashSet<i32> = baseline
                        .keys()
                        .chain(latest.keys())
                        .map(|&(z, _, _)| z)
                        .collect();
                    for meta in &mut latest_z_levels {
                        meta.recorded = Some(recorded_zs.contains(&meta.z));
                    }
                }
                let mut pending_files = Vec::with_capacity(tracks.len());
                for (pending, mut writer) in tracks {
                    if !latest_z_levels.is_empty() {
                        writer.set_z_levels(&latest_z_levels);
                    }
                    writer.finish(now())?.sync_all()?;
                    pending_files.push(pending);
                }
                let final_cfg = current_config().unwrap_or_else(|| initial_cfg_for_io.clone());
                if final_cfg.publish_after_round_end {
                    // Hold sealed .partial tracks (with their advisory locks) until round end
                    // so mid-round `/admin/replay/stop` never leaks live-round archives via `/api/replays`.
                    Ok(pending_files)
                } else {
                    // Perform blocking rename, directory fsync, and quota pruning
                    // on the I/O worker thread so the main tick thread never stalls.
                    publish_pending_tracks(pending_files)?;
                    prune(&final_cfg);
                    Ok(Vec::new())
                }
            })();
            if let Err(ref e) = result {
                eprintln!("[replay] worker error: {e:#}");
                ACTIVE.store(false, Release);
            }
            result
        })?;
    let stat_sym = vm.sym_opt("stat");
    CAP.set(Some(Capture {
        name: round,
        sealed,
        queued,
        tx,
        terminal,
        io,
        revisions: HashMap::new(),
        row_cache: world::view::ReplayRowCache::default(),
        stat_sym,
        active_z: BTreeSet::new(),
        scan_cursor: 0,
        player_chunks: HashMap::new(),
        dead: HashSet::new(),
        next: f32::NEG_INFINITY,
        key: f32::NEG_INFINITY,
        z_levels_captured: z_levels_captured_at_start,
        z_levels_maxz: z_levels_maxz_at_start,
        station_z_seeded: false,
    }));
    ACTIVE.store(true, Release);
    marker("round_start", "Round start");
    Ok(())
}

const MAX_REPLAY_AREAS_PER_Z: usize = 160;

/// Purely read-only summary of every Z-level (`1..=vm.maxz`) with `SSmapping`
/// names/traits/station flags plus top non-space areas (`min_x..max_x`,
/// `min_y..max_y`, centroid `(cx, cy)`, tile count, and `is_ruin`).
pub(crate) fn collect_replay_z_levels(
    vm: &Vm,
    active_zs: Option<&HashSet<i32>>,
) -> Vec<ReplayZLevelMeta> {
    if vm.maxz < 1 || vm.maxx < 1 || vm.maxy < 1 {
        return Vec::new();
    }
    let station_zs = crate::world::mapping_mode::station_z_levels(vm);
    let live = crate::world::mapping_mode::live_z_levels(vm, &station_zs);

    struct AreaAcc {
        min_x: i32,
        min_y: i32,
        max_x: i32,
        max_y: i32,
        sum_x: i64,
        sum_y: i64,
        tiles: u32,
    }

    let mut out = Vec::with_capacity(live.len());
    for entry in live {
        let Some(z) = entry.get("z").and_then(Json::as_i64).map(|v| v as i32) else {
            continue;
        };
        let name = entry
            .get("name")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_owned();
        let name = if name.is_empty() {
            format!("Z{z}")
        } else {
            name
        };
        let traits: Vec<String> = entry
            .get("traits")
            .and_then(Json::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Json::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let is_station = entry
            .get("is_station")
            .and_then(Json::as_bool)
            .unwrap_or(false);

        let mut by_area: HashMap<crate::value::ObjId, AreaAcc> = HashMap::new();
        for y in 1..=vm.maxy {
            for x in 1..=vm.maxx {
                let Some(&turf_id) = vm.grid.get(&(x, y, z)) else {
                    continue;
                };
                let Some(area_id) = vm
                    .obj(turf_id)
                    .and_then(|t| t.loc)
                    .filter(|&aid| vm.obj(aid).is_some_and(|o| o.kind == Kind::Area))
                else {
                    continue;
                };
                by_area
                    .entry(area_id)
                    .and_modify(|acc| {
                        acc.min_x = acc.min_x.min(x);
                        acc.min_y = acc.min_y.min(y);
                        acc.max_x = acc.max_x.max(x);
                        acc.max_y = acc.max_y.max(y);
                        acc.sum_x += i64::from(x);
                        acc.sum_y += i64::from(y);
                        acc.tiles = acc.tiles.saturating_add(1);
                    })
                    .or_insert(AreaAcc {
                        min_x: x,
                        min_y: y,
                        max_x: x,
                        max_y: y,
                        sum_x: i64::from(x),
                        sum_y: i64::from(y),
                        tiles: 1,
                    });
            }
        }

        let mut areas: Vec<ReplayAreaMeta> = by_area
            .into_iter()
            .filter_map(|(aid, acc)| {
                let obj = vm.obj(aid)?;
                let path = vm.type_path(obj.ty);
                let lower = path.to_ascii_lowercase();
                if matches!(
                    lower.as_str(),
                    "/area" | "/area/space" | "/area/template_noop" | "/area/space/nearstation"
                ) {
                    return None;
                }
                let area_name = obj
                    .vars
                    .get_sym(sym::NAME)
                    .and_then(|v| match v {
                        Value::Text(t) => {
                            let flat = crate::text::strip_markers(&t.flat());
                            let trimmed = flat.trim();
                            (!trimmed.is_empty()).then(|| trimmed.to_owned())
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path).to_owned());
                let is_ruin = lower.contains("/ruin")
                    || lower.contains("/away")
                    || lower.contains("/lavaland/surface/outdoors/explor")
                    || lower.contains("/lavaland/surface/interior")
                    || lower.contains("/shuttle");
                let denom = i64::from(acc.tiles.max(1));
                let cx = ((acc.sum_x / denom) as i32).clamp(acc.min_x, acc.max_x);
                let cy = ((acc.sum_y / denom) as i32).clamp(acc.min_y, acc.max_y);
                Some(ReplayAreaMeta {
                    name: area_name,
                    min_x: acc.min_x,
                    min_y: acc.min_y,
                    max_x: acc.max_x,
                    max_y: acc.max_y,
                    cx,
                    cy,
                    tiles: acc.tiles,
                    is_ruin,
                })
            })
            .collect();

        areas.sort_by(|a, b| {
            b.is_ruin
                .cmp(&a.is_ruin)
                .then_with(|| b.tiles.cmp(&a.tiles))
                .then_with(|| a.name.cmp(&b.name))
        });
        areas.truncate(MAX_REPLAY_AREAS_PER_Z);

        out.push(ReplayZLevelMeta {
            z,
            name,
            traits,
            is_station,
            recorded: active_zs.map(|set| set.contains(&z)),
            areas,
        });
    }
    out
}

fn detect_primary_station_z(vm: &Vm) -> i32 {
    if vm.maxz <= 1 {
        return 1;
    }
    let step_x = (vm.maxx / 32).max(1);
    let step_y = (vm.maxy / 32).max(1);
    let mut best_z = 1;
    let mut best_score = 0usize;
    for z in 1..=vm.maxz {
        let mut score = 0usize;
        let mut y = 1;
        while y <= vm.maxy {
            let mut x = 1;
            while x <= vm.maxx {
                if let Some(&t) = vm.grid.get(&(x, y, z)) {
                    if let Some(o) = vm.obj(t) {
                        if !vm.type_path(o.ty).starts_with("/turf/open/space") {
                            score += 1 + o.contents.len();
                        } else if !o.contents.is_empty() {
                            score += o.contents.len();
                        }
                    }
                }
                x += step_x;
            }
            y += step_y;
        }
        if score > best_score {
            best_score = score;
            best_z = z;
        }
    }
    best_z
}

pub fn begin(vm: &mut Vm) -> Result<()> {
    DROPPED.store(0, Relaxed);
    DETERMINISTIC.store(crate::replay::is_recording(), Release);
    if current_config().is_some_and(|c| c.enabled && c.mode != "deterministic") {
        start(vm)?;
        sample(vm, false);
    }
    Ok(())
}

pub fn tick(vm: &mut Vm) {
    let tick_start = crate::flight_recorder::enabled().then(Instant::now);
    drain_finished_workers();
    if let Ok(mut commands) = COMMANDS.try_lock() {
        let q = std::mem::take(&mut *commands);
        drop(commands);
        for cmd in q {
            match cmd {
                Command::Start => {
                    if let Err(e) = start(vm) {
                        eprintln!("[replay] {e:#}")
                    }
                }
                Command::Stop => stop(vm),
                Command::Bookmark(label) => marker("bookmark", &label),
            }
        }
    }
    if recording() {
        sample(vm, false);
    }
    if let Some(start) = tick_start {
        crate::flight_recorder::record_slow_span("replay.visual_tick", start.elapsed());
    }
}

fn fallback_status_panel(vm: &mut Vm, mob_count: usize) -> Json {
    let mut map = vm.world_string_var("map_name");
    if map.is_empty() {
        if let Some((file_map, _)) = SOURCE.get() {
            map = file_map.clone();
        }
    }
    let total_secs = (vm.time / 10.0).max(0.0) as u64;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    let mut lines = Vec::new();
    if !map.is_empty() {
        lines.push(json!(["Map:", map]));
    }
    lines.push(json!(["Round Time:", format!("{mins:02}:{secs:02}")]));
    lines.push(json!(["Players:", vm.clients.len().to_string()]));
    lines.push(json!(["Mobs:", mob_count.to_string()]));
    lines.push(json!(["Tick:", vm.tick_count.to_string()]));
    json!({
        "active": "Status",
        "panels": [{"name": "Status", "lines": lines}],
    })
}

fn sample(vm: &mut Vm, finishing: bool) {
    let mut worker_dead = false;
    CAP.with_borrow_mut(|slot| {
        let Some(c) = slot else { return };
        if vm.time < c.next && !finishing {
            return;
        }
        let Some(cfg) = current_config() else { return };
        c.next = vm.time + 10. / cfg.record_hz as f32;
        // Avoid constructing any rows while disk/DEFLATE is behind.
        if !finishing && c.queued.load(Relaxed) >= 4 {
            DROPPED.fetch_add(1, Relaxed);
            return;
        }
        let key = vm.time >= c.key;
        let chunks_x = ((vm.maxx + 15) / 16).max(0);
        let chunks_y = ((vm.maxy + 15) / 16).max(0);
        let total_chunks = (vm.maxz.max(0) as usize)
            .saturating_mul(chunks_x as usize)
            .saturating_mul(chunks_y as usize);
        let large_map = total_chunks > 256;

        if large_map {
            // Seed all station Z-levels as soon as map initialization completes so
            // the station is captured from segment 0 even while players wait in the
            // CentCom lobby, eliminating early-round black chunk holes.
            if !c.station_z_seeded
                && vm.maxz >= 1
                && !crate::world::mapping_mode::world_subsystems_initializing(vm)
            {
                for sz in crate::world::mapping_mode::station_z_levels(vm) {
                    if (1..=vm.maxz).contains(&sz) {
                        c.active_z.insert(sz);
                    }
                }
                c.station_z_seeded = true;
            }
            // Automatically record every Z-level visited by a connected player;
            // seed with the primary station Z-level when no players have joined yet.
            for &client_id in vm.clients.keys() {
                if let Some(co) = vm.obj(client_id) {
                    let target = co
                        .vars
                        .get_sym(sym::EYE)
                        .and_then(Value::as_ref)
                        .or_else(|| co.vars.get_sym(sym::MOB).and_then(Value::as_ref));
                    if let Some(mob) = target {
                        if let Some((_, _, z)) = vm.coords(mob) {
                            if (1..=vm.maxz).contains(&z) {
                                c.active_z.insert(z);
                            }
                        }
                    }
                }
            }
            if c.active_z.is_empty() && vm.maxz >= 1 {
                c.active_z.insert(detect_primary_station_z(vm));
            }
            c.active_z.retain(|&z| (1..=vm.maxz).contains(&z));
        }

        let z_list: Vec<i32> = if large_map {
            c.active_z.iter().copied().collect()
        } else {
            (1..=vm.maxz).collect()
        };
        let total_active_chunks = z_list
            .len()
            .saturating_mul(chunks_x as usize)
            .saturating_mul(chunks_y as usize);
        let per_z = (chunks_x as usize).saturating_mul(chunks_y as usize);

        let mut updates = Vec::new();
        let mut chunks = Vec::new();
        let sample_start = Instant::now();
        let has_unscanned_baseline = large_map && c.revisions.len() < total_active_chunks;
        let sample_budget = if has_unscanned_baseline {
            Duration::from_millis(8)
        } else if key {
            Duration::from_millis(6)
        } else {
            Duration::from_millis(4)
        };

        if total_active_chunks > 0 && per_z > 0 && chunks_x > 0 && chunks_y > 0 {
            let mut visited_chunks: HashSet<(i32, i32, i32)> = HashSet::new();
            let mut tier1_chunks: Vec<(i32, i32, i32)> = Vec::new();
            let mut tier2_chunks: Vec<(i32, i32, i32)> = Vec::new();
            let mut next_player_chunks: HashMap<ObjId, (i32, i32, i32)> = HashMap::new();

            let record_player_target =
                |target: ObjId,
                 coords: (i32, i32, i32),
                 prev_map: &HashMap<ObjId, (i32, i32, i32)>,
                 next_map: &mut HashMap<ObjId, (i32, i32, i32)>,
                 t1: &mut Vec<(i32, i32, i32)>,
                 t2: &mut Vec<(i32, i32, i32)>| {
                    let (x, y, z) = coords;
                    if !(1..=vm.maxz).contains(&z) || (large_map && !c.active_z.contains(&z)) {
                        return;
                    }
                    let cx = (x - 1).div_euclid(16).clamp(0, chunks_x - 1);
                    let cy = (y - 1).div_euclid(16).clamp(0, chunks_y - 1);
                    let ch = (z, cx, cy);
                    if let Some(&old_ch) = prev_map.get(&target) {
                        if old_ch != ch {
                            t1.push(old_ch);
                        }
                    }
                    t1.push(ch);
                    next_map.insert(target, ch);
                    for dy in -1..=1 {
                        let ny = cy + dy;
                        if !(0..chunks_y).contains(&ny) {
                            continue;
                        }
                        for dx in -1..=1 {
                            if dx == 0 && dy == 0 {
                                continue;
                            }
                            let nx = cx + dx;
                            if (0..chunks_x).contains(&nx) {
                                t2.push((z, nx, ny));
                            }
                        }
                    }
                };

            for &client_id in vm.clients.keys() {
                if let Some(co) = vm.obj(client_id) {
                    let mob = co.vars.get_sym(sym::MOB).and_then(Value::as_ref);
                    let eye = co.vars.get_sym(sym::EYE).and_then(Value::as_ref);
                    if let Some(m) = mob {
                        if let Some(coords) = vm.coords(m) {
                            record_player_target(
                                m,
                                coords,
                                &c.player_chunks,
                                &mut next_player_chunks,
                                &mut tier1_chunks,
                                &mut tier2_chunks,
                            );
                        }
                    }
                    if let Some(e) = eye {
                        if Some(e) != mob {
                            if let Some(coords) = vm.coords(e) {
                                record_player_target(
                                    e,
                                    coords,
                                    &c.player_chunks,
                                    &mut next_player_chunks,
                                    &mut tier1_chunks,
                                    &mut tier2_chunks,
                                );
                            }
                        }
                    }
                }
            }
            // Any player mob that left the active map or disconnected still gets its
            // previous chunk rescanned promptly so no stale body lingers behind.
            for (&old_id, &old_ch) in &c.player_chunks {
                if !next_player_chunks.contains_key(&old_id) {
                    let (oz, ocx, ocy) = old_ch;
                    if (1..=vm.maxz).contains(&oz)
                        && (0..chunks_x).contains(&ocx)
                        && (0..chunks_y).contains(&ocy)
                    {
                        tier1_chunks.push(old_ch);
                    }
                }
            }
            c.player_chunks = next_player_chunks;

            // Tier 1: Always capture dirty chunks containing active players (and any chunk a
            // player just left) unconditionally so player sprites stay synchronized with `mobs`
            // and never freeze, vanish, or duplicate across chunk boundaries.
            for i @ (z, cx, cy) in tier1_chunks {
                if !visited_chunks.insert(i) {
                    continue;
                }
                let rev = vm.grid.chunk_rev(z, cx, cy);
                if c.revisions.get(&i) == Some(&rev) {
                    continue;
                }
                let rows = c.row_cache.replay_rows(vm, z, cx, cy, large_map);
                if !large_map || !rows.is_empty() || c.revisions.contains_key(&i) {
                    chunks.push(Chunk { i, rows });
                }
                updates.push((i, rev));
            }

            // Tier 2: Capture dirty chunks in the immediate 3x3 neighborhood around players
            // while sample budget remains.
            for i @ (z, cx, cy) in tier2_chunks {
                if large_map && !finishing && sample_start.elapsed() >= sample_budget {
                    break;
                }
                if !visited_chunks.insert(i) {
                    continue;
                }
                let rev = vm.grid.chunk_rev(z, cx, cy);
                if c.revisions.get(&i) == Some(&rev) {
                    continue;
                }
                let rows = c.row_cache.replay_rows(vm, z, cx, cy, large_map);
                if !large_map || !rows.is_empty() || c.revisions.contains_key(&i) {
                    chunks.push(Chunk { i, rows });
                }
                updates.push((i, rev));
            }

            // Tier 3: Round-robin background sweep across the rest of the active Z-levels.
            let start_idx = if large_map {
                c.scan_cursor % total_active_chunks
            } else {
                0
            };
            let mut visited = 0usize;
            while visited < total_active_chunks {
                if large_map && !finishing && sample_start.elapsed() >= sample_budget {
                    break;
                }
                let idx = (start_idx + visited) % total_active_chunks;
                visited += 1;
                let z = z_list[idx / per_z];
                let rem = idx % per_z;
                let cy = (rem / chunks_x as usize) as i32;
                let cx = (rem % chunks_x as usize) as i32;
                let i = (z, cx, cy);
                if !visited_chunks.insert(i) {
                    continue;
                }
                let rev = vm.grid.chunk_rev(z, cx, cy);
                if c.revisions.get(&i) == Some(&rev) {
                    continue;
                }
                let rows = c.row_cache.replay_rows(vm, z, cx, cy, large_map);
                if !large_map || !rows.is_empty() || c.revisions.contains_key(&i) {
                    chunks.push(Chunk { i, rows });
                }
                updates.push((i, rev));
                if large_map && !finishing && sample_start.elapsed() >= sample_budget {
                    break;
                }
            }
            c.row_cache.finish_sample();
            if large_map {
                c.scan_cursor = (start_idx + visited) % total_active_chunks;
            }
        }

        // Explicit empty replacements clear tiles lost when DM shrinks a map.
        let removed: Vec<_> = c
            .revisions
            .keys()
            .copied()
            .filter(|&(z, cx, cy)| z > vm.maxz || cx * 16 >= vm.maxx || cy * 16 >= vm.maxy)
            .collect();
        chunks.extend(removed.iter().map(|&i| Chunk { i, rows: vec![] }));
        let non_empty_text = |val: Option<&Value>| -> Option<String> {
            let Value::Text(t) = val? else {
                return None;
            };
            let s = t.flat();
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        };
        let stat_sym = c.stat_sym.or_else(|| {
            let s = vm.sym_opt("stat");
            c.stat_sym = s;
            s
        });
        let mut mobs = Vec::new();
        for id in vm.world_by_kind[Kind::Mob as usize].iter() {
            let (Some(o), Some(turf_id)) = (vm.obj(id), vm.turf_of(id)) else {
                continue;
            };
            let Some(turf) = vm.obj(turf_id) else {
                continue;
            };
            let (x, y, z) = turf.xyz;
            if large_map && !c.active_z.contains(&z) {
                continue;
            }
            let name = o
                .vars
                .get_sym(sym::NAME)
                .map(|v| vm.flat(v).to_string())
                .unwrap_or_default();
            let key_str = non_empty_text(o.vars.get_sym(sym::KEY))
                .or_else(|| non_empty_text(o.vars.get_sym(sym::CKEY)))
                .or_else(|| {
                    o.vars
                        .get_sym(sym::CLIENT)
                        .and_then(Value::as_ref)
                        .and_then(|cid| vm.obj(cid))
                        .and_then(|co| {
                            non_empty_text(co.vars.get_sym(sym::KEY))
                                .or_else(|| non_empty_text(co.vars.get_sym(sym::CKEY)))
                        })
                });
            let area_name = turf
                .loc
                .and_then(|aid| vm.obj(aid))
                .filter(|ao| ao.kind == Kind::Area)
                .and_then(|ao| non_empty_text(ao.vars.get_sym(sym::NAME)));
            let dead = stat_sym
                .and_then(|s| o.vars.get_sym(s))
                .and_then(Value::as_num)
                .is_some_and(|n| n >= 2.);
            if dead && c.dead.insert(id.0) {
                EVENTS.with_borrow_mut(|q| {
                    q.push((
                        "markers",
                        json!({"kind":"death","label":name,"x":x,"y":y,"z":z,"mob_id":id.0,"vis":"public"}),
                    ))
                });
            } else if !dead {
                c.dead.remove(&id.0);
            }
            let mut mob = json!({"id":id.0,"name":name,"x":x,"y":y,"z":z});
            if let Some(k) = key_str {
                mob["key"] = k.into();
                mob["player"] = true.into();
            }
            if let Some(area) = area_name {
                mob["area"] = area.into();
            }
            mobs.push(mob);
        }
        let statpanels = if cfg.include_statpanel {
            PENDING_STAT.take().or_else(|| {
                if key {
                    LATEST_STAT
                        .with_borrow(|s| s.clone())
                        .or_else(|| Some(fallback_status_panel(vm, mobs.len())))
                } else {
                    None
                }
            })
        } else {
            PENDING_STAT.take();
            None
        };
        let need_z_levels = if !c.z_levels_captured {
            finishing
                || (vm.maxz >= 1
                    && !crate::world::mapping_mode::world_subsystems_initializing(vm))
        } else {
            (key || finishing)
                && vm.maxz >= 1
                && vm.maxz != c.z_levels_maxz
                && !crate::world::mapping_mode::world_subsystems_initializing(vm)
        };
        let sampled_z_levels = if need_z_levels {
            let active_set: HashSet<i32> = if large_map {
                c.active_z.iter().copied().collect()
            } else {
                (1..=vm.maxz).collect()
            };
            let collected = collect_replay_z_levels(vm, Some(&active_set));
            (!collected.is_empty()).then_some(collected)
        } else {
            None
        };
        let captured_z_levels_now = sampled_z_levels.is_some();
        CHAT_DEDUP.with_borrow_mut(|s| s.clear());
        let inputs = if cfg.include_inputs {
            INPUTS.take()
        } else {
            INPUTS.with_borrow_mut(|q| q.clear());
            Vec::new()
        };
        let frame = Sample {
            key,
            prune_empty: large_map,
            tick: vm.tick_count,
            wt: vm.time,
            chunks,
            mobs,
            events: EVENTS.take(),
            inputs,
            statpanels,
            z_levels: sampled_z_levels,
        };
        c.queued.fetch_add(1, Relaxed);
        let dest = if finishing { &c.terminal } else { &c.tx };
        match dest.try_send(frame) {
            Ok(()) => {
                c.revisions.extend(updates);
                for i in removed {
                    c.revisions.remove(&i);
                    c.row_cache.evict(i);
                }
                if captured_z_levels_now {
                    c.z_levels_captured = true;
                    c.z_levels_maxz = vm.maxz;
                }
                if key {
                    c.key = vm.time + 10. * cfg.keyframe_secs as f32;
                }
            }
            Err(mpsc::TrySendError::Full(mut f)) => {
                c.queued.fetch_sub(1, Relaxed);
                DROPPED.fetch_add(1, Relaxed);
                EVENTS.set(f.events);
                if !f.inputs.is_empty() {
                    INPUTS.with_borrow_mut(|cur| {
                        let extra = std::mem::take(cur);
                        f.inputs.extend(extra);
                        if f.inputs.len() > MAX_INPUTS_PER_SAMPLE {
                            let overflow = f.inputs.len() - MAX_INPUTS_PER_SAMPLE;
                            f.inputs.drain(..overflow);
                            DROPPED.fetch_add(overflow as u64, Relaxed);
                        }
                        *cur = f.inputs;
                    });
                }
                if let Some(s) = f.statpanels {
                    PENDING_STAT.set(Some(s));
                }
            }
            Err(mpsc::TrySendError::Disconnected(_)) => {
                c.queued.fetch_sub(1, Relaxed);
                DROPPED.fetch_add(1, Relaxed);
                worker_dead = true;
            }
        }
    });
    if worker_dead {
        if let Some(c) = CAP.take() {
            FINISHING.with_borrow_mut(|v| v.push(c.io));
        }
        ACTIVE.store(false, Release);
    }
}

fn stop(vm: &mut Vm) {
    if !recording() {
        return;
    }
    EVENTS.with_borrow_mut(|v| {
        v.push((
            "markers",
            json!({"kind":"round_end","label":"Round end","vis":"public"}),
        ))
    });
    sample(vm, true);
    let c = CAP.take().unwrap();
    EVENTS.take();
    INPUTS.take();
    CHAT_DEDUP.with_borrow_mut(|s| s.clear());
    ORIGINS.with_borrow_mut(|m| m.clear());
    drop(c.tx);
    drop(c.terminal);
    FINISHING.with_borrow_mut(|v| v.push(c.io));
    ACTIVE.store(false, Release);
}

pub fn finish(vm: &mut Vm) -> Result<()> {
    tick(vm);
    stop(vm);
    let workers = FINISHING.take();
    let deterministic = DETERMINISTIC.swap(false, AcqRel);
    let mut deferred = SEALED_UNTIL_ROUND_END.take();
    for io in workers {
        deferred.extend(finalize_worker(io)?);
    }
    let published_deferred = !deferred.is_empty();
    if published_deferred {
        publish_pending_tracks(deferred)?;
    }
    if deterministic || published_deferred {
        if let Some(cfg) = current_config() {
            prune(&cfg);
        }
    }
    Ok(())
}

fn prune(cfg: &Config) {
    if cfg.max_disk_mib == 0 && cfg.max_rounds == 0 {
        return;
    }
    let mut files = vec![];
    // Include active `.pending/*.partial` bytes in quota accounting so old archives &
    // recovered files are evicted while a long round is recording (never deleting `.partial`).
    let (_, pending_bytes) = dir_files_stats(&cfg.dir.join(".pending"), ".partial");
    let mut total = pending_bytes;
    let mut stems = std::collections::BTreeSet::new();

    let mut collect_dir = |dir: &Path, is_recovered: bool| {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if !matches!(
                p.extension().and_then(|s| s.to_str()),
                Some("dmrec" | "dmreplay")
            ) {
                continue;
            }
            let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let base = stem
                .strip_suffix(".recovered")
                .unwrap_or(stem)
                .strip_suffix(".admin")
                .unwrap_or(stem.strip_suffix(".recovered").unwrap_or(stem));
            let Some((id, utc)) = base.split_once('-') else {
                continue;
            };
            if id.parse::<u64>().is_err()
                || utc.len() != 19
                || !utc.bytes().enumerate().all(|(n, c)| match n {
                    8 => c == b'T',
                    18 => c == b'Z',
                    _ => c.is_ascii_digit(),
                })
            {
                continue;
            }
            if let Ok(m) = e.metadata() {
                if m.is_file() {
                    total = total.saturating_add(m.len());
                    stems.insert(base.to_owned());
                    // Evict older recovered files ahead of newer finals when timestamps tie.
                    files.push((m.modified().ok(), !is_recovered, base.to_owned(), p, m.len()));
                }
            }
        }
    };

    collect_dir(&cfg.dir, false);
    let rec_dir = cfg.dir.join(".recovered");
    if rec_dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        collect_dir(&rec_dir, true);
    }

    files.sort();
    let max_bytes = if cfg.max_disk_mib == 0 {
        u64::MAX
    } else {
        cfg.max_disk_mib.saturating_mul(1 << 20)
    };
    let max_rounds = if cfg.max_rounds == 0 {
        usize::MAX
    } else {
        cfg.max_rounds as usize
    };
    for (_, _, base, p, size) in files {
        if total <= max_bytes && stems.len() <= max_rounds {
            break;
        }
        if fs::remove_file(&p).is_ok() {
            total = total.saturating_sub(size);
            if !cfg.dir.join(format!("{base}.dmrec")).exists()
                && !cfg.dir.join(format!("{base}.admin.dmrec")).exists()
                && !cfg.dir.join(format!("{base}.dmreplay")).exists()
                && !rec_dir.join(format!("{base}.recovered.dmrec")).exists()
                && !rec_dir.join(format!("{base}.admin.recovered.dmrec")).exists()
            {
                stems.remove(&base);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_CONFIG_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn decodes_browseroutput_and_statbrowser_and_filters_admin_chat() {
        assert!(!is_admin_only_chat(Some("say"), "Alice says, \"Hi\""));
        assert!(is_admin_only_chat(Some("adminchat"), "Secret"));
        assert!(is_admin_only_chat(None, "<span class=\"adminsay\">Mod</span>"));
        assert!(is_raw_tgui_ipc_payload("%7b%22type%22%3a%22update_stat%22%7d"));

        let raw_stat = "%7b%22type%22%3a%22update_stat%22%2c%22payload%22%3a%7b%22global_data%22%3a%5b%22Map%3a+MetaStation%22%2c%22Round+Time%3a+02%3a19%22%5d%7d%7d";
        let decoded = percent_decode_form(raw_stat);
        let parsed: Json = serde_json::from_str(&decoded).unwrap();
        let mut lines = Vec::new();
        append_statbrowser_entries(parsed["payload"]["global_data"].as_array().unwrap(), &mut lines);
        assert_eq!(
            lines,
            vec![json!(["Map:", "MetaStation"]), json!(["Round Time:", "02:19"])]
        );
    }

    #[test]
    fn prune_evicts_recovered_and_accounts_for_active_pending() {
        let dir = std::env::temp_dir().join(format!(
            "dmrun_replay_prune_test_{}_{}",
            std::process::id(),
            now()
        ));
        let rec_dir = dir.join(".recovered");
        let pend_dir = dir.join(".pending");
        fs::create_dir_all(&rec_dir).unwrap();
        fs::create_dir_all(&pend_dir).unwrap();

        // Active partial = 600 KiB, recovered = 600 KiB, regular = 600 KiB -> total 1.8 MiB vs 1 MiB quota.
        let blob = vec![0u8; 600 * 1024];
        let partial = pend_dir.join("1700000003000-20261218T000003000Z.dmrec.partial");
        let rec_old = rec_dir.join("1700000001000-20261217T000001000Z.recovered.dmrec");
        let reg_mid = dir.join("1700000002000-20261217T000002000Z.dmrec");
        fs::write(&rec_old, &blob).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&reg_mid, &blob).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&partial, &blob).unwrap();

        let cfg = Config {
            dir: dir.clone(),
            max_disk_mib: 1, // 1024 KiB -> must evict both rec_old and reg_mid, never partial
            max_rounds: 50,
            ..Config::default()
        };
        prune(&cfg);

        assert!(!rec_old.exists(), "oldest recovered archive should be pruned");
        assert!(!reg_mid.exists(), "regular archive should be pruned when active pending + archive exceeds quota");
        assert!(partial.exists(), "active pending partial must never be deleted by prune");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_and_delete_include_recovered_archives() {
        let _cfg_guard = TEST_CONFIG_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!(
            "dmrun_replay_list_rec_test_{}_{}",
            std::process::id(),
            now()
        ));
        let rec_dir = dir.join(".recovered");
        fs::create_dir_all(&rec_dir).unwrap();

        let write_archive = |path: &Path| {
            let f = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(true)
                .open(path)
                .unwrap();
            let mut w = ReplayArchiveWriter::new(
                f,
                FLAG_FULL_WORLD,
                json!({
                    "round_id": "test",
                    "world_name": "TestWorld",
                    "map_name": "TestMap",
                    "max_x": 32, "max_y": 32, "max_z": 1,
                    "icon_size": 32, "tick_lag": 0.5, "record_hz": 2,
                    "started_unix_ms": 1700000000000u64,
                }),
            )
            .unwrap();
            w.write_segment_raw_json(
                true,
                true,
                0,
                0,
                0.0,
                0.0,
                &[],
                &[],
                br#"{"keyframe":true,"world_time_start":0,"ticks":[{"tick":0,"wt":0,"chunks":[{"z":1,"cx":0,"cy":0,"base":true,"rows":[[1,1,1,1,"f",{}]]}]}]}"#,
            )
            .unwrap();
            w.finish(1700000010000).unwrap();
        };

        let regular = dir.join("1700000002000-20261217T000002000Z.dmrec");
        let recovered = rec_dir.join("1700000001000-20261217T000001000Z.recovered.dmrec");
        write_archive(&regular);
        write_archive(&recovered);

        let prev = CONFIG_STATE.write().unwrap().replace(Config {
            dir: dir.clone(),
            publish_after_round_end: true,
            ..Config::default()
        });
        let admin_list = list_archives(true);
        let pub_list = list_archives(false);
        assert_eq!(admin_list.len(), 2);
        assert_eq!(pub_list.len(), 1);
        let rec_entry = admin_list.iter().find(|v| v["recovered"] == true).unwrap();
        assert_eq!(rec_entry["id"], "1700000001000-20261217T000001000Z.recovered");
        assert_eq!(rec_entry["published"], false);

        assert!(delete_archive("1700000001000-20261217T000001000Z.recovered").unwrap());
        assert!(!recovered.exists());
        assert_eq!(list_archives(true).len(), 1);

        *CONFIG_STATE.write().unwrap() = prev;
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn worker_publishes_and_prunes_off_tick_before_drain() {
        let _cfg_guard = TEST_CONFIG_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let old_archive = dir.path().join("1700000001000-20261217T000001000Z.dmrec");
        fs::write(&old_archive, b"old-archive-placeholder").unwrap();

        let prev = CONFIG_STATE.write().unwrap().replace(Config {
            enabled: true,
            mode: "visual".into(),
            dir: dir.path().to_path_buf(),
            record_hz: 2,
            max_rounds: 1,
            max_disk_mib: 50,
            ..Config::default()
        });

        let ctx = Box::leak(Box::new(dm::Context::default()));
        let tree = Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins()));
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.boot(&[]).unwrap();

        begin(&mut vm).unwrap();
        assert!(recording());
        stop(&mut vm);
        assert!(!recording());

        // Wait for the background worker to finish WITHOUT calling drain_finished_workers()
        // or finish() on the main tick thread.
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let done = FINISHING.with_borrow(|w| w.len() == 1 && w[0].is_finished());
            if done {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            FINISHING.with_borrow(|w| w.len() == 1 && w[0].is_finished()),
            "visual replay worker did not finish in time"
        );

        // Before drain_finished_workers() runs on the tick thread, the new archive must
        // already be renamed into place and the old archive pruned by the worker thread.
        let dmrecs: Vec<PathBuf> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("dmrec"))
            .collect();
        assert_eq!(dmrecs.len(), 1, "expected 1 published dmrec after worker prune, got {dmrecs:?}");
        assert!(!old_archive.exists(), "old archive should have been pruned on worker thread");
        let pending_entries: Vec<PathBuf> = fs::read_dir(dir.path().join(".pending"))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        assert!(pending_entries.is_empty(), "no partial or lock files should remain: {pending_entries:?}");

        // Tick-side drain simply reaps the finished JoinHandle with zero blocking FS work.
        drain_finished_workers();
        assert!(FINISHING.with_borrow(|w| w.is_empty()));

        // finish() also waits cleanly for an active recording to finalize end-to-end.
        begin(&mut vm).unwrap();
        finish(&mut vm).unwrap();
        assert!(!recording());
        assert!(FINISHING.with_borrow(|w| w.is_empty()));
        let dmrecs_after: Vec<PathBuf> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("dmrec"))
            .collect();
        assert_eq!(dmrecs_after.len(), 1);

        *CONFIG_STATE.write().unwrap() = prev;
    }

    #[test]
    fn mark_replay_dirty_bumps_turf_chunk_rev_for_nullspace_vis_contents_lighting() {
        let _cfg_guard = TEST_CONFIG_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("vis_lighting.dme");
        let src = r#"
/world
	maxx = 20
	maxy = 20
	maxz = 1
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/atom/movable/lighting_object
	icon = 'lighting_object.dmi'
	icon_state = "lighting"
/atom/movable/nested_light
	icon = 'lighting_object.dmi'
	icon_state = "inner"
"#;
        fs::write(&dme, src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let prev = CONFIG_STATE.write().unwrap().replace(Config {
            enabled: true,
            mode: "visual".into(),
            dir: dir.path().join("replays"),
            record_hz: 2,
            ..Config::default()
        });

        begin(&mut vm).unwrap();
        assert!(recording());

        let turf_id = *vm.grid.get(&(3, 4, 1)).expect("turf at (3,4,1)");
        let light_ty = vm.tree.find("/atom/movable/lighting_object").unwrap().index();
        let light_id = vm
            .create(light_ty, vec![], Value::Null)
            .unwrap();
        assert_eq!(vm.coords(light_id), None, "lighting_object must stay in nullspace");
        assert!(vm.vis_link_at(turf_id, &Value::Ref(light_id), None));

        // Direct nullspace atom in turf.vis_contents: mutating icon_state and color must bump turf chunk_rev.
        let rev0 = vm.grid.chunk_rev(1, 0, 0);
        vm.set_var(&Value::Ref(light_id), "icon_state", Value::str("transparent"))
            .unwrap();
        let rev1 = vm.grid.chunk_rev(1, 0, 0);
        assert!(
            rev1 > rev0,
            "mutating icon_state on nullspace vis_contents lighting_object must bump chunk_rev ({rev0} -> {rev1})"
        );

        vm.set_var(&Value::Ref(light_id), "color", Value::str("#ffaa55"))
            .unwrap();
        let rev2 = vm.grid.chunk_rev(1, 0, 0);
        assert!(
            rev2 > rev1,
            "mutating color on nullspace vis_contents lighting_object must bump chunk_rev ({rev1} -> {rev2})"
        );

        // Nested nullspace -> nullspace -> turf vis_contents + cycle safety.
        let nested_ty = vm.tree.find("/atom/movable/nested_light").unwrap().index();
        let nested_id = vm
            .create(nested_ty, vec![], Value::Null)
            .unwrap();
        assert!(vm.vis_link_at(light_id, &Value::Ref(nested_id), None));
        assert!(vm.vis_link_at(nested_id, &Value::Ref(light_id), None));

        let rev3 = vm.grid.chunk_rev(1, 0, 0);
        vm.set_var(&Value::Ref(nested_id), "color", Value::str("#33ccff"))
            .unwrap();
        let rev4 = vm.grid.chunk_rev(1, 0, 0);
        assert!(
            rev4 > rev3,
            "mutating color on nested cyclic vis_contents atom must terminate and bump chunk_rev ({rev3} -> {rev4})"
        );

        finish(&mut vm).unwrap();
        *CONFIG_STATE.write().unwrap() = prev;
    }

    #[test]
    fn collect_replay_z_levels_and_archive_roundtrip() {
        let _cfg_guard = TEST_CONFIG_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("zlevels_test.dme");
        let src = r#"
/datum/space_level
	var/name = ""
	var/z_value = 1
	var/list/traits = list()
/datum/controller/subsystem/mapping
	var/initialized = 1
	var/list/z_list = list()
	var/list/z_trait_levels = list()
var/global/datum/controller/subsystem/mapping/SSmapping
/area/space
	name = "Space"
/area/centcom
	name = "CentCom"
/area/command/bridge
	name = "Bridge"
/area/ruin/space/derelict
	name = "Derelict Outpost"
/turf/open/space
	icon = 't.dmi'
	icon_state = "space"
/turf/open/floor
	icon = 't.dmi'
	icon_state = "floor"
/world
	maxx = 16
	maxy = 16
	maxz = 2
	area = /area/space
	turf = /turf/open/space
/world/New()
	..()
	SSmapping = new
	var/datum/space_level/z1 = new
	z1.name = "CentCom"
	z1.z_value = 1
	z1.traits = list("Centcom" = 1)
	var/datum/space_level/z2 = new
	z2.name = "MetaStation"
	z2.z_value = 2
	z2.traits = list("Station" = 1)
	SSmapping.z_list = list(z1, z2)
	SSmapping.z_trait_levels = list("Station" = list(2))
	var/area/centcom/A1 = new
	var/area/command/bridge/B = new
	var/area/ruin/space/derelict/R = new
	for(var/x in 2 to 5)
		for(var/y in 2 to 5)
			var/turf/T = locate(x, y, 1)
			A1.contents += T
	for(var/x in 4 to 9)
		for(var/y in 5 to 8)
			var/turf/T = locate(x, y, 2)
			B.contents += T
	for(var/x in 11 to 13)
		for(var/y in 11 to 12)
			var/turf/T = locate(x, y, 2)
			R.contents += T
"#;
        fs::write(&dme, src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let active: HashSet<i32> = [2].into_iter().collect();
        let collected = collect_replay_z_levels(&vm, Some(&active));
        assert_eq!(collected.len(), 2);
        assert_eq!(collected[0].z, 1);
        assert_eq!(collected[0].name, "CentCom");
        assert!(!collected[0].is_station);
        assert_eq!(collected[0].recorded, Some(false));
        assert_eq!(collected[0].areas.len(), 1);
        assert_eq!(collected[0].areas[0].name, "CentCom");
        assert_eq!(collected[0].areas[0].tiles, 16);

        assert_eq!(collected[1].z, 2);
        assert_eq!(collected[1].name, "MetaStation");
        assert!(collected[1].is_station);
        assert_eq!(collected[1].recorded, Some(true));
        assert_eq!(collected[1].areas.len(), 2);
        // Ruins sort ahead of non-ruin areas.
        assert_eq!(collected[1].areas[0].name, "Derelict Outpost");
        assert!(collected[1].areas[0].is_ruin);
        assert_eq!(collected[1].areas[0].tiles, 6);
        assert_eq!(collected[1].areas[1].name, "Bridge");
        assert!(!collected[1].areas[1].is_ruin);
        assert_eq!(collected[1].areas[1].tiles, 24);
        assert_eq!(
            (
                collected[1].areas[1].min_x,
                collected[1].areas[1].min_y,
                collected[1].areas[1].max_x,
                collected[1].areas[1].max_y
            ),
            (4, 5, 9, 8)
        );

        let replay_dir = dir.path().join("replays");
        let prev = CONFIG_STATE.write().unwrap().replace(Config {
            enabled: true,
            mode: "visual".into(),
            dir: replay_dir.clone(),
            record_hz: 2,
            ..Config::default()
        });

        begin(&mut vm).unwrap();
        finish(&mut vm).unwrap();

        let archive_path = fs::read_dir(&replay_dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().and_then(|s| s.to_str()) == Some("dmrec"))
            .expect("expected recorded .dmrec file");
        let mut reader = ReplayArchiveReader::new(File::open(&archive_path).unwrap()).unwrap();
        reader.verify().unwrap();
        let hdr_levels = z_levels_from_json(&reader.header["z_levels"]);
        let idx_levels = z_levels_from_json(&reader.index["z_levels"]);
        assert_eq!(hdr_levels.len(), 2);
        assert_eq!(idx_levels.len(), 2);
        assert_eq!(idx_levels[1].name, "MetaStation");
        assert!(idx_levels[1].is_station);
        assert_eq!(idx_levels[1].recorded, Some(true));
        assert_eq!(idx_levels[1].areas.len(), 2);

        *CONFIG_STATE.write().unwrap() = prev;
    }

    #[test]
    fn replay_rows_filter_hidden_underfloor_invisibility_and_track_player_chunks() {
        let _guard = TEST_CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("invis_replay.dme");
        let src = r#"
/world
	maxx = 40
	maxy = 20
	maxz = 1
/obj/normal_box
	name = "crate"
	icon = 't.dmi'
	icon_state = "crate"
	invisibility = 0
/obj/lighting_ov
	name = "lighting"
	icon = 't.dmi'
	icon_state = "light"
	invisibility = 20
/mob/ghost_obs
	name = "ghost"
	icon = 't.dmi'
	icon_state = "ghost"
	invisibility = 60
/obj/admin_hidden
	name = "admin_marker"
	icon = 't.dmi'
	icon_state = "marker"
	invisibility = 61
/obj/underfloor_pipe
	name = "power cable"
	icon = 't.dmi'
	icon_state = "cable"
	invisibility = 100
	alpha = 128
/obj/abstract_ctrl
	name = "ctrl"
	icon = 't.dmi'
	icon_state = "ctrl"
	invisibility = 101
/mob/player_hero
	name = "Hero"
	icon = 't.dmi'
	icon_state = "hero"
	key = "hero"
/world/New()
	..()
	new /obj/normal_box(locate(4, 4, 1))
	new /obj/lighting_ov(locate(4, 4, 1))
	new /mob/ghost_obs(locate(4, 4, 1))
	new /obj/admin_hidden(locate(4, 4, 1))
	new /obj/underfloor_pipe(locate(4, 4, 1))
	new /obj/abstract_ctrl(locate(4, 4, 1))
	new /mob/player_hero(locate(15, 4, 1))
"#;
        fs::write(&dme, src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let rows = crate::world::view::replay_rows(&mut vm, 1, 0, 0, false);
        let names: Vec<String> = rows
            .iter()
            .filter_map(|r| serde_json::from_str::<Json>(r).ok())
            .filter_map(|v| v.get(4).and_then(Json::as_str).map(str::to_owned))
            .collect();
        assert!(names.iter().any(|n| n == "crate"), "normal obj must be captured: {names:?}");
        assert!(names.iter().any(|n| n == "lighting"), "INVISIBILITY_LIGHTING (20) must be captured: {names:?}");
        assert!(names.iter().any(|n| n == "ghost"), "INVISIBILITY_OBSERVER (60) must be captured: {names:?}");
        assert!(names.iter().any(|n| n == "Hero"), "player mob must be captured: {names:?}");
        assert!(!names.iter().any(|n| n == "admin_marker"), "INVISIBILITY_ADMIN (61) must be skipped: {names:?}");
        assert!(!names.iter().any(|n| n == "power cable"), "INVISIBILITY_MAXIMUM (100) pipe/cable must be skipped: {names:?}");
        assert!(!names.iter().any(|n| n == "ctrl"), "INVISIBILITY_ABSTRACT (101) must be skipped: {names:?}");

        // Exposing the pipe (invisibility 100 -> 0) makes it appear on the next replay capture.
        let pipe_id = vm.world_by_kind[Kind::Obj as usize]
            .iter()
            .find(|&id| vm.obj(id).is_some_and(|o| vm.type_path(o.ty) == "/obj/underfloor_pipe"))
            .expect("pipe obj");
        vm.gc_assign_own_sym(pipe_id, sym::INVISIBILITY, Value::Num(0.0));
        let rows_after = crate::world::view::replay_rows(&mut vm, 1, 0, 0, false);
        let names_after: Vec<String> = rows_after
            .iter()
            .filter_map(|r| serde_json::from_str::<Json>(r).ok())
            .filter_map(|v| v.get(4).and_then(Json::as_str).map(str::to_owned))
            .collect();
        assert!(names_after.iter().any(|n| n == "power cable"), "exposed pipe (invisibility=0) must be captured: {names_after:?}");
    }

    #[test]
    fn canonical_gameplay_verb_allowlist_blocks_chat_and_admin() {
        // Allowed discrete gameplay verbs & TG KeyDown hotkeys
        assert_eq!(canonical_gameplay_verb("drop", None), Some("drop"));
        assert_eq!(canonical_gameplay_verb("Drop-Item", None), Some("drop"));
        assert_eq!(canonical_gameplay_verb("swap_hand", None), Some("swap_hand"));
        assert_eq!(canonical_gameplay_verb("Swap-Hands", None), Some("swap_hand"));
        assert_eq!(canonical_gameplay_verb("throw_mode", None), Some("throw"));
        assert_eq!(canonical_gameplay_verb("toggle-combat", None), Some("toggle_combat"));
        assert_eq!(canonical_gameplay_verb("wield", None), Some("wield"));
        assert_eq!(canonical_gameplay_verb("activate_held_object", None), Some("wield"));
        assert_eq!(canonical_gameplay_verb("resist", None), Some("resist"));
        assert_eq!(canonical_gameplay_verb("KeyDown", Some("\"Q\"")), Some("drop"));
        assert_eq!(canonical_gameplay_verb("KeyDown", Some("\"X\"")), Some("swap_hand"));
        assert_eq!(canonical_gameplay_verb("KeyDown", Some("\"R\"")), Some("throw"));
        assert_eq!(canonical_gameplay_verb("KeyDown", Some("\"Z\"")), Some("wield"));
        assert_eq!(canonical_gameplay_verb("KeyDown", Some("\"4\"")), Some("toggle_combat"));
        assert_eq!(canonical_gameplay_verb("KeyDown", Some("\"1\"")), Some("toggle_combat"));
        assert_eq!(canonical_gameplay_verb("KeyDown", Some("\"B\"")), Some("resist"));

        // Strictly blocked chat, admin, movement, and unknown commands (ZERO PII)
        for blocked in [
            ("say", Some("hello secret")),
            ("whisper", Some("secret password")),
            ("me", Some("emotes")),
            ("ooc", Some("private ooc")),
            ("looc", Some("local ooc")),
            ("asay", Some("admin chat")),
            ("msay", Some("mentor chat")),
            ("ahelp", Some("help me")),
            ("adminpm", Some("secret")),
            ("ban", Some("player")),
            ("login", Some("hunter2")),
            ("KeyUp", Some("\"Q\"")),
            ("KeyDown", Some("\"W\"")),
            ("KeyDown", Some("\"T\"")),
            ("KeyDown", Some("\"F8\"")),
        ] {
            assert_eq!(
                canonical_gameplay_verb(blocked.0, blocked.1),
                None,
                "command {:?} must never be recorded in anonymous inputs",
                blocked
            );
        }
    }

    #[test]
    fn input_telemetry_opt_in_default_off_and_anonymous_roundtrip() {
        let _guard = TEST_CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("inputs_replay.dme");
        let src = r#"
/world
	maxx = 20
	maxy = 20
	maxz = 1
	mob = /mob/player_hero
/obj/wrench
	name = "wrench"
	icon = 't.dmi'
	icon_state = "wrench"
/obj/supply_crate
	name = "supply crate"
	icon = 't.dmi'
	icon_state = "crate_closed"
/obj/hud_spell
	name = "Fireball Spell"
	icon = 't.dmi'
	icon_state = "fireball"
	screen_loc = "NORTH-1,WEST+1"
/datum/tgui_mock
	var/interface = "CargoConsole"
/mob/player_hero
	name = "Jane Engineer"
	icon = 't.dmi'
	icon_state = "hero"
	verb/drop()
		return
	verb/swap_hand()
		return
	verb/resist()
		return
	verb/say(msg as text)
		return
	verb/ooc(msg as text)
		return
	verb/ahelp(msg as text)
		return
/client
	var/datum/tgui_mock/mock_ui
	verb/KeyDown(k as text)
		return
	Topic(href, href_list, hsrc)
		return
/mob/player_hero/Login()
	..()
	loc = locate(5, 5, 1)
/world/New()
	..()
	new /obj/wrench(locate(6, 5, 1))
	new /obj/supply_crate(locate(5, 6, 1))
"#;
        fs::write(&dme, src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let (tx, _rx) = mpsc::channel();
        let client = vm.connect(
            &crate::net::Login {
                key: "SecretPlayerCkey42".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "203.0.113.77".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_channel(tx),
        );
        let mob = vm.client_mob(client).expect("mob");
        let wrench = vm.world_by_kind[Kind::Obj as usize]
            .iter()
            .find(|&id| vm.obj(id).is_some_and(|o| vm.type_path(o.ty) == "/obj/wrench"))
            .expect("wrench");
        let crate_obj = vm.world_by_kind[Kind::Obj as usize]
            .iter()
            .find(|&id| vm.obj(id).is_some_and(|o| vm.type_path(o.ty) == "/obj/supply_crate"))
            .expect("crate");
        let hud_ty = vm.tree.find("/obj/hud_spell").unwrap().index();
        let hud_spell = vm.create(hud_ty, vec![], Value::Null).unwrap();
        vm.set_var(
            &Value::Ref(client),
            "screen",
            Value::list(vec![Value::Ref(hud_spell)]),
        )
        .unwrap();
        let ui_ty = vm.tree.find("/datum/tgui_mock").unwrap().index();
        let ui_id = vm.create(ui_ty, vec![], Value::Null).unwrap();
        vm.set_var(&Value::Ref(client), "mock_ui", Value::Ref(ui_id))
            .unwrap();
        vm.tick();

        let prev_cfg = CONFIG_STATE.read().unwrap().clone();
        let prev_env = std::env::var_os("DMRUN_REPLAY_INPUTS");

        // 1. Default OFF (env unset): zero `"include_inputs"` in header and zero `"inputs"` in ticks.
        std::env::remove_var("DMRUN_REPLAY_INPUTS");
        let dir_off = dir.path().join("replays_off");
        let cfg_off = configure(
            Config {
                enabled: true,
                mode: "visual".into(),
                dir: dir_off.clone(),
                record_hz: 2,
                ..Config::default()
            },
            &[],
            dir.path(),
        )
        .unwrap();
        assert!(!cfg_off.include_inputs);
        assert!(!include_inputs_enabled());
        begin(&mut vm).unwrap();
        assert!(!capturing_inputs());
        vm.time = 5.0;
        vm.tick_count = 1;
        vm.handle_input(client, &json!({"t": "click", "id": wrench.0, "button": "left"}).to_string());
        vm.handle_input(client, &json!({"t": "command", "text": "drop"}).to_string());
        tick(&mut vm);
        finish(&mut vm).unwrap();

        let off_archive = fs::read_dir(&dir_off)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().and_then(|s| s.to_str()) == Some("dmrec"))
            .expect("off archive");
        let mut off_reader = ReplayArchiveReader::new(File::open(&off_archive).unwrap()).unwrap();
        off_reader.verify().unwrap();
        assert!(off_reader.header.get("include_inputs").is_none());
        let seg_count = off_reader.index["segments"].as_array().unwrap().len();
        for sid in 0..seg_count {
            let body = off_reader.read_segment(sid as u32).unwrap();
            for t in body["ticks"].as_array().unwrap() {
                assert!(t.get("inputs").is_none(), "inputs must not be written when opt-in is OFF");
            }
        }

        // 2. Opt-in ON via `DMRUN_REPLAY_INPUTS=1`: captures exact anonymous click/drag/tgui/verb inputs.
        std::env::set_var("DMRUN_REPLAY_INPUTS", "1");
        let dir_on = dir.path().join("replays_on");
        let cfg_on = configure(
            Config {
                enabled: true,
                mode: "visual".into(),
                dir: dir_on.clone(),
                record_hz: 2,
                ..Config::default()
            },
            &[],
            dir.path(),
        )
        .unwrap();
        assert!(cfg_on.include_inputs);
        assert!(include_inputs_enabled());
        begin(&mut vm).unwrap();
        assert!(capturing_inputs());

        vm.time = 12.0;
        vm.tick_count = 2;
        // World clicks (left, right, shift, ctrl, alt)
        vm.handle_input(client, &json!({"t": "click", "id": wrench.0, "button": "left"}).to_string());
        vm.handle_input(client, &json!({"t": "click", "id": crate_obj.0, "button": "right"}).to_string());
        vm.handle_input(client, &json!({"t": "click", "id": crate_obj.0, "button": "left", "shift": true}).to_string());
        vm.handle_input(client, &json!({"t": "click", "id": crate_obj.0, "button": "left", "ctrl": true}).to_string());
        vm.handle_input(client, &json!({"t": "click", "id": crate_obj.0, "button": "left", "alt": true}).to_string());
        // HUD click
        vm.handle_input(client, &json!({"t": "click", "id": hud_spell.0, "button": "left"}).to_string());
        // Drag-drop (self -> crate)
        vm.handle_input(client, &json!({"t": "mouse_down", "id": mob.0, "button": "left"}).to_string());
        vm.handle_input(client, &json!({"t": "mouse_drop", "id": crate_obj.0, "button": "left"}).to_string());
        // TGUI gameplay act (with secret payload that MUST NOT be dumped) + filtered lifecycle/chat/admin topics
        let ui_ref = format!("[0x{:x}]", ui_id.0);
        vm.handle_input(
            client,
            &json!({"t": "topic", "href": format!("?tgui=1&src={ui_ref}&window_id=tgui-window-1&type=act/order&payload=%7B%22secret%22%3A%22do_not_log%22%7D")}).to_string(),
        );
        vm.handle_input(
            client,
            &json!({"t": "topic", "href": "?tgui=1&window_id=tgui-window-1&type=ready"}).to_string(),
        );
        vm.handle_input(
            client,
            &json!({"t": "topic", "href": "?tgui=1&window_id=tgui_say&type=act/submit&payload=%7B%22text%22%3A%22private_chat%22%7D"}).to_string(),
        );
        vm.handle_input(
            client,
            &json!({"t": "topic", "href": "?tgui=1&window_id=admin_panel&type=act/ban"}).to_string(),
        );
        // Discrete gameplay verbs + hotkeys AND forbidden chat/admin/movement commands
        vm.handle_input(client, &json!({"t": "command", "text": "drop"}).to_string());
        vm.handle_input(client, &json!({"t": "cmd", "verb": "swap_hand"}).to_string());
        vm.handle_input(client, &json!({"t": "command", "text": "KeyDown \"R\""}).to_string());
        vm.handle_input(client, &json!({"t": "command", "text": "KeyDown \"Z\""}).to_string());
        vm.handle_input(client, &json!({"t": "command", "text": "KeyDown \"4\""}).to_string());
        vm.handle_input(client, &json!({"t": "command", "text": "resist"}).to_string());
        vm.handle_input(client, &json!({"t": "command", "text": "say super secret chat password"}).to_string());
        vm.handle_input(client, &json!({"t": "command", "text": "ooc private ooc leak"}).to_string());
        vm.handle_input(client, &json!({"t": "command", "text": "ahelp admin leak"}).to_string());
        vm.handle_input(client, &json!({"t": "command", "text": "KeyDown \"W\""}).to_string());
        vm.handle_input(client, &json!({"t": "command", "text": "KeyDown \"F8\""}).to_string());

        tick(&mut vm);
        finish(&mut vm).unwrap();

        let on_archive = fs::read_dir(&dir_on)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().and_then(|s| s.to_str()) == Some("dmrec"))
            .expect("on archive");
        let mut on_reader = ReplayArchiveReader::new(File::open(&on_archive).unwrap()).unwrap();
        on_reader.verify().unwrap();
        assert_eq!(on_reader.flags & !7, 0, "must never set unknown DMRREC1 flag bits");
        assert_eq!(on_reader.header["include_inputs"], true);

        let mut all_inputs: Vec<Json> = Vec::new();
        let on_segs = on_reader.index["segments"].as_array().unwrap().len();
        for sid in 0..on_segs {
            let body = on_reader.read_segment(sid as u32).unwrap();
            for t in body["ticks"].as_array().unwrap() {
                if let Some(arr) = t.get("inputs").and_then(Json::as_array) {
                    all_inputs.extend(arr.iter().cloned());
                }
            }
        }

        // Verify all expected anonymous events were captured with exact schema
        assert!(all_inputs.iter().any(|e| e["kind"] == "click" && e["mob_id"] == mob.0 && e["target_id"] == wrench.0 && e["button"] == "left" && e["is_hud"] == false && e["target_name"] == "wrench"));
        assert!(all_inputs.iter().any(|e| e["kind"] == "click" && e["target_id"] == crate_obj.0 && e["button"] == "right" && e["target_name"] == "supply crate"));
        assert!(all_inputs.iter().any(|e| e["kind"] == "click" && e["target_id"] == crate_obj.0 && e["shift"] == true));
        assert!(all_inputs.iter().any(|e| e["kind"] == "click" && e["target_id"] == crate_obj.0 && e["ctrl"] == true));
        assert!(all_inputs.iter().any(|e| e["kind"] == "click" && e["target_id"] == crate_obj.0 && e["alt"] == true));
        assert!(all_inputs.iter().any(|e| e["kind"] == "click" && e["target_id"] == hud_spell.0 && e["is_hud"] == true && e["hud_name"] == "Fireball Spell"));
        assert!(all_inputs.iter().any(|e| e["kind"] == "drag" && e["mob_id"] == mob.0 && e["from_id"] == mob.0 && e["to_id"] == crate_obj.0));
        assert!(
            all_inputs.iter().any(|e| e["kind"] == "tgui"
                && e["mob_id"] == mob.0
                && e["window_id"] == "tgui-window-1"
                && e["interface"] == "CargoConsole"
                && e["action"] == "order"),
            "missing expected tgui event in {all_inputs:?}"
        );
        for expected_verb in ["drop", "swap_hand", "throw", "wield", "toggle_combat", "resist"] {
            assert!(
                all_inputs.iter().any(|e| e["kind"] == "verb" && e["mob_id"] == mob.0 && e["verb"] == expected_verb),
                "missing expected verb '{expected_verb}' in {all_inputs:?}"
            );
        }
        assert_eq!(all_inputs.len(), 14, "expected exactly 14 clean gameplay inputs (6 clicks + 1 drag + 1 tgui + 6 verbs), got {all_inputs:?}");

        // ZERO PII / ZERO private command or payload leakage check
        let serialized_inputs = serde_json::to_string(&all_inputs).unwrap();
        for forbidden in [
            "SecretPlayerCkey42",
            "203.0.113.77",
            "do_not_log",
            "private_chat",
            "tgui_say",
            "admin_panel",
            "super secret",
            "ooc",
            "ahelp",
            "ready",
            "F8",
        ] {
            assert!(
                !serialized_inputs.contains(forbidden),
                "forbidden/PII token '{forbidden}' leaked into recorded inputs: {serialized_inputs}"
            );
        }

        // Restore global env & config cleanly
        match prev_env {
            Some(v) => std::env::set_var("DMRUN_REPLAY_INPUTS", v),
            None => std::env::remove_var("DMRUN_REPLAY_INPUTS"),
        }
        INCLUDE_INPUTS.store(false, Release);
        *CONFIG_STATE.write().unwrap() = prev_cfg;
    }

    #[test]
    fn browseroutput_double_encoded_tg_chat_messages_are_captured_with_categories() {
        let _guard = TEST_CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev_cfg = CONFIG_STATE.read().unwrap().clone();
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("chat_replay.dme");
        fs::write(&dme, "/world\n\tmaxx = 16\n\tmaxy = 16\n\tmaxz = 1\n").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();
        vm.time = 10.0;
        vm.tick_count = 1;
        configure(
            Config {
                enabled: true,
                mode: "visual".into(),
                dir: dir.path().to_path_buf(),
                record_hz: 2,
                include_chat: true,
                include_admin_track: false,
                ..Config::default()
            },
            &[],
            dir.path(),
        )
        .unwrap();
        begin(&mut vm).unwrap();

        // 1. Exact TGStation/TianGuan13 double-encoded JSON string payload (`sequence` + `content`)
        let inner_say = json!({
            "sequence": 12,
            "content": {
                "html": "<span class='game say'><span class='name'>Captain</span> says, \"Report in!\"</span>",
                "type": "say"
            }
        })
        .to_string();
        let outer_say = json!({"type": "chat/message", "payload": inner_say}).to_string();
        record_output_directive("browseroutput:update", &outer_say, false, Some((10, 12, 2)));

        // 2. `.browser` leaf control name + radio category + URL-encoded body
        let inner_radio = json!({
            "sequence": 13,
            "content": {
                "html": "<span class='secradio'>[Security] Officer says, \"Clear!\"</span>",
                "type": "radio"
            }
        })
        .to_string();
        let outer_radio = json!({"type": "chat/message", "payload": inner_radio}).to_string();
        let encoded_radio: String = outer_radio
            .bytes()
            .map(|b| match b {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => (b as char).to_string(),
                _ => format!("%{b:02X}"),
            })
            .collect();
        record_output_directive("browseroutput.browser:update", &encoded_radio, false, None);

        // 3. Batched array inside payload + combat + admin filtering
        let inner_batch = json!([
            {"sequence": 14, "content": {"html": "<span class='danger'>Clown hits Mime!</span>", "type": "combat"}},
            {"sequence": 15, "content": {"html": "<span class='admin'>ASAY: secret</span>", "type": "asay"}},
            {"sequence": 16, "content": {"html": "<span class='ooc'>OOC: gg</span>", "type": "ooc"}}
        ])
        .to_string();
        let outer_batch = json!({"type": "chat/message", "payload": inner_batch}).to_string();
        record_output_directive("browseroutput:updateMessage", &outer_batch, false, None);

        // 4. Duplicate say from a second client with different sequence number must dedup cleanly
        let dup_say = json!({
            "type": "chat/message",
            "payload": json!({
                "sequence": 99,
                "content": {
                    "html": "<span class='game say'><span class='name'>Captain</span> says, \"Report in!\"</span>",
                    "type": "say"
                }
            }).to_string()
        })
        .to_string();
        record_output_directive("browseroutput:update", &dup_say, false, Some((10, 12, 2)));

        vm.time = 20.0;
        vm.tick_count = 2;
        tick(&mut vm);
        finish(&mut vm).unwrap();

        let archive = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().and_then(|s| s.to_str()) == Some("dmrec"))
            .expect("chat test archive");
        let mut reader = ReplayArchiveReader::new(File::open(&archive).unwrap()).unwrap();
        reader.verify().unwrap();
        let mut chats: Vec<Json> = Vec::new();
        for sid in 0..reader.index["segments"].as_array().unwrap().len() {
            let body = reader.read_segment(sid as u32).unwrap();
            for t in body["ticks"].as_array().unwrap() {
                if let Some(arr) = t.get("chat").and_then(Json::as_array) {
                    chats.extend(arr.iter().cloned());
                }
            }
        }
        assert_eq!(chats.len(), 4, "expected 4 public deduped chats, got {chats:?}");
        assert!(chats.iter().any(|c| c["cat"] == "say" && c["text"].as_str().unwrap().contains("Report in!") && c["x"] == 10 && c["y"] == 12 && c["z"] == 2));
        assert!(chats.iter().any(|c| c["cat"] == "radio" && c["text"].as_str().unwrap().contains("Clear!")));
        assert!(chats.iter().any(|c| c["cat"] == "combat" && c["text"].as_str().unwrap().contains("Clown hits Mime!")));
        assert!(chats.iter().any(|c| c["cat"] == "ooc" && c["text"].as_str().unwrap().contains("OOC: gg")));
        assert!(!chats.iter().any(|c| c["text"].as_str().unwrap().contains("ASAY")));

        *CONFIG_STATE.write().unwrap() = prev_cfg;
    }
}
