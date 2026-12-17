//! Visual full-round replay recorder (`.dmrec` / `DMRREC1`).
//!
//! The simulation owns the revision cursor. A failed `try_send` never advances
//! that cursor, so the next sample includes all unsent changes.
//! Captures dirty map chunks, mobs, public/admin chat (both plain `<<` and
//! decoded `browseroutput:update`), status panels (`statbrowser:update` and
//! legacy `Stat()`), sounds, flicks, and timeline markers.
use crate::{
    interp::{sym, Kind, Vm},
    value::Value,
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
    60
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
static DROPPED: AtomicU64 = AtomicU64::new(0);
static CURRENT_TICKS: AtomicU64 = AtomicU64::new(0);
static CURRENT_BYTES: AtomicU64 = AtomicU64::new(0);
static CURRENT_STARTED_MS: AtomicU64 = AtomicU64::new(0);
static CURRENT_CHAT_COUNT: AtomicU64 = AtomicU64::new(0);
static CURRENT_STAT_COUNT: AtomicU64 = AtomicU64::new(0);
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
    validate_config(&cfg)?;
    INCLUDE_CHAT.store(cfg.include_chat, Release);
    INCLUDE_STATPANEL.store(cfg.include_statpanel, Release);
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
    for e in fs::read_dir(&cfg.dir).into_iter().flatten().flatten() {
        if !e.file_type().is_ok_and(|k| k.is_file()) {
            continue;
        }
        let name = e.file_name();
        let Some(id) = name.to_str().and_then(|s| s.strip_suffix(".dmrec")) else {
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
        list.push(json!({
            "id": id,
            "filename": format!("{id}.dmrec"),
            "admin_track": is_admin,
            "published": cfg.publish_after_round_end && !is_admin,
            "header": r.header,
            "byte_len": r.size,
            "size_bytes": r.size,
            "duration_ms": r.index["duration_ms"],
            "total_ticks": r.index["total_ticks"],
            "markers_count": r.index["markers"].as_array().map(|a| a.len()).unwrap_or(0),
            "mobs_count": r.index["mobs"].as_array().map(|a| a.len()).unwrap_or(0),
        }));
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
    statpanels: Option<Json>,
}

struct Capture {
    name: String,
    sealed: Arc<AtomicU64>,
    queued: Arc<AtomicU64>,
    tx: SyncSender<Sample>,
    terminal: SyncSender<Sample>,
    io: Worker,
    revisions: HashMap<(i32, i32, i32), u64>,
    active_z: BTreeSet<i32>,
    scan_cursor: usize,
    dead: HashSet<u32>,
    next: f32,
    key: f32,
}

thread_local! {
    static CAP: RefCell<Option<Capture>> = const { RefCell::new(None) };
    static EVENTS: RefCell<Vec<(&'static str, Json)>> = const { RefCell::new(Vec::new()) };
    static CHAT_DEDUP: RefCell<HashSet<(bool, String)>> = RefCell::new(HashSet::new());
    static LAST_STAT_KEY: RefCell<String> = const { RefCell::new(String::new()) };
    static LATEST_STAT: RefCell<Option<Json>> = const { RefCell::new(None) };
    static PENDING_STAT: RefCell<Option<Json>> = const { RefCell::new(None) };
    static FINISHING: RefCell<Vec<Worker>> = const { RefCell::new(Vec::new()) };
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
        ) || k.contains("admin")
            || k.contains("mentor")
        {
            return true;
        }
    }
    let lower = text.to_ascii_lowercase();
    lower.contains("class=\"admin\"")
        || lower.contains("class='admin'")
        || lower.contains("class=\"adminsay\"")
        || lower.contains("class=\"mentor\"")
        || lower.contains("class=\"asay\"")
        || lower.contains("class=\"msay\"")
        || lower.contains("class=\"ahelp\"")
        || lower.contains("class=\"adminpm\"")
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
    let vis_public = public && !is_admin_only_chat(None, trimmed);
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
    if let Some((x, y, z)) = pos {
        item["x"] = x.into();
        item["y"] = y.into();
        item["z"] = z.into();
    }
    CURRENT_CHAT_COUNT.fetch_add(1, Relaxed);
    event("chat", item);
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
        if leaf == "browseroutput" && include_chat_enabled() {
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
            for item in list {
                let msg_type = item.get("type").and_then(Json::as_str);
                // Ignore non-chat browseroutput control packets (`chat/ping`, `asset/...`, etc.)
                if let Some(mt) = msg_type {
                    if !mt.eq_ignore_ascii_case("chat/message")
                        && !mt.eq_ignore_ascii_case("message")
                        && !mt.eq_ignore_ascii_case("chat")
                    {
                        continue;
                    }
                }
                let payload = item.get("payload").unwrap_or(item);
                let sub_type = payload
                    .get("type")
                    .or_else(|| payload.get("message_type"))
                    .and_then(Json::as_str);
                let text_opt = payload
                    .get("html")
                    .or_else(|| payload.get("text"))
                    .and_then(Json::as_str);
                if let Some(text) = text_opt {
                    let is_public = !is_admin_only_chat(sub_type, text);
                    record_chat(text, is_public, pos);
                }
            }
            return;
        }
        if leaf == "statbrowser" && include_statpanel_enabled() {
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
    Ok(json!({"recovered":reports,"skipped":skipped,"errors":errors}))
}

fn finalize_worker(io: Worker) -> Result<()> {
    for file in io
        .join()
        .map_err(|_| anyhow::anyhow!("visual replay worker panicked"))??
    {
        anyhow::ensure!(!file.path.try_exists()?, "archive already exists");
        fs::rename(&file.partial, &file.path)?;
        #[cfg(unix)]
        File::open(file.path.parent().unwrap())?.sync_all()?;
        eprintln!("[replay] saved {}", file.path.display());
    }
    Ok(())
}

fn drain_finished_workers() {
    let mut completed = false;
    FINISHING.with_borrow_mut(|workers| {
        let mut i = 0;
        while i < workers.len() {
            if workers[i].is_finished() {
                let io = workers.swap_remove(i);
                match finalize_worker(io) {
                    Ok(()) => completed = true,
                    Err(e) => eprintln!("[replay] finalize failed: {e:#}"),
                }
            } else {
                i += 1;
            }
        }
    });
    if completed {
        if let Some(cfg) = current_config() {
            prune(&cfg);
        }
    }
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
    let header = json!({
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
    CURRENT_TICKS.store(0, Relaxed);
    CURRENT_BYTES.store(0, Relaxed);
    CURRENT_STARTED_MS.store(started_ms, Relaxed);
    CURRENT_CHAT_COUNT.store(0, Relaxed);
    CURRENT_STAT_COUNT.store(0, Relaxed);
    LAST_STAT_KEY.with_borrow_mut(|s| s.clear());
    LATEST_STAT.set(None);
    PENDING_STAT.set(None);
    CHAT_DEDUP.with_borrow_mut(|s| s.clear());
    let io = thread::Builder::new()
        .name("dmrun-replay-io".into())
        .spawn(move || {
            let result: Result<Vec<Pending>> = (|| {
                fs::create_dir_all(&dir)?;
                let mut tracks = vec![track(&dir, &name, header.clone(), false)?];
                if include_admin {
                    tracks.push(track(&dir, &name, header, true)?);
                }
                // Retain wire rows directly as pre-serialized JSON strings so keyframes
                // never allocate a multi-gigabyte serde_json::Value DOM tree.
                let mut latest: BTreeMap<(i32, i32, i32), Vec<String>> = BTreeMap::new();
                let mut raw_buf: Vec<u8> = Vec::with_capacity(256 * 1024);
                for sample in rx.into_iter().chain(tail) {
                    pending.fetch_sub(1, Relaxed);
                    let mut changed = Vec::with_capacity(sample.chunks.len());
                    for Chunk { i, rows } in sample.chunks {
                        if sample.prune_empty && rows.is_empty() {
                            if latest.remove(&i).is_some() {
                                changed.push(i);
                            }
                        } else {
                            latest.insert(i, rows);
                            changed.push(i);
                        }
                    }
                    if sample.key {
                        changed.clear();
                        changed.extend(latest.keys().copied());
                    }
                    let mut written_bytes = 0u64;
                    let tick_u32 = u32::try_from(sample.tick).unwrap_or(u32::MAX);
                    // Keep every segment well below the 256 MiB DMRREC1 wire limit by
                    // splitting oversized keyframes/deltas into same-tick follow-up segments.
                    const MAX_SEGMENT_RAW_BYTES: usize = 128 << 20;
                    for (n, (_, writer)) in tracks.iter_mut().enumerate() {
                        let mut grouped: BTreeMap<&'static str, Vec<&Json>> = BTreeMap::new();
                        let mut track_markers: Vec<Json> = Vec::new();
                        for (k, v) in &sample.events {
                            if (v["vis"] == "admin") != (n == 1) {
                                continue;
                            }
                            if *k == "markers" {
                                track_markers.push(v.clone());
                            }
                            grouped.entry(*k).or_default().push(v);
                        }
                        let mut chunk_idx = 0usize;
                        let mut part = 0usize;
                        loop {
                            let is_first_part = part == 0;
                            let part_key = sample.key && is_first_part;
                            raw_buf.clear();
                            write!(
                                raw_buf,
                                "{{\"keyframe\":{},\"world_time_start\":{},\"ticks\":[{{\"tick\":{},\"wt\":{},\"chunks\":[",
                                if part_key { "true" } else { "false" },
                                sample.wt,
                                sample.tick,
                                sample.wt,
                            )?;
                            let mut first_chunk = true;
                            let mut emitted_chunks = 0usize;
                            while chunk_idx < changed.len() {
                                let (z, cx, cy) = changed[chunk_idx];
                                let rows = latest.get(&(z, cx, cy));
                                if sample.prune_empty && sample.key && rows.is_none_or(Vec::is_empty)
                                {
                                    chunk_idx += 1;
                                    continue;
                                }
                                let est_chunk_bytes = 40
                                    + rows.map_or(0, |r| {
                                        r.iter().map(|s| s.len() + 1).sum::<usize>()
                                    });
                                if emitted_chunks > 0
                                    && raw_buf.len().saturating_add(est_chunk_bytes)
                                        > MAX_SEGMENT_RAW_BYTES
                                {
                                    break;
                                }
                                if !first_chunk {
                                    raw_buf.push(b',');
                                }
                                first_chunk = false;
                                write!(raw_buf, "{{\"z\":{z},\"cx\":{cx},\"cy\":{cy},\"rows\":[")?;
                                if let Some(rows) = rows {
                                    for (ri, row) in rows.iter().enumerate() {
                                        if ri > 0 {
                                            raw_buf.push(b',');
                                        }
                                        raw_buf.extend_from_slice(row.as_bytes());
                                    }
                                }
                                raw_buf.extend_from_slice(b"]}");
                                emitted_chunks += 1;
                                chunk_idx += 1;
                            }
                            if is_first_part {
                                raw_buf.extend_from_slice(b"],\"mobs\":");
                                serde_json::to_writer(&mut raw_buf, &sample.mobs)?;
                                if let Some(stat) = sample.statpanels.as_ref() {
                                    raw_buf.extend_from_slice(b",\"statpanels\":");
                                    serde_json::to_writer(&mut raw_buf, stat)?;
                                }
                                for (k, list) in &grouped {
                                    write!(raw_buf, ",\"{k}\":")?;
                                    serde_json::to_writer(&mut raw_buf, list)?;
                                }
                            } else {
                                raw_buf.extend_from_slice(b"],\"mobs\":[]");
                            }
                            raw_buf.extend_from_slice(b"}]}");

                            writer.write_segment_raw_json(
                                part_key,
                                tick_u32,
                                tick_u32,
                                sample.wt,
                                sample.wt,
                                if is_first_part { &track_markers } else { &[] },
                                if is_first_part { &sample.mobs } else { &[] },
                                &raw_buf,
                            )?;
                            part += 1;
                            if chunk_idx >= changed.len() {
                                break;
                            }
                        }
                        if sample.key {
                            writer.output().sync_data()?;
                        }
                        if let Ok(pos) = writer.output().stream_position() {
                            written_bytes = written_bytes.saturating_add(pos);
                        }
                    }
                    CURRENT_TICKS.store(sample.tick, Relaxed);
                    CURRENT_BYTES.store(written_bytes, Relaxed);
                    progress.fetch_add(1, Release);
                }
                tracks
                    .into_iter()
                    .map(|(pending, writer)| {
                        writer.finish(now())?.sync_all()?;
                        Ok(pending)
                    })
                    .collect()
            })();
            if let Err(ref e) = result {
                eprintln!("[replay] worker error: {e:#}");
                ACTIVE.store(false, Release);
            }
            result
        })?;
    CAP.set(Some(Capture {
        name: round,
        sealed,
        queued,
        tx,
        terminal,
        io,
        revisions: HashMap::new(),
        active_z: BTreeSet::new(),
        scan_cursor: 0,
        dead: HashSet::new(),
        next: f32::NEG_INFINITY,
        key: f32::NEG_INFINITY,
    }));
    ACTIVE.store(true, Release);
    marker("round_start", "Round start");
    Ok(())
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
        const MAX_SAMPLE_BUDGET: Duration = Duration::from_millis(2);

        if total_active_chunks > 0 && per_z > 0 && chunks_x > 0 {
            let start_idx = if large_map {
                c.scan_cursor % total_active_chunks
            } else {
                0
            };
            let mut visited = 0usize;
            while visited < total_active_chunks {
                let idx = (start_idx + visited) % total_active_chunks;
                visited += 1;
                let z = z_list[idx / per_z];
                let rem = idx % per_z;
                let cy = (rem / chunks_x as usize) as i32;
                let cx = (rem % chunks_x as usize) as i32;
                let i = (z, cx, cy);
                let rev = vm.grid.chunk_rev(z, cx, cy);
                if c.revisions.get(&i) == Some(&rev) {
                    continue;
                }
                let rows = world::view::replay_rows(vm, z, cx, cy, large_map);
                if !large_map || !rows.is_empty() || c.revisions.contains_key(&i) {
                    chunks.push(Chunk { i, rows });
                }
                updates.push((i, rev));
                if large_map && !finishing && sample_start.elapsed() >= MAX_SAMPLE_BUDGET {
                    break;
                }
            }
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
            let dead = o
                .vars
                .get(&vm.syms, "stat")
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
        CHAT_DEDUP.with_borrow_mut(|s| s.clear());
        let frame = Sample {
            key,
            prune_empty: large_map,
            tick: vm.tick_count,
            wt: vm.time,
            chunks,
            mobs,
            events: EVENTS.take(),
            statpanels,
        };
        c.queued.fetch_add(1, Relaxed);
        let dest = if finishing { &c.terminal } else { &c.tx };
        match dest.try_send(frame) {
            Ok(()) => {
                c.revisions.extend(updates);
                for i in removed {
                    c.revisions.remove(&i);
                }
                if key {
                    c.key = vm.time + 10. * cfg.keyframe_secs as f32;
                }
            }
            Err(mpsc::TrySendError::Full(f)) => {
                c.queued.fetch_sub(1, Relaxed);
                DROPPED.fetch_add(1, Relaxed);
                EVENTS.set(f.events);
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
    let recorded = !workers.is_empty() || DETERMINISTIC.load(Acquire);
    for io in workers {
        finalize_worker(io)?;
    }
    DETERMINISTIC.store(false, Release);
    if let Some(cfg) = current_config().filter(|_| recorded) {
        prune(&cfg);
    }
    Ok(())
}

fn prune(cfg: &Config) {
    if cfg.max_disk_mib == 0 && cfg.max_rounds == 0 {
        return;
    }
    let mut files = vec![];
    let mut total = 0u64;
    let mut stems = std::collections::BTreeSet::new();
    for e in fs::read_dir(&cfg.dir).into_iter().flatten().flatten() {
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
        let base = stem.strip_suffix(".admin").unwrap_or(stem);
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
                total += m.len();
                stems.insert(base.to_owned());
                files.push((m.modified().ok(), base.to_owned(), p, m.len()));
            }
        }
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
    for (_, base, p, size) in files {
        if total <= max_bytes && stems.len() <= max_rounds {
            break;
        }
        if fs::remove_file(&p).is_ok() {
            total = total.saturating_sub(size);
            if !cfg.dir.join(format!("{base}.dmrec")).exists()
                && !cfg.dir.join(format!("{base}.admin.dmrec")).exists()
                && !cfg.dir.join(format!("{base}.dmreplay")).exists()
            {
                stems.remove(&base);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
