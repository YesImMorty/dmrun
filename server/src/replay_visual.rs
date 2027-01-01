//! Visual full-round replay recorder (`.dmrec` / `DMRREC1`).
//!
//! The simulation owns the revision cursor. A failed `try_send` never advances
//! that cursor, so the next sample includes all unsent changes.
//! Captures dirty map chunks, mobs, public/admin chat (both plain `<<` and
//! decoded `browseroutput:update`), status panels (`statbrowser:update` and
//! legacy `Stat()`), sounds, flicks, and timeline markers.
use crate::{
    fast::{HashMap as FastHashMap, HashSet as FastHashSet},
    interp::{sym, Kind, Sym, Vm},
    value::{ObjId, Value},
    world,
};
use anyhow::{Context, Result};
use dmrun_protocol::replay_archive::*;
use serde_json::{json, Value as Json};
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    fs::{self, File, OpenOptions},
    io::{Seek, Write},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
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
static ACTIVE_GENERATION: AtomicU64 = AtomicU64::new(0);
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
static CURRENT_UNIQUE_ICONS: AtomicU64 = AtomicU64::new(0);
static CURRENT_ICON_REFS: AtomicU64 = AtomicU64::new(0);
static CURRENT_KEYFRAME_COUNT: AtomicU64 = AtomicU64::new(0);
static CURRENT_BOOKMARK_COUNT: AtomicU64 = AtomicU64::new(0);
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
    let unique_icons = CURRENT_UNIQUE_ICONS.load(Relaxed);
    let total_icon_refs = CURRENT_ICON_REFS.load(Relaxed);
    let icon_stats = IconDedupStats::from_counts(unique_icons, total_icon_refs, 0, 0);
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
        "unique_icons": icon_stats.unique_icons,
        "total_icon_refs": icon_stats.total_icon_refs,
        "icon_dedup_ratio": icon_stats.icon_dedup_ratio,
        "keyframe_count": CURRENT_KEYFRAME_COUNT.load(Relaxed),
        "bookmark_count": CURRENT_BOOKMARK_COUNT.load(Relaxed),
        "config": cfg.as_ref().map(|c| json!(c)),
        "storage": cfg.as_ref().map(storage_stats),
    })
}

const MAX_INTERNED_ICONS: usize = 65_536;

/// Compact statistics for shared icon/resource deduplication across visual replay frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct IconDedupStats {
    pub unique_icons: u64,
    pub total_icon_refs: u64,
    pub icon_dedup_ratio: f64,
    pub total_rows: u64,
    pub reused_rows: u64,
}

impl IconDedupStats {
    pub fn from_counts(
        unique_icons: u64,
        total_icon_refs: u64,
        total_rows: u64,
        reused_rows: u64,
    ) -> Self {
        let icon_dedup_ratio = if unique_icons > 0 && total_icon_refs > 0 {
            ((total_icon_refs as f64 / unique_icons as f64) * 1000.0).round() / 1000.0
        } else {
            0.0
        };
        Self {
            unique_icons,
            total_icon_refs,
            icon_dedup_ratio,
            total_rows,
            reused_rows,
        }
    }
}

/// Zero-allocation JSON-string-aware scanner extracting icon resource values from
/// serialized wire appearance rows (`"i":"..."` or `"icon":"..."`), including nested
/// overlays and underlays, without misidentifying substrings inside atom names.
fn scan_row_icon_refs(row: &str, mut f: impl FnMut(&str)) {
    let bytes = row.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    fn read_json_str(bytes: &[u8], open_quote: usize) -> Option<(usize, usize, usize)> {
        let start = open_quote + 1;
        let mut idx = start;
        while idx < bytes.len() {
            match bytes[idx] {
                b'\\' => idx = idx.saturating_add(2),
                b'"' => return Some((start, idx, idx + 1)),
                _ => idx += 1,
            }
        }
        None
    }

    while i < len {
        if bytes[i] != b'"' {
            i += 1;
            continue;
        }
        let Some((k_start, k_end, next_i)) = read_json_str(bytes, i) else {
            break;
        };
        i = next_i;
        let mut j = i;
        while j < len && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j < len && bytes[j] == b':' {
            let key = &bytes[k_start..k_end];
            let is_icon_key = key == b"i" || key == b"icon";
            j += 1;
            while j < len && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if is_icon_key && j < len && bytes[j] == b'"' {
                if let Some((v_start, v_end, after_val)) = read_json_str(bytes, j) {
                    if v_end > v_start {
                        f(&row[v_start..v_end]);
                    }
                    i = after_val;
                } else {
                    break;
                }
            }
        }
    }
}

/// Bounded shared icon/resource interning pool deduplicating icon strings across
/// atoms, chunks, and ticks via shared `Arc<str>` handles.
#[derive(Default)]
pub struct IconResourcePool {
    interned: FastHashMap<Arc<str>, u32>,
    total_icon_refs: u64,
    total_rows: u64,
    reused_rows: u64,
}

impl IconResourcePool {
    /// Intern `icon` into the pool, returning a shared `Arc<str>` handle and stable ID.
    pub fn intern(&mut self, icon: &str) -> (Option<Arc<str>>, u32) {
        self.total_icon_refs = self.total_icon_refs.saturating_add(1);
        if let Some((existing, &id)) = self.interned.get_key_value(icon) {
            return (Some(Arc::clone(existing)), id);
        }
        if self.interned.len() >= MAX_INTERNED_ICONS {
            return (None, u32::MAX);
        }
        let id = self.interned.len() as u32;
        let shared: Arc<str> = Arc::from(icon);
        self.interned.insert(Arc::clone(&shared), id);
        (Some(shared), id)
    }

    /// Observe a newly constructed appearance row, interning every icon resource
    /// referenced by it and returning the number of icon references found.
    pub fn observe_new_row(&mut self, row: &str) -> u32 {
        self.total_rows = self.total_rows.saturating_add(1);
        let mut refs = 0u32;
        scan_row_icon_refs(row, |icon| {
            let _ = self.intern(icon);
            refs = refs.saturating_add(1);
        });
        refs
    }

    /// Observe a row reused unchanged via `Arc<str>` from a prior tick or baseline in O(1).
    pub fn observe_reused_row(&mut self, cached_icon_refs: u32) {
        self.total_rows = self.total_rows.saturating_add(1);
        self.reused_rows = self.reused_rows.saturating_add(1);
        self.total_icon_refs = self.total_icon_refs.saturating_add(u64::from(cached_icon_refs));
    }

    pub fn unique_icons(&self) -> usize {
        self.interned.len()
    }

    pub fn stats(&self) -> IconDedupStats {
        IconDedupStats::from_counts(
            self.interned.len() as u64,
            self.total_icon_refs,
            self.total_rows,
            self.reused_rows,
        )
    }
}

/// Indexed segment metadata entry inside a finalized `.dmrec` archive.
#[derive(Clone, Debug, PartialEq)]
pub struct IndexedSegment {
    pub id: u32,
    pub start_tick: u32,
    pub end_tick: u32,
    pub start_wt: f64,
    pub end_wt: f64,
    pub offset: u64,
    pub byte_len: u64,
    pub keyframe: bool,
    pub has_base: bool,
}

/// Indexed timeline marker / bookmark entry sorted by `tick`.
#[derive(Clone, Debug, PartialEq)]
pub struct IndexedMarker {
    pub tick: u32,
    pub wt: f64,
    pub kind: String,
    pub label: String,
    pub is_admin: bool,
}

/// Minimal segment decode range required to seek to an arbitrary tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeekPlan {
    pub target_tick: u32,
    pub needs_base_segment: bool,
    pub keyframe_segment_id: u32,
    pub target_segment_id: u32,
}

impl SeekPlan {
    pub fn segment_ids(&self) -> std::ops::RangeInclusive<u32> {
        self.keyframe_segment_id..=self.target_segment_id
    }
}

/// Compact summary statistics reported by [`VisualReplayIndex`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VisualReplayStats {
    pub segment_count: usize,
    pub keyframe_count: usize,
    pub marker_count: usize,
    pub bookmark_count: usize,
    pub total_ticks: u32,
    pub duration_ms: u64,
    pub unique_icons: u64,
    pub total_icon_refs: u64,
    pub icon_dedup_ratio: f64,
}

/// O(log N) binary-search seek index for `.dmrec` archives covering keyframes,
/// segments, timeline markers, and bookmarks without linear scans over tick lists.
#[derive(Clone, Debug)]
pub struct VisualReplayIndex {
    segments: Vec<IndexedSegment>,
    /// Indices into `segments` for keyframe segments, ordered by `start_tick`.
    keyframes: Vec<usize>,
    /// All markers sorted stably by `tick`.
    markers: Vec<IndexedMarker>,
    /// Indices into `markers` where `kind == "bookmark"`, ordered by `tick`.
    bookmarks: Vec<usize>,
    stats: VisualReplayStats,
}

impl VisualReplayIndex {
    pub fn from_reader<R>(reader: &ReplayArchiveReader<R>) -> Result<Self> {
        Self::from_index_json(&reader.index)
    }

    pub fn from_index_json(index: &Json) -> Result<Self> {
        let raw_segments = index
            .get("segments")
            .and_then(Json::as_array)
            .context("visual replay index missing segments array")?;
        anyhow::ensure!(!raw_segments.is_empty(), "visual replay index has no segments");

        let mut segments = Vec::with_capacity(raw_segments.len());
        let mut keyframes = Vec::new();
        for (i, s) in raw_segments.iter().enumerate() {
            let id = u32::try_from(
                s.get("id")
                    .and_then(Json::as_u64)
                    .unwrap_or(i as u64),
            )
            .context("segment id overflow")?;
            let start_tick = u32::try_from(
                s.get("start_tick")
                    .and_then(Json::as_u64)
                    .context("missing segment start_tick")?,
            )
            .context("segment start_tick overflow")?;
            let end_tick = u32::try_from(
                s.get("end_tick")
                    .and_then(Json::as_u64)
                    .context("missing segment end_tick")?,
            )
            .context("segment end_tick overflow")?;
            anyhow::ensure!(end_tick >= start_tick, "invalid segment tick range");
            if let Some(prev) = segments.last() {
                let prev: &IndexedSegment = prev;
                anyhow::ensure!(
                    start_tick >= prev.start_tick,
                    "visual replay segments are not sorted by start_tick"
                );
            }
            let keyframe = s.get("keyframe").and_then(Json::as_bool).unwrap_or(false);
            let seg = IndexedSegment {
                id,
                start_tick,
                end_tick,
                start_wt: s.get("start_wt").and_then(Json::as_f64).unwrap_or(0.0),
                end_wt: s.get("end_wt").and_then(Json::as_f64).unwrap_or(0.0),
                offset: s.get("offset").and_then(Json::as_u64).unwrap_or(0),
                byte_len: s.get("byte_len").and_then(Json::as_u64).unwrap_or(0),
                keyframe,
                has_base: s.get("has_base").and_then(Json::as_bool).unwrap_or(false),
            };
            if keyframe {
                keyframes.push(segments.len());
            }
            segments.push(seg);
        }

        let mut markers = Vec::new();
        if let Some(raw_markers) = index.get("markers").and_then(Json::as_array) {
            markers.reserve(raw_markers.len());
            for m in raw_markers {
                let Some(obj) = m.as_object() else { continue };
                let tick = obj
                    .get("tick")
                    .and_then(Json::as_u64)
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(0);
                let wt = obj.get("wt").and_then(Json::as_f64).unwrap_or(0.0);
                let kind = obj
                    .get("kind")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_owned();
                let label = obj
                    .get("label")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_owned();
                let is_admin = obj.get("vis").and_then(Json::as_str) == Some("admin");
                markers.push(IndexedMarker {
                    tick,
                    wt,
                    kind,
                    label,
                    is_admin,
                });
            }
        }
        markers.sort_by_key(|m| m.tick);
        let bookmarks: Vec<usize> = markers
            .iter()
            .enumerate()
            .filter_map(|(idx, m)| (m.kind == "bookmark").then_some(idx))
            .collect();

        let round_meta = index.get("round_meta").and_then(Json::as_object);
        let unique_icons = round_meta
            .and_then(|m| m.get("unique_icons"))
            .and_then(Json::as_u64)
            .unwrap_or(0);
        let total_icon_refs = round_meta
            .and_then(|m| m.get("total_icon_refs"))
            .and_then(Json::as_u64)
            .unwrap_or(0);
        let icon_dedup_ratio = round_meta
            .and_then(|m| m.get("icon_dedup_ratio"))
            .and_then(Json::as_f64)
            .unwrap_or_else(|| {
                IconDedupStats::from_counts(unique_icons, total_icon_refs, 0, 0).icon_dedup_ratio
            });

        let total_ticks = index
            .get("total_ticks")
            .and_then(Json::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or_else(|| segments.last().map_or(0, |s| s.end_tick));
        let duration_ms = index.get("duration_ms").and_then(Json::as_u64).unwrap_or(0);

        let stats = VisualReplayStats {
            segment_count: segments.len(),
            keyframe_count: keyframes.len(),
            marker_count: markers.len(),
            bookmark_count: bookmarks.len(),
            total_ticks,
            duration_ms,
            unique_icons,
            total_icon_refs,
            icon_dedup_ratio,
        };

        Ok(Self {
            segments,
            keyframes,
            markers,
            bookmarks,
            stats,
        })
    }

    /// Binary search (`partition_point`) for the latest keyframe segment at or before `tick`.
    pub fn seek_keyframe_for_tick(&self, tick: u32) -> Option<&IndexedSegment> {
        let pos = self
            .keyframes
            .partition_point(|&idx| self.segments[idx].start_tick <= tick);
        let seg_idx = *self.keyframes.get(pos.checked_sub(1)?)?;
        self.segments.get(seg_idx)
    }

    /// Binary search (`partition_point`) for the segment containing `tick` (or the nearest
    /// preceding segment if `tick` falls between sampled segments).
    pub fn seek_segment_for_tick(&self, tick: u32) -> Option<&IndexedSegment> {
        let pos = self.segments.partition_point(|s| s.start_tick <= tick);
        self.segments.get(pos.checked_sub(1)?)
    }

    /// Build an O(log N) seek plan (keyframe -> target segment range) for `tick`.
    pub fn seek_plan_for_tick(&self, tick: u32) -> Option<SeekPlan> {
        let keyframe = self.seek_keyframe_for_tick(tick)?;
        let target = self.seek_segment_for_tick(tick)?;
        let target_id = target.id.max(keyframe.id);
        Some(SeekPlan {
            target_tick: tick,
            needs_base_segment: keyframe.id > 0,
            keyframe_segment_id: keyframe.id,
            target_segment_id: target_id,
        })
    }

    /// Binary search (`partition_point`) for the latest bookmark at or before `tick`.
    pub fn seek_bookmark_at_or_before(&self, tick: u32) -> Option<&IndexedMarker> {
        let pos = self
            .bookmarks
            .partition_point(|&idx| self.markers[idx].tick <= tick);
        let marker_idx = *self.bookmarks.get(pos.checked_sub(1)?)?;
        self.markers.get(marker_idx)
    }

    /// Binary search (`partition_point`) for the earliest bookmark strictly after `tick`.
    pub fn seek_bookmark_after(&self, tick: u32) -> Option<&IndexedMarker> {
        let pos = self
            .bookmarks
            .partition_point(|&idx| self.markers[idx].tick <= tick);
        let marker_idx = *self.bookmarks.get(pos)?;
        self.markers.get(marker_idx)
    }

    /// Return all markers with `start_tick <= tick <= end_tick` using two binary searches.
    pub fn markers_in_tick_range(&self, start_tick: u32, end_tick: u32) -> &[IndexedMarker] {
        if start_tick > end_tick || self.markers.is_empty() {
            return &[];
        }
        let lo = self.markers.partition_point(|m| m.tick < start_tick);
        let hi = self.markers.partition_point(|m| m.tick <= end_tick);
        &self.markers[lo..hi]
    }

    /// Binary search (`partition_point`) inside a decoded segment's `ticks` array for the
    /// latest tick entry at or before `target_tick`.
    pub fn seek_tick_in_segment(ticks: &[Json], target_tick: u32) -> Option<usize> {
        let target = u64::from(target_tick);
        let pos = ticks.partition_point(|t| {
            t.get("tick").and_then(Json::as_u64).unwrap_or(0) <= target
        });
        pos.checked_sub(1)
    }

    pub fn segments(&self) -> &[IndexedSegment] {
        &self.segments
    }

    pub fn markers(&self) -> &[IndexedMarker] {
        &self.markers
    }

    pub fn stats(&self) -> &VisualReplayStats {
        &self.stats
    }

    pub fn stats_json(&self) -> Json {
        json!({
            "segment_count": self.stats.segment_count,
            "keyframe_count": self.stats.keyframe_count,
            "marker_count": self.stats.marker_count,
            "bookmark_count": self.stats.bookmark_count,
            "total_ticks": self.stats.total_ticks,
            "duration_ms": self.stats.duration_ms,
            "unique_icons": self.stats.unique_icons,
            "total_icon_refs": self.stats.total_icon_refs,
            "icon_dedup_ratio": self.stats.icon_dedup_ratio,
        })
    }
}

/// Scan every segment in a `.dmrec` archive through [`IconResourcePool`] to compute
/// exact icon/resource deduplication stats (works even for legacy archives without
/// `round_meta` icon counters).
pub fn scan_archive_icon_stats<R: std::io::Read + std::io::Seek>(
    reader: &mut ReplayArchiveReader<R>,
) -> Result<IconDedupStats> {
    let seg_count = reader
        .index
        .get("segments")
        .and_then(Json::as_array)
        .map(|a| a.len())
        .unwrap_or(0);
    let mut pool = IconResourcePool::default();
    let mut buf: Vec<u8> = Vec::with_capacity(256);
    for sid in 0..seg_count {
        let body = reader.read_segment(sid as u32)?;
        let Some(ticks) = body.get("ticks").and_then(Json::as_array) else {
            continue;
        };
        for tick in ticks {
            let Some(chunks) = tick.get("chunks").and_then(Json::as_array) else {
                continue;
            };
            for chunk in chunks {
                for field in ["rows", "put"] {
                    let Some(rows) = chunk.get(field).and_then(Json::as_array) else {
                        continue;
                    };
                    for row in rows {
                        buf.clear();
                        if serde_json::to_writer(&mut buf, row).is_ok() {
                            if let Ok(s) = std::str::from_utf8(&buf) {
                                pool.observe_new_row(s);
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(pool.stats())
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

/// Slim, enriched listing summary for a finalized `.dmrec` archive shared by
/// both public `/api/replays` and admin replay listings. Strips bloated
/// `header.z_levels` area polygons while surfacing marker/mob/death/join counts
/// and finalized `round_meta` fields directly so the browser never needs hover fetches.
pub(crate) fn archive_summary_json(id: &str, r: &ReplayArchiveReader<File>) -> Json {
    let mut header = r.header.clone();
    let header_z_count = header
        .as_object_mut()
        .and_then(|o| o.remove("z_levels"))
        .and_then(|v| v.as_array().map(|a| a.len()))
        .unwrap_or(0);
    let round_meta = r.index.get("round_meta").and_then(Json::as_object);
    if let (Some(hdr_obj), Some(meta)) = (header.as_object_mut(), round_meta) {
        for key in [
            "world_name",
            "map_name",
            "game_round_id",
            "station_name",
            "game_mode",
            "mode_result",
            "end_state",
            "player_count",
            "peak_players",
            "chat_count",
        ] {
            if let Some(v) = meta.get(key) {
                let non_empty = match v {
                    Json::Null => false,
                    Json::String(s) => !s.trim().is_empty(),
                    _ => true,
                };
                if non_empty {
                    hdr_obj.insert(key.to_string(), v.clone());
                }
            }
        }
    }

    let markers = r.index["markers"].as_array();
    let markers_count = markers.map(|a| a.len()).unwrap_or(0);
    let mut death_count = 0usize;
    let mut join_count = 0usize;
    let mut bookmark_count = 0usize;
    if let Some(arr) = markers {
        for m in arr {
            match m.get("kind").and_then(Json::as_str) {
                Some("death") => death_count += 1,
                Some("join") => join_count += 1,
                Some("bookmark") => bookmark_count += 1,
                _ => {}
            }
        }
    }
    let keyframe_count = r
        .index
        .get("segments")
        .and_then(Json::as_array)
        .map(|segs| {
            segs.iter()
                .filter(|s| s.get("keyframe").and_then(Json::as_bool) == Some(true))
                .count()
        })
        .unwrap_or(0);
    let unique_icons = round_meta
        .and_then(|m| m.get("unique_icons"))
        .and_then(Json::as_u64)
        .unwrap_or(0);
    let total_icon_refs = round_meta
        .and_then(|m| m.get("total_icon_refs"))
        .and_then(Json::as_u64)
        .unwrap_or(0);
    let icon_dedup_ratio = round_meta
        .and_then(|m| m.get("icon_dedup_ratio"))
        .and_then(Json::as_f64)
        .unwrap_or_else(|| {
            IconDedupStats::from_counts(unique_icons, total_icon_refs, 0, 0).icon_dedup_ratio
        });
    let mobs_count = r.index["mobs"].as_array().map(|a| a.len()).unwrap_or(0);
    let z_levels_count = r
        .index
        .get("z_levels")
        .and_then(Json::as_array)
        .map(|a| a.len())
        .filter(|&n| n > 0)
        .unwrap_or(header_z_count);

    let mut summary = json!({
        "id": id,
        "header": header,
        "byte_len": r.size,
        "size_bytes": r.size,
        "duration_ms": r.index["duration_ms"],
        "total_ticks": r.index["total_ticks"],
        "started_unix_ms": r.header["started_unix_ms"],
        "ended_unix_ms": r.header["ended_unix_ms"],
        "markers_count": markers_count,
        "bookmark_count": bookmark_count,
        "keyframe_count": keyframe_count,
        "unique_icons": unique_icons,
        "icon_dedup_ratio": icon_dedup_ratio,
        "mobs_count": mobs_count,
        "death_count": death_count,
        "join_count": join_count,
        "z_levels_count": z_levels_count,
    });
    if let Some(obj) = summary.as_object_mut() {
        for key in [
            "game_round_id",
            "station_name",
            "game_mode",
            "mode_result",
            "end_state",
            "player_count",
            "peak_players",
            "chat_count",
        ] {
            let val = round_meta
                .and_then(|m| m.get(key))
                .or_else(|| r.header.get(key));
            if let Some(v) = val {
                let non_empty = match v {
                    Json::Null => false,
                    Json::String(s) => !s.trim().is_empty(),
                    _ => true,
                };
                if non_empty {
                    obj.insert(key.to_string(), v.clone());
                }
            }
        }
    }
    summary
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
            let mut entry = archive_summary_json(id, &r);
            if let Some(obj) = entry.as_object_mut() {
                obj.insert("filename".to_string(), json!(name_str));
                obj.insert("admin_track".to_string(), json!(is_admin));
                obj.insert("recovered".to_string(), json!(recovered_flag));
                obj.insert(
                    "published".to_string(),
                    json!(cfg.publish_after_round_end && !is_admin && !recovered_flag),
                );
            }
            out.push(entry);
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

#[derive(Clone, Copy)]
struct SampleConfig {
    record_hz: u32,
    keyframe_secs: u32,
    include_statpanel: bool,
    include_inputs: bool,
}

fn sample_config() -> Option<SampleConfig> {
    CONFIG_STATE.read().ok().and_then(|g| {
        let c = g.as_ref()?;
        Some(SampleConfig {
            record_hz: c.record_hz,
            keyframe_secs: c.keyframe_secs,
            include_statpanel: c.include_statpanel,
            include_inputs: c.include_inputs,
        })
    })
}

struct Chunk {
    i: (i32, i32, i32),
    rows: Vec<String>,
}

#[derive(Clone, PartialEq, Eq)]
struct SampleMob {
    id: u32,
    name: Arc<str>,
    x: i32,
    y: i32,
    z: i32,
    key: Option<Arc<str>>,
    area: Option<Arc<str>>,
}

impl SampleMob {
    fn write_json(&self, out: &mut Vec<u8>) -> Result<()> {
        write!(out, "{{\"id\":{},\"name\":", self.id)?;
        serde_json::to_writer(&mut *out, self.name.as_ref())?;
        write!(out, ",\"x\":{},\"y\":{},\"z\":{}", self.x, self.y, self.z)?;
        if let Some(ref k) = self.key {
            out.extend_from_slice(b",\"key\":");
            serde_json::to_writer(&mut *out, k.as_ref())?;
            out.extend_from_slice(b",\"player\":true");
        }
        if let Some(ref a) = self.area {
            out.extend_from_slice(b",\"area\":");
            serde_json::to_writer(&mut *out, a.as_ref())?;
        }
        out.push(b'}');
        Ok(())
    }

    fn to_json(&self) -> Json {
        let mut obj = serde_json::Map::with_capacity(8);
        obj.insert("id".into(), self.id.into());
        obj.insert("name".into(), Json::String(self.name.as_ref().to_owned()));
        obj.insert("x".into(), self.x.into());
        obj.insert("y".into(), self.y.into());
        obj.insert("z".into(), self.z.into());
        if let Some(ref k) = self.key {
            obj.insert("key".into(), Json::String(k.as_ref().to_owned()));
            obj.insert("player".into(), Json::Bool(true));
        }
        if let Some(ref a) = self.area {
            obj.insert("area".into(), Json::String(a.as_ref().to_owned()));
        }
        Json::Object(obj)
    }
}

struct SampleMobsDelta {
    upserts: Vec<SampleMob>,
    removed: Vec<u32>,
}

#[derive(Clone, PartialEq, Eq)]
struct SampleHeldItem {
    id: u64,
    name: Arc<str>,
    slot: Option<Cow<'static, str>>,
}

#[derive(Clone, PartialEq)]
struct SampleMobState {
    mob_id: u64,
    health: Option<f64>,
    stat: Option<i32>,
    combat_mode: Option<bool>,
    active_hand: Option<Cow<'static, str>>,
    held_items: Vec<SampleHeldItem>,
    pulling: Option<u64>,
    buckled: Option<u64>,
}

impl SampleMobState {
    fn is_empty(&self) -> bool {
        self.health.is_none()
            && self.stat.is_none()
            && self.combat_mode.is_none()
            && self.active_hand.is_none()
            && self.held_items.is_empty()
            && self.pulling.is_none()
            && self.buckled.is_none()
    }

    fn write_json(&self, out: &mut Vec<u8>) -> Result<()> {
        write!(out, "{{\"mob_id\":{}", self.mob_id)?;
        if let Some(health) = self.health.filter(|h| h.is_finite()) {
            out.extend_from_slice(b",\"health\":");
            serde_json::to_writer(&mut *out, &health)?;
        }
        if let Some(stat) = self.stat {
            write!(out, ",\"stat\":{stat}")?;
        }
        if let Some(combat_mode) = self.combat_mode {
            out.extend_from_slice(if combat_mode {
                b",\"combat_mode\":true"
            } else {
                b",\"combat_mode\":false"
            });
        }
        if let Some(ref active_hand) = self.active_hand {
            if !active_hand.is_empty() {
                out.extend_from_slice(b",\"active_hand\":");
                serde_json::to_writer(&mut *out, active_hand.as_ref())?;
            }
        }
        if !self.held_items.is_empty() {
            out.extend_from_slice(b",\"held_items\":[");
            for (i, item) in self.held_items.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write!(out, "{{\"id\":{},\"name\":", item.id)?;
                serde_json::to_writer(&mut *out, item.name.as_ref())?;
                if let Some(ref slot) = item.slot {
                    if !slot.is_empty() {
                        out.extend_from_slice(b",\"slot\":");
                        serde_json::to_writer(&mut *out, slot.as_ref())?;
                    }
                }
                out.push(b'}');
            }
            out.push(b']');
        }
        if let Some(pulling) = self.pulling {
            write!(out, ",\"pulling\":{pulling}")?;
        }
        if let Some(buckled) = self.buckled {
            write!(out, ",\"buckled\":{buckled}")?;
        }
        out.push(b'}');
        Ok(())
    }
}

struct SamplePlayerHud {
    mob_id: u64,
    items: Arc<Vec<ReplayHudItem>>,
}

fn write_player_hud_json(out: &mut Vec<u8>, huds: &[SamplePlayerHud]) -> Result<()> {
    out.push(b'[');
    for (i, hud) in huds.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        write!(out, "{{\"mob_id\":{}", hud.mob_id)?;
        if !hud.items.is_empty() {
            out.extend_from_slice(b",\"items\":[");
            for (j, item) in hud.items.iter().enumerate() {
                if j > 0 {
                    out.push(b',');
                }
                write!(out, "{{\"id\":{},\"name\":", item.id)?;
                serde_json::to_writer(&mut *out, &item.name)?;
                out.extend_from_slice(b",\"screen_loc\":");
                serde_json::to_writer(&mut *out, &item.screen_loc)?;
                if let Some(ref icon_state) = item.icon_state {
                    if !icon_state.is_empty() {
                        out.extend_from_slice(b",\"icon_state\":");
                        serde_json::to_writer(&mut *out, icon_state)?;
                    }
                }
                out.push(b'}');
            }
            out.push(b']');
        }
        out.push(b'}');
    }
    out.push(b']');
    Ok(())
}

struct CachedAreaName {
    birth: ObjId,
    visual_rev: u32,
    name: Option<Arc<str>>,
}

struct CachedItemName {
    birth: ObjId,
    visual_rev: u32,
    name: Arc<str>,
}

struct CachedMob {
    birth: ObjId,
    visual_rev: u32,
    name_is_simple: bool,
    name: Arc<str>,
    key_node: Option<crate::text::Text>,
    key: Option<Arc<str>>,
    area_id: Option<ObjId>,
    area_birth: ObjId,
    area_rev: u32,
    area: Option<Arc<str>>,
    x: i32,
    y: i32,
    z: i32,
    seen_gen: u64,
    in_worker: bool,
}

struct MobCacheCommit {
    id: u32,
    entry: CachedMob,
}

struct CachedClientHud {
    list: Weak<crate::value::ListCell>,
    valid: Rc<Cell<bool>>,
    items: Arc<Vec<ReplayHudItem>>,
    hash: u64,
    combat_fallback: Option<bool>,
}

#[derive(Default)]
struct MobTelemetrySyms {
    health: Option<Sym>,
    stat: Option<Sym>,
    combat_mode: Option<Sym>,
    a_intent: Option<Sym>,
    active_hand: Option<Sym>,
    active_hand_index: Option<Sym>,
    held_items: Option<Sym>,
    l_hand: Option<Sym>,
    r_hand: Option<Sym>,
    pulling: Option<Sym>,
    buckled: Option<Sym>,
}

impl MobTelemetrySyms {
    fn from_vm(vm: &Vm) -> Self {
        let mut s = Self::default();
        s.refresh(vm);
        s
    }

    fn refresh(&mut self, vm: &Vm) {
        if self.health.is_none() {
            self.health = vm.sym_opt("health");
        }
        if self.stat.is_none() {
            self.stat = vm.sym_opt("stat");
        }
        if self.combat_mode.is_none() {
            self.combat_mode = vm.sym_opt("combat_mode");
        }
        if self.a_intent.is_none() {
            self.a_intent = vm.sym_opt("a_intent");
        }
        if self.active_hand.is_none() {
            self.active_hand = vm.sym_opt("active_hand");
        }
        if self.active_hand_index.is_none() {
            self.active_hand_index = vm.sym_opt("active_hand_index");
        }
        if self.held_items.is_none() {
            self.held_items = vm.sym_opt("held_items");
        }
        if self.l_hand.is_none() {
            self.l_hand = vm.sym_opt("l_hand");
        }
        if self.r_hand.is_none() {
            self.r_hand = vm.sym_opt("r_hand");
        }
        if self.pulling.is_none() {
            self.pulling = vm.sym_opt("pulling");
        }
        if self.buckled.is_none() {
            self.buckled = vm.sym_opt("buckled");
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RoundMeta {
    world_name: Option<String>,
    map_name: Option<String>,
    game_round_id: Option<String>,
    station_name: Option<String>,
    game_mode: Option<String>,
    mode_result: Option<String>,
    end_state: Option<String>,
    player_count: Option<u32>,
    peak_players: Option<u32>,
}

impl RoundMeta {
    fn to_json(&self, chat_count: u64) -> Json {
        let mut map = serde_json::Map::new();
        if let Some(v) = self.world_name.as_deref().filter(|s| !s.is_empty()) {
            map.insert("world_name".to_string(), json!(v));
        }
        if let Some(v) = self.map_name.as_deref().filter(|s| !s.is_empty()) {
            map.insert("map_name".to_string(), json!(v));
        }
        if let Some(v) = self.game_round_id.as_deref().filter(|s| !s.is_empty()) {
            map.insert("game_round_id".to_string(), json!(v));
        }
        if let Some(v) = self.station_name.as_deref().filter(|s| !s.is_empty()) {
            map.insert("station_name".to_string(), json!(v));
        }
        if let Some(v) = self.game_mode.as_deref().filter(|s| !s.is_empty()) {
            map.insert("game_mode".to_string(), json!(v));
        }
        if let Some(v) = self.mode_result.as_deref().filter(|s| !s.is_empty()) {
            map.insert("mode_result".to_string(), json!(v));
        }
        if let Some(v) = self.end_state.as_deref().filter(|s| !s.is_empty()) {
            map.insert("end_state".to_string(), json!(v));
        }
        if let Some(v) = self.player_count.filter(|&n| n > 0) {
            map.insert("player_count".to_string(), json!(v));
        }
        if let Some(v) = self.peak_players.filter(|&n| n > 0) {
            map.insert("peak_players".to_string(), json!(v));
        }
        if chat_count > 0 {
            map.insert("chat_count".to_string(), json!(chat_count));
        }
        Json::Object(map)
    }
}

fn clean_round_id_val(val: &Value) -> Option<String> {
    match val {
        Value::Num(n) if n.is_finite() && *n > 0.0 => Some(format!("{}", *n as u64)),
        _ => crate::world::mapping_mode::value_as_clean_string(val).filter(|s| {
            let lower = s.to_ascii_lowercase();
            !matches!(lower.as_str(), "" | "0" | "null" | "none" | "undefined" | "n/a")
        }),
    }
}

fn clean_outcome_val(val: &Value) -> Option<String> {
    crate::world::mapping_mode::value_as_clean_string(val).filter(|s| {
        let lower = s.to_ascii_lowercase();
        !matches!(lower.as_str(), "" | "null" | "none" | "undefined" | "n/a")
    })
}

fn collect_round_meta(vm: &Vm, file_map: &str, peak_players: u32, unique_players: u32) -> RoundMeta {
    use crate::world::mapping_mode::{read_live_map_name, read_obj_var_readonly, value_as_clean_string};

    let world_name = read_obj_var_readonly(vm, vm.world, "name").and_then(value_as_clean_string);
    let map_name = read_live_map_name(vm)
        .or_else(|| read_obj_var_readonly(vm, vm.world, "map_name").and_then(value_as_clean_string))
        .or_else(|| (!file_map.trim().is_empty()).then(|| file_map.trim().to_owned()));

    let glob_id = vm
        .sym_opt("GLOB")
        .and_then(|s| vm.globals.get(&s).and_then(Value::as_ref));
    let game_round_id = glob_id
        .and_then(|gid| read_obj_var_readonly(vm, gid, "round_id"))
        .and_then(clean_round_id_val);
    let station_name = glob_id
        .and_then(|gid| read_obj_var_readonly(vm, gid, "station_name"))
        .and_then(clean_outcome_val);

    let ticker_id = vm
        .sym_opt("SSticker")
        .and_then(|s| vm.globals.get(&s).and_then(Value::as_ref));
    let gamemode_id = vm
        .sym_opt("SSgamemode")
        .and_then(|s| vm.globals.get(&s).and_then(Value::as_ref));

    let game_mode = ticker_id
        .and_then(|tid| read_obj_var_readonly(vm, tid, "mode").and_then(Value::as_ref))
        .and_then(|mid| read_obj_var_readonly(vm, mid, "name"))
        .and_then(clean_outcome_val)
        .or_else(|| {
            gamemode_id
                .and_then(|gid| read_obj_var_readonly(vm, gid, "storyteller").and_then(Value::as_ref))
                .and_then(|sid| read_obj_var_readonly(vm, sid, "name"))
                .and_then(clean_outcome_val)
        })
        .or_else(|| {
            glob_id
                .and_then(|gid| read_obj_var_readonly(vm, gid, "master_mode"))
                .and_then(clean_outcome_val)
        });

    let mode_result = ticker_id
        .and_then(|tid| read_obj_var_readonly(vm, tid, "mode_result"))
        .and_then(clean_outcome_val);
    let end_state = ticker_id
        .and_then(|tid| read_obj_var_readonly(vm, tid, "end_state"))
        .and_then(clean_outcome_val);

    RoundMeta {
        world_name,
        map_name,
        game_round_id,
        station_name,
        game_mode,
        mode_result,
        end_state,
        player_count: (unique_players > 0).then_some(unique_players),
        peak_players: (peak_players > 0).then_some(peak_players),
    }
}

struct Sample {
    key: bool,
    prune_empty: bool,
    tick: u64,
    wt: f32,
    chunks: Vec<Chunk>,
    mobs: SampleMobsDelta,
    mob_states: Option<Vec<SampleMobState>>,
    player_hud: Vec<SamplePlayerHud>,
    events: Vec<(&'static str, Json)>,
    inputs: Vec<Json>,
    statpanels: Option<Arc<str>>,
    z_levels: Option<Vec<ReplayZLevelMeta>>,
    round_meta: Option<RoundMeta>,
}

struct Capture {
    name: String,
    file_map: String,
    sealed: Arc<AtomicU64>,
    queued: Arc<AtomicU64>,
    tx: SyncSender<Sample>,
    terminal: SyncSender<Sample>,
    io: Worker,
    revisions: FastHashMap<(i32, i32, i32), u64>,
    last_world_dims: (i32, i32, i32),
    row_cache: world::view::ReplayRowCache,
    stat_sym: Option<Sym>,
    telemetry_syms: MobTelemetrySyms,
    hud_sample_seq: u64,
    last_hud_hashes: FastHashMap<u32, u64>,
    hud_cache: FastHashMap<ObjId, CachedClientHud>,
    empty_hud_items: Arc<Vec<ReplayHudItem>>,
    empty_str: Arc<str>,
    area_name_cache: FastHashMap<ObjId, CachedAreaName>,
    item_name_cache: FastHashMap<ObjId, CachedItemName>,
    mob_cache: FastHashMap<u32, CachedMob>,
    mob_scan_gen: u64,
    worker_mob_count: usize,
    last_mob_states: Vec<SampleMobState>,
    mob_states_synced: bool,
    active_z: BTreeSet<i32>,
    scan_cursor: usize,
    tier1_cursor: (i32, i32, i32),
    tier2_cursor: (i32, i32, i32),
    pending_vacated_chunks: VecDeque<(i32, i32, i32)>,
    player_chunks: FastHashMap<ObjId, (i32, i32, i32)>,
    scratch_visited: FastHashSet<(i32, i32, i32)>,
    scratch_tier1: Vec<(i32, i32, i32)>,
    scratch_tier2: Vec<(i32, i32, i32)>,
    scratch_next_player_chunks: FastHashMap<ObjId, (i32, i32, i32)>,
    scratch_player_mob_clients: Vec<(ObjId, ObjId)>,
    scratch_hud_combat: FastHashMap<ObjId, Option<bool>>,
    scratch_mob_states: Vec<SampleMobState>,
    dead: FastHashSet<u32>,
    next: f32,
    key: f32,
    z_levels_captured: bool,
    z_levels_maxz: i32,
    station_z_seeded: bool,
    peak_players: u32,
    seen_players: FastHashSet<String>,
    last_round_meta: Option<RoundMeta>,
}

const MAX_INPUTS_PER_SAMPLE: usize = 512;
const HUD_KEYFRAME_EVERY_FRAMES: u64 = 30;
const MAX_HUD_ITEMS_PER_PLAYER: usize = 96;
const MAX_TGUI_PARAMS: usize = 8;
const MAX_TGUI_PARAM_STR_BYTES: usize = 48;
const MAX_PENDING_VACATED_CHUNKS: usize = 256;
const TIER1_MIN_CHUNKS_PER_SAMPLE: usize = 3;

thread_local! {
    static CAP: RefCell<Option<Capture>> = const { RefCell::new(None) };
    static EVENTS: RefCell<Vec<(&'static str, Json)>> = const { RefCell::new(Vec::new()) };
    static INPUTS: RefCell<Vec<Json>> = const { RefCell::new(Vec::new()) };
    static CHAT_DEDUP: RefCell<HashSet<(bool, String)>> = RefCell::new(HashSet::new());
    static LAST_STAT_KEY: RefCell<Option<Arc<str>>> = const { RefCell::new(None) };
    static LATEST_STAT: RefCell<Option<Arc<str>>> = const { RefCell::new(None) };
    static PENDING_STAT: RefCell<Option<Arc<str>>> = const { RefCell::new(None) };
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

fn sanitize_input_text_cow<'a>(raw: &'a str, max_chars: usize) -> Cow<'a, str> {
    if raw.bytes().all(|b| (0x20..0x7f).contains(&b)) {
        let trimmed = raw.trim();
        let slice = if trimmed.len() <= max_chars {
            trimmed
        } else {
            &trimmed[..max_chars]
        };
        return Cow::Borrowed(slice);
    }
    let needs_strip = raw.chars().any(|c| {
        c.is_control()
            || c == crate::text::IMPROPER
            || c == crate::text::PROPER
            || c == crate::text::LEGACY_ESCAPE
    });
    if !needs_strip {
        let trimmed = raw.trim();
        let slice = trimmed
            .char_indices()
            .nth(max_chars)
            .map_or(trimmed, |(idx, _)| &trimmed[..idx]);
        return Cow::Borrowed(slice);
    }
    let stripped = crate::text::strip_markers(raw);
    let cleaned: String = stripped.chars().filter(|&c| !c.is_control()).collect();
    let trimmed = cleaned.trim();
    let slice = trimmed
        .char_indices()
        .nth(max_chars)
        .map_or(trimmed, |(idx, _)| &trimmed[..idx]);
    Cow::Owned(slice.to_owned())
}

fn sanitize_input_text(raw: &str, max_chars: usize) -> String {
    sanitize_input_text_cow(raw, max_chars).into_owned()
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

fn is_allowed_tgui_param_key(key: &str) -> bool {
    matches!(
        key,
        "map"
            | "loadout"
            | "id"
            | "uid"
            | "ref"
            | "shuttle_id"
            | "destination"
            | "recipe"
            | "choice"
            | "category"
            | "tab"
            | "mode"
            | "slot"
            | "index"
            | "amount"
            | "dir"
            | "target"
            | "selected"
            | "item"
            | "job"
            | "rank"
            | "dept"
            | "department"
            | "button"
            | "toggle"
            | "page"
            | "filter"
            | "action_type"
            | "freq"
            | "frequency"
            | "channel"
            | "power"
            | "enabled"
            | "locked"
            | "level"
            | "x"
            | "y"
            | "z"
            | "key"
            | "type"
            | "src"
            | "href"
            | "act"
    )
}

/// Strictly filter TGUI action parameters through a non-PII, non-free-text allowlist.
/// Permits only allowlisted keys, scalar values (`bool`, finite `number`, or short string
/// `<= 48` bytes with no `\n`, `\r`, `@`, or control chars), capped at 8 entries.
pub fn filter_safe_tgui_params(
    raw: &serde_json::Map<String, Json>,
) -> Option<serde_json::Map<String, Json>> {
    let mut out = serde_json::Map::new();
    for (k, v) in raw {
        if out.len() >= MAX_TGUI_PARAMS {
            break;
        }
        let k_norm = k.trim().to_ascii_lowercase();
        if !is_allowed_tgui_param_key(&k_norm) || out.contains_key(&k_norm) {
            continue;
        }
        let filtered = match v {
            Json::Bool(b) => Some(Json::Bool(*b)),
            Json::Number(n) => n.as_f64().is_some_and(f64::is_finite).then(|| Json::Number(n.clone())),
            Json::String(s) => {
                if s.len() > MAX_TGUI_PARAM_STR_BYTES
                    || s.contains('\n')
                    || s.contains('\r')
                    || s.contains('@')
                    || s.chars().any(char::is_control)
                {
                    None
                } else {
                    let stripped = crate::text::strip_markers(s);
                    let trimmed = stripped.trim();
                    if trimmed.is_empty()
                        || trimmed.len() > MAX_TGUI_PARAM_STR_BYTES
                        || trimmed.contains('\n')
                        || trimmed.contains('\r')
                        || trimmed.contains('@')
                        || trimmed.chars().any(char::is_control)
                    {
                        None
                    } else {
                        Some(Json::String(trimmed.to_owned()))
                    }
                }
            }
            _ => None,
        };
        if let Some(val) = filtered {
            out.insert(k_norm, val);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Record an anonymous TGUI gameplay action with strictly allowlisted non-PII parameters.
pub fn record_input_tgui(
    tick_ms: u64,
    mob_id: u32,
    window_id: &str,
    interface: &str,
    action: &str,
    raw_params: Option<&serde_json::Map<String, Json>>,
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
    let mut item = json!({
        "t": tick_ms,
        "kind": "tgui",
        "mob_id": mob_id,
        "window_id": clean_win,
        "interface": clean_iface,
        "action": clean_action,
    });
    if let Some(safe_params) = raw_params.and_then(filter_safe_tgui_params) {
        item["params"] = Json::Object(safe_params);
    }
    push_input(item);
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
    let encoded: Arc<str> = Arc::from(snapshot.to_string());
    let changed = LAST_STAT_KEY.with_borrow_mut(|last| {
        if last.as_deref() == Some(encoded.as_ref()) {
            false
        } else {
            *last = Some(Arc::clone(&encoded));
            true
        }
    });
    if changed {
        LATEST_STAT.set(Some(Arc::clone(&encoded)));
        PENDING_STAT.set(Some(encoded));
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
    let mut map = crate::world::mapping_mode::read_live_map_name(vm)
        .unwrap_or_else(|| vm.world_string_var("map_name"));
    if map.is_empty() {
        map = file_map.clone();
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
    let worker_gen = ACTIVE_GENERATION.fetch_add(1, AcqRel) + 1;
    CURRENT_TICKS.store(0, Relaxed);
    CURRENT_BYTES.store(0, Relaxed);
    CURRENT_STARTED_MS.store(started_ms, Relaxed);
    CURRENT_CHAT_COUNT.store(0, Relaxed);
    CURRENT_STAT_COUNT.store(0, Relaxed);
    CURRENT_INPUT_COUNT.store(0, Relaxed);
    CURRENT_UNIQUE_ICONS.store(0, Relaxed);
    CURRENT_ICON_REFS.store(0, Relaxed);
    CURRENT_KEYFRAME_COUNT.store(0, Relaxed);
    CURRENT_BOOKMARK_COUNT.store(0, Relaxed);
    LAST_STAT_KEY.set(None);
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
                // Share row payloads via `Arc<str>` (plus cached icon-ref count) so
                // `baseline` and `latest` avoid deep-cloning unchanged rows or rescanning icons.
                type RowEntry = (Arc<str>, u32);
                type RowMap = BTreeMap<u64, RowEntry>;
                struct DeltaBatch {
                    ticks_json: Vec<u8>,
                    tick_count: usize,
                    start_tick: u32,
                    end_tick: u32,
                    start_wt: f32,
                    end_wt: f32,
                    has_base: bool,
                    markers: Vec<Json>,
                    mobs_dirty: FastHashMap<u32, SampleMob>,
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
                            mobs_dirty: FastHashMap::default(),
                        }
                    }
                    fn clear(&mut self) {
                        self.ticks_json.clear();
                        self.tick_count = 0;
                        self.has_base = false;
                        self.markers.clear();
                        self.mobs_dirty.clear();
                    }
                    fn flush(
                        &mut self,
                        writer: &mut ReplayArchiveWriter<File>,
                        raw_buf: &mut Vec<u8>,
                        mobs_index_buf: &mut Vec<Json>,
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
                        mobs_index_buf.clear();
                        mobs_index_buf.reserve(self.mobs_dirty.len());
                        for m in self.mobs_dirty.values() {
                            mobs_index_buf.push(m.to_json());
                        }
                        writer.write_segment_raw_json(
                            false,
                            self.has_base,
                            self.start_tick,
                            self.end_tick,
                            self.start_wt,
                            self.end_wt,
                            &self.markers,
                            mobs_index_buf,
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

                fn rows_to_map(
                    rows: Vec<String>,
                    prev: Option<&RowMap>,
                    base: Option<&RowMap>,
                    icon_pool: &mut IconResourcePool,
                ) -> Option<RowMap> {
                    let mut map = RowMap::new();
                    for r in rows {
                        let id = row_atom_id(&r)?;
                        let reused = prev
                            .and_then(|m| m.get(&id))
                            .filter(|existing| existing.0.as_ref() == r.as_str())
                            .or_else(|| {
                                base.and_then(|m| m.get(&id))
                                    .filter(|existing| existing.0.as_ref() == r.as_str())
                            });
                        let entry = if let Some(existing) = reused {
                            icon_pool.observe_reused_row(existing.1);
                            (Arc::clone(&existing.0), existing.1)
                        } else {
                            let refs = icon_pool.observe_new_row(&r);
                            (Arc::<str>::from(r), refs)
                        };
                        map.insert(id, entry);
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
                                out.extend_from_slice(r.0.as_bytes());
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
                        let unchanged = prev
                            .get(id)
                            .is_some_and(|old| {
                                Arc::ptr_eq(&old.0, &row.0) || old.0.as_ref() == row.0.as_ref()
                            });
                        if !unchanged {
                            put.push(row.0.as_ref());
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
                let mut icon_pool = IconResourcePool::default();
                let mut latest_z_levels: Vec<ReplayZLevelMeta> = initial_z_levels;
                let mut latest_round_meta: Option<RoundMeta> = None;
                let mut track_chat_counts: Vec<u64> = vec![0; tracks.len()];
                let mut track_keyframe_counts: Vec<u64> = vec![0; tracks.len()];
                let mut track_bookmark_counts: Vec<u64> = vec![0; tracks.len()];
                let mut batches: Vec<DeltaBatch> = (0..tracks.len()).map(|_| DeltaBatch::new()).collect();
                let mut worker_mobs: BTreeMap<u32, SampleMob> = BTreeMap::new();
                let mut mobs_gen: u64 = 0;
                let mut mob_states_gen: u64 = 0;
                let mut last_mobs_gen: Vec<u64> = vec![0; tracks.len()];
                let mut last_mob_states_gen: Vec<u64> = vec![0; tracks.len()];
                let mut raw_buf: Vec<u8> = Vec::with_capacity(256 * 1024);
                let mut mobs_buf: Vec<u8> = Vec::with_capacity(16 * 1024);
                mobs_buf.extend_from_slice(b"[]");
                let mut mob_states_buf: Vec<u8> = Vec::with_capacity(4096);
                let mut mobs_index_buf: Vec<Json> = Vec::new();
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
                    if let Some(rm) = sample.round_meta {
                        latest_round_meta = Some(rm);
                    }
                    for (k, v) in &sample.events {
                        if *k == "chat" {
                            let track_idx = usize::from(v["vis"] == "admin");
                            if let Some(cnt) = track_chat_counts.get_mut(track_idx) {
                                *cnt = cnt.saturating_add(1);
                            }
                        } else if *k == "markers" && v["kind"] == "bookmark" {
                            let track_idx = usize::from(v["vis"] == "admin");
                            if let Some(cnt) = track_bookmark_counts.get_mut(track_idx) {
                                *cnt = cnt.saturating_add(1);
                            }
                        }
                    }
                    let mut delta_ops: Vec<((i32, i32, i32), bool, Option<RowMap>)> =
                        Vec::with_capacity(sample.chunks.len());
                    let mut newly_baselined: HashSet<(i32, i32, i32)> = HashSet::new();

                    for Chunk { i, rows } in sample.chunks {
                        let next_map = rows_to_map(
                            rows,
                            latest.get(&i),
                            baseline.get(&i),
                            &mut icon_pool,
                        )
                        .unwrap_or_default();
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
                    if !sample.mobs.upserts.is_empty() || !sample.mobs.removed.is_empty() {
                        for id in &sample.mobs.removed {
                            worker_mobs.remove(id);
                        }
                        for m in &sample.mobs.upserts {
                            worker_mobs.insert(m.id, m.clone());
                        }
                        mobs_buf.clear();
                        mobs_buf.push(b'[');
                        for (idx_m, m) in worker_mobs.values().enumerate() {
                            if idx_m > 0 {
                                mobs_buf.push(b',');
                            }
                            m.write_json(&mut mobs_buf)?;
                        }
                        mobs_buf.push(b']');
                        mobs_gen = mobs_gen.wrapping_add(1);
                    }
                    if let Some(states) = sample.mob_states {
                        mob_states_buf.clear();
                        if !states.is_empty() {
                            mob_states_buf.push(b'[');
                            for (idx_s, st) in states.iter().enumerate() {
                                if idx_s > 0 {
                                    mob_states_buf.push(b',');
                                }
                                st.write_json(&mut mob_states_buf)?;
                            }
                            mob_states_buf.push(b']');
                        }
                        mob_states_gen = mob_states_gen.wrapping_add(1);
                    }

                    let mut written_bytes = 0u64;
                    if sample.key {
                        // Flush any accumulated delta batch before emitting the keyframe.
                        for (n, (_, writer)) in tracks.iter_mut().enumerate() {
                            batches[n].flush(writer, &mut raw_buf, &mut mobs_index_buf)?;
                        }
                        // Build keyframe diff entries against `baseline` (Segment 0 is the
                        // initial baseline itself; subsequent keyframes set `from_base: true`).
                        let from_base = has_written_keyframe;
                        mobs_index_buf.clear();
                        if !from_base {
                            mobs_index_buf.reserve(worker_mobs.len());
                            for m in worker_mobs.values() {
                                mobs_index_buf.push(m.to_json());
                            }
                        } else if !sample.mobs.upserts.is_empty() {
                            mobs_index_buf.reserve(sample.mobs.upserts.len());
                            for m in &sample.mobs.upserts {
                                mobs_index_buf.push(m.to_json());
                            }
                        }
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
                                    last_mobs_gen[n] = mobs_gen;
                                    if !mob_states_buf.is_empty() {
                                        raw_buf.extend_from_slice(b",\"mob_states\":");
                                        raw_buf.extend_from_slice(&mob_states_buf);
                                    }
                                    last_mob_states_gen[n] = mob_states_gen;
                                    if !sample.player_hud.is_empty() {
                                        raw_buf.extend_from_slice(b",\"player_hud\":");
                                        write_player_hud_json(&mut raw_buf, &sample.player_hud)?;
                                    }
                                    if let Some(stat) = sample.statpanels.as_ref() {
                                        raw_buf.extend_from_slice(b",\"statpanels\":");
                                        raw_buf.extend_from_slice(stat.as_bytes());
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
                                    if is_first_part { &mobs_index_buf } else { &[] },
                                    &raw_buf,
                                )?;
                                if part_key {
                                    track_keyframe_counts[n] =
                                        track_keyframe_counts[n].saturating_add(1);
                                }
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

                            let mobs_changed = last_mobs_gen[n] != mobs_gen;
                            if mobs_changed {
                                tick_buf.extend_from_slice(b",\"mobs\":");
                                tick_buf.extend_from_slice(&mobs_buf);
                                last_mobs_gen[n] = mobs_gen;
                            }
                            if !mob_states_buf.is_empty()
                                && last_mob_states_gen[n] != mob_states_gen
                            {
                                tick_buf.extend_from_slice(b",\"mob_states\":");
                                tick_buf.extend_from_slice(&mob_states_buf);
                                last_mob_states_gen[n] = mob_states_gen;
                            } else if mob_states_buf.is_empty() {
                                last_mob_states_gen[n] = mob_states_gen;
                            }
                            if !sample.player_hud.is_empty() {
                                tick_buf.extend_from_slice(b",\"player_hud\":");
                                write_player_hud_json(&mut tick_buf, &sample.player_hud)?;
                            }
                            if let Some(stat) = sample.statpanels.as_ref() {
                                tick_buf.extend_from_slice(b",\"statpanels\":");
                                tick_buf.extend_from_slice(stat.as_bytes());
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
                                batch.flush(writer, &mut raw_buf, &mut mobs_index_buf)?;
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
                            for m in &sample.mobs.upserts {
                                batch.mobs_dirty.insert(m.id, m.clone());
                            }

                            let should_flush = batch.tick_count >= DELTA_BATCH_MAX_TICKS
                                || (batch.end_wt - batch.start_wt) >= DELTA_BATCH_MAX_WT
                                || batch.ticks_json.len() >= DELTA_BATCH_MAX_RAW_BYTES;
                            if should_flush {
                                batch.flush(writer, &mut raw_buf, &mut mobs_index_buf)?;
                            }
                            if let Ok(pos) = writer.output().stream_position() {
                                written_bytes = written_bytes.saturating_add(pos);
                            }
                        }
                    }

                    if ACTIVE_GENERATION.load(Acquire) == worker_gen {
                        let istats = icon_pool.stats();
                        CURRENT_TICKS.store(sample.tick, Relaxed);
                        CURRENT_BYTES.store(written_bytes, Relaxed);
                        CURRENT_UNIQUE_ICONS.store(istats.unique_icons, Relaxed);
                        CURRENT_ICON_REFS.store(istats.total_icon_refs, Relaxed);
                        CURRENT_KEYFRAME_COUNT
                            .store(track_keyframe_counts.first().copied().unwrap_or(0), Relaxed);
                        CURRENT_BOOKMARK_COUNT
                            .store(track_bookmark_counts.first().copied().unwrap_or(0), Relaxed);
                    }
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
                                if ACTIVE_GENERATION.load(Acquire) == worker_gen {
                                    ACTIVE.store(false, Release);
                                }
                                break;
                            }
                        }
                    }
                }
                for (n, (_, writer)) in tracks.iter_mut().enumerate() {
                    batches[n].flush(writer, &mut raw_buf, &mut mobs_index_buf)?;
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
                let final_icon_stats = icon_pool.stats();
                for (n, (pending, mut writer)) in tracks.into_iter().enumerate() {
                    if !latest_z_levels.is_empty() {
                        writer.set_z_levels(&latest_z_levels);
                    }
                    let chat_cnt = track_chat_counts.get(n).copied().unwrap_or(0);
                    let mut meta_val = if let Some(rm) = &latest_round_meta {
                        rm.to_json(chat_cnt)
                    } else if chat_cnt > 0 {
                        json!({ "chat_count": chat_cnt })
                    } else {
                        json!({})
                    };
                    if let Some(obj) = meta_val.as_object_mut() {
                        obj.insert(
                            "unique_icons".to_string(),
                            json!(final_icon_stats.unique_icons),
                        );
                        obj.insert(
                            "total_icon_refs".to_string(),
                            json!(final_icon_stats.total_icon_refs),
                        );
                        obj.insert(
                            "icon_dedup_ratio".to_string(),
                            json!(final_icon_stats.icon_dedup_ratio),
                        );
                        obj.insert(
                            "keyframe_count".to_string(),
                            json!(track_keyframe_counts.get(n).copied().unwrap_or(0)),
                        );
                        obj.insert(
                            "bookmark_count".to_string(),
                            json!(track_bookmark_counts.get(n).copied().unwrap_or(0)),
                        );
                    }
                    writer.set_round_meta(meta_val);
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
                if ACTIVE_GENERATION.load(Acquire) == worker_gen {
                    ACTIVE.store(false, Release);
                }
            }
            result
        })?;
    let stat_sym = vm.sym_opt("stat");
    let telemetry_syms = MobTelemetrySyms::from_vm(vm);
    CAP.set(Some(Capture {
        name: round,
        file_map,
        sealed,
        queued,
        tx,
        terminal,
        io,
        revisions: FastHashMap::default(),
        last_world_dims: (vm.maxx, vm.maxy, vm.maxz),
        row_cache: world::view::ReplayRowCache::default(),
        stat_sym,
        telemetry_syms,
        hud_sample_seq: 0,
        last_hud_hashes: FastHashMap::default(),
        hud_cache: FastHashMap::default(),
        empty_hud_items: Arc::new(Vec::new()),
        empty_str: Arc::from(""),
        area_name_cache: FastHashMap::default(),
        item_name_cache: FastHashMap::default(),
        mob_cache: FastHashMap::default(),
        mob_scan_gen: 0,
        worker_mob_count: 0,
        last_mob_states: Vec::new(),
        mob_states_synced: false,
        active_z: BTreeSet::new(),
        scan_cursor: 0,
        tier1_cursor: (i32::MIN, i32::MIN, i32::MIN),
        tier2_cursor: (i32::MIN, i32::MIN, i32::MIN),
        pending_vacated_chunks: VecDeque::new(),
        player_chunks: FastHashMap::default(),
        scratch_visited: FastHashSet::default(),
        scratch_tier1: Vec::new(),
        scratch_tier2: Vec::new(),
        scratch_next_player_chunks: FastHashMap::default(),
        scratch_player_mob_clients: Vec::new(),
        scratch_hud_combat: FastHashMap::default(),
        scratch_mob_states: Vec::new(),
        dead: FastHashSet::default(),
        next: f32::NEG_INFINITY,
        key: f32::NEG_INFINITY,
        z_levels_captured: z_levels_captured_at_start,
        z_levels_maxz: z_levels_maxz_at_start,
        station_z_seeded: false,
        peak_players: vm.clients.len() as u32,
        seen_players: FastHashSet::default(),
        last_round_meta: None,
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

fn fallback_status_panel(vm: &mut Vm, mob_count: usize) -> Arc<str> {
    let mut map = crate::world::mapping_mode::read_live_map_name(vm)
        .unwrap_or_else(|| vm.world_string_var("map_name"));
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
    Arc::from(
        json!({
            "active": "Status",
            "panels": [{"name": "Status", "lines": lines}],
        })
        .to_string(),
    )
}

fn replay_obj_display_name_cached(
    vm: &Vm,
    id: ObjId,
    cache: &mut FastHashMap<ObjId, CachedItemName>,
    empty_str: &Arc<str>,
) -> Arc<str> {
    let Some(obj) = vm.obj(id) else {
        return Arc::clone(empty_str);
    };
    let visual_rev = obj.vars.rev();
    if let Some(cached) = cache.get(&id) {
        if cached.birth == obj.birth && cached.visual_rev == visual_rev {
            return Arc::clone(&cached.name);
        }
    }
    let name: Arc<str> = if let Some(Value::Text(t)) = obj.vars.get_sym(sym::NAME) {
        let s = sanitize_input_text_cow(t.as_str(), 64);
        if !s.is_empty() {
            Arc::from(s.as_ref())
        } else {
            let fallback =
                sanitize_input_text_cow(vm.type_path(obj.ty).rsplit('/').next().unwrap_or(""), 64);
            if fallback.is_empty() {
                Arc::clone(empty_str)
            } else {
                Arc::from(fallback.as_ref())
            }
        }
    } else {
        let fallback =
            sanitize_input_text_cow(vm.type_path(obj.ty).rsplit('/').next().unwrap_or(""), 64);
        if fallback.is_empty() {
            Arc::clone(empty_str)
        } else {
            Arc::from(fallback.as_ref())
        }
    };
    if cache.len() >= 1024 && !cache.contains_key(&id) {
        cache.clear();
    }
    cache.insert(
        id,
        CachedItemName {
            birth: obj.birth,
            visual_rev,
            name: Arc::clone(&name),
        },
    );
    name
}

fn hash_hud_items(items: &[ReplayHudItem]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= u64::from(b);
            *h = h.wrapping_mul(0x100000001b3);
        }
        *h ^= 0xff;
        *h = h.wrapping_mul(0x100000001b3);
    };
    mix(&mut h, &(items.len() as u64).to_le_bytes());
    for item in items {
        mix(&mut h, &item.id.to_le_bytes());
        mix(&mut h, item.name.as_bytes());
        mix(&mut h, item.screen_loc.as_bytes());
        if let Some(st) = &item.icon_state {
            mix(&mut h, st.as_bytes());
        } else {
            mix(&mut h, b"");
        }
    }
    h
}

fn infer_combat_mode_from_hud(items: &[ReplayHudItem]) -> Option<bool> {
    for h in items {
        let nl = h.name.to_ascii_lowercase();
        let sl = h.icon_state.as_deref().unwrap_or("").to_ascii_lowercase();
        if nl.contains("combat") || sl.contains("combat") {
            if sl == "combat_on"
                || sl == "combat"
                || (sl != "combat_off"
                    && (sl.contains("on")
                        || sl.contains("active")
                        || sl.contains("enabled")
                        || sl.contains("harm")))
            {
                return Some(true);
            } else if sl == "combat_off" || sl.contains("off") || sl.ends_with('0') {
                return Some(false);
            }
        }
    }
    None
}

/// Collect compact interactive HUD items from a connected player's `client.screen`,
/// using `DmList::watch_items` + `VarStore::watch_hud` so unchanged client HUDs hit
/// an O(1), zero-allocation cache fast path on steady ticks.
fn collect_player_hud_items_cached(
    vm: &Vm,
    client_id: ObjId,
    hud_cache: &mut FastHashMap<ObjId, CachedClientHud>,
    empty_hud_items: &Arc<Vec<ReplayHudItem>>,
) -> (Arc<Vec<ReplayHudItem>>, u64, Option<bool>) {
    let Some(Value::List(list)) = vm.obj(client_id).and_then(|c| c.vars.get_sym(sym::SCREEN)) else {
        hud_cache.remove(&client_id);
        return (Arc::clone(empty_hud_items), hash_hud_items(&[]), None);
    };
    if let Some(cached) = hud_cache.get(&client_id) {
        if cached.valid.get() && cached.list.upgrade().is_some_and(|l| Rc::ptr_eq(&l, list)) {
            return (
                Arc::clone(&cached.items),
                cached.hash,
                cached.combat_fallback,
            );
        }
    }

    let mut seen: FastHashSet<u32> = FastHashSet::default();
    let mut items: Vec<ReplayHudItem> = Vec::new();
    let mut can_watch = true;

    let mut collect_from = |screen_items: &[Value]| {
        for item_id in screen_items.iter().filter_map(Value::as_ref) {
            if !seen.insert(item_id.0) {
                continue;
            }
            let Some(obj) = vm.obj(item_id) else {
                can_watch = false;
                continue;
            };
            if obj.vars.rev() == crate::interp::VarStore::LAST_REV {
                can_watch = false;
            }
            if !obj.kind.is_movable() {
                continue;
            }
            if obj
                .vars
                .get_sym(sym::INVISIBILITY)
                .and_then(Value::as_num)
                .is_some_and(|n| n >= 101.0)
            {
                continue;
            }
            if obj
                .vars
                .get_sym(sym::MOUSE_OPACITY)
                .and_then(Value::as_num)
                == Some(0.0)
            {
                continue;
            }
            let Some(Value::Text(loc_t)) = obj.vars.get_sym(sym::SCREEN_LOC) else {
                continue;
            };
            let screen_loc = sanitize_input_text_cow(loc_t.as_str(), 48);
            if screen_loc.is_empty() {
                continue;
            }
            let Some(Value::Text(name_t)) = obj.vars.get_sym(sym::NAME) else {
                continue;
            };
            let name = sanitize_input_text_cow(name_t.as_str(), 64);
            if name.is_empty() {
                continue;
            }
            let icon_state = match obj.vars.get_sym(sym::ICON_STATE) {
                Some(Value::Text(st_t)) => {
                    let s = sanitize_input_text_cow(st_t.as_str(), 64);
                    (!s.is_empty()).then(|| s.into_owned())
                }
                _ => None,
            };
            items.push(ReplayHudItem {
                id: u64::from(item_id.0),
                name: name.into_owned(),
                screen_loc: screen_loc.into_owned(),
                icon_state,
            });
        }
    };

    let installed_watch = if let Ok(mut screen_mut) = list.try_borrow_mut() {
        collect_from(&screen_mut.items);
        if can_watch {
            let valid = Rc::new(Cell::new(true));
            screen_mut.watch_items(&valid);
            for &id_raw in &seen {
                if let Some(obj) = vm.obj(ObjId(id_raw)) {
                    obj.vars.watch_hud(&valid);
                }
            }
            Some(valid)
        } else {
            None
        }
    } else if let Ok(screen) = list.try_borrow() {
        collect_from(&screen.items);
        None
    } else {
        hud_cache.remove(&client_id);
        return (Arc::clone(empty_hud_items), hash_hud_items(&[]), None);
    };

    items.sort_by(|a, b| a.id.cmp(&b.id).then_with(|| a.screen_loc.cmp(&b.screen_loc)));
    items.truncate(MAX_HUD_ITEMS_PER_PLAYER);
    let hash = hash_hud_items(&items);
    let combat_fallback = infer_combat_mode_from_hud(&items);
    let items_arc = if items.is_empty() {
        Arc::clone(empty_hud_items)
    } else {
        Arc::new(items)
    };

    if let Some(valid) = installed_watch {
        hud_cache.insert(
            client_id,
            CachedClientHud {
                list: Rc::downgrade(list),
                valid,
                items: Arc::clone(&items_arc),
                hash,
                combat_fallback,
            },
        );
    } else {
        hud_cache.remove(&client_id);
    }

    (items_arc, hash, combat_fallback)
}

/// Game-agnostic read of standard DM player mob state variables (`health`, `stat`,
/// `combat_mode`, `active_hand`, `held_items`, `pulling`, `buckled`). Never assumes
/// codebase-specific type paths; missing or null vars are omitted cleanly.
fn collect_player_mob_state(
    vm: &Vm,
    syms: &MobTelemetrySyms,
    mob_id: ObjId,
    hud_combat_fallback: Option<bool>,
    item_name_cache: &mut FastHashMap<ObjId, CachedItemName>,
    empty_str: &Arc<str>,
) -> Option<SampleMobState> {
    let o = vm.obj(mob_id)?;
    let health = syms
        .health
        .and_then(|s| o.vars.get_sym(s))
        .and_then(Value::as_num)
        .filter(|n| n.is_finite())
        .map(|n| (f64::from(n) * 100.0).round() / 100.0);
    let stat = syms
        .stat
        .and_then(|s| o.vars.get_sym(s))
        .and_then(Value::as_num)
        .filter(|n| n.is_finite())
        .map(|n| n.round() as i32);

    let mut combat_mode = match syms.combat_mode.and_then(|s| o.vars.get_sym(s)) {
        Some(Value::Num(n)) if n.is_finite() => Some(*n != 0.0),
        Some(Value::Null) | None => None,
        Some(other) => Some(other.truthy()),
    };
    if combat_mode.is_none() {
        if let Some(Value::Text(t)) = syms.a_intent.and_then(|s| o.vars.get_sym(s)) {
            let trimmed = t.as_str().trim();
            combat_mode = if trimmed.eq_ignore_ascii_case("harm") {
                Some(true)
            } else if trimmed.eq_ignore_ascii_case("help")
                || trimmed.eq_ignore_ascii_case("disarm")
                || trimmed.eq_ignore_ascii_case("grab")
            {
                Some(false)
            } else {
                None
            };
        }
    }
    if combat_mode.is_none() {
        combat_mode = hud_combat_fallback;
    }

    let active_hand: Option<Cow<'static, str>> =
        match syms.active_hand.and_then(|s| o.vars.get_sym(s)) {
            Some(Value::Text(t)) => {
                let s = sanitize_input_text_cow(t.as_str(), 24);
                if s.is_empty() {
                    None
                } else if s.as_ref() == "left" {
                    Some(Cow::Borrowed("left"))
                } else if s.as_ref() == "right" {
                    Some(Cow::Borrowed("right"))
                } else {
                    Some(Cow::Owned(s.into_owned()))
                }
            }
            Some(Value::Num(n)) if n.is_finite() => Some(Cow::Owned((n.round() as i32).to_string())),
            _ => None,
        }
        .or_else(|| match syms.active_hand_index.and_then(|s| o.vars.get_sym(s)) {
            Some(Value::Num(n)) if n.is_finite() => match n.round() as i32 {
                0 | 1 => Some(Cow::Borrowed("left")),
                2 => Some(Cow::Borrowed("right")),
                k if k >= 3 => Some(Cow::Owned(format!("hand_{k}"))),
                _ => None,
            },
            Some(Value::Text(t)) => {
                let s = sanitize_input_text_cow(t.as_str(), 24);
                (!s.is_empty()).then(|| Cow::Owned(s.into_owned()))
            }
            _ => None,
        });

    let mut held_items: Vec<SampleHeldItem> = Vec::new();
    if let Some(Value::List(list)) = syms.held_items.and_then(|s| o.vars.get_sym(s)) {
        if let Ok(b) = list.try_borrow() {
            for (idx, val) in b.items.iter().enumerate().take(8) {
                let Some(item_id) = val.as_ref() else {
                    continue;
                };
                if vm.obj(item_id).is_none() {
                    continue;
                }
                let name = replay_obj_display_name_cached(vm, item_id, item_name_cache, empty_str);
                if name.is_empty() {
                    continue;
                }
                let slot = match idx {
                    0 => Some(Cow::Borrowed("left")),
                    1 => Some(Cow::Borrowed("right")),
                    k => Some(Cow::Owned(format!("hand_{}", k + 1))),
                };
                held_items.push(SampleHeldItem {
                    id: u64::from(item_id.0),
                    name,
                    slot,
                });
            }
        }
    }
    if held_items.is_empty() {
        for (sym_opt, slot_name) in [(syms.l_hand, "left"), (syms.r_hand, "right")] {
            if let Some(item_id) = sym_opt
                .and_then(|s| o.vars.get_sym(s))
                .and_then(Value::as_ref)
            {
                if vm.obj(item_id).is_some() {
                    let name =
                        replay_obj_display_name_cached(vm, item_id, item_name_cache, empty_str);
                    if !name.is_empty() {
                        held_items.push(SampleHeldItem {
                            id: u64::from(item_id.0),
                            name,
                            slot: Some(Cow::Borrowed(slot_name)),
                        });
                    }
                }
            }
        }
    }

    let pulling = syms
        .pulling
        .and_then(|s| o.vars.get_sym(s))
        .and_then(Value::as_ref)
        .filter(|id| vm.obj(*id).is_some())
        .map(|id| u64::from(id.0));
    let buckled = syms
        .buckled
        .and_then(|s| o.vars.get_sym(s))
        .and_then(Value::as_ref)
        .filter(|id| vm.obj(*id).is_some())
        .map(|id| u64::from(id.0));

    let state = SampleMobState {
        mob_id: u64::from(mob_id.0),
        health,
        stat,
        combat_mode,
        active_hand,
        held_items,
        pulling,
        buckled,
    };
    (!state.is_empty()).then_some(state)
}

#[inline]
fn find_non_empty_text(val: Option<&Value>) -> Option<(&crate::text::Text, &str)> {
    let Value::Text(t) = val? else {
        return None;
    };
    if t.is_empty() {
        return None;
    }
    let trimmed = t.as_str().trim();
    (!trimmed.is_empty()).then_some((t, trimmed))
}

fn push_pending_vacated(queue: &mut VecDeque<(i32, i32, i32)>, ch: (i32, i32, i32)) {
    if queue.contains(&ch) {
        return;
    }
    if queue.len() >= MAX_PENDING_VACATED_CHUNKS {
        queue.pop_front();
    }
    queue.push_back(ch);
}

fn sample(vm: &mut Vm, finishing: bool) {
    let mut worker_dead = false;
    CAP.with_borrow_mut(|slot| {
        let Some(c) = slot else { return };
        if vm.time < c.next && !finishing {
            return;
        }
        let Some(cfg) = sample_config() else { return };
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
        // Strict main-thread chunk-capture budget so 5 Hz replay ticks never push a
        // 50ms server tick over budget while guaranteeing fair forward progress.
        let chunk_budget = if has_unscanned_baseline {
            Duration::from_micros(2500)
        } else if key {
            Duration::from_micros(2000)
        } else {
            Duration::from_micros(1500)
        };

        let mut next_tier1_cursor = c.tier1_cursor;
        let mut next_tier2_cursor = c.tier2_cursor;
        let mut next_scan_cursor = c.scan_cursor;

        c.scratch_player_mob_clients.clear();
        if total_active_chunks > 0 && per_z > 0 && chunks_x > 0 && chunks_y > 0 {
            c.scratch_visited.clear();
            c.scratch_tier1.clear();
            c.scratch_tier2.clear();
            c.scratch_next_player_chunks.clear();

            for &client_id in vm.clients.keys() {
                if let Some(co) = vm.obj(client_id) {
                    let mob = co.vars.get_sym(sym::MOB).and_then(Value::as_ref);
                    let eye = co.vars.get_sym(sym::EYE).and_then(Value::as_ref);
                    if cfg.include_inputs {
                        if let Some(m) = mob {
                            if vm.obj(m).is_some() {
                                c.scratch_player_mob_clients.push((m, client_id));
                            }
                        }
                    }
                    let mut record_target = |target: ObjId| {
                        let Some((x, y, z)) = vm.coords(target) else {
                            return;
                        };
                        if !(1..=vm.maxz).contains(&z) || (large_map && !c.active_z.contains(&z)) {
                            return;
                        }
                        let cx = (x - 1).div_euclid(16).clamp(0, chunks_x - 1);
                        let cy = (y - 1).div_euclid(16).clamp(0, chunks_y - 1);
                        let ch = (z, cx, cy);
                        if let Some(&old_ch) = c.player_chunks.get(&target) {
                            if old_ch != ch {
                                push_pending_vacated(&mut c.pending_vacated_chunks, old_ch);
                            }
                        }
                        c.scratch_tier1.push(ch);
                        c.scratch_next_player_chunks.insert(target, ch);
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
                                    c.scratch_tier2.push((z, nx, ny));
                                }
                            }
                        }
                    };
                    if let Some(m) = mob {
                        record_target(m);
                    }
                    if let Some(e) = eye {
                        if Some(e) != mob {
                            record_target(e);
                        }
                    }
                }
            }
            // Any player mob that left the active map or disconnected still gets its
            // previous chunk queued for rescan so no stale body lingers behind.
            for (&old_id, &old_ch) in &c.player_chunks {
                if !c.scratch_next_player_chunks.contains_key(&old_id) {
                    let (oz, ocx, ocy) = old_ch;
                    if (1..=vm.maxz).contains(&oz)
                        && (0..chunks_x).contains(&ocx)
                        && (0..chunks_y).contains(&ocy)
                        && (!large_map || c.active_z.contains(&oz))
                    {
                        push_pending_vacated(&mut c.pending_vacated_chunks, old_ch);
                    }
                }
            }
            std::mem::swap(&mut c.player_chunks, &mut c.scratch_next_player_chunks);

            // Include all carried-over vacated player chunks in Tier 1 so they rotate fairly
            // alongside active player chunks and never drop until captured.
            for &vac in &c.pending_vacated_chunks {
                let (vz, vcx, vcy) = vac;
                if (1..=vm.maxz).contains(&vz)
                    && (0..chunks_x).contains(&vcx)
                    && (0..chunks_y).contains(&vcy)
                    && (!large_map || c.active_z.contains(&vz))
                {
                    c.scratch_tier1.push(vac);
                }
            }

            // Tier 1: Capture dirty chunks containing active players (and any chunk a player
            // recently left) with a fair rotating coordinate cursor and strict time budget
            // (after a guaranteed minimum floor of rebuilt chunks so no player ever starves).
            let mut tier1_budget_hit = false;
            if !c.scratch_tier1.is_empty() {
                c.scratch_tier1.sort_unstable();
                c.scratch_tier1.dedup();
                let len = c.scratch_tier1.len();
                let start = c.scratch_tier1.partition_point(|&ch| ch < c.tier1_cursor) % len;
                let mut rebuilt_tier1 = 0usize;
                for step in 0..len {
                    let idx = (start + step) % len;
                    let i @ (z, cx, cy) = c.scratch_tier1[idx];
                    if !c.scratch_visited.insert(i) {
                        continue;
                    }
                    let rev = vm.grid.chunk_rev(z, cx, cy);
                    if c.revisions.get(&i) == Some(&rev) {
                        continue;
                    }
                    if large_map
                        && !finishing
                        && rebuilt_tier1 >= TIER1_MIN_CHUNKS_PER_SAMPLE
                        && sample_start.elapsed() >= chunk_budget
                    {
                        next_tier1_cursor = i;
                        tier1_budget_hit = true;
                        break;
                    }
                    let rows = c.row_cache.replay_rows(vm, z, cx, cy, large_map);
                    if !large_map || !rows.is_empty() || c.revisions.contains_key(&i) {
                        chunks.push(Chunk { i, rows });
                    }
                    updates.push((i, rev));
                    rebuilt_tier1 += 1;
                    next_tier1_cursor = c.scratch_tier1[(idx + 1) % len];
                }
            }

            // Tier 2: Capture dirty chunks in the immediate 3x3 neighborhood around players
            // using a rotating cursor while sample budget remains.
            let mut budget_hit =
                tier1_budget_hit || (large_map && !finishing && sample_start.elapsed() >= chunk_budget);
            if !budget_hit && !c.scratch_tier2.is_empty() {
                c.scratch_tier2.sort_unstable();
                c.scratch_tier2.dedup();
                let len = c.scratch_tier2.len();
                let start = c.scratch_tier2.partition_point(|&ch| ch < c.tier2_cursor) % len;
                for step in 0..len {
                    if large_map && !finishing && sample_start.elapsed() >= chunk_budget {
                        next_tier2_cursor = c.scratch_tier2[(start + step) % len];
                        budget_hit = true;
                        break;
                    }
                    let idx = (start + step) % len;
                    let i @ (z, cx, cy) = c.scratch_tier2[idx];
                    if !c.scratch_visited.insert(i) {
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
                    next_tier2_cursor = c.scratch_tier2[(idx + 1) % len];
                }
            }

            // Tier 3: Round-robin background sweep across the rest of the active Z-levels.
            if !budget_hit {
                let start_idx = if large_map {
                    c.scan_cursor % total_active_chunks
                } else {
                    0
                };
                let mut visited = 0usize;
                while visited < total_active_chunks {
                    if large_map && !finishing && sample_start.elapsed() >= chunk_budget {
                        break;
                    }
                    let idx = (start_idx + visited) % total_active_chunks;
                    visited += 1;
                    let z = z_list[idx / per_z];
                    let rem = idx % per_z;
                    let cy = (rem / chunks_x as usize) as i32;
                    let cx = (rem % chunks_x as usize) as i32;
                    let i = (z, cx, cy);
                    if !c.scratch_visited.insert(i) {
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
                    if large_map && !finishing && sample_start.elapsed() >= chunk_budget {
                        break;
                    }
                }
                if large_map {
                    next_scan_cursor = (start_idx + visited) % total_active_chunks;
                }
            }
            c.row_cache.finish_sample();
        } else if cfg.include_inputs {
            for &client_id in vm.clients.keys() {
                if let Some(mob_id) = vm.client_mob(client_id) {
                    c.scratch_player_mob_clients.push((mob_id, client_id));
                }
            }
        }

        // Explicit empty replacements clear tiles lost when DM shrinks a map; skip scanning
        // `revisions` completely when world dimensions did not shrink.
        let (prev_maxx, prev_maxy, prev_maxz) = c.last_world_dims;
        let removed: Vec<(i32, i32, i32)> =
            if vm.maxx < prev_maxx || vm.maxy < prev_maxy || vm.maxz < prev_maxz {
                c.revisions
                    .keys()
                    .copied()
                    .filter(|&(z, cx, cy)| z > vm.maxz || cx * 16 >= vm.maxx || cy * 16 >= vm.maxy)
                    .collect()
            } else {
                Vec::new()
            };
        chunks.extend(removed.iter().map(|&i| Chunk { i, rows: vec![] }));

        let stat_sym = c.stat_sym.or_else(|| {
            let s = vm.sym_opt("stat");
            c.stat_sym = s;
            s
        });
        let mut player_hud: Vec<SamplePlayerHud> = Vec::new();
        let mut hud_hash_updates: Vec<(u32, Option<u64>)> = Vec::new();
        c.scratch_hud_combat.clear();
        if cfg.include_inputs {
            c.telemetry_syms.refresh(vm);
            if c.hud_cache.len() > vm.clients.len() {
                c.hud_cache.retain(|cid, _| vm.clients.contains_key(cid));
            }
            c.scratch_player_mob_clients
                .sort_unstable_by_key(|&(mob_id, _)| mob_id.0);
            c.scratch_player_mob_clients
                .dedup_by_key(|(mob_id, _)| mob_id.0);
            let force_hud_keyframe =
                key || c.hud_sample_seq == 0 || (c.hud_sample_seq % HUD_KEYFRAME_EVERY_FRAMES == 0);
            for i in 0..c.scratch_player_mob_clients.len() {
                let (mob_id, client_id) = c.scratch_player_mob_clients[i];
                let (items, hash, combat_fallback) = collect_player_hud_items_cached(
                    vm,
                    client_id,
                    &mut c.hud_cache,
                    &c.empty_hud_items,
                );
                let prev_hash = c.last_hud_hashes.get(&mob_id.0).copied();
                let is_empty = items.is_empty();
                let should_emit = if is_empty {
                    prev_hash.is_some()
                } else {
                    force_hud_keyframe || prev_hash != Some(hash)
                };
                if should_emit {
                    player_hud.push(SamplePlayerHud {
                        mob_id: u64::from(mob_id.0),
                        items,
                    });
                }
                hud_hash_updates.push((mob_id.0, (!is_empty).then_some(hash)));
                c.scratch_hud_combat.insert(mob_id, combat_fallback);
            }
        }

        // Scan world mobs incrementally: reuse cached `Arc<str>` names/keys/areas via visual
        // revisions & Text pointer identity, emit only changed/new/removed mob deltas to the
        // worker, and serialize JSON strictly on the background worker thread.
        c.mob_scan_gen = c.mob_scan_gen.wrapping_add(1);
        let scan_gen = c.mob_scan_gen;
        let mut seen_worker_mobs = 0usize;
        let mut active_mob_count = 0usize;
        let mut mob_upserts: Vec<SampleMob> = Vec::new();
        let mut mob_commits: Vec<MobCacheCommit> = Vec::new();
        c.scratch_mob_states.clear();

        for id in vm.world_by_kind[Kind::Mob as usize].iter() {
            let Some(o) = vm.obj(id) else {
                continue;
            };
            let Some(loc_id) = o.loc else {
                continue;
            };
            let turf = match vm.obj(loc_id) {
                Some(lo) if lo.kind == Kind::Turf => lo,
                _ => match vm.turf_of(id).and_then(|tid| vm.obj(tid)) {
                    Some(t) => t,
                    None => continue,
                },
            };
            let (x, y, z) = turf.xyz;
            if large_map && !c.active_z.contains(&z) {
                continue;
            }
            active_mob_count += 1;

            let visual_rev = o.vars.rev();
            let area_obj = turf
                .loc
                .and_then(|aid| vm.obj(aid).filter(|ao| ao.kind == Kind::Area).map(|ao| (aid, ao)));
            let (area_id, area_birth, area_rev) = match area_obj {
                Some((aid, ao)) => (Some(aid), ao.birth, ao.vars.rev()),
                None => (None, ObjId(0), 0),
            };

            let dead = stat_sym
                .and_then(|s| o.vars.get_sym(s))
                .and_then(Value::as_num)
                .is_some_and(|n| n >= 2.0);

            let prev = c.mob_cache.get_mut(&id.0);
            let mut mob_name_for_death: Option<Arc<str>> = None;
            let has_key;

            if let Some(entry) = prev {
                let first_seen_this_scan = entry.seen_gen != scan_gen;
                entry.seen_gen = scan_gen;
                if entry.in_worker && first_seen_this_scan {
                    seen_worker_mobs += 1;
                }

                // Fast check for unchanged key_node (most mobs have None; players keep same Text node).
                let key_val = o.vars.get_sym(sym::KEY);
                let key_fast_same = match (&entry.key_node, key_val) {
                    (Some(prev_t), Some(Value::Text(t))) if prev_t.same_node(t) => true,
                    (None, None | Some(Value::Null)) => {
                        let ckey_empty = matches!(
                            o.vars.get_sym(sym::CKEY),
                            None | Some(Value::Null)
                        ) || matches!(o.vars.get_sym(sym::CKEY), Some(Value::Text(t)) if t.is_empty());
                        let client_none = matches!(
                            o.vars.get_sym(sym::CLIENT),
                            None | Some(Value::Null)
                        );
                        ckey_empty && client_none
                    }
                    (None, Some(Value::Text(t))) if t.is_empty() => {
                        let ckey_empty = matches!(
                            o.vars.get_sym(sym::CKEY),
                            None | Some(Value::Null)
                        ) || matches!(o.vars.get_sym(sym::CKEY), Some(Value::Text(t)) if t.is_empty());
                        let client_none = matches!(
                            o.vars.get_sym(sym::CLIENT),
                            None | Some(Value::Null)
                        );
                        ckey_empty && client_none
                    }
                    _ => false,
                };

                if entry.in_worker
                    && entry.birth == o.birth
                    && entry.x == x
                    && entry.y == y
                    && entry.z == z
                    && entry.visual_rev == visual_rev
                    && entry.name_is_simple
                    && entry.area_id == area_id
                    && entry.area_birth == area_birth
                    && entry.area_rev == area_rev
                    && key_fast_same
                {
                    has_key = entry.key.is_some();
                    if dead {
                        mob_name_for_death = Some(Arc::clone(&entry.name));
                    }
                } else {
                    // Slow/partial-recompute path for a mob that moved or changed a field.
                    let (name, name_is_simple) =
                        if entry.birth == o.birth && entry.visual_rev == visual_rev && entry.name_is_simple {
                            (Arc::clone(&entry.name), true)
                        } else {
                            match o.vars.get_sym(sym::NAME) {
                                None => (Arc::clone(&c.empty_str), true),
                                Some(Value::Text(t)) => {
                                    let s = t.as_str();
                                    let arc = if entry.name.as_ref() == s {
                                        Arc::clone(&entry.name)
                                    } else if s.is_empty() {
                                        Arc::clone(&c.empty_str)
                                    } else {
                                        Arc::from(s)
                                    };
                                    (arc, true)
                                }
                                Some(other) => {
                                    let flat = vm.flat(other);
                                    let arc = if entry.name.as_ref() == flat.as_ref() {
                                        Arc::clone(&entry.name)
                                    } else {
                                        Arc::from(flat.as_ref())
                                    };
                                    (arc, false)
                                }
                            }
                        };

                    let (key_node, key) = if key_fast_same {
                        (entry.key_node.clone(), entry.key.clone())
                    } else {
                        let found = find_non_empty_text(key_val)
                            .or_else(|| find_non_empty_text(o.vars.get_sym(sym::CKEY)))
                            .or_else(|| {
                                o.vars
                                    .get_sym(sym::CLIENT)
                                    .and_then(Value::as_ref)
                                    .and_then(|cid| vm.obj(cid))
                                    .and_then(|co| {
                                        find_non_empty_text(co.vars.get_sym(sym::KEY))
                                            .or_else(|| find_non_empty_text(co.vars.get_sym(sym::CKEY)))
                                    })
                            });
                        match found {
                            Some((t, trimmed)) => {
                                let arc = if entry.key.as_deref() == Some(trimmed) {
                                    entry.key.clone()
                                } else {
                                    Some(Arc::from(trimmed))
                                };
                                (Some(t.clone()), arc)
                            }
                            None => (None, None),
                        }
                    };

                    let area = if entry.area_id == area_id
                        && entry.area_birth == area_birth
                        && entry.area_rev == area_rev
                    {
                        entry.area.clone()
                    } else if let Some((aid, ao)) = area_obj {
                        if let Some(ac) = c.area_name_cache.get(&aid) {
                            if ac.birth == ao.birth && ac.visual_rev == area_rev {
                                ac.name.clone()
                            } else {
                                let resolved = find_non_empty_text(ao.vars.get_sym(sym::NAME))
                                    .map(|(_, s)| Arc::from(s));
                                c.area_name_cache.insert(
                                    aid,
                                    CachedAreaName {
                                        birth: ao.birth,
                                        visual_rev: area_rev,
                                        name: resolved.clone(),
                                    },
                                );
                                resolved
                            }
                        } else {
                            let resolved = find_non_empty_text(ao.vars.get_sym(sym::NAME))
                                .map(|(_, s)| Arc::from(s));
                            c.area_name_cache.insert(
                                aid,
                                CachedAreaName {
                                    birth: ao.birth,
                                    visual_rev: area_rev,
                                    name: resolved.clone(),
                                },
                            );
                            resolved
                        }
                    } else {
                        None
                    };

                    has_key = key.is_some();
                    if dead {
                        mob_name_for_death = Some(Arc::clone(&name));
                    }

                    let payload_unchanged = entry.in_worker
                        && entry.x == x
                        && entry.y == y
                        && entry.z == z
                        && entry.name == name
                        && entry.key == key
                        && entry.area == area;

                    if payload_unchanged {
                        // Refresh cached stamps (e.g. non-name visual_rev bump like dir/icon_state)
                        // without resending an identical mob record to the worker.
                        entry.birth = o.birth;
                        entry.visual_rev = visual_rev;
                        entry.name_is_simple = name_is_simple;
                        entry.key_node = key_node;
                        entry.area_id = area_id;
                        entry.area_birth = area_birth;
                        entry.area_rev = area_rev;
                    } else {
                        mob_upserts.push(SampleMob {
                            id: id.0,
                            name: Arc::clone(&name),
                            x,
                            y,
                            z,
                            key: key.clone(),
                            area: area.clone(),
                        });
                        mob_commits.push(MobCacheCommit {
                            id: id.0,
                            entry: CachedMob {
                                birth: o.birth,
                                visual_rev,
                                name_is_simple,
                                name,
                                key_node,
                                key,
                                area_id,
                                area_birth,
                                area_rev,
                                area,
                                x,
                                y,
                                z,
                                seen_gen: scan_gen,
                                in_worker: true,
                            },
                        });
                    }
                }
            } else {
                // Brand new mob entering active Z for the first time.
                let (name, name_is_simple) = match o.vars.get_sym(sym::NAME) {
                    None => (Arc::clone(&c.empty_str), true),
                    Some(Value::Text(t)) => {
                        let s = t.as_str();
                        let arc = if s.is_empty() {
                            Arc::clone(&c.empty_str)
                        } else {
                            Arc::from(s)
                        };
                        (arc, true)
                    }
                    Some(other) => (Arc::from(vm.flat(other).as_ref()), false),
                };
                let (key_node, key) = match find_non_empty_text(o.vars.get_sym(sym::KEY))
                    .or_else(|| find_non_empty_text(o.vars.get_sym(sym::CKEY)))
                    .or_else(|| {
                        o.vars
                            .get_sym(sym::CLIENT)
                            .and_then(Value::as_ref)
                            .and_then(|cid| vm.obj(cid))
                            .and_then(|co| {
                                find_non_empty_text(co.vars.get_sym(sym::KEY))
                                    .or_else(|| find_non_empty_text(co.vars.get_sym(sym::CKEY)))
                            })
                    }) {
                    Some((t, trimmed)) => (Some(t.clone()), Some(Arc::from(trimmed))),
                    None => (None, None),
                };
                let area = if let Some((aid, ao)) = area_obj {
                    if let Some(ac) = c.area_name_cache.get(&aid) {
                        if ac.birth == ao.birth && ac.visual_rev == area_rev {
                            ac.name.clone()
                        } else {
                            let resolved = find_non_empty_text(ao.vars.get_sym(sym::NAME))
                                .map(|(_, s)| Arc::from(s));
                            c.area_name_cache.insert(
                                aid,
                                CachedAreaName {
                                    birth: ao.birth,
                                    visual_rev: area_rev,
                                    name: resolved.clone(),
                                },
                            );
                            resolved
                        }
                    } else {
                        let resolved = find_non_empty_text(ao.vars.get_sym(sym::NAME))
                            .map(|(_, s)| Arc::from(s));
                        c.area_name_cache.insert(
                            aid,
                            CachedAreaName {
                                birth: ao.birth,
                                visual_rev: area_rev,
                                name: resolved.clone(),
                            },
                        );
                        resolved
                    }
                } else {
                    None
                };

                has_key = key.is_some();
                if dead {
                    mob_name_for_death = Some(Arc::clone(&name));
                }

                mob_upserts.push(SampleMob {
                    id: id.0,
                    name: Arc::clone(&name),
                    x,
                    y,
                    z,
                    key: key.clone(),
                    area: area.clone(),
                });
                mob_commits.push(MobCacheCommit {
                    id: id.0,
                    entry: CachedMob {
                        birth: o.birth,
                        visual_rev,
                        name_is_simple,
                        name,
                        key_node,
                        key,
                        area_id,
                        area_birth,
                        area_rev,
                        area,
                        x,
                        y,
                        z,
                        seen_gen: scan_gen,
                        in_worker: true,
                    },
                });
            }

            if dead {
                if c.dead.insert(id.0) {
                    let label = mob_name_for_death
                        .as_deref()
                        .unwrap_or("");
                    EVENTS.with_borrow_mut(|q| {
                        q.push((
                            "markers",
                            json!({"kind":"death","label":label,"x":x,"y":y,"z":z,"mob_id":id.0,"vis":"public"}),
                        ))
                    });
                }
            } else if !c.dead.is_empty() {
                c.dead.remove(&id.0);
            }

            if cfg.include_inputs {
                let hud_combat = c.scratch_hud_combat.get(&id).copied();
                let is_player_mob = has_key || hud_combat.is_some();
                if is_player_mob {
                    if let Some(ms) = collect_player_mob_state(
                        vm,
                        &c.telemetry_syms,
                        id,
                        hud_combat.flatten(),
                        &mut c.item_name_cache,
                        &c.empty_str,
                    ) {
                        c.scratch_mob_states.push(ms);
                    }
                }
            }
        }

        let mut mob_removed: Vec<u32> = Vec::new();
        if seen_worker_mobs < c.worker_mob_count {
            for (&mid, entry) in &c.mob_cache {
                if entry.in_worker && entry.seen_gen != scan_gen {
                    mob_removed.push(mid);
                }
            }
        }

        let mob_states_changed =
            !c.mob_states_synced || c.scratch_mob_states != c.last_mob_states;
        let sample_mob_states = mob_states_changed.then(|| c.scratch_mob_states.clone());

        let statpanels = if cfg.include_statpanel {
            PENDING_STAT.take().or_else(|| {
                if key {
                    LATEST_STAT
                        .with_borrow(|s| s.clone())
                        .or_else(|| Some(fallback_status_panel(vm, active_mob_count)))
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
        c.peak_players = c.peak_players.max(vm.clients.len() as u32);
        if c.seen_players.len() < 4096 {
            for &client_id in vm.clients.keys() {
                if let Some(obj) = vm.obj(client_id) {
                    if let Some(ckey_val) = obj.vars.get_sym(sym::CKEY) {
                        let raw = vm.flat(ckey_val);
                        if !raw.is_empty() && !c.seen_players.contains(raw.as_ref()) {
                            c.seen_players.insert(raw.as_ref().to_owned());
                        }
                    }
                }
            }
        }
        let need_round_meta = finishing
            || ((key || c.last_round_meta.is_none())
                && !crate::world::mapping_mode::world_subsystems_initializing(vm));
        let sampled_round_meta = if need_round_meta {
            let meta = collect_round_meta(
                vm,
                &c.file_map,
                c.peak_players,
                c.seen_players.len() as u32,
            );
            (c.last_round_meta.as_ref() != Some(&meta)).then_some(meta)
        } else {
            None
        };
        let captured_round_meta_now = sampled_round_meta.clone();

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
            mobs: SampleMobsDelta {
                upserts: mob_upserts,
                removed: mob_removed.clone(),
            },
            mob_states: sample_mob_states,
            player_hud,
            events: EVENTS.take(),
            inputs,
            statpanels,
            z_levels: sampled_z_levels,
            round_meta: sampled_round_meta,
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
                c.last_world_dims = (vm.maxx, vm.maxy, vm.maxz);
                c.tier1_cursor = next_tier1_cursor;
                c.tier2_cursor = next_tier2_cursor;
                if large_map {
                    c.scan_cursor = next_scan_cursor;
                }
                if !c.pending_vacated_chunks.is_empty() {
                    c.pending_vacated_chunks.retain(|&(z, cx, cy)| {
                        if !(1..=vm.maxz).contains(&z)
                            || !(0..chunks_x).contains(&cx)
                            || !(0..chunks_y).contains(&cy)
                        {
                            return false;
                        }
                        if large_map && !c.active_z.contains(&z) {
                            return false;
                        }
                        let rev = vm.grid.chunk_rev(z, cx, cy);
                        c.revisions.get(&(z, cx, cy)) != Some(&rev)
                    });
                }
                for commit in mob_commits {
                    let was_in_worker = c
                        .mob_cache
                        .insert(commit.id, commit.entry)
                        .is_some_and(|old| old.in_worker);
                    if !was_in_worker {
                        c.worker_mob_count += 1;
                    }
                }
                for rid in mob_removed {
                    if c.mob_cache.remove(&rid).is_some_and(|old| old.in_worker) {
                        c.worker_mob_count = c.worker_mob_count.saturating_sub(1);
                    }
                }
                if mob_states_changed {
                    c.last_mob_states.clear();
                    c.last_mob_states.extend(c.scratch_mob_states.iter().cloned());
                    c.mob_states_synced = true;
                }
                if cfg.include_inputs {
                    c.hud_sample_seq = c.hud_sample_seq.saturating_add(1);
                    let active_mobs: FastHashSet<u32> = c
                        .scratch_player_mob_clients
                        .iter()
                        .map(|(id, _)| id.0)
                        .collect();
                    c.last_hud_hashes.retain(|mid, _| active_mobs.contains(mid));
                    for (mid, h_opt) in hud_hash_updates {
                        if let Some(h) = h_opt {
                            c.last_hud_hashes.insert(mid, h);
                        } else {
                            c.last_hud_hashes.remove(&mid);
                        }
                    }
                }
                if captured_z_levels_now {
                    c.z_levels_captured = true;
                    c.z_levels_maxz = vm.maxz;
                }
                if let Some(rm) = captured_round_meta_now {
                    c.last_round_meta = Some(rm);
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
    ACTIVE_GENERATION.fetch_add(1, AcqRel);
    ACTIVE.store(false, Release);
}

/// Detached visual replay handles from an exiting round so a warm standby swap
/// can hand control to the promoted round immediately while the retiring thread
/// finishes joining the I/O worker, publishing tracks, and pruning old archives.
pub struct WarmReplayFinalizer {
    workers: Vec<Worker>,
    deferred: Vec<Pending>,
    deterministic: bool,
}

impl WarmReplayFinalizer {
    pub fn finish(self) -> Result<()> {
        let mut deferred = self.deferred;
        for io in self.workers {
            deferred.extend(finalize_worker(io)?);
        }
        let published_deferred = !deferred.is_empty();
        if published_deferred {
            publish_pending_tracks(deferred)?;
        }
        if self.deterministic || published_deferred {
            if let Some(cfg) = current_config() {
                prune(&cfg);
            }
        }
        Ok(())
    }
}

/// Flush the final visual sample, detach the I/O worker, and reset the active
/// capture flag without waiting for disk finalization.
pub fn stop_for_warm_swap(vm: &mut Vm) -> WarmReplayFinalizer {
    tick(vm);
    stop(vm);
    WarmReplayFinalizer {
        workers: FINISHING.take(),
        deferred: SEALED_UNTIL_ROUND_END.take(),
        deterministic: DETERMINISTIC.swap(false, AcqRel),
    }
}

pub fn finish(vm: &mut Vm) -> Result<()> {
    stop_for_warm_swap(vm).finish()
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
        let _cfg_guard = TEST_CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
        let _cfg_guard = TEST_CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
        let _cfg_guard = TEST_CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
        let _cfg_guard = TEST_CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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

    #[test]
    fn tgui_param_allowlist_drops_pii_and_caps_entries() {
        let mut raw = serde_json::Map::new();
        // Safe allowlisted keys & value types
        raw.insert("map".into(), json!("MetaStation"));
        raw.insert("loadout".into(), json!("engineer_standard"));
        raw.insert("recipe".into(), json!("medkit"));
        raw.insert("job".into(), json!("Station Engineer"));
        raw.insert("shuttle_id".into(), json!("mining"));
        raw.insert("amount".into(), json!(3));
        raw.insert("enabled".into(), json!(true));
        // Forbidden PII / free-text keys MUST be dropped
        raw.insert("text".into(), json!("secret chat text"));
        raw.insert("message".into(), json!("private message"));
        raw.insert("msg".into(), json!("private msg"));
        raw.insert("email".into(), json!("player@example.com"));
        raw.insert("password".into(), json!("hunter2"));
        raw.insert("ckey".into(), json!("secret_ckey"));
        raw.insert("note".into(), json!("handwritten note"));
        raw.insert("bio".into(), json!("character backstory"));
        raw.insert("name".into(), json!("real human name"));
        raw.insert("value".into(), json!("arbitrary value"));
        // Unsafe values even on allowlisted keys MUST be dropped
        raw.insert("destination".into(), json!("alice@example.com"));
        raw.insert("choice".into(), json!("line1\nline2"));
        raw.insert("category".into(), json!("line1\rline2"));
        raw.insert("tab".into(), json!("a".repeat(49)));
        raw.insert("mode".into(), json!(["nested", "array"]));
        raw.insert("slot".into(), json!({"nested": "obj"}));
        raw.insert("filter".into(), json!("bad\x07ctrl"));

        let filtered = filter_safe_tgui_params(&raw).expect("expected safe params");
        assert_eq!(filtered.get("map"), Some(&json!("MetaStation")));
        assert_eq!(filtered.get("loadout"), Some(&json!("engineer_standard")));
        assert_eq!(filtered.get("recipe"), Some(&json!("medkit")));
        assert_eq!(filtered.get("job"), Some(&json!("Station Engineer")));
        assert_eq!(filtered.get("shuttle_id"), Some(&json!("mining")));
        assert_eq!(filtered.get("amount"), Some(&json!(3)));
        assert_eq!(filtered.get("enabled"), Some(&json!(true)));
        assert_eq!(filtered.len(), 7);
        for dropped in [
            "text",
            "message",
            "msg",
            "email",
            "password",
            "ckey",
            "note",
            "bio",
            "name",
            "value",
            "destination",
            "choice",
            "category",
            "tab",
            "mode",
            "slot",
            "filter",
        ] {
            assert!(
                !filtered.contains_key(dropped),
                "unsafe key '{dropped}' must be dropped: {filtered:?}"
            );
        }

        // Max 8 entries cap
        let mut many = serde_json::Map::new();
        for (i, k) in [
            "map",
            "loadout",
            "id",
            "uid",
            "ref",
            "shuttle_id",
            "destination",
            "recipe",
            "choice",
            "category",
            "tab",
        ]
        .iter()
        .enumerate()
        {
            many.insert((*k).into(), json!(format!("v{i}")));
        }
        let capped = filter_safe_tgui_params(&many).unwrap();
        assert_eq!(capped.len(), 8);

        // Purely unsafe map returns None
        let mut only_pii = serde_json::Map::new();
        only_pii.insert("text".into(), json!("hello"));
        only_pii.insert("email".into(), json!("a@b.com"));
        only_pii.insert("id".into(), json!("user@domain.com"));
        assert!(filter_safe_tgui_params(&only_pii).is_none());
    }

    #[test]
    fn mob_states_delta_hud_and_tgui_params_roundtrip_and_opt_in_gating() {
        let _guard = TEST_CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("telemetry_v4_replay.dme");
        let src = r#"
/world
	maxx = 20
	maxy = 20
	maxz = 1
	mob = /mob/player_tg
/obj/item/baton
	name = "stun baton"
	icon = 't.dmi'
	icon_state = "baton"
/obj/item/wrench
	name = "wrench"
	icon = 't.dmi'
	icon_state = "wrench"
/obj/crate
	name = "supply crate"
	icon = 't.dmi'
	icon_state = "crate"
/obj/chair
	name = "office chair"
	icon = 't.dmi'
	icon_state = "chair"
/obj/hud_spell
	name = "Fireball Spell"
	icon = 't.dmi'
	icon_state = "fireball"
	screen_loc = "NORTH-1,WEST+1"
/obj/hud_combat
	name = "combat mode"
	icon = 't.dmi'
	icon_state = "combat_on"
	screen_loc = "EAST-1,SOUTH+1"
/obj/hud_blank
	name = ""
	icon = 't.dmi'
	icon_state = "blank"
	screen_loc = "1,1"
/obj/hud_no_loc
	name = "Detached"
	icon = 't.dmi'
	icon_state = "x"
	screen_loc = ""
/obj/hud_plane_master
	name = "Lighting Plane"
	icon = 't.dmi'
	icon_state = "plane"
	screen_loc = "CENTER"
	mouse_opacity = 0
/datum/tgui_mock
	var/interface = "CargoConsole"
/mob/player_tg
	name = "Alice Engineer"
	icon = 't.dmi'
	icon_state = "hero"
	var/health = 95
	var/stat = 0
	var/combat_mode = 1
	var/active_hand_index = 2
	var/list/held_items = list()
	var/pulling = null
	var/buckled = null
/mob/player_classic
	name = "Bob Medic"
	icon = 't.dmi'
	icon_state = "hero"
	var/health = 80
	var/stat = 0
	var/active_hand = "left"
	var/l_hand = null
	var/r_hand = null
/mob/npc_drone
	name = "Maintenance Drone"
	icon = 't.dmi'
	icon_state = "drone"
	var/health = 50
	var/stat = 0
/client
	Topic(href, href_list, hsrc)
		return
/mob/player_tg/Login()
	..()
	loc = locate(5, 5, 1)
/world/New()
	..()
	new /mob/npc_drone(locate(8, 8, 1))
"#;
        fs::write(&dme, src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let (tx1, _rx1) = mpsc::channel();
        let client1 = vm.connect(
            &crate::net::Login {
                key: "AliceCkey".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "198.51.100.10".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_channel(tx1),
        );
        let mob1 = vm.client_mob(client1).expect("mob1");

        // Second player using classic l_hand/r_hand + HUD combat fallback (no combat_mode var)
        let (tx2, _rx2) = mpsc::channel();
        let client2 = vm.connect(
            &crate::net::Login {
                key: "BobCkey".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "198.51.100.11".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_channel(tx2),
        );
        let classic_ty = vm.tree.find("/mob/player_classic").unwrap().index();
        let turf_bob = *vm.grid.get(&(6, 5, 1)).unwrap();
        let mob2 = vm.create(classic_ty, vec![], Value::Ref(turf_bob)).unwrap();
        vm.set_var(&Value::Ref(client2), "mob", Value::Ref(mob2)).unwrap();
        vm.set_var(&Value::Ref(mob2), "client", Value::Ref(client2)).unwrap();
        vm.set_var(&Value::Ref(mob2), "key", Value::str("BobCkey")).unwrap();

        let npc_id = vm.world_by_kind[Kind::Mob as usize]
            .iter()
            .find(|&id| vm.obj(id).is_some_and(|o| vm.type_path(o.ty) == "/mob/npc_drone"))
            .expect("npc drone");

        let baton = vm.create(vm.tree.find("/obj/item/baton").unwrap().index(), vec![], Value::Null).unwrap();
        let wrench = vm.create(vm.tree.find("/obj/item/wrench").unwrap().index(), vec![], Value::Null).unwrap();
        let crate_obj = vm.create(vm.tree.find("/obj/crate").unwrap().index(), vec![], Value::Ref(turf_bob)).unwrap();
        let chair_obj = vm.create(vm.tree.find("/obj/chair").unwrap().index(), vec![], Value::Ref(turf_bob)).unwrap();
        vm.set_var(
            &Value::Ref(mob1),
            "held_items",
            Value::list(vec![Value::Ref(wrench), Value::Ref(baton)]),
        )
        .unwrap();
        vm.set_var(&Value::Ref(mob1), "pulling", Value::Ref(crate_obj)).unwrap();
        vm.set_var(&Value::Ref(mob1), "buckled", Value::Ref(chair_obj)).unwrap();
        vm.set_var(&Value::Ref(mob2), "l_hand", Value::Ref(wrench)).unwrap();

        let hud_spell = vm.create(vm.tree.find("/obj/hud_spell").unwrap().index(), vec![], Value::Null).unwrap();
        let hud_combat = vm.create(vm.tree.find("/obj/hud_combat").unwrap().index(), vec![], Value::Null).unwrap();
        let hud_blank = vm.create(vm.tree.find("/obj/hud_blank").unwrap().index(), vec![], Value::Null).unwrap();
        let hud_no_loc = vm.create(vm.tree.find("/obj/hud_no_loc").unwrap().index(), vec![], Value::Null).unwrap();
        let hud_plane = vm.create(vm.tree.find("/obj/hud_plane_master").unwrap().index(), vec![], Value::Null).unwrap();
        vm.set_var(
            &Value::Ref(client1),
            "screen",
            Value::list(vec![
                Value::Ref(hud_spell),
                Value::Ref(hud_blank),
                Value::Ref(hud_no_loc),
                Value::Ref(hud_plane),
            ]),
        )
        .unwrap();
        vm.set_var(
            &Value::Ref(client2),
            "screen",
            Value::list(vec![Value::Ref(hud_combat)]),
        )
        .unwrap();
        let ui_id = vm.create(vm.tree.find("/datum/tgui_mock").unwrap().index(), vec![], Value::Null).unwrap();

        let prev_cfg = CONFIG_STATE.read().unwrap().clone();
        let prev_env = std::env::var_os("DMRUN_REPLAY_INPUTS");

        // 1. Opt-in OFF: zero mob_states, zero player_hud, zero inputs.
        std::env::remove_var("DMRUN_REPLAY_INPUTS");
        let dir_off = dir.path().join("off");
        configure(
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
        vm.time = 0.0;
        vm.tick_count = 0;
        begin(&mut vm).unwrap();
        vm.time = 10.0;
        vm.tick_count = 1;
        tick(&mut vm);
        finish(&mut vm).unwrap();
        let off_archive = fs::read_dir(&dir_off)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().and_then(|s| s.to_str()) == Some("dmrec"))
            .unwrap();
        let mut off_reader = ReplayArchiveReader::new(File::open(&off_archive).unwrap()).unwrap();
        off_reader.verify().unwrap();
        for sid in 0..off_reader.index["segments"].as_array().unwrap().len() {
            let body = off_reader.read_segment(sid as u32).unwrap();
            for t in body["ticks"].as_array().unwrap() {
                assert!(t.get("mob_states").is_none());
                assert!(t.get("player_hud").is_none());
                assert!(t.get("inputs").is_none());
            }
        }

        // 2. Opt-in ON: verify mob_states, delta player_hud (emit on frame 0, skip identical, emit on change & frame 30), and allowlisted TGUI params!
        std::env::set_var("DMRUN_REPLAY_INPUTS", "1");
        let dir_on = dir.path().join("on");
        configure(
            Config {
                enabled: true,
                mode: "visual".into(),
                dir: dir_on.clone(),
                record_hz: 2,
                keyframe_secs: 600,
                ..Config::default()
            },
            &[],
            dir.path(),
        )
        .unwrap();
        vm.time = 0.0;
        vm.tick_count = 0;
        begin(&mut vm).unwrap(); // sample #0 (keyframe=true)

        // Advance samples 1..=30 (step wt by 5.0 deciseconds = 0.5s at 2 Hz)
        let ui_ref = format!("[0x{:x}]", ui_id.0);
        for seq in 1u64..=30 {
            vm.time = (seq as f32) * 5.0;
            vm.tick_count = seq;
            if seq == 6 {
                // Mutate mob1 health & HUD spell icon_state + fire TGUI action with safe & PII params!
                vm.set_var(&Value::Ref(mob1), "health", Value::Num(72.5)).unwrap();
                vm.set_var(&Value::Ref(hud_spell), "icon_state", Value::str("fireball_active"))
                    .unwrap();
                let payload = json!({
                    "map": "MetaStation",
                    "loadout": "eng_kit",
                    "recipe": "medkit",
                    "job": "Engineer",
                    "shuttle_id": "mining",
                    "amount": 2,
                    "enabled": true,
                    "text": "DO_NOT_LOG_TEXT",
                    "message": "DO_NOT_LOG_MSG",
                    "email": "alice@example.com",
                    "destination": "bob@example.com",
                    "choice": "x".repeat(60)
                })
                .to_string();
                let encoded: String = payload
                    .bytes()
                    .map(|b| match b {
                        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => (b as char).to_string(),
                        _ => format!("%{b:02X}"),
                    })
                    .collect();
                vm.handle_input(
                    client1,
                    &json!({"t": "topic", "href": format!("?tgui=1&src={ui_ref}&window_id=tgui-w1&type=act/order&payload={encoded}")}).to_string(),
                );
            }
            tick(&mut vm);
            let drain_deadline = Instant::now() + Duration::from_secs(2);
            while CAP.with_borrow(|c| c.as_ref().is_some_and(|cap| cap.queued.load(Relaxed) > 0))
                && Instant::now() < drain_deadline
            {
                thread::yield_now();
            }
        }
        finish(&mut vm).unwrap();

        let on_archive = fs::read_dir(&dir_on)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().and_then(|s| s.to_str()) == Some("dmrec"))
            .unwrap();
        let mut on_reader = ReplayArchiveReader::new(File::open(&on_archive).unwrap()).unwrap();
        on_reader.verify().unwrap();

        let mut all_ticks: Vec<Json> = Vec::new();
        for sid in 0..on_reader.index["segments"].as_array().unwrap().len() {
            let body = on_reader.read_segment(sid as u32).unwrap();
            for t in body["ticks"].as_array().unwrap() {
                all_ticks.push(t.clone());
            }
        }

        // Tick 0 (keyframe): full mob_states (player mobs ONLY, never NPC) & full player_hud
        let t0 = all_ticks.iter().find(|t| t["tick"] == 0).expect("tick 0");
        let ms0 = mob_states_from_json(&t0["mob_states"]);
        assert!(ms0.iter().all(|m| m.mob_id != u64::from(npc_id.0)), "NPC mob must not appear in mob_states");
        let m1_0 = ms0.iter().find(|m| m.mob_id == u64::from(mob1.0)).expect("mob1 state");
        assert_eq!(m1_0.health, Some(95.0));
        assert_eq!(m1_0.stat, Some(0));
        assert_eq!(m1_0.combat_mode, Some(true));
        assert_eq!(m1_0.active_hand.as_deref(), Some("right"));
        assert_eq!(m1_0.held_items.len(), 2);
        assert_eq!(m1_0.held_items[0].name, "wrench");
        assert_eq!(m1_0.held_items[0].slot.as_deref(), Some("left"));
        assert_eq!(m1_0.held_items[1].name, "stun baton");
        assert_eq!(m1_0.held_items[1].slot.as_deref(), Some("right"));
        assert_eq!(m1_0.pulling, Some(u64::from(crate_obj.0)));
        assert_eq!(m1_0.buckled, Some(u64::from(chair_obj.0)));

        let m2_0 = ms0.iter().find(|m| m.mob_id == u64::from(mob2.0)).expect("mob2 state");
        assert_eq!(m2_0.health, Some(80.0));
        assert_eq!(m2_0.combat_mode, Some(true), "classic mob should infer combat_mode from HUD button fallback");
        assert_eq!(m2_0.active_hand.as_deref(), Some("left"));
        assert_eq!(m2_0.held_items.len(), 1);
        assert_eq!(m2_0.held_items[0].name, "wrench");
        assert_eq!(m2_0.held_items[0].slot.as_deref(), Some("left"));

        // Tick 0 player_hud: skips blank, missing screen_loc, and mouse_opacity==0 decorative entries!
        let hud0 = player_hud_from_json(&t0["player_hud"]);
        let h1_0 = hud0.iter().find(|h| h.mob_id == u64::from(mob1.0)).expect("mob1 hud at tick 0");
        assert_eq!(h1_0.items.len(), 1, "only interactive Fireball Spell should be kept: {h1_0:?}");
        assert_eq!(h1_0.items[0].name, "Fireball Spell");
        assert_eq!(h1_0.items[0].screen_loc, "NORTH-1,WEST+1");
        assert_eq!(h1_0.items[0].icon_state.as_deref(), Some("fireball"));

        // Delta HUD: ticks 1..=5 MUST omit player_hud (unchanged!)
        for seq in 1u64..=5 {
            let tk = all_ticks.iter().find(|t| t["tick"] == seq).expect("delta tick");
            assert!(tk.get("player_hud").is_none(), "tick {seq} should skip identical player_hud");
        }

        // Tick 6: HUD changed for mob1 ONLY, health updated to 72.5, and TGUI allowlisted params captured!
        let t6 = all_ticks.iter().find(|t| t["tick"] == 6).expect("tick 6");
        let hud6 = player_hud_from_json(&t6["player_hud"]);
        assert_eq!(hud6.len(), 1, "only changed player mob1 should emit delta player_hud: {hud6:?}");
        assert_eq!(hud6[0].mob_id, u64::from(mob1.0));
        assert_eq!(hud6[0].items[0].icon_state.as_deref(), Some("fireball_active"));
        let ms6 = mob_states_from_json(&t6["mob_states"]);
        assert_eq!(ms6.iter().find(|m| m.mob_id == u64::from(mob1.0)).unwrap().health, Some(72.5));

        let tgui_ev = t6["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["kind"] == "tgui")
            .expect("tgui event at tick 6");
        let tparams = tgui_ev["params"].as_object().expect("allowlisted tgui params");
        assert_eq!(tparams.get("map"), Some(&json!("MetaStation")));
        assert_eq!(tparams.get("loadout"), Some(&json!("eng_kit")));
        assert_eq!(tparams.get("recipe"), Some(&json!("medkit")));
        assert_eq!(tparams.get("job"), Some(&json!("Engineer")));
        assert_eq!(tparams.get("shuttle_id"), Some(&json!("mining")));
        assert_eq!(tparams.get("amount"), Some(&json!(2)));
        assert_eq!(tparams.get("enabled"), Some(&json!(true)));
        let serialized_tgui = serde_json::to_string(tgui_ev).unwrap();
        for forbidden in ["DO_NOT_LOG_TEXT", "DO_NOT_LOG_MSG", "alice@example.com", "bob@example.com", "xxxxxxxx"] {
            assert!(!serialized_tgui.contains(forbidden), "PII/free-text '{forbidden}' leaked into {serialized_tgui}");
        }

        // Ticks 7..=29: unchanged HUD MUST skip player_hud; Tick 30 (hud_sample_seq == 30) MUST re-emit keyframe HUD!
        for seq in 7u64..=29 {
            let tk = all_ticks.iter().find(|t| t["tick"] == seq).expect("delta tick");
            assert!(tk.get("player_hud").is_none(), "tick {seq} should skip identical player_hud");
        }
        let t30 = all_ticks.iter().find(|t| t["tick"] == 30).expect("tick 30");
        let hud30 = player_hud_from_json(&t30["player_hud"]);
        assert_eq!(hud30.len(), 2, "keyframe tick 30 must re-emit HUD for both players: {hud30:?}");

        // Restore env & config cleanly
        match prev_env {
            Some(v) => std::env::set_var("DMRUN_REPLAY_INPUTS", v),
            None => std::env::remove_var("DMRUN_REPLAY_INPUTS"),
        }
        INCLUDE_INPUTS.store(false, Release);
        *CONFIG_STATE.write().unwrap() = prev_cfg;
    }

    #[test]
    fn benchmark_blueshift_34_players_800_mobs_multi_z() {
        let _guard = TEST_CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev_cfg = CONFIG_STATE.read().unwrap().clone();
        let prev_env = std::env::var_os("DMRUN_REPLAY_INPUTS");

        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("blueshift_bench.dme");
        let src = r#"
/world
	maxx = 192
	maxy = 192
	maxz = 3
	area = /area/space
	turf = /turf/open/space
	mob = /mob/player_crew
/area/space
	name = "Space"
/area/station/hallway
	name = "Central Hallway"
/area/station/medbay
	name = "Medbay"
/area/station/engineering
	name = "Engineering"
/area/station/cargo
	name = "Cargo Bay"
/area/station/bridge
	name = "Bridge"
/turf/open/space
	icon = 't.dmi'
	icon_state = "space"
/turf/open/floor
	icon = 't.dmi'
	icon_state = "floor"
/obj/structure/table
	name = "table"
	icon = 't.dmi'
	icon_state = "table"
/obj/machinery/light_fixture
	name = "light tube"
	icon = 't.dmi'
	icon_state = "tube1"
/obj/structure/cable
	name = "power cable"
	icon = 't.dmi'
	icon_state = "cable"
	invisibility = 100
/obj/item/tool
	name = "multitool"
	icon = 't.dmi'
	icon_state = "multitool"
/obj/item/card
	name = "ID card"
	icon = 't.dmi'
	icon_state = "id"
/atom/movable/lighting_overlay
	icon = 't.dmi'
	icon_state = "light_ov"
	invisibility = 20
/obj/hud_button
	name = "Action Button"
	icon = 't.dmi'
	icon_state = "btn_idle"
	screen_loc = "SOUTH+1,WEST+1"
/obj/hud_plane
	name = "Plane Master"
	icon = 't.dmi'
	icon_state = "plane"
	screen_loc = "CENTER"
	mouse_opacity = 0
/mob/player_crew
	name = "Crewmember"
	icon = 't.dmi'
	icon_state = "human"
	var/health = 100
	var/stat = 0
	var/combat_mode = 0
	var/active_hand_index = 1
	var/list/held_items = list()
	var/pulling = null
	var/buckled = null
/mob/npc_critter
	name = "Station Critter"
	icon = 't.dmi'
	icon_state = "critter"
	var/health = 50
	var/stat = 0
"#;
        fs::write(&dme, src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let area_tys = [
            vm.tree.find("/area/station/hallway").unwrap().index(),
            vm.tree.find("/area/station/medbay").unwrap().index(),
            vm.tree.find("/area/station/engineering").unwrap().index(),
            vm.tree.find("/area/station/cargo").unwrap().index(),
            vm.tree.find("/area/station/bridge").unwrap().index(),
        ];
        let floor_ty = vm.tree.find("/turf/open/floor").unwrap().index();
        let table_ty = vm.tree.find("/obj/structure/table").unwrap().index();
        let light_ty = vm.tree.find("/obj/machinery/light_fixture").unwrap().index();
        let cable_ty = vm.tree.find("/obj/structure/cable").unwrap().index();
        let tool_ty = vm.tree.find("/obj/item/tool").unwrap().index();
        let card_ty = vm.tree.find("/obj/item/card").unwrap().index();
        let light_ov_ty = vm.tree.find("/atom/movable/lighting_overlay").unwrap().index();
        let hud_btn_ty = vm.tree.find("/obj/hud_button").unwrap().index();
        let hud_plane_ty = vm.tree.find("/obj/hud_plane").unwrap().index();
        let npc_ty = vm.tree.find("/mob/npc_critter").unwrap().index();

        let areas: Vec<ObjId> = area_tys
            .iter()
            .map(|&ty| vm.create(ty, vec![], Value::Null).unwrap())
            .collect();

        // Populate a realistic 6x6 chunk (96x96) station core on each of 3 Z-levels:
        // 34+ active chunks with ~350-450 atoms per chunk (turfs + tables + lights + cables).
        let mut chunk_lights: HashMap<(i32, i32, i32), ObjId> = HashMap::new();
        for z in 1..=3 {
            for cy in 0..6 {
                for cx in 0..6 {
                    let area_id = areas[((z as usize) + (cx as usize) + (cy as usize)) % areas.len()];
                    for dy in 0..16 {
                        for dx in 0..16 {
                            let x = cx * 16 + dx + 1;
                            let y = cy * 16 + dy + 1;
                            let old_turf = *vm.grid.get(&(x, y, z)).unwrap();
                            let _ = vm
                                .create(floor_ty, vec![(None, Value::Ref(old_turf))], Value::Null)
                                .unwrap();
                            let turf = *vm.grid.get(&(x, y, z)).unwrap();
                            vm.relocate(turf, Some(area_id));
                            // ~1.5 visible/hidden objects per tile -> ~500 atoms per 16x16 chunk
                            if (dx + dy) % 2 == 0 {
                                let _ = vm
                                    .create(table_ty, vec![(None, Value::Ref(turf))], Value::Null)
                                    .unwrap();
                            }
                            if (dx + dy) % 3 == 0 {
                                let _ = vm
                                    .create(cable_ty, vec![(None, Value::Ref(turf))], Value::Null)
                                    .unwrap();
                            }
                            if dx == 4 && dy == 4 {
                                let l = vm
                                    .create(light_ty, vec![(None, Value::Ref(turf))], Value::Null)
                                    .unwrap();
                                chunk_lights.insert((z, cx, cy), l);
                            }
                            if dx == 8 && dy == 8 {
                                let ov = vm.create(light_ov_ty, vec![], Value::Null).unwrap();
                                let _ = vm.vis_link_at(turf, &Value::Ref(ov), None);
                            }
                        }
                    }
                }
            }
        }

        // Connect 34 players across 34 distinct station chunks across all 3 Z-levels.
        let mut player_mobs: Vec<ObjId> = Vec::with_capacity(34);
        let mut player_hud_first: Vec<ObjId> = Vec::with_capacity(34);
        let mut player_chunks_pos: Vec<(i32, i32, i32)> = Vec::with_capacity(34);
        for i in 0..34usize {
            let z = (i % 3) as i32 + 1;
            let chunk_idx = i / 3; // 0..=11 -> 12 distinct chunks per Z (all inside 6x6 station)
            let cx = (chunk_idx % 6) as i32;
            let cy = (chunk_idx / 6) as i32;
            let x = cx * 16 + 8;
            let y = cy * 16 + 8;
            let (tx, _rx) = mpsc::channel();
            let client = vm.connect(
                &crate::net::Login {
                    key: format!("PlayerKey{i:02}"),
                    locale: "en".into(),
                    token: String::new(),
                    cid: format!("cid{i}"),
                    address: format!("198.51.100.{}", i + 1),
                    view_delta: false,
                },
                crate::net::WsOut::from_channel(tx),
            );
            let mob = vm.client_mob(client).expect("player mob");
            let turf = *vm.grid.get(&(x, y, z)).unwrap();
            vm.relocate(mob, Some(turf));
            vm.set_var(&Value::Ref(mob), "name", Value::str(&format!("Crewmember {i:02}")))
                .unwrap();
            let tool = vm.create(tool_ty, vec![], Value::Null).unwrap();
            let card = vm.create(card_ty, vec![], Value::Null).unwrap();
            vm.set_var(
                &Value::Ref(mob),
                "held_items",
                Value::list(vec![Value::Ref(tool), Value::Ref(card)]),
            )
            .unwrap();

            // 40 HUD objects per player (30 interactive + 10 decorative mouse_opacity=0)
            let mut screen_vals = Vec::with_capacity(40);
            let mut first_btn = None;
            for h in 0..30usize {
                let btn = vm.create(hud_btn_ty, vec![], Value::Null).unwrap();
                vm.set_var(&Value::Ref(btn), "name", Value::str(&format!("HUD Action {h}")))
                    .unwrap();
                vm.set_var(
                    &Value::Ref(btn),
                    "screen_loc",
                    Value::str(&format!("SOUTH+1,WEST+{}", (h % 15) + 1)),
                )
                .unwrap();
                if first_btn.is_none() {
                    first_btn = Some(btn);
                }
                screen_vals.push(Value::Ref(btn));
            }
            for _ in 0..10 {
                let pm = vm.create(hud_plane_ty, vec![], Value::Null).unwrap();
                screen_vals.push(Value::Ref(pm));
            }
            vm.set_var(&Value::Ref(client), "screen", Value::list(screen_vals))
                .unwrap();

            player_mobs.push(mob);
            player_hud_first.push(first_btn.unwrap());
            player_chunks_pos.push((z, cx, cy));
        }

        // Spawn 766 NPC mobs (total = 800 mobs across the 3 Z-levels).
        let mut npc_mobs: Vec<(ObjId, i32, i32, i32)> = Vec::with_capacity(766);
        for i in 0..766usize {
            let z = (i % 3) as i32 + 1;
            let x = ((i * 7) % 90) as i32 + 2;
            let y = ((i * 13) % 90) as i32 + 2;
            let turf = *vm.grid.get(&(x, y, z)).unwrap();
            let npc = vm
                .create(npc_ty, vec![(None, Value::Ref(turf))], Value::Null)
                .unwrap();
            vm.set_var(&Value::Ref(npc), "name", Value::str(&format!("NPC #{i}")))
                .unwrap();
            npc_mobs.push((npc, x, y, z));
        }
        assert_eq!(vm.world_by_kind[Kind::Mob as usize].len(), 800);

        std::env::set_var("DMRUN_REPLAY_INPUTS", "1");
        let replay_dir = dir.path().join("bench_replays");
        configure(
            Config {
                enabled: true,
                mode: "visual".into(),
                dir: replay_dir.clone(),
                record_hz: 5,
                keyframe_secs: 180,
                include_inputs: true,
                include_statpanel: true,
                include_chat: true,
                ..Config::default()
            },
            &[],
            dir.path(),
        )
        .unwrap();

        let wait_worker_drain = || {
            let deadline = Instant::now() + Duration::from_secs(10);
            while CAP.with_borrow(|c| c.as_ref().is_some_and(|cap| cap.queued.load(Relaxed) > 0))
                && Instant::now() < deadline
            {
                thread::yield_now();
            }
        };

        vm.time = 0.0;
        vm.tick_count = 0;
        begin(&mut vm).unwrap();
        wait_worker_drain();

        // Warm up baseline scan so all 432 active chunks are scanned and ReplayRowCache is warm.
        for warm in 1u64..=120 {
            let done = CAP.with_borrow(|c| c.as_ref().is_some_and(|cap| cap.revisions.len() >= 432));
            if done {
                break;
            }
            vm.time = (warm as f32) * 2.0;
            vm.tick_count = warm;
            tick(&mut vm);
            wait_worker_drain();
        }
        let baselined = CAP.with_borrow(|c| c.as_ref().map(|cap| cap.revisions.len()).unwrap_or(0));
        assert!(baselined >= 432, "expected baseline scan to cover 432 chunks, got {baselined}");

        // Record initial statpanel snapshot.
        record_stat_panels(
            Some("Status"),
            vec![("Status".into(), vec![json!(["Map:", "Blueshift"]), json!(["Players:", "34"])])],
        );

        // Measure 40 steady-state 5 Hz samples with heavy multi-Z activity:
        // - All 34 player chunks dirty every sample (24 players moving + 10 light mutations)
        // - 6 background chunks dirty + 30 NPCs moving
        // - 2 players updating health + 2 players updating a HUD icon_state (32 HUDs unchanged)
        const MEASURED_TICKS: usize = 40;
        let mut samples_us: Vec<u128> = Vec::with_capacity(MEASURED_TICKS);
        let base_tick = vm.tick_count;
        let base_time = vm.time;
        for step in 1..=MEASURED_TICKS {
            // Move 24 players 1 tile (oscillating within their chunk & crossing boundary periodically)
            for p in 0..24usize {
                let (z, cx, cy) = player_chunks_pos[p];
                let dx = if (step + p) % 2 == 0 { 1 } else { 0 };
                let x = (cx * 16 + 15 + dx).min(vm.maxx);
                let y = cy * 16 + 8;
                let turf = *vm.grid.get(&(x, y, z)).unwrap();
                vm.relocate(player_mobs[p], Some(turf));
            }
            // Dirty the remaining 10 player chunks via fixture icon_state
            // A state that repeats would equal the last recorded one when captures skip samples
            let light_state = format!("tube{}", step + 1);
            for p in 24..34usize {
                if let Some(&l) = chunk_lights.get(&player_chunks_pos[p]) {
                    vm.set_var(&Value::Ref(l), "icon_state", Value::str(&light_state))
                        .unwrap();
                }
            }
            // Dirty 6 non-player background station chunks
            for b in 0..6usize {
                let z = (b % 3) as i32 + 1;
                let cx = ((b + step) % 6) as i32;
                let cy = 4 + (b as i32 % 2);
                if let Some(&l) = chunk_lights.get(&(z, cx, cy)) {
                    vm.set_var(&Value::Ref(l), "icon_state", Value::str(&light_state))
                        .unwrap();
                }
            }
            // Move 30 NPCs
            for k in 0..30usize {
                let idx = (step * 30 + k) % npc_mobs.len();
                let (npc, nx, ny, nz) = npc_mobs[idx];
                let next_x = if step % 2 == 0 { nx + 1 } else { nx };
                let turf = *vm.grid.get(&(next_x, ny, nz)).unwrap();
                vm.relocate(npc, Some(turf));
            }
            // Mutate 2 players' health and 2 players' HUD button icon_state
            for m in 0..2usize {
                let p = (step + m) % 34;
                vm.set_var(
                    &Value::Ref(player_mobs[p]),
                    "health",
                    Value::Num(100.0 - (step % 25) as f32),
                )
                .unwrap();
                vm.set_var(
                    &Value::Ref(player_hud_first[p]),
                    "icon_state",
                    Value::str(if step % 2 == 0 { "btn_on" } else { "btn_idle" }),
                )
                .unwrap();
            }

            wait_worker_drain();
            vm.time = base_time + (step as f32) * 2.0;
            vm.tick_count = base_tick + step as u64;
            let t0 = Instant::now();
            sample(&mut vm, false);
            samples_us.push(t0.elapsed().as_micros());
            wait_worker_drain();
        }

        finish(&mut vm).unwrap();

        let mut sorted = samples_us.clone();
        sorted.sort_unstable();
        let sum_us: u128 = samples_us.iter().sum();
        let avg_ms = (sum_us as f64) / (MEASURED_TICKS as f64) / 1000.0;
        let p50_ms = (sorted[MEASURED_TICKS / 2] as f64) / 1000.0;
        let p95_ms = (sorted[(MEASURED_TICKS * 95) / 100] as f64) / 1000.0;
        let max_ms = (*sorted.last().unwrap() as f64) / 1000.0;
        eprintln!(
            "[BENCH replay.visual_tick steady 34p/800m/3Z] n={} avg={:.3}ms p50={:.3}ms p95={:.3}ms max={:.3}ms",
            MEASURED_TICKS, avg_ms, p50_ms, p95_ms, max_ms
        );

        // Verify the recorded .dmrec archive is valid and captures all 34 players + telemetry.
        let archive = fs::read_dir(&replay_dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().and_then(|s| s.to_str()) == Some("dmrec"))
            .expect("expected .dmrec archive");
        let mut reader = ReplayArchiveReader::new(File::open(&archive).unwrap()).unwrap();
        reader.verify().unwrap();
        let indexed_mobs = reader.index["mobs"].as_array().unwrap();
        assert_eq!(indexed_mobs.len(), 800, "all 800 mobs must be indexed");
        let player_count = indexed_mobs
            .iter()
            .filter(|m| m["player"] == true)
            .count();
        assert_eq!(player_count, 34, "all 34 player mobs must have player=true");

        // Verify fair Tier-1 rotation & full telemetry across the 40 measured ticks:
        // every single one of the 34 player chunks must have been updated in delta ticks
        // (zero starvation), and mob_states + player_hud must decode cleanly.
        let mut updated_chunks: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut saw_mob_states = false;
        let mut saw_hud_updates = 0usize;
        let seg_count = reader.index["segments"].as_array().unwrap().len();
        for sid in 0..seg_count {
            let body = reader.read_segment(sid as u32).unwrap();
            for t in body["ticks"].as_array().unwrap() {
                let tick_num = t["tick"].as_u64().unwrap_or(0);
                if tick_num > base_tick {
                    if let Some(cs) = t.get("chunks").and_then(Json::as_array) {
                        for ch in cs {
                            if let (Some(z), Some(cx), Some(cy)) = (
                                ch["z"].as_i64(),
                                ch["cx"].as_i64(),
                                ch["cy"].as_i64(),
                            ) {
                                updated_chunks.insert((z as i32, cx as i32, cy as i32));
                            }
                        }
                    }
                    if let Some(ms) = t.get("mob_states") {
                        let decoded = mob_states_from_json(ms);
                        if decoded.len() == 34 {
                            saw_mob_states = true;
                        }
                    }
                    if let Some(hud) = t.get("player_hud") {
                        saw_hud_updates += player_hud_from_json(hud).len();
                    }
                }
            }
        }
        for &pch in &player_chunks_pos {
            assert!(
                updated_chunks.contains(&pch),
                "Tier-1 rotating cursor starved player chunk {pch:?}"
            );
        }
        assert!(saw_mob_states, "expected 34 player mob_states during steady ticks");
        assert!(
            saw_hud_updates >= 40,
            "expected mutated player HUD deltas during steady ticks, got {saw_hud_updates}"
        );

        match prev_env {
            Some(v) => std::env::set_var("DMRUN_REPLAY_INPUTS", v),
            None => std::env::remove_var("DMRUN_REPLAY_INPUTS"),
        }
        INCLUDE_INPUTS.store(false, Release);
        *CONFIG_STATE.write().unwrap() = prev_cfg;
    }

    #[test]
    fn hud_watcher_cache_invalidates_on_skipped_item_mutation_list_edit_and_delete() {
        let _guard = TEST_CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev_cfg = CONFIG_STATE.read().unwrap().clone();
        let prev_env = std::env::var_os("DMRUN_REPLAY_INPUTS");

        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("hud_watch.dme");
        let src = r#"
/world
	maxx = 16
	maxy = 16
	maxz = 1
	mob = /mob/tester
/obj/hud_btn
	name = "Primary"
	icon = 't.dmi'
	icon_state = "idle"
	screen_loc = "SOUTH+1,WEST+1"
/obj/hud_hidden
	name = "Hidden Toggle"
	icon = 't.dmi'
	icon_state = "off"
	screen_loc = "SOUTH+1,WEST+2"
	mouse_opacity = 0
/mob/tester
	name = "Tester"
	icon = 't.dmi'
	icon_state = "mob"
/mob/tester/Login()
	..()
	loc = locate(5, 5, 1)
"#;
        fs::write(&dme, src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let (tx, _rx) = mpsc::channel();
        let client = vm.connect(
            &crate::net::Login {
                key: "WatchTester".into(),
                locale: "en".into(),
                token: String::new(),
                cid: "1".into(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_channel(tx),
        );
        let btn = vm
            .create(vm.tree.find("/obj/hud_btn").unwrap().index(), vec![], Value::Null)
            .unwrap();
        let hidden = vm
            .create(vm.tree.find("/obj/hud_hidden").unwrap().index(), vec![], Value::Null)
            .unwrap();
        let extra = vm
            .create(vm.tree.find("/obj/hud_btn").unwrap().index(), vec![], Value::Null)
            .unwrap();
        vm.set_var(&Value::Ref(extra), "name", Value::str("Extra"))
            .unwrap();
        vm.set_var(&Value::Ref(extra), "screen_loc", Value::str("NORTH-1,EAST-1"))
            .unwrap();

        let screen_list = Value::list(vec![Value::Ref(btn), Value::Ref(hidden)]);
        vm.set_var(&Value::Ref(client), "screen", screen_list.clone())
            .unwrap();

        std::env::set_var("DMRUN_REPLAY_INPUTS", "1");
        let replay_dir = dir.path().join("replays");
        configure(
            Config {
                enabled: true,
                mode: "visual".into(),
                dir: replay_dir.clone(),
                record_hz: 2,
                keyframe_secs: 600,
                include_inputs: true,
                ..Config::default()
            },
            &[],
            dir.path(),
        )
        .unwrap();

        let wait_drain = || {
            let deadline = Instant::now() + Duration::from_secs(2);
            while CAP.with_borrow(|c| c.as_ref().is_some_and(|cap| cap.queued.load(Relaxed) > 0))
                && Instant::now() < deadline
            {
                thread::yield_now();
            }
        };

        vm.time = 0.0;
        vm.tick_count = 0;
        begin(&mut vm).unwrap();
        wait_drain();
        // Watch should now be installed and valid for `client`.
        assert!(CAP.with_borrow(|c| {
            c.as_ref()
                .and_then(|cap| cap.hud_cache.get(&client))
                .is_some_and(|h| h.valid.get() && h.items.len() == 1)
        }));

        // Tick 1: unchanged -> cache stays valid, no HUD emitted.
        vm.time = 5.0;
        vm.tick_count = 1;
        tick(&mut vm);
        wait_drain();
        assert!(CAP.with_borrow(|c| {
            c.as_ref()
                .and_then(|cap| cap.hud_cache.get(&client))
                .is_some_and(|h| h.valid.get())
        }));

        // Tick 2: mutate previously SKIPPED item's mouse_opacity 0 -> 1 -> must invalidate cache!
        vm.set_var(&Value::Ref(hidden), "mouse_opacity", Value::Num(1.0))
            .unwrap();
        assert!(CAP.with_borrow(|c| {
            c.as_ref()
                .and_then(|cap| cap.hud_cache.get(&client))
                .is_some_and(|h| !h.valid.get())
        }));
        vm.time = 10.0;
        vm.tick_count = 2;
        tick(&mut vm);
        wait_drain();
        assert!(CAP.with_borrow(|c| {
            c.as_ref()
                .and_then(|cap| cap.hud_cache.get(&client))
                .is_some_and(|h| h.valid.get() && h.items.len() == 2)
        }));

        // Tick 3: mutate `client.screen` list in-place (push `extra`) -> must invalidate cache!
        if let Some(Value::List(l)) = vm.obj(client).and_then(|c| c.vars.get_sym(sym::SCREEN)).cloned() {
            l.borrow_mut().items.push(Value::Ref(extra));
        }
        assert!(CAP.with_borrow(|c| {
            c.as_ref()
                .and_then(|cap| cap.hud_cache.get(&client))
                .is_some_and(|h| !h.valid.get())
        }));
        vm.time = 15.0;
        vm.tick_count = 3;
        tick(&mut vm);
        wait_drain();
        assert!(CAP.with_borrow(|c| {
            c.as_ref()
                .and_then(|cap| cap.hud_cache.get(&client))
                .is_some_and(|h| h.valid.get() && h.items.len() == 3)
        }));

        // Tick 4: delete `hidden` object -> must invalidate cache and drop it from HUD!
        vm.delete(hidden).unwrap();
        vm.time = 20.0;
        vm.tick_count = 4;
        tick(&mut vm);
        wait_drain();

        // Tick 5: replace `client.screen` with a fresh empty list -> must emit empty HUD!
        vm.set_var(&Value::Ref(client), "screen", Value::list(vec![]))
            .unwrap();
        vm.time = 25.0;
        vm.tick_count = 5;
        tick(&mut vm);
        wait_drain();

        vm.time = 30.0;
        vm.tick_count = 6;
        finish(&mut vm).unwrap();

        let archive = fs::read_dir(&replay_dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().and_then(|s| s.to_str()) == Some("dmrec"))
            .unwrap();
        let mut reader = ReplayArchiveReader::new(File::open(&archive).unwrap()).unwrap();
        reader.verify().unwrap();
        let mut ticks_by_num: HashMap<u64, Json> = HashMap::new();
        for sid in 0..reader.index["segments"].as_array().unwrap().len() {
            let body = reader.read_segment(sid as u32).unwrap();
            for t in body["ticks"].as_array().unwrap() {
                ticks_by_num.insert(t["tick"].as_u64().unwrap(), t.clone());
            }
        }
        assert_eq!(player_hud_from_json(&ticks_by_num[&0]["player_hud"])[0].items.len(), 1);
        assert!(ticks_by_num[&1].get("player_hud").is_none());
        assert_eq!(player_hud_from_json(&ticks_by_num[&2]["player_hud"])[0].items.len(), 2);
        assert_eq!(player_hud_from_json(&ticks_by_num[&3]["player_hud"])[0].items.len(), 3);
        assert_eq!(player_hud_from_json(&ticks_by_num[&4]["player_hud"])[0].items.len(), 2);
        assert_eq!(player_hud_from_json(&ticks_by_num[&5]["player_hud"])[0].items.len(), 0);

        match prev_env {
            Some(v) => std::env::set_var("DMRUN_REPLAY_INPUTS", v),
            None => std::env::remove_var("DMRUN_REPLAY_INPUTS"),
        }
        INCLUDE_INPUTS.store(false, Release);
        *CONFIG_STATE.write().unwrap() = prev_cfg;
    }

    #[test]
    fn mob_delta_cache_tracks_move_rename_area_change_key_death_and_removal() {
        let _guard = TEST_CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev_cfg = CONFIG_STATE.read().unwrap().clone();
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("mob_delta.dme");
        let src = r#"
/world
	maxx = 16
	maxy = 16
	maxz = 1
/area/room_a
	name = "Room A"
/area/room_b
	name = "Room B"
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/mob/subject
	name = "Subject One"
	icon = 't.dmi'
	icon_state = "m"
	var/stat = 0
"#;
        fs::write(&dme, src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let area_a = vm
            .create(vm.tree.find("/area/room_a").unwrap().index(), vec![], Value::Null)
            .unwrap();
        let area_b = vm
            .create(vm.tree.find("/area/room_b").unwrap().index(), vec![], Value::Null)
            .unwrap();
        let t1 = *vm.grid.get(&(3, 3, 1)).unwrap();
        let t2 = *vm.grid.get(&(4, 3, 1)).unwrap();
        vm.relocate(t1, Some(area_a));
        vm.relocate(t2, Some(area_b));

        let mob = vm
            .create(
                vm.tree.find("/mob/subject").unwrap().index(),
                vec![(None, Value::Ref(t1))],
                Value::Null,
            )
            .unwrap();

        let replay_dir = dir.path().join("replays");
        configure(
            Config {
                enabled: true,
                mode: "visual".into(),
                dir: replay_dir.clone(),
                record_hz: 2,
                keyframe_secs: 600,
                ..Config::default()
            },
            &[],
            dir.path(),
        )
        .unwrap();

        let wait_drain = || {
            let deadline = Instant::now() + Duration::from_secs(2);
            while CAP.with_borrow(|c| c.as_ref().is_some_and(|cap| cap.queued.load(Relaxed) > 0))
                && Instant::now() < deadline
            {
                thread::yield_now();
            }
        };

        vm.time = 0.0;
        vm.tick_count = 0;
        begin(&mut vm).unwrap();
        wait_drain();

        // Tick 1: completely unchanged -> must omit "mobs" delta!
        vm.time = 5.0;
        vm.tick_count = 1;
        tick(&mut vm);
        wait_drain();

        // Tick 2: rename mob + attach key
        vm.set_var(&Value::Ref(mob), "name", Value::str("Captain One"))
            .unwrap();
        vm.set_var(&Value::Ref(mob), "key", Value::str("CapCkey"))
            .unwrap();
        vm.time = 10.0;
        vm.tick_count = 2;
        tick(&mut vm);
        wait_drain();

        // Tick 3: move mob into Room B + rename Room B + mark dead (stat = 2)
        vm.relocate(mob, Some(t2));
        vm.set_var(&Value::Ref(area_b), "name", Value::str("Bridge Annex"))
            .unwrap();
        vm.set_var(&Value::Ref(mob), "stat", Value::Num(2.0))
            .unwrap();
        vm.time = 15.0;
        vm.tick_count = 3;
        tick(&mut vm);
        wait_drain();

        // Tick 4: move mob to nullspace -> removed from active mobs list!
        vm.relocate(mob, None);
        vm.time = 20.0;
        vm.tick_count = 4;
        tick(&mut vm);
        wait_drain();

        vm.time = 25.0;
        vm.tick_count = 5;
        finish(&mut vm).unwrap();

        let archive = fs::read_dir(&replay_dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().and_then(|s| s.to_str()) == Some("dmrec"))
            .unwrap();
        let mut reader = ReplayArchiveReader::new(File::open(&archive).unwrap()).unwrap();
        reader.verify().unwrap();

        let mut ticks_by_num: HashMap<u64, Json> = HashMap::new();
        for sid in 0..reader.index["segments"].as_array().unwrap().len() {
            let body = reader.read_segment(sid as u32).unwrap();
            for t in body["ticks"].as_array().unwrap() {
                ticks_by_num.insert(t["tick"].as_u64().unwrap(), t.clone());
            }
        }

        assert_eq!(ticks_by_num[&0]["mobs"][0]["name"], "Subject One");
        assert_eq!(ticks_by_num[&0]["mobs"][0]["area"], "Room A");
        assert!(ticks_by_num[&1].get("mobs").is_none(), "unchanged tick must omit mobs");

        assert_eq!(ticks_by_num[&2]["mobs"][0]["name"], "Captain One");
        assert_eq!(ticks_by_num[&2]["mobs"][0]["key"], "CapCkey");
        assert_eq!(ticks_by_num[&2]["mobs"][0]["player"], true);

        assert_eq!(ticks_by_num[&3]["mobs"][0]["x"], 4);
        assert_eq!(ticks_by_num[&3]["mobs"][0]["area"], "Bridge Annex");
        assert!(
            ticks_by_num[&3]["markers"]
                .as_array()
                .is_some_and(|ms| ms.iter().any(|m| m["kind"] == "death" && m["label"] == "Captain One")),
            "expected death marker with updated mob name"
        );

        assert_eq!(ticks_by_num[&4]["mobs"].as_array().unwrap().len(), 0);
        // Seek index retains the mob's latest metadata cleanly.
        assert_eq!(reader.index["mobs"][0]["name"], "Captain One");
        assert_eq!(reader.index["mobs"][0]["area"], "Bridge Annex");

        *CONFIG_STATE.write().unwrap() = prev_cfg;
    }

    #[test]
    fn visual_replay_index_binary_search_seeks_keyframes_segments_and_bookmarks() {
        // Construct a 100-segment archive index with keyframes every 10 segments
        // and out-of-order bookmarks/markers to verify sorting and partition_point seeks.
        let mut segments = Vec::new();
        let mut offset = 1024u64;
        for sid in 0..100u32 {
            let start_tick = sid * 10;
            let end_tick = start_tick + 9;
            let keyframe = sid % 10 == 0;
            segments.push(json!({
                "id": sid,
                "start_tick": start_tick,
                "end_tick": end_tick,
                "start_wt": f64::from(start_tick) * 0.5,
                "end_wt": f64::from(end_tick) * 0.5,
                "offset": offset,
                "byte_len": 256,
                "keyframe": keyframe,
                "has_base": sid == 0,
            }));
            offset += 256;
        }
        let index_json = json!({
            "segments": segments,
            "markers": [
                {"tick": 420, "wt": 210.0, "kind": "bookmark", "label": "Shuttle called", "vis": "public"},
                {"tick": 55, "wt": 27.5, "kind": "join", "label": "Alice", "vis": "public"},
                {"tick": 120, "wt": 60.0, "kind": "bookmark", "label": "Power outage", "vis": "public"},
                {"tick": 750, "wt": 375.0, "kind": "death", "label": "Bob", "vis": "public"},
                {"tick": 880, "wt": 440.0, "kind": "bookmark", "label": "Explosion", "vis": "public"},
            ],
            "mobs": [],
            "total_ticks": 999,
            "duration_ms": 500_000,
            "round_meta": {
                "unique_icons": 12,
                "total_icon_refs": 1200,
                "icon_dedup_ratio": 100.0
            }
        });

        let idx = VisualReplayIndex::from_index_json(&index_json).unwrap();
        assert_eq!(idx.stats().segment_count, 100);
        assert_eq!(idx.stats().keyframe_count, 10);
        assert_eq!(idx.stats().marker_count, 5);
        assert_eq!(idx.stats().bookmark_count, 3);
        assert_eq!(idx.stats().unique_icons, 12);
        assert_eq!(idx.stats().icon_dedup_ratio, 100.0);

        // Keyframe & segment binary-search seeks across arbitrary ticks.
        let kf0 = idx.seek_keyframe_for_tick(0).unwrap();
        assert_eq!(kf0.id, 0);
        let kf_mid = idx.seek_keyframe_for_tick(455).unwrap();
        assert_eq!(kf_mid.id, 40);
        assert_eq!(kf_mid.start_tick, 400);
        let seg_mid = idx.seek_segment_for_tick(455).unwrap();
        assert_eq!(seg_mid.id, 45);

        let plan = idx.seek_plan_for_tick(455).unwrap();
        assert_eq!(plan.keyframe_segment_id, 40);
        assert_eq!(plan.target_segment_id, 45);
        assert!(plan.needs_base_segment);
        assert_eq!(plan.segment_ids(), 40..=45);

        let plan0 = idx.seek_plan_for_tick(5).unwrap();
        assert_eq!(plan0.keyframe_segment_id, 0);
        assert_eq!(plan0.target_segment_id, 0);
        assert!(!plan0.needs_base_segment);

        // Bookmark binary-search seeks (before, exact, between, after).
        assert!(idx.seek_bookmark_at_or_before(100).is_none());
        assert_eq!(idx.seek_bookmark_after(100).unwrap().label, "Power outage");
        assert_eq!(idx.seek_bookmark_at_or_before(120).unwrap().label, "Power outage");
        assert_eq!(idx.seek_bookmark_after(120).unwrap().label, "Shuttle called");
        assert_eq!(idx.seek_bookmark_at_or_before(500).unwrap().label, "Shuttle called");
        assert_eq!(idx.seek_bookmark_at_or_before(999).unwrap().label, "Explosion");
        assert!(idx.seek_bookmark_after(880).is_none());

        // Range marker query via dual partition_point.
        let range = idx.markers_in_tick_range(100, 750);
        let labels: Vec<&str> = range.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(labels, ["Power outage", "Shuttle called", "Bob"]);

        // Tick binary-search inside a decoded segment.
        let seg_ticks = vec![
            json!({"tick": 100}),
            json!({"tick": 102}),
            json!({"tick": 105}),
            json!({"tick": 109}),
        ];
        assert_eq!(VisualReplayIndex::seek_tick_in_segment(&seg_ticks, 99), None);
        assert_eq!(VisualReplayIndex::seek_tick_in_segment(&seg_ticks, 100), Some(0));
        assert_eq!(VisualReplayIndex::seek_tick_in_segment(&seg_ticks, 104), Some(1));
        assert_eq!(VisualReplayIndex::seek_tick_in_segment(&seg_ticks, 109), Some(3));
        assert_eq!(VisualReplayIndex::seek_tick_in_segment(&seg_ticks, 200), Some(3));
    }

    #[test]
    fn icon_resource_pool_deduplicates_icons_across_rows_and_overlays() {
        let mut pool = IconResourcePool::default();
        // Fake `"i":"bogus.dmi"` inside atom name must NOT be misclassified as an icon key.
        let r1 = r#"[1,1,1,1,"fake \"i\":\"bogus.dmi\" floor",{"i":"icons/floors.dmi","s":"tile","o":[{"i":"icons/decals.dmi","s":"stripe"}]}]"#;
        let r2 = r#"[2,2,1,1,"floor",{"i":"icons/floors.dmi","s":"tile"}]"#;
        let r3 = r#"[3,3,1,1,"wall",{"i":"icons/walls.dmi","s":"metal","o":[{"i":"icons/floors.dmi"}]}]"#;

        let refs1 = pool.observe_new_row(r1);
        let refs2 = pool.observe_new_row(r2);
        let refs3 = pool.observe_new_row(r3);
        assert_eq!(refs1, 2);
        assert_eq!(refs2, 1);
        assert_eq!(refs3, 2);
        // Simulate reusing r1 and r2 unchanged across 3 more ticks.
        for _ in 0..3 {
            pool.observe_reused_row(refs1);
            pool.observe_reused_row(refs2);
        }

        // Interning returns identical Arc<str> pointer and stable ID.
        let (h1, id1) = pool.intern("icons/floors.dmi");
        let (h2, id2) = pool.intern("icons/floors.dmi");
        assert_eq!(id1, id2);
        assert!(Arc::ptr_eq(h1.as_ref().unwrap(), h2.as_ref().unwrap()));

        let stats = pool.stats();
        assert_eq!(stats.unique_icons, 3); // floors.dmi, decals.dmi, walls.dmi (NOT bogus.dmi)
        // 5 initial + 3*(2+1) reused + 2 direct interns = 16 total refs
        assert_eq!(stats.total_icon_refs, 16);
        assert_eq!(stats.total_rows, 9);
        assert_eq!(stats.reused_rows, 6);
        assert_eq!(stats.icon_dedup_ratio, ((16.0 / 3.0) * 1000.0f64).round() / 1000.0);
    }

    #[test]
    fn recorded_visual_archive_reports_icon_dedup_keyframes_and_bookmarks() {
        let _guard = TEST_CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev_cfg = CONFIG_STATE.read().unwrap().clone();
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("dedup_stats.dme");
        let src = r#"
/world
	maxx = 8
	maxy = 8
	maxz = 1
	turf = /turf/floor
/turf/floor
	icon = 'floors.dmi'
	icon_state = "steel"
/obj/crate
	icon = 'crates.dmi'
	icon_state = "crate"
/world/New()
	..()
	new /obj/crate(locate(2, 2, 1))
	new /obj/crate(locate(3, 2, 1))
"#;
        fs::write(&dme, src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let replay_dir = dir.path().join("replays");
        configure(
            Config {
                enabled: true,
                mode: "visual".into(),
                dir: replay_dir.clone(),
                record_hz: 2,
                keyframe_secs: 1, // force multiple keyframes quickly
                ..Config::default()
            },
            &[],
            dir.path(),
        )
        .unwrap();

        let wait_sealed = |expected: u64| {
            let deadline = Instant::now() + Duration::from_secs(2);
            while CAP.with_borrow(|c| {
                c.as_ref()
                    .is_some_and(|cap| cap.sealed.load(Acquire) < expected)
            }) && Instant::now() < deadline
            {
                thread::yield_now();
            }
        };

        vm.time = 0.0;
        vm.tick_count = 0;
        begin(&mut vm).unwrap();
        wait_sealed(1);

        // Add bookmarks and advance past keyframe interval.
        assert!(enqueue(Command::Bookmark("Alpha".into())));
        vm.time = 5.0;
        vm.tick_count = 1;
        tick(&mut vm);
        wait_sealed(2);

        assert!(enqueue(Command::Bookmark("Bravo".into())));
        vm.time = 15.0;
        vm.tick_count = 3;
        tick(&mut vm);
        wait_sealed(3);

        let live_status = status();
        assert!(live_status["unique_icons"].as_u64().unwrap() >= 2);
        assert!(live_status["icon_dedup_ratio"].as_f64().unwrap() > 1.0);
        assert!(live_status["keyframe_count"].as_u64().unwrap() >= 2);
        assert_eq!(live_status["bookmark_count"], 2);

        vm.time = 20.0;
        vm.tick_count = 4;
        finish(&mut vm).unwrap();

        let archive = fs::read_dir(&replay_dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().and_then(|s| s.to_str()) == Some("dmrec"))
            .unwrap();
        let mut reader = ReplayArchiveReader::new(File::open(&archive).unwrap()).unwrap();
        reader.verify().unwrap();

        let summary = archive_summary_json("dedup-test", &reader);
        assert!(summary["keyframe_count"].as_u64().unwrap() >= 2);
        assert_eq!(summary["bookmark_count"], 2);
        assert!(summary["unique_icons"].as_u64().unwrap() >= 2);
        assert!(summary["icon_dedup_ratio"].as_f64().unwrap() > 1.0);

        let index = VisualReplayIndex::from_reader(&reader).unwrap();
        assert!(index.stats().keyframe_count >= 2);
        assert_eq!(index.stats().bookmark_count, 2);
        assert_eq!(index.seek_bookmark_at_or_before(1).unwrap().label, "Alpha");
        assert_eq!(index.seek_bookmark_after(1).unwrap().label, "Bravo");
        assert!(index.seek_plan_for_tick(3).is_some());

        let scanned = scan_archive_icon_stats(&mut reader).unwrap();
        assert!(scanned.unique_icons >= 2);
        assert!(scanned.total_icon_refs >= 66); // 64 floor tiles + 2 crates
        assert!(scanned.icon_dedup_ratio > 10.0);

        *CONFIG_STATE.write().unwrap() = prev_cfg;
    }
}
