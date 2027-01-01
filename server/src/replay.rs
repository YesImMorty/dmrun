//! Deterministic input replay & time-travel verification (`.dmreplay`).
//!
//! Records every client session event (connect, disconnect, move, command,
//! click, topic, raw input, world.Topic) alongside periodic SHA-256 world state
//! checkpoints into a versioned, zlib-compressed, checksum-verified binary
//! archive (`DMRPLAY1`).
//!
//! When recording is disabled, hot-path hooks in `world/input.rs` and
//! `world/tick.rs` execute a single thread-local boolean check with zero
//! allocations and zero locking.

use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, ensure, Context, Result};
use bincode::Options;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::fast::{HashMap, HashSet};
use crate::generator::Gen;
use crate::interp::{sym, Place, PointerTarget, Vm};
use crate::net::{Login, WsOut};
use crate::value::{ObjId, ResourceFile, Value};

pub const REPLAY_MAGIC: &[u8; 8] = b"DMRPLAY1";
pub const REPLAY_VERSION: u32 = 1;
pub const DEFAULT_CHECKPOINT_INTERVAL: u64 = 20;
const MAX_REPLAY_BYTES: u64 = 256 << 20;

// ---------------------------------------------------------------------------
// Deterministic RNG seed tracking

static SEED_COUNTER: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static ACTIVE_RNG_SEED: Cell<Option<u64>> = const { Cell::new(None) };
    static REPLAY_RECORDING: Cell<bool> = const { Cell::new(false) };
    static REPLAY_TICK_HOOK: Cell<bool> = const { Cell::new(false) };
    static RECORDER: RefCell<Option<ReplayRecorder>> = const { RefCell::new(None) };
}

/// Seed the thread-local DM RNG and record the active seed for replay/snapshot metadata.
pub fn seed_rng(seed: u64) {
    ACTIVE_RNG_SEED.with(|s| s.set(Some(seed)));
    crate::natives::seed(seed);
}

/// Return the last deterministic seed installed on this thread via [`seed_rng`].
pub fn active_rng_seed() -> Option<u64> {
    ACTIVE_RNG_SEED.with(Cell::get)
}

/// Install the snapshot's seed metadata only after successful validation.
/// A seed supplied for a fresh boot must not leak into an unseeded restore.
pub(crate) fn restore_snapshot_rng(
    seed: u64, explicit: bool, cursor: Option<std::num::NonZeroU64>,
) {
    ACTIVE_RNG_SEED.with(|s| s.set(explicit.then_some(seed)));
    match cursor {
        Some(cursor) => crate::natives::restore_rng_cursor(cursor),
        None => crate::natives::seed(seed),
    }
}

/// Generate a fresh non-zero 64-bit seed when the user did not supply `DMRUN_RANDOM_SEED`.
pub fn generate_seed() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x5eed_cafe_1234_5678);
    let seq = SEED_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = u64::from(std::process::id());
    let mut x = nanos ^ pid.rotate_left(19) ^ seq.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    if x == 0 { 1 } else { x }
}

/// Format a 32-byte digest as lowercase hexadecimal.
pub fn hex32(bytes: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// World source / compiled tree fingerprint (shared by replay and snapshot)

/// Compute a stable SHA-256 fingerprint binding a `.dmreplay` or `.dmsnap`
/// artifact to the exact `.dme`, defines, compiled `ObjectTree` schema, and
/// map/source inputs.
///
/// For worlds with <= 64 source files (all unit fixtures, examples, and
/// synthetic benchmark worlds), hashes the full raw bytes of every source and
/// map file so even single-character proc-body edits invalidate immediately.
/// For massive SS13 trees (> 64 files), hashes the `.dme` and `.dmm` raw bytes,
/// the complete `ObjectTree` type/var/proc layout, and every included file's
/// `(path, len, mtime)` to stay under a few milliseconds on warm snapshot boot.
pub fn compute_world_fingerprint(
    dme: &Path,
    ctx: &dm::Context,
    tree: &dm::objtree::ObjectTree,
    defines: &[(String, String)],
    maps: &[PathBuf],
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"DMRWORLD1");
    hash_str(&mut hasher, dm::COMPILER_SCHEMA);

    // Canonicalized sorted defines.
    let mut sorted_defs = defines.to_vec();
    sorted_defs.sort();
    hasher.update((sorted_defs.len() as u64).to_le_bytes());
    for (k, v) in &sorted_defs {
        hash_str(&mut hasher, k);
        hash_str(&mut hasher, v);
    }

    // ObjectTree structural schema (guarantees identical NodeIndex assignments).
    let type_count = tree.type_count();
    hasher.update((type_count as u64).to_le_bytes());
    for idx in 0..type_count {
        let ni = dm::objtree::NodeIndex::new(idx);
        let ty = &tree[ni];
        hasher.update((idx as u32).to_le_bytes());
        hash_str(&mut hasher, &ty.path);
        let parent = ty.parent_type_index().map_or(u32::MAX, |p| p.index() as u32);
        hasher.update(parent.to_le_bytes());

        let mut var_names: Vec<&str> = ty.vars.keys().map(String::as_str).collect();
        var_names.sort_unstable();
        hasher.update((var_names.len() as u32).to_le_bytes());
        for vn in var_names {
            hash_str(&mut hasher, vn);
            let var = &ty.vars[vn];
            let is_static = var
                .declaration
                .as_ref()
                .is_some_and(|d| d.var_type.flags.is_static());
            hasher.update([u8::from(is_static)]);
            hasher.update((var.value.declaration_order as u64).to_le_bytes());
        }

        let mut proc_names: Vec<&str> = ty.procs.keys().map(String::as_str).collect();
        proc_names.sort_unstable();
        hasher.update((proc_names.len() as u32).to_le_bytes());
        for pn in proc_names {
            hash_str(&mut hasher, pn);
            let pv = &ty.procs[pn];
            hasher.update((pv.value.len() as u32).to_le_bytes());
            for def in &pv.value {
                hasher.update((def.declaration_order as u64).to_le_bytes());
                hasher.update(def.location.line.to_le_bytes());
                hasher.update(u32::from(def.location.column).to_le_bytes());
            }
        }
    }

    // Always hash the root .dme file contents when readable.
    hash_str(&mut hasher, &dme.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
    if let Ok(bytes) = std::fs::read(dme) {
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }

    // Collect included source files + maps.
    let mut files: Vec<PathBuf> = Vec::new();
    ctx.clone_file_list().for_each(|p| {
        if !p.as_os_str().is_empty() {
            files.push(p.to_owned());
        }
    });
    files.sort();
    files.dedup();

    let full_content_hash = files.len() <= 64;
    hasher.update([u8::from(full_content_hash)]);
    hasher.update((files.len() as u64).to_le_bytes());
    let base_dir = dme.parent().filter(|p| !p.as_os_str().is_empty());
    for path in &files {
        let resolved = if path.is_absolute() {
            path.clone()
        } else if let Some(base) = base_dir {
            base.join(path)
        } else {
            path.clone()
        };
        hash_str(&mut hasher, &path.to_string_lossy());
        if full_content_hash {
            if let Ok(bytes) = std::fs::read(&resolved) {
                hasher.update((bytes.len() as u64).to_le_bytes());
                hasher.update(&bytes);
            } else {
                hasher.update(u64::MAX.to_le_bytes());
            }
        } else if let Ok(meta) = std::fs::metadata(&resolved) {
            hasher.update(meta.len().to_le_bytes());
            let mtime_ns = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0);
            hasher.update(mtime_ns.to_le_bytes());
        } else {
            hasher.update(u64::MAX.to_le_bytes());
        }
    }

    // Hash all map files in include order (always content-hashed since maps directly build turfs).
    hasher.update((maps.len() as u64).to_le_bytes());
    for map in maps {
        hash_str(
            &mut hasher,
            &map.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
        );
        if let Ok(bytes) = std::fs::read(map) {
            hasher.update((bytes.len() as u64).to_le_bytes());
            hasher.update(&bytes);
        } else {
            hasher.update(u64::MAX.to_le_bytes());
        }
    }

    hasher.finalize().into()
}

#[inline]
fn hash_str(h: &mut Sha256, s: &str) {
    h.update((s.len() as u64).to_le_bytes());
    h.update(s.as_bytes());
}

#[inline]
fn canonical_f32_bits(n: f32) -> u32 {
    if n.is_nan() { 0x7fc0_0000 } else { n.to_bits() }
}

// ---------------------------------------------------------------------------
// Replay binary schema

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ReplayHeader {
    pub version: u32,
    pub dme_path: String,
    pub dme_fingerprint: [u8; 32],
    pub random_seed: u64,
    pub tick_lag: f32,
    pub defines: Vec<(String, String)>,
    pub created_unix_ms: u64,
    pub checkpoint_interval: u64,
    pub total_ticks: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ReplayEntry {
    pub tick: u64,
    pub event: ReplayEvent,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum ReplayEvent {
    ClientConnect {
        client_key: String,
        ckey: String,
        addr: String,
        cid: String,
        locale: String,
    },
    ClientDisconnect {
        client_key: String,
    },
    Command {
        client_key: String,
        text: String,
    },
    Move {
        client_key: String,
        dir: i32,
        held: bool,
    },
    Click {
        client_key: String,
        target_id: u32,
        params: String,
    },
    Topic {
        client_key: String,
        href: String,
    },
    /// Fallback preserving any additional client JSON event (mouse_down/up/drag/drop,
    /// prompt_reply, statpanel, stat_click, context_menu, invoke_obj_verb, winget_reply).
    RawInput {
        client_key: String,
        raw_json: String,
    },
    /// Out-of-band `world.Topic(query, addr)` call.
    WorldTopic {
        query: String,
        addr: String,
    },
    Checkpoint {
        tick: u64,
        state_hash: [u8; 32],
        obj_count: u32,
        world_time: f32,
    },
    /// Appended to retain the bincode discriminants of all historical events.
    /// Replay world/New with this seed, then reseed to header.random_seed
    /// at the promotion tick, immediately before its first checkpoint.
    WarmStart { boot_seed: u64 },
}

impl ReplayEvent {
    fn kind_name(&self) -> &'static str {
        match self {
            Self::ClientConnect { .. } => "ClientConnect",
            Self::ClientDisconnect { .. } => "ClientDisconnect",
            Self::Command { .. } => "Command",
            Self::Move { .. } => "Move",
            Self::Click { .. } => "Click",
            Self::Topic { .. } => "Topic",
            Self::RawInput { .. } => "RawInput",
            Self::WorldTopic { .. } => "WorldTopic",
            Self::Checkpoint { .. } => "Checkpoint",
            Self::WarmStart { .. } => "WarmStart",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ReplayFile {
    pub header: ReplayHeader,
    pub events: Vec<ReplayEntry>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReplayIntegrity {
    pub ok: bool,
    pub magic_valid: bool,
    pub version_valid: bool,
    pub sha256_valid: bool,
    pub non_truncated: bool,
    pub monotonic_ticks: bool,
    pub checkpoint_continuity: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct CheckpointSpacing {
    pub min: Option<u64>,
    pub avg: Option<f64>,
    pub max: Option<u64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ReplayTimeline {
    pub first_tick: Option<u64>,
    pub last_tick: Option<u64>,
    pub total_ticks: u64,
    pub tick_span: u64,
    pub duration_secs: f64,
    pub checkpoint_count: usize,
    pub checkpoint_spacing: CheckpointSpacing,
    pub event_histogram: std::collections::BTreeMap<String, u64>,
    pub compressed_bytes: u64,
    pub uncompressed_bytes: u64,
    pub compression_ratio: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ReplayVerificationReport {
    pub ok: bool,
    pub format: String,
    pub version: Option<u32>,
    pub file_bytes: u64,
    pub integrity: ReplayIntegrity,
    pub timeline: Option<ReplayTimeline>,
}

struct DecodedReplay {
    file: ReplayFile,
    compressed_bytes: u64,
    uncompressed_bytes: u64,
    trailing_zlib_bytes: usize,
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn is_chat_command(text: &str) -> bool {
    let first = text.split_whitespace().next().unwrap_or("");
    matches!(
        first.to_ascii_lowercase().as_str(),
        "say" | "whisper" | "ooc" | "looc" | "me" | "emote" | "asay" | "dsay" | "msay" | "say_hi"
    )
}

impl ReplayFile {
    pub fn boot_seed(&self) -> u64 {
        match self.events.first().map(|e| &e.event) {
            Some(ReplayEvent::WarmStart { boot_seed }) => *boot_seed,
            _ => self.header.random_seed,
        }
    }

    /// Serialize, zlib-compress, checksum with SHA-256, and atomically write to `path`.
    pub fn save(&self, path: &Path) -> Result<usize> {
        let encoded = bincode::DefaultOptions::new()
            .with_varint_encoding()
            .with_limit(MAX_REPLAY_BYTES)
            .serialize(self)
            .context("serialize replay payload")?;

        let mut enc = ZlibEncoder::new(Vec::with_capacity(encoded.len() / 2 + 64), Compression::fast());
        enc.write_all(&encoded).context("compress replay payload")?;
        let compressed = enc.finish().context("finish replay compression")?;

        let mut body = Vec::with_capacity(12 + compressed.len() + 32);
        body.extend_from_slice(REPLAY_MAGIC);
        body.extend_from_slice(&REPLAY_VERSION.to_le_bytes());
        body.extend_from_slice(&compressed);
        let digest: [u8; 32] = Sha256::digest(&body).into();
        body.extend_from_slice(&digest);

        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create replay directory {}", parent.display()))?;
        }
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let mut tmp = tempfile::NamedTempFile::new_in(parent)
            .with_context(|| format!("create temp replay in {}", parent.display()))?;
        tmp.write_all(&body).context("write replay file")?;
        tmp.flush().context("flush replay file")?;
        tmp.persist(path)
            .map_err(|e| anyhow::anyhow!("persist replay {}: {}", path.display(), e.error))?;
        Ok(body.len())
    }

    /// Read, verify magic/version/SHA-256 footer, decompress, and deserialize a `.dmreplay` file.
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path)
            .with_context(|| format!("read replay {}", path.display()))?;
        Self::from_bytes(&bytes)
            .with_context(|| format!("decode replay {}", path.display()))
    }

    fn from_bytes_with_stats(bytes: &[u8]) -> Result<DecodedReplay> {
        ensure!(bytes.len() >= 12 + 32, "truncated replay file ({} bytes)", bytes.len());
        ensure!(&bytes[..8] == REPLAY_MAGIC, "invalid replay magic (expected DMRPLAY1)");
        let version = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        ensure!(version == REPLAY_VERSION, "unsupported replay version {version} (expected {REPLAY_VERSION})");

        let split = bytes.len() - 32;
        let expected_digest = &bytes[split..];
        let actual_digest: [u8; 32] = Sha256::digest(&bytes[..split]).into();
        ensure!(
            actual_digest.as_slice() == expected_digest,
            "replay SHA-256 integrity check failed (corrupted or truncated file)"
        );

        let compressed = &bytes[12..split];
        let mut zlib = ZlibDecoder::new(compressed);
        let mut raw = Vec::new();
        (&mut zlib)
            .take(MAX_REPLAY_BYTES + 1)
            .read_to_end(&mut raw)
            .context("decompress replay payload")?;
        ensure!(
            (raw.len() as u64) <= MAX_REPLAY_BYTES,
            "replay payload exceeds maximum size ({MAX_REPLAY_BYTES} bytes)"
        );
        let trailing_zlib_bytes = compressed.len().saturating_sub(zlib.total_in() as usize);

        let file: Self = bincode::DefaultOptions::new()
            .with_varint_encoding()
            .with_limit(MAX_REPLAY_BYTES)
            .deserialize(&raw)
            .context("deserialize replay payload")?;
        ensure!(
            file.header.version == REPLAY_VERSION,
            "replay header version mismatch ({})",
            file.header.version
        );
        Ok(DecodedReplay {
            file,
            compressed_bytes: compressed.len() as u64,
            uncompressed_bytes: raw.len() as u64,
            trailing_zlib_bytes,
        })
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        Ok(Self::from_bytes_with_stats(bytes)?.file)
    }

    /// Last tick covered by this replay (maximum of `header.total_ticks` and event ticks).
    pub fn effective_total_ticks(&self) -> u64 {
        let max_ev = self.events.iter().map(|e| e.tick).max().unwrap_or(0);
        self.header.total_ticks.max(max_ev)
    }

    /// Check the requested verification range before executing any DM code.
    /// Short replay runs may stop between checkpoints, but full runs need
    /// a recorded final state to compare with.
    pub(crate) fn require_checkpoints(&self, max_ticks: Option<u64>) -> Result<()> {
        let total = self.effective_total_ticks();
        let until = max_ticks.unwrap_or(total);
        ensure!(until <= total, "cannot verify beyond the last recorded tick {total}");
        let mut previous = 0;
        let mut last = None;
        for entry in &self.events {
            ensure!(entry.tick >= previous, "replay events are out of order");
            previous = entry.tick;
            if let ReplayEvent::Checkpoint { tick, .. } = &entry.event {
                ensure!(*tick == entry.tick, "inconsistent replay checkpoint tick");
                if *tick <= until { last = Some(*tick); }
            }
        }
        ensure!(until < total || last == Some(total), "replay has no final checkpoint at tick {total}");
        ensure!(last.is_some(), "no recorded checkpoint in the requested replay interval");
        Ok(())
    }

    fn analyze_frames(
        &self,
        mut integrity: ReplayIntegrity,
        compressed_bytes: u64,
        uncompressed_bytes: u64,
    ) -> (ReplayIntegrity, ReplayTimeline) {
        const MAX_DETAIL_ERRORS: usize = 16;
        const MAX_DETAIL_WARNINGS: usize = 32;

        if self.header.version != REPLAY_VERSION {
            integrity.version_valid = false;
            integrity.errors.push(format!(
                "replay header version mismatch ({} != {REPLAY_VERSION})",
                self.header.version
            ));
        }
        if !self.header.tick_lag.is_finite() || self.header.tick_lag <= 0.0 {
            integrity.errors.push(format!(
                "invalid header tick_lag ({})",
                self.header.tick_lag
            ));
        }
        if self.header.dme_path.trim().is_empty() {
            integrity.warnings.push("header dme_path is empty".into());
        }

        let mut histogram: std::collections::BTreeMap<String, u64> =
            std::collections::BTreeMap::new();
        for key in [
            "inputs",
            "connects",
            "disconnects",
            "moves",
            "commands",
            "chats",
            "clicks",
            "topics",
            "world_topics",
            "raw_inputs",
            "checkpoints",
            "warm_starts",
        ] {
            histogram.insert(key.to_owned(), 0);
        }

        let mut first_tick: Option<u64> = None;
        let mut last_tick: Option<u64> = None;
        let mut max_event_tick: u64 = 0;
        let mut prev_tick: u64 = 0;
        let mut suppressed_order_errors: usize = 0;

        let mut checkpoint_count: usize = 0;
        let mut prev_cp_tick: Option<u64> = None;
        let mut prev_cp_world_time: Option<f32> = None;
        let mut spacing_min: Option<u64> = None;
        let mut spacing_max: Option<u64> = None;
        let mut spacing_sum: u128 = 0;
        let mut spacing_samples: u64 = 0;
        let mut connected_clients: HashSet<String> = HashSet::default();

        for (idx, entry) in self.events.iter().enumerate() {
            if first_tick.is_none() {
                first_tick = Some(entry.tick);
            }
            last_tick = Some(entry.tick);
            if entry.tick > max_event_tick {
                max_event_tick = entry.tick;
            }
            if idx > 0 && entry.tick < prev_tick {
                integrity.monotonic_ticks = false;
                if integrity.errors.len() < MAX_DETAIL_ERRORS {
                    integrity.errors.push(format!(
                        "non-monotonic tick at event #{idx}: tick {} < previous tick {prev_tick}",
                        entry.tick
                    ));
                } else {
                    suppressed_order_errors += 1;
                }
            }
            prev_tick = entry.tick;

            match &entry.event {
                ReplayEvent::ClientConnect { client_key, ckey, .. } => {
                    *histogram.get_mut("inputs").unwrap() += 1;
                    *histogram.get_mut("connects").unwrap() += 1;
                    let norm = if ckey.is_empty() {
                        crate::world::ckey(client_key)
                    } else {
                        ckey.clone()
                    };
                    connected_clients.insert(norm);
                }
                ReplayEvent::ClientDisconnect { client_key } => {
                    *histogram.get_mut("inputs").unwrap() += 1;
                    *histogram.get_mut("disconnects").unwrap() += 1;
                    let norm = crate::world::ckey(client_key);
                    if !connected_clients.remove(&norm)
                        && integrity.warnings.len() < MAX_DETAIL_WARNINGS
                    {
                        integrity.warnings.push(format!(
                            "disconnect at tick {} for client {:?} without matching connect",
                            entry.tick, client_key
                        ));
                    }
                }
                ReplayEvent::Move { .. } => {
                    *histogram.get_mut("inputs").unwrap() += 1;
                    *histogram.get_mut("moves").unwrap() += 1;
                }
                ReplayEvent::Command { text, .. } => {
                    *histogram.get_mut("inputs").unwrap() += 1;
                    *histogram.get_mut("commands").unwrap() += 1;
                    if is_chat_command(text) {
                        *histogram.get_mut("chats").unwrap() += 1;
                    }
                }
                ReplayEvent::Click { .. } => {
                    *histogram.get_mut("inputs").unwrap() += 1;
                    *histogram.get_mut("clicks").unwrap() += 1;
                }
                ReplayEvent::Topic { .. } => {
                    *histogram.get_mut("inputs").unwrap() += 1;
                    *histogram.get_mut("topics").unwrap() += 1;
                }
                ReplayEvent::WorldTopic { .. } => {
                    *histogram.get_mut("inputs").unwrap() += 1;
                    *histogram.get_mut("world_topics").unwrap() += 1;
                }
                ReplayEvent::RawInput { .. } => {
                    *histogram.get_mut("inputs").unwrap() += 1;
                    *histogram.get_mut("raw_inputs").unwrap() += 1;
                }
                ReplayEvent::WarmStart { .. } => {
                    *histogram.get_mut("warm_starts").unwrap() += 1;
                    if idx != 0 {
                        integrity.errors.push(format!(
                            "WarmStart event at index {idx} must be at index 0"
                        ));
                    }
                }
                ReplayEvent::Checkpoint { tick: cp_tick, world_time, .. } => {
                    *histogram.get_mut("checkpoints").unwrap() += 1;
                    checkpoint_count += 1;
                    if *cp_tick != entry.tick {
                        integrity.checkpoint_continuity = false;
                        if integrity.errors.len() < MAX_DETAIL_ERRORS {
                            integrity.errors.push(format!(
                                "checkpoint tick mismatch at event #{idx}: entry.tick={} != checkpoint.tick={cp_tick}",
                                entry.tick
                            ));
                        }
                    }
                    if !world_time.is_finite() {
                        integrity.checkpoint_continuity = false;
                        if integrity.errors.len() < MAX_DETAIL_ERRORS {
                            integrity.errors.push(format!(
                                "non-finite checkpoint world_time at tick {cp_tick}"
                            ));
                        }
                    } else if let Some(prev_wt) = prev_cp_world_time {
                        if *world_time < prev_wt && integrity.warnings.len() < MAX_DETAIL_WARNINGS {
                            integrity.warnings.push(format!(
                                "checkpoint world_time regressed at tick {cp_tick} ({world_time} < {prev_wt})"
                            ));
                        }
                    }
                    if world_time.is_finite() {
                        prev_cp_world_time = Some(*world_time);
                    }
                    if let Some(prev_cp) = prev_cp_tick {
                        if *cp_tick == prev_cp {
                            if integrity.warnings.len() < MAX_DETAIL_WARNINGS {
                                integrity.warnings.push(format!(
                                    "duplicate checkpoint recorded at tick {cp_tick}"
                                ));
                            }
                        } else if *cp_tick > prev_cp {
                            let gap = *cp_tick - prev_cp;
                            spacing_min = Some(spacing_min.map_or(gap, |m| m.min(gap)));
                            spacing_max = Some(spacing_max.map_or(gap, |m| m.max(gap)));
                            spacing_sum += u128::from(gap);
                            spacing_samples += 1;
                            if self.header.checkpoint_interval > 0
                                && gap > self.header.checkpoint_interval.saturating_mul(2)
                                && integrity.warnings.len() < MAX_DETAIL_WARNINGS
                            {
                                integrity.warnings.push(format!(
                                    "checkpoint gap of {gap} ticks between {prev_cp} and {cp_tick} exceeds configured interval {}",
                                    self.header.checkpoint_interval
                                ));
                            }
                        }
                    }
                    prev_cp_tick = Some(*cp_tick);
                }
            }
        }

        if suppressed_order_errors > 0 {
            integrity.errors.push(format!(
                "... plus {suppressed_order_errors} additional non-monotonic tick error(s)"
            ));
        }

        let total_ticks = self.effective_total_ticks();
        if max_event_tick > self.header.total_ticks {
            integrity.warnings.push(format!(
                "header.total_ticks ({}) is smaller than max event tick ({max_event_tick})",
                self.header.total_ticks
            ));
        }
        if self.events.is_empty() {
            integrity.warnings.push("replay contains no events".into());
        } else if checkpoint_count == 0 && total_ticks > 0 {
            integrity.warnings.push("replay contains no checkpoints".into());
        } else if let Some(last_cp) = prev_cp_tick {
            if last_cp < total_ticks {
                integrity.warnings.push(format!(
                    "no final checkpoint at tick {total_ticks} (last checkpoint at tick {last_cp})"
                ));
            }
        }

        integrity.ok = integrity.errors.is_empty()
            && integrity.magic_valid
            && integrity.version_valid
            && integrity.sha256_valid
            && integrity.non_truncated
            && integrity.monotonic_ticks
            && integrity.checkpoint_continuity;

        let tick_span = match (first_tick, last_tick) {
            (Some(a), Some(b)) => b.saturating_sub(a),
            _ => 0,
        };
        let duration_secs = if self.header.tick_lag.is_finite() && self.header.tick_lag > 0.0 {
            round3((total_ticks as f64) * (f64::from(self.header.tick_lag) / 10.0))
        } else {
            0.0
        };
        let avg_spacing = if spacing_samples > 0 {
            Some(round3(spacing_sum as f64 / spacing_samples as f64))
        } else {
            None
        };
        let compression_ratio = if compressed_bytes > 0 {
            round3(uncompressed_bytes as f64 / compressed_bytes as f64)
        } else {
            0.0
        };

        let timeline = ReplayTimeline {
            first_tick,
            last_tick,
            total_ticks,
            tick_span,
            duration_secs,
            checkpoint_count,
            checkpoint_spacing: CheckpointSpacing {
                min: spacing_min,
                avg: avg_spacing,
                max: spacing_max,
            },
            event_histogram: histogram,
            compressed_bytes,
            uncompressed_bytes,
            compression_ratio,
        };
        (integrity, timeline)
    }

    fn inspect_json_with_stats(
        &self,
        file_bytes: u64,
        compressed_bytes: u64,
        uncompressed_bytes: u64,
        trailing_zlib_bytes: usize,
    ) -> serde_json::Value {
        let mut by_kind: std::collections::BTreeMap<&'static str, u64> = std::collections::BTreeMap::new();
        let mut checkpoints: Vec<serde_json::Value> = Vec::new();
        let mut input_events = 0u64;
        for entry in &self.events {
            *by_kind.entry(entry.event.kind_name()).or_default() += 1;
            if let ReplayEvent::Checkpoint { tick, state_hash, obj_count, world_time } = &entry.event {
                checkpoints.push(serde_json::json!({
                    "tick": tick,
                    "state_hash": hex32(state_hash),
                    "obj_count": obj_count,
                    "world_time": world_time,
                }));
            } else if !matches!(entry.event, ReplayEvent::WarmStart { .. }) {
                input_events += 1;
            }
        }
        let mut base_integrity = ReplayIntegrity {
            ok: true,
            magic_valid: true,
            version_valid: true,
            sha256_valid: true,
            non_truncated: true,
            monotonic_ticks: true,
            checkpoint_continuity: true,
            errors: Vec::new(),
            warnings: Vec::new(),
        };
        if trailing_zlib_bytes > 0 {
            base_integrity.warnings.push(format!(
                "trailing {trailing_zlib_bytes} byte(s) after zlib stream"
            ));
        }
        let (integrity, timeline) =
            self.analyze_frames(base_integrity, compressed_bytes, uncompressed_bytes);

        let ticks = self.effective_total_ticks();
        let duration_secs = (ticks as f64) * (f64::from(self.header.tick_lag) / 10.0);
        serde_json::json!({
            "format": "DMRPLAY1",
            "version": self.header.version,
            "dme_path": self.header.dme_path,
            "dme_fingerprint": hex32(&self.header.dme_fingerprint),
            "random_seed": self.header.random_seed,
            "tick_lag": self.header.tick_lag,
            "defines": self.header.defines,
            "created_unix_ms": self.header.created_unix_ms,
            "checkpoint_interval": self.header.checkpoint_interval,
            "ticks": ticks,
            "duration_secs": round3(duration_secs),
            "events": self.events.len(),
            "input_events": input_events,
            "checkpoints": checkpoints.len(),
            "event_breakdown": by_kind,
            "first_checkpoint": checkpoints.first().cloned(),
            "last_checkpoint": checkpoints.last().cloned(),
            "file_bytes": file_bytes,
            "integrity": integrity,
            "timeline": timeline,
        })
    }

    /// Return a structured JSON summary for `--replay-inspect`.
    pub fn inspect_json(&self, file_bytes: u64) -> serde_json::Value {
        let uncompressed_bytes = bincode::DefaultOptions::new()
            .with_varint_encoding()
            .serialized_size(self)
            .unwrap_or(0);
        let compressed_bytes = file_bytes.saturating_sub(44);
        self.inspect_json_with_stats(file_bytes, compressed_bytes, uncompressed_bytes, 0)
    }
}

/// Validate every container header, SHA-256 footer, compressed frame, and event invariant
/// in raw `.dmreplay` bytes without booting a VM. Never panics on truncated or corrupted input.
pub fn verify_bytes(bytes: &[u8]) -> ReplayVerificationReport {
    let file_bytes = bytes.len() as u64;
    let mut integrity = ReplayIntegrity {
        ok: false,
        magic_valid: false,
        version_valid: false,
        sha256_valid: false,
        non_truncated: true,
        monotonic_ticks: true,
        checkpoint_continuity: true,
        errors: Vec::new(),
        warnings: Vec::new(),
    };
    let mut version_out: Option<u32> = None;

    if bytes.len() < 8 {
        integrity.non_truncated = false;
        integrity.errors.push(format!(
            "truncated replay file ({} bytes; minimum header+footer is 44 bytes)",
            bytes.len()
        ));
        return ReplayVerificationReport {
            ok: false,
            format: "DMRPLAY1".into(),
            version: None,
            file_bytes,
            integrity,
            timeline: None,
        };
    }

    integrity.magic_valid = &bytes[..8] == REPLAY_MAGIC;
    if !integrity.magic_valid {
        integrity
            .errors
            .push("invalid replay magic (expected DMRPLAY1)".into());
    }

    if bytes.len() >= 12 {
        let ver = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        version_out = Some(ver);
        integrity.version_valid = ver == REPLAY_VERSION;
        if !integrity.version_valid {
            integrity.errors.push(format!(
                "unsupported replay version {ver} (expected {REPLAY_VERSION})"
            ));
        }
    }

    if bytes.len() < 12 + 32 {
        integrity.non_truncated = false;
        integrity.errors.push(format!(
            "truncated replay file ({} bytes; minimum header+footer is 44 bytes)",
            bytes.len()
        ));
        return ReplayVerificationReport {
            ok: false,
            format: "DMRPLAY1".into(),
            version: version_out,
            file_bytes,
            integrity,
            timeline: None,
        };
    }

    let split = bytes.len() - 32;
    let expected_digest = &bytes[split..];
    let actual_digest: [u8; 32] = Sha256::digest(&bytes[..split]).into();
    integrity.sha256_valid = actual_digest.as_slice() == expected_digest;
    if !integrity.sha256_valid {
        integrity
            .errors
            .push("replay SHA-256 integrity check failed (corrupted or truncated file)".into());
    }

    if !integrity.magic_valid || !integrity.version_valid {
        return ReplayVerificationReport {
            ok: false,
            format: "DMRPLAY1".into(),
            version: version_out,
            file_bytes,
            integrity,
            timeline: None,
        };
    }

    let compressed = &bytes[12..split];
    let mut zlib = ZlibDecoder::new(compressed);
    let mut raw = Vec::new();
    match (&mut zlib)
        .take(MAX_REPLAY_BYTES + 1)
        .read_to_end(&mut raw)
    {
        Ok(_) => {}
        Err(err) => {
            integrity.non_truncated = false;
            integrity
                .errors
                .push(format!("failed to decompress replay payload: {err}"));
            return ReplayVerificationReport {
                ok: false,
                format: "DMRPLAY1".into(),
                version: version_out,
                file_bytes,
                integrity,
                timeline: None,
            };
        }
    }

    if (raw.len() as u64) > MAX_REPLAY_BYTES {
        integrity.errors.push(format!(
            "replay payload exceeds maximum size ({MAX_REPLAY_BYTES} bytes)"
        ));
        return ReplayVerificationReport {
            ok: false,
            format: "DMRPLAY1".into(),
            version: version_out,
            file_bytes,
            integrity,
            timeline: None,
        };
    }

    let trailing = compressed.len().saturating_sub(zlib.total_in() as usize);
    if trailing > 0 {
        integrity
            .warnings
            .push(format!("trailing {trailing} byte(s) after zlib stream"));
    }

    let file: ReplayFile = match bincode::DefaultOptions::new()
        .with_varint_encoding()
        .with_limit(MAX_REPLAY_BYTES)
        .deserialize(&raw)
    {
        Ok(file) => file,
        Err(err) => {
            integrity.non_truncated = false;
            integrity
                .errors
                .push(format!("failed to deserialize replay payload: {err}"));
            return ReplayVerificationReport {
                ok: false,
                format: "DMRPLAY1".into(),
                version: version_out,
                file_bytes,
                integrity,
                timeline: None,
            };
        }
    };

    let (integrity, timeline) =
        file.analyze_frames(integrity, compressed.len() as u64, raw.len() as u64);
    let ok = integrity.ok;
    ReplayVerificationReport {
        ok,
        format: "DMRPLAY1".into(),
        version: version_out,
        file_bytes,
        integrity,
        timeline: Some(timeline),
    }
}

/// Validate every container header, checksum, compressed stream, and recorded event frame
/// in a `.dmreplay` file on disk without needing to boot a VM.
pub fn verify_file(path: &Path) -> Result<ReplayVerificationReport> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("read replay {}", path.display()))?;
    Ok(verify_bytes(&bytes))
}

/// Inspect a `.dmreplay` file on disk and return its pretty JSON summary string.
pub fn inspect_file_json(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("read replay {}", path.display()))?;
    let decoded = ReplayFile::from_bytes_with_stats(&bytes)
        .with_context(|| format!("decode replay {}", path.display()))?;
    serde_json::to_string_pretty(&decoded.file.inspect_json_with_stats(
        bytes.len() as u64,
        decoded.compressed_bytes,
        decoded.uncompressed_bytes,
        decoded.trailing_zlib_bytes,
    ))
    .context("format replay inspection JSON")
}

// ---------------------------------------------------------------------------
// Deterministic World State Hashing

/// Count live non-tombstone objects in `vm.objs`.
pub fn live_obj_count(vm: &Vm) -> u32 {
    vm.objs.live_count() as u32
}

struct StateHasher<'a> {
    vm: &'a Vm,
    h: Sha256,
    list_ids: HashMap<usize, u32>,
    next_list_id: u32,
}

impl<'a> StateHasher<'a> {
    fn new(vm: &'a Vm) -> Self {
        let mut h = Sha256::new();
        h.update(b"DMRSTATE1");
        Self {
            vm,
            h,
            list_ids: HashMap::default(),
            next_list_id: 0,
        }
    }

    fn u8(&mut self, v: u8) { self.h.update([v]); }
    fn u32(&mut self, v: u32) { self.h.update(v.to_le_bytes()); }
    fn i32(&mut self, v: i32) { self.h.update(v.to_le_bytes()); }
    fn u64(&mut self, v: u64) { self.h.update(v.to_le_bytes()); }
    fn f32(&mut self, v: f32) { self.h.update(canonical_f32_bits(v).to_le_bytes()); }
    fn str(&mut self, s: &str) { hash_str(&mut self.h, s); }

    fn hash_value(&mut self, value: &Value) {
        match value {
            Value::Null => self.u8(0),
            Value::Num(n) => {
                self.u8(1);
                self.f32(*n);
            }
            Value::Text(t) => {
                self.u8(2);
                self.str(t.as_str());
            }
            Value::Ref(id) => {
                self.u8(3);
                self.u32(id.0);
            }
            Value::DeletedSrc(id) => {
                self.u8(4);
                self.u32(id.0);
            }
            Value::Path(ty) => {
                self.u8(5);
                self.str(self.vm.type_path(*ty));
            }
            Value::Resource(res) => {
                self.u8(6);
                match res {
                    ResourceFile::Cached(name) => {
                        self.u8(1);
                        self.str(name.as_ref());
                    }
                    ResourceFile::Filesystem(name) => {
                        self.u8(0);
                        self.str(name.as_ref());
                    }
                }
            }
            Value::Icon(id) => {
                self.u8(7);
                self.u32(id.0);
            }
            Value::WorldLog => self.u8(8),
            Value::Global => self.u8(9),
            Value::ProcRef(pr) => {
                self.u8(10);
                self.u8(u8::from(pr.global));
                match pr.ty {
                    Some(ty) => {
                        self.u8(1);
                        self.str(self.vm.type_path(ty));
                    }
                    None => self.u8(0),
                }
                self.str(pr.name.as_ref());
                match pr.idx {
                    Some(idx) => {
                        self.u8(1);
                        self.u32(idx as u32);
                    }
                    None => self.u8(0),
                }
            }
            Value::External(ext) => {
                self.u8(11);
                self.str(&ext.0);
                self.str(&ext.1);
            }
            Value::LazyEmptyList => self.u8(12),
            Value::EmptyListInitializer(init) => {
                self.u8(13);
                self.u8(*init as u8);
            }
            Value::GlobalInitializer(id) => {
                self.u8(18);
                self.u32(*id);
            }
            Value::ListTemplate(t) => {
                self.u8(19);
                self.h.update(bincode::serialize(t.as_ref()).expect("serialize list template"));
            }
            Value::List(list) => {
                let ptr = Rc::as_ptr(list) as usize;
                if let Some(&existing) = self.list_ids.get(&ptr) {
                    self.u8(14);
                    self.u32(existing);
                    return;
                }
                let lid = self.next_list_id;
                self.next_list_id += 1;
                self.list_ids.insert(ptr, lid);
                self.u8(15);
                self.u32(lid);
                if let Ok(b) = list.try_borrow() {
                    self.u8(u8::from(b.alist));
                    self.u8(u8::from(b.global_vars));
                    self.u32(b.appearances().map_or(0, |id| id.0));
                    self.u32(b.filters_of().map_or(0, |id| id.0));
                    self.u32(b.contents_of().map_or(0, |id| id.0));
                    self.u32(b.vis_contents_of().map_or(0, |id| id.0));
                    self.u32(b.vis_locs_of().map_or(0, |id| id.0));
                    self.u32(b.vars_of().map_or(0, |id| id.0));
                    self.u32(b.savedir_of().map_or(0, |id| id.0));
                    self.u8(u8::from(b.args_of().is_some()));

                    self.u32(b.items.len() as u32);
                    for item in &b.items {
                        self.hash_value(item);
                    }
                    // Hash associations in deterministic item order (never HashMap iteration order!).
                    if b.assoc.is_empty() {
                        self.u32(0);
                    } else {
                        let mut seen = HashSet::default();
                        let mut assoc_vals: Vec<(u32, Value)> = Vec::new();
                        for (idx, item) in b.items.iter().enumerate() {
                            let k = item.key();
                            if seen.insert(k.clone()) {
                                if let Some(val) = b.assoc.get(&k) {
                                    assoc_vals.push((idx as u32, val.clone()));
                                }
                            }
                        }
                        self.u32(assoc_vals.len() as u32);
                        for (idx, val) in &assoc_vals {
                            self.u32(*idx);
                            self.hash_value(val);
                        }
                    }
                } else {
                    self.u8(0xff);
                }
            }
            Value::Pointer(ptr) => {
                self.u8(16);
                self.hash_pointer(ptr);
            }
        }
    }

    fn hash_pointer(&mut self, ptr: &PointerTarget) {
        let is_live = self.vm.has_live_frame(ptr.frame);
        self.u8(u8::from(is_live));
        match &ptr.place {
            Place::Void => self.u8(0),
            Place::ProcStatic(_) => self.u8(1),
            Place::Static(ty, s) => {
                self.u8(2);
                self.str(self.vm.type_path(*ty));
                self.str(self.vm.sym_str(*s));
            }
            Place::Local(s) => {
                self.u8(3);
                self.str(self.vm.sym_str(*s));
            }
            Place::LocalSlot(slot, s) => {
                if is_live {
                    self.u8(4);
                    self.u32(u32::from(*slot));
                    self.str(self.vm.sym_str(*s));
                } else {
                    // Dead local pointers behave identically regardless of bytecode slot vs map storage.
                    self.u8(3);
                    self.str(self.vm.sym_str(*s));
                }
            }
            Place::Special(_) => self.u8(5),
            Place::Dot => self.u8(6),
            Place::Var(target, s) => {
                self.u8(7);
                self.hash_value(target);
                self.str(self.vm.sym_str(*s));
            }
            Place::Global(s) => {
                self.u8(8);
                self.str(self.vm.sym_str(*s));
            }
            Place::ListIdx(list, idx) => {
                self.u8(9);
                self.hash_value(&Value::List(list.clone()));
                self.hash_value(idx);
            }
            Place::ListLen(list) => {
                self.u8(10);
                self.hash_value(&Value::List(list.clone()));
            }
            Place::Deref(inner) => {
                self.u8(11);
                self.hash_pointer(inner);
            }
            Place::OverloadIdx(target, idx) => {
                self.u8(12);
                self.hash_value(target);
                self.hash_value(idx);
            }
        }
    }

    fn hash_generator(&mut self, g: &Gen) {
        match g {
            Gen::Base { kind, a, b, rand } => {
                self.u8(0);
                self.str(kind);
                self.hash_value(a);
                self.hash_value(b);
                self.i32(*rand);
            }
            Gen::Turn(inner, angle) => {
                self.u8(1);
                self.hash_generator(inner);
                self.f32(*angle);
            }
            Gen::Op(inner, op, operand) => {
                self.u8(2);
                self.hash_generator(inner);
                self.str(op);
                self.hash_value(operand);
            }
        }
    }

    fn finish(mut self, seed: Option<u64>, include_log: bool) -> [u8; 32] {
        let vm = self.vm;

        // 1. World clock, dimensions, and active RNG seed metadata.
        self.f32(vm.time);
        self.u64(vm.clock_tick);
        self.u64(vm.tick_count);
        self.f32(vm.clock_tick_lag);
        self.i32(vm.maxx);
        self.i32(vm.maxy);
        self.i32(vm.maxz);
        self.u32(vm.world.0);
        self.u64(vm.world_atom_count as u64);
        self.u64(vm.deleted_count as u64);
        match seed {
            Some(seed) => {
                self.u8(1);
                self.u64(seed);
            }
            None => self.u8(0),
        }

        // 2. All object slots in strict ObjId order.
        self.u32(vm.objs.len() as u32);
        for idx in 0..vm.objs.len() {
            let Some(obj) = vm.objs.get(idx) else {
                self.u8(0);
                continue;
            };
            let id = ObjId(idx as u32);
            self.u8(1);
            self.u32(id.0);
            self.u32(obj.birth.0);
            self.u8(obj.kind as u8);
            self.str(vm.type_path(obj.ty));
            self.u8(u8::from(obj.dir_mode.explicit()));
            self.u8(u8::from(obj.dir_mode.overridden()));
            self.u8(u8::from(obj.cell_step));
            self.u32(obj.loc.map_or(0, |l| l.0));
            self.i32(obj.xyz.0);
            self.i32(obj.xyz.1);
            self.i32(obj.xyz.2);
            self.str(obj.initial_name.as_str());

            // Contents in exact insertion order.
            self.u32(obj.contents.len() as u32);
            for child in obj.contents.iter() {
                self.u32(child.0);
            }

            // Own vars sorted by canonical symbol name.
            // Exclude wall-clock telemetry vars on `world` (`cpu`, `map_cpu`, `tick_usage`)
            // which depend on host CPU speed rather than deterministic simulation state.
            let is_world = id == vm.world;
            let mut vars: Vec<(&str, &Value)> = obj
                .vars
                .own
                .iter()
                .filter(|(s, _)| {
                    !(is_world && matches!(**s, sym::CPU | sym::MAP_CPU | sym::TICK_USAGE))
                })
                .map(|(s, v)| (vm.sym_str(*s), v))
                .collect();
            vars.sort_unstable_by(|a, b| a.0.cmp(b.0));
            self.u32(vars.len() as u32);
            for (name, val) in vars {
                self.str(name);
                self.hash_value(val);
            }
        }

        // 3. Globals sorted by name.
        let mut globals: Vec<(&str, &Value)> = vm
            .globals
            .iter()
            .map(|(s, v)| (vm.sym_str(*s), v))
            .collect();
        globals.sort_unstable_by(|a, b| a.0.cmp(b.0));
        self.u32(globals.len() as u32);
        for (name, val) in globals {
            self.str(name);
            self.hash_value(val);
        }

        // 4. Type statics sorted by (type_path, name).
        let mut statics: Vec<(&str, &str, &Value)> = vm
            .statics
            .iter()
            .map(|((ty, s), v)| (vm.type_path(*ty), vm.sym_str(*s), v))
            .collect();
        statics.sort_unstable_by(|a, b| a.0.cmp(b.0).then_with(|| a.1.cmp(b.1)));
        self.u32(statics.len() as u32);
        for (tp, name, val) in statics {
            self.str(tp);
            self.str(name);
            self.hash_value(val);
        }

        // 5. Tags sorted by tag name.
        let mut tags: Vec<(&str, u32)> = vm.tags.iter().map(|(k, id)| (k.as_str(), id.0)).collect();
        tags.sort_unstable_by(|a, b| a.0.cmp(b.0));
        self.u32(tags.len() as u32);
        for (tag, id) in tags {
            self.str(tag);
            self.u32(id);
        }

        // 6. Areas sorted by type path.
        let mut areas: Vec<(&str, u32)> = vm
            .areas
            .iter()
            .map(|(ty, id)| (vm.type_path(*ty), id.0))
            .collect();
        areas.sort_unstable_by(|a, b| a.0.cmp(b.0));
        self.u32(areas.len() as u32);
        for (tp, id) in areas {
            self.str(tp);
            self.u32(id);
        }

        // 7. Walks in execution order.
        self.u32(vm.ext.walks.len() as u32);
        for walk in &vm.ext.walks {
            self.u32(walk.mover.0);
            self.str(walk.kind);
            self.i32(walk.dir);
            self.hash_value(&walk.target);
            self.f32(walk.range);
            self.f32(walk.lag);
            self.f32(walk.due);
        }

        // 8. Generators sorted by ObjId.
        let mut gens: Vec<(u32, &Gen)> = vm.ext.generators.iter().map(|(id, g)| (id.0, g)).collect();
        gens.sort_unstable_by_key(|(id, _)| *id);
        self.u32(gens.len() as u32);
        for (id, g) in gens {
            self.u32(id);
            self.hash_generator(g);
        }

        // 9. vis_contents_lists sorted by holder ObjId.
        let mut vis: Vec<u32> = vm.vis_contents_lists.keys().map(|id| id.0).collect();
        vis.sort_unstable();
        self.u32(vis.len() as u32);
        for holder in vis {
            self.u32(holder);
            if let Some(list) = vm.vis_contents_lists.get(&ObjId(holder)) {
                if let Ok(b) = list.try_borrow() {
                    self.u32(b.items.len() as u32);
                    for item in &b.items {
                        self.hash_value(item);
                    }
                } else {
                    self.u32(0);
                }
            }
        }

        // 10. world.log digest (when captured in log_sink).
        self.h.update(b"WORLDLOG");
        if let Some(sink) = vm.log_sink.as_ref().filter(|_| include_log) {
            let lines = sink.borrow();
            self.u64(lines.len() as u64);
            for line in lines.iter() {
                self.str(line);
            }
        } else {
            self.u64(0);
        }

        self.h.finalize().into()
    }
}

/// Compute a 100% deterministic SHA-256 digest of the VM's entire simulation state.
///
/// Pure and non-mutating: calling this at any checkpoint never perturbs RNG,
/// object layouts, or GC state.
pub fn compute_world_state_hash(vm: &Vm) -> [u8; 32] {
    StateHasher::new(vm).finish(active_rng_seed(), true)
}

/// A replay captures the log. A snapshot serializes only the game state,
/// so hash the empty log exactly as a standalone v1 snapshot always did.
pub(crate) fn snapshot_state_hash(vm: &Vm, seed: Option<u64>) -> [u8; 32] {
    StateHasher::new(vm).finish(seed, false)
}

/// Produce a human-readable first-difference summary between two VM states for diagnostics.
pub fn diff_world_states(a: &Vm, b: &Vm) -> String {
    fn fmt_val(vm: &Vm, v: &Value) -> String {
        match v {
            Value::Null => "null".into(),
            Value::Num(n) => format!("num({n}:0x{:08x})", n.to_bits()),
            Value::Text(t) => format!("text({:?})", t.as_str()),
            Value::Ref(id) => format!("ref(#{})", id.0),
            Value::DeletedSrc(id) => format!("deleted(#{})", id.0),
            Value::List(l) => match l.try_borrow() {
                Ok(b) => format!("list(len={},assoc={},alist={})", b.items.len(), b.assoc.len(), b.alist),
                Err(_) => "list(borrowed)".into(),
            },
            Value::Path(p) => format!("path({})", vm.type_path(*p)),
            Value::Resource(r) => format!("res({r:?})"),
            Value::Icon(id) => format!("icon(#{})", id.0),
            Value::WorldLog => "world.log".into(),
            Value::Global => "global".into(),
            Value::ProcRef(pr) => format!("proc({:?}:{}:{}:{:?})", pr.ty, pr.name, pr.global, pr.idx),
            Value::External(e) => format!("ext({}:{})", e.0, e.1),
            Value::Pointer(_) => "ptr".into(),
            Value::LazyEmptyList => "lazy_empty_list".into(),
            Value::EmptyListInitializer(i) => format!("empty_list_init({i:?})"),
            Value::GlobalInitializer(id) => format!("global_init({id})"),
            Value::ListTemplate(t) => format!("list_init({t:?})"),
        }
    }
    if a.time.to_bits() != b.time.to_bits() || a.tick_count != b.tick_count {
        return format!("clock diff: a=(t={}, tick={}) vs b=(t={}, tick={})", a.time, a.tick_count, b.time, b.tick_count);
    }
    if a.objs.len() != b.objs.len() {
        let a_extra: Vec<_> = (0..a.objs.len().max(b.objs.len()))
            .filter(|&i| a.objs.get(i).is_some() != b.objs.get(i).is_some())
            .take(5)
            .map(|i| {
                let pa = a.objs.get(i).map(|o| a.type_path(o.ty));
                let pb = b.objs.get(i).map(|o| b.type_path(o.ty));
                format!("#{i}(a={pa:?}, b={pb:?})")
            })
            .collect();
        return format!("objs.len diff: a={} vs b={}, first diffs: {:?}", a.objs.len(), b.objs.len(), a_extra);
    }
    for i in 0..a.objs.len() {
        match (a.objs.get(i), b.objs.get(i)) {
            (None, None) => {}
            (Some(oa), Some(ob)) => {
                if oa.ty != ob.ty || oa.kind != ob.kind || oa.loc != ob.loc || oa.xyz != ob.xyz || oa.contents.to_vec() != ob.contents.to_vec() {
                    return format!("obj #{i} ({}) header diff: loc {:?} vs {:?}, xyz {:?} vs {:?}", a.type_path(oa.ty), oa.loc, ob.loc, oa.xyz, ob.xyz);
                }
                let is_world = ObjId(i as u32) == a.world;
                let mut va: Vec<_> = oa.vars.own.iter().filter(|(s, _)| !(is_world && matches!(**s, sym::CPU | sym::MAP_CPU | sym::TICK_USAGE))).map(|(s, v)| (a.sym_str(*s), fmt_val(a, v))).collect();
                let mut vb: Vec<_> = ob.vars.own.iter().filter(|(s, _)| !(is_world && matches!(**s, sym::CPU | sym::MAP_CPU | sym::TICK_USAGE))).map(|(s, v)| (b.sym_str(*s), fmt_val(b, v))).collect();
                va.sort_by(|x, y| x.0.cmp(y.0));
                vb.sort_by(|x, y| x.0.cmp(y.0));
                if va != vb {
                    return format!("obj #{i} ({}) vars diff:\n  a={va:?}\n  b={vb:?}", a.type_path(oa.ty));
                }
            }
            (pa, pb) => return format!("obj #{i} presence diff: a={} b={}", pa.is_some(), pb.is_some()),
        }
    }
    let mut ga: Vec<_> = a.globals.iter().map(|(s, v)| (a.sym_str(*s), fmt_val(a, v))).collect();
    let mut gb: Vec<_> = b.globals.iter().map(|(s, v)| (b.sym_str(*s), fmt_val(b, v))).collect();
    ga.sort_by(|x, y| x.0.cmp(y.0));
    gb.sort_by(|x, y| x.0.cmp(y.0));
    if ga != gb {
        return format!("globals diff:\n  a={ga:?}\n  b={gb:?}");
    }
    "sub-component (lists/statics/tags/walks/log) differed".into()
}

// ---------------------------------------------------------------------------
// Input classification & reconstruction

fn client_key_of(vm: &Vm, client: ObjId) -> Option<String> {
    let o = vm.obj(client)?;
    match o.vars.get_sym(sym::KEY) {
        Some(Value::Text(t)) if !t.is_empty() => Some(t.as_str().to_owned()),
        _ => match o.vars.get_sym(sym::CKEY) {
            Some(Value::Text(t)) if !t.is_empty() => Some(t.as_str().to_owned()),
            _ => None,
        },
    }
}

/// Classify a raw JSON client input string into a structured [`ReplayEvent`].
/// Returns `None` for purely visual/telemetry messages that do not mutate DM state.
pub fn classify_client_input(client_key: String, raw: &str) -> Option<ReplayEvent> {
    let msg: serde_json::Value = serde_json::from_str(raw).ok()?;
    let kind = msg["t"].as_str()?;
    match kind {
        // Purely client-side/diagnostic messages with no DM simulation effect.
        "movement_trace" | "telemetry" | "inspect" | "locale" => None,
        "move" => {
            let dir = msg["dir"].as_i64().unwrap_or(0) as i32;
            let held = msg["held"].as_bool().unwrap_or(false);
            Some(ReplayEvent::Move { client_key, dir, held })
        }
        "command" => {
            let text = msg["text"].as_str().unwrap_or("").to_owned();
            Some(ReplayEvent::Command { client_key, text })
        }
        "cmd" => {
            let verb = msg["verb"].as_str().unwrap_or("");
            let arg = msg["arg"].as_str().unwrap_or("");
            if !verb.contains(' ') {
                let text = if arg.is_empty() {
                    verb.to_owned()
                } else {
                    format!("{verb} {arg}")
                };
                Some(ReplayEvent::Command { client_key, text })
            } else {
                Some(ReplayEvent::RawInput {
                    client_key,
                    raw_json: raw.to_owned(),
                })
            }
        }
        "click" => {
            let target_id = msg["id"].as_u64().unwrap_or(0) as u32;
            // Preserve every click attribute (button, ix, iy, shift, ctrl, alt, sl, double)
            // in canonical JSON so replay reproduces the exact input payload.
            let mut params = serde_json::Map::new();
            for key in ["button", "ix", "iy", "shift", "ctrl", "alt", "sl", "double"] {
                if let Some(v) = msg.get(key) {
                    params.insert(key.to_owned(), v.clone());
                }
            }
            Some(ReplayEvent::Click {
                client_key,
                target_id,
                params: serde_json::Value::Object(params).to_string(),
            })
        }
        "topic" => {
            let href = msg["href"].as_str().unwrap_or("").to_owned();
            Some(ReplayEvent::Topic { client_key, href })
        }
        _ => Some(ReplayEvent::RawInput {
            client_key,
            raw_json: raw.to_owned(),
        }),
    }
}

/// Convert a recorded `Click { target_id, params }` back into the JSON message accepted
/// by `Vm::handle_input`. Supports both JSON-encoded params (produced by recording)
/// and BYOND query strings (`left=1;icon-x=16;icon-y=16;shift=1;screen-loc=...`).
fn click_event_to_json(target_id: u32, params: &str) -> String {
    let mut obj = serde_json::Map::new();
    obj.insert("t".into(), serde_json::json!("click"));
    obj.insert("id".into(), serde_json::json!(target_id));
    if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(params) {
        for (k, v) in map {
            obj.insert(k, v);
        }
    } else if !params.is_empty() {
        for part in params.split([';', '&']) {
            let Some((k, v)) = part.split_once('=') else { continue };
            match k.trim() {
                "button" => { obj.insert("button".into(), serde_json::json!(v.trim())); }
                "right" if v.trim() == "1" => { obj.insert("button".into(), serde_json::json!("right")); }
                "middle" if v.trim() == "1" => { obj.insert("button".into(), serde_json::json!("middle")); }
                "icon-x" | "ix" => {
                    if let Ok(n) = v.trim().parse::<i64>() {
                        obj.insert("ix".into(), serde_json::json!(n));
                    }
                }
                "icon-y" | "iy" => {
                    if let Ok(n) = v.trim().parse::<i64>() {
                        obj.insert("iy".into(), serde_json::json!(n));
                    }
                }
                "shift" if v.trim() == "1" => { obj.insert("shift".into(), serde_json::json!(true)); }
                "ctrl" if v.trim() == "1" => { obj.insert("ctrl".into(), serde_json::json!(true)); }
                "alt" if v.trim() == "1" => { obj.insert("alt".into(), serde_json::json!(true)); }
                "double" if v.trim() == "1" => { obj.insert("double".into(), serde_json::json!(true)); }
                "screen-loc" | "sl" => { obj.insert("sl".into(), serde_json::json!(v.trim())); }
                _ => {}
            }
        }
    }
    serde_json::Value::Object(obj).to_string()
}

// ---------------------------------------------------------------------------
// Recorder + Zero-overhead hot-path hooks

#[derive(Clone, Debug)]
pub struct RecordSummary {
    pub path: PathBuf,
    pub total_ticks: u64,
    pub total_events: usize,
    pub checkpoints: usize,
    pub bytes_written: usize,
    pub final_hash: [u8; 32],
}

pub struct ReplayRecorder {
    output_path: PathBuf,
    file: ReplayFile,
    checkpoint_interval: u64,
    last_checkpoint_tick: u64,
    echo_world_log: bool,
    printed_log_lines: usize,
}

impl ReplayRecorder {
    pub fn new(
        output_path: PathBuf,
        dme_path: String,
        dme_fingerprint: [u8; 32],
        random_seed: u64,
        tick_lag: f32,
        defines: Vec<(String, String)>,
        checkpoint_interval: u64,
        echo_world_log: bool,
    ) -> Self {
        Self {
            output_path,
            file: ReplayFile {
                header: ReplayHeader {
                    version: REPLAY_VERSION,
                    dme_path,
                    dme_fingerprint,
                    random_seed,
                    tick_lag,
                    defines,
                    created_unix_ms: now_unix_ms(),
                    checkpoint_interval,
                    total_ticks: 0,
                },
                events: Vec::new(),
            },
            checkpoint_interval,
            last_checkpoint_tick: 0,
            echo_world_log,
            printed_log_lines: 0,
        }
    }

    pub fn record_event(&mut self, tick: u64, event: ReplayEvent) {
        self.file.events.push(ReplayEntry { tick, event });
    }

    pub fn record_checkpoint(&mut self, vm: &Vm) -> [u8; 32] {
        self.flush_world_log_echo(vm);
        let tick = vm.tick_count;
        let state_hash = compute_world_state_hash(vm);
        let obj_count = live_obj_count(vm);
        let world_time = vm.time;
        self.file.events.push(ReplayEntry {
            tick,
            event: ReplayEvent::Checkpoint {
                tick,
                state_hash,
                obj_count,
                world_time,
            },
        });
        self.last_checkpoint_tick = tick;
        state_hash
    }

    fn flush_world_log_echo(&mut self, vm: &Vm) {
        if !self.echo_world_log {
            return;
        }
        if let Some(sink) = &vm.log_sink {
            let lines = sink.borrow();
            while self.printed_log_lines < lines.len() {
                println!("[world.log] {}", lines[self.printed_log_lines]);
                self.printed_log_lines += 1;
            }
        }
    }

    pub fn on_tick_end(&mut self, vm: &Vm) {
        self.flush_world_log_echo(vm);
        self.file.header.total_ticks = vm.tick_count;
        self.file.header.tick_lag = vm.tick_lag();
        if self.checkpoint_interval!=0 && vm.tick_count > 0 && vm.tick_count % self.checkpoint_interval == 0 {
            self.record_checkpoint(vm);
        }
    }

    pub fn finish(mut self, vm: &Vm) -> Result<RecordSummary> {
        self.flush_world_log_echo(vm);
        self.file.header.total_ticks = vm.tick_count;
        self.file.header.tick_lag = vm.tick_lag();
        let final_hash = if self.last_checkpoint_tick == vm.tick_count && !self.file.events.is_empty() {
            // Reuse the hash already recorded at this exact tick.
            self.file
                .events
                .iter()
                .rev()
                .find_map(|e| match &e.event {
                    ReplayEvent::Checkpoint { tick, state_hash, .. } if *tick == vm.tick_count => Some(*state_hash),
                    _ => None,
                })
                .unwrap_or_else(|| self.record_checkpoint(vm))
        } else {
            self.record_checkpoint(vm)
        };
        let checkpoints = self
            .file
            .events
            .iter()
            .filter(|e| matches!(e.event, ReplayEvent::Checkpoint { .. }))
            .count();
        let bytes_written = self.file.save(&self.output_path)?;
        Ok(RecordSummary {
            path: self.output_path,
            total_ticks: self.file.header.total_ticks,
            total_events: self.file.events.len(),
            checkpoints,
            bytes_written,
            final_hash,
        })
    }

    pub fn replay_file(&self) -> &ReplayFile {
        &self.file
    }
}

/// Fast zero-overhead gate checked by `world/input.rs`.
#[inline(always)]
pub(crate) fn is_recording() -> bool {
    REPLAY_RECORDING.with(Cell::get)
}

/// Fast zero-overhead gate checked by `world/tick.rs`.
#[inline(always)]
pub(crate) fn tick_hook_active() -> bool {
    REPLAY_TICK_HOOK.with(Cell::get)
}

/// Install a `ReplayRecorder` on the current thread and activate zero-overhead hooks.
pub fn install_recorder(recorder: ReplayRecorder) {
    RECORDER.with(|slot| *slot.borrow_mut() = Some(recorder));
    REPLAY_RECORDING.with(|b| b.set(true));
    REPLAY_TICK_HOOK.with(|b| b.set(true));
}

pub(crate) fn finish_for_reboot(vm: &Vm) -> Result<()> {
    if let Some(rec) = take_recorder() {
        let s = rec.finish(vm)?;
        eprintln!("[replay] saved {} at reboot", s.path.display());
    }
    Ok(())
}

pub fn take_recorder() -> Option<ReplayRecorder> {
    REPLAY_RECORDING.with(|b| b.set(false));
    REPLAY_TICK_HOOK.with(|b| b.set(false));
    RECORDER.with(|slot| slot.borrow_mut().take())
}

/// Record a client connection at the current tick (`vm.tick_count + 1`).
pub(crate) fn record_connect(vm: &Vm, login: &Login) {
    if !is_recording() {
        return;
    }
    let tick = vm.tick_count + 1;
    let ckey = crate::world::ckey(&login.key);
    RECORDER.with(|slot| {
        if let Some(rec) = slot.borrow_mut().as_mut() {
            rec.record_event(
                tick,
                ReplayEvent::ClientConnect {
                    client_key: login.key.clone(),
                    ckey,
                    addr: login.address.clone(),
                    cid: login.cid.clone(),
                    locale: login.locale.clone(),
                },
            );
        }
    });
}

/// Record a native DreamSeeker client connection after `AdmittedGuest::enter`.
pub(crate) fn record_native_connect(vm: &Vm, client: ObjId) {
    if !is_recording() {
        return;
    }
    let Some(o) = vm.obj(client) else { return };
    let str_var = |s| match o.vars.get_sym(s) {
        Some(Value::Text(t)) => t.as_str().to_owned(),
        _ => String::new(),
    };
    let client_key = str_var(sym::KEY);
    if client_key.is_empty() {
        return;
    }
    let ckey = str_var(sym::CKEY);
    let addr = str_var(sym::ADDRESS);
    let cid = str_var(sym::COMPUTER_ID);
    let locale = vm
        .clients
        .get(&client)
        .map(|c| c.locale.clone())
        .unwrap_or_else(|| "en".into());
    let tick = vm.tick_count + 1;
    RECORDER.with(|slot| {
        if let Some(rec) = slot.borrow_mut().as_mut() {
            rec.record_event(
                tick,
                ReplayEvent::ClientConnect {
                    client_key,
                    ckey,
                    addr,
                    cid,
                    locale,
                },
            );
        }
    });
}

/// Record a client disconnect at the current tick (`vm.tick_count + 1`).
pub(crate) fn record_disconnect(vm: &Vm, client: ObjId) {
    if !is_recording() {
        return;
    }
    let Some(client_key) = client_key_of(vm, client) else { return };
    let tick = vm.tick_count + 1;
    RECORDER.with(|slot| {
        if let Some(rec) = slot.borrow_mut().as_mut() {
            rec.record_event(tick, ReplayEvent::ClientDisconnect { client_key });
        }
    });
}

/// Record a raw client JSON input in `Vm::handle_input` (called only when `is_recording()` is true).
pub(crate) fn record_raw_input(vm: &Vm, client: ObjId, raw: &str) {
    let Some(client_key) = client_key_of(vm, client) else { return };
    let Some(event) = classify_client_input(client_key, raw) else { return };
    let tick = vm.tick_count + 1;
    RECORDER.with(|slot| {
        if let Some(rec) = slot.borrow_mut().as_mut() {
            rec.record_event(tick, event);
        }
    });
}

/// Record an inbound `world.Topic(query, addr)` at the current tick (`vm.tick_count + 1`).
pub(crate) fn record_world_topic(vm: &Vm, query: &str, addr: &str) {
    if !is_recording() {
        return;
    }
    let tick = vm.tick_count + 1;
    RECORDER.with(|slot| {
        if let Some(rec) = slot.borrow_mut().as_mut() {
            rec.record_event(
                tick,
                ReplayEvent::WorldTopic {
                    query: query.to_owned(),
                    addr: addr.to_owned(),
                },
            );
        }
    });
}

/// Tick-end hook invoked by `world/tick.rs` ONLY when `tick_hook_active()` is true.
pub(crate) fn on_tick_end(vm: &Vm) {
    RECORDER.with(|slot| {
        if let Some(rec) = slot.borrow_mut().as_mut() {
            rec.on_tick_end(vm);
        }
    });
}

// ---------------------------------------------------------------------------
// Deterministic Replayer & Checkpoint Verifier

#[derive(Clone, Debug, PartialEq)]
pub struct ReplayMismatch {
    pub tick: u64,
    pub expected_hash: [u8; 32],
    pub actual_hash: [u8; 32],
    pub expected_obj_count: u32,
    pub actual_obj_count: u32,
    pub expected_world_time: f32,
    pub actual_world_time: f32,
}

impl std::fmt::Display for ReplayMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "replay determinism divergence at tick {}: expected hash {} (objs={}, wt={}) vs actual hash {} (objs={}, wt={})",
            self.tick,
            hex32(&self.expected_hash),
            self.expected_obj_count,
            self.expected_world_time,
            hex32(&self.actual_hash),
            self.actual_obj_count,
            self.actual_world_time,
        )
    }
}

impl std::error::Error for ReplayMismatch {}

#[derive(Clone, Debug)]
pub struct ReplayReport {
    pub ticks_executed: u64,
    pub input_events_replayed: u64,
    pub checkpoints_verified: u64,
    pub checkpoint_hashes: Vec<(u64, [u8; 32])>,
    pub final_hash: [u8; 32],
    pub elapsed: std::time::Duration,
}

pub struct ReplayPlayer {
    file: ReplayFile,
    cursor: usize,
    verify: bool,
    clients: HashMap<String, ObjId>,
    input_events_replayed: u64,
    checkpoints_verified: u64,
    checkpoint_hashes: Vec<(u64, [u8; 32])>,
    echo_world_log: bool,
    printed_log_lines: usize,
}

impl ReplayPlayer {
    pub fn new(file: ReplayFile, verify: bool, echo_world_log: bool) -> Self {
        Self {
            file,
            cursor: 0,
            verify,
            clients: HashMap::default(),
            input_events_replayed: 0,
            checkpoints_verified: 0,
            checkpoint_hashes: Vec::new(),
            echo_world_log,
            printed_log_lines: 0,
        }
    }

    pub fn header(&self) -> &ReplayHeader {
        &self.file.header
    }

    /// Construct a headless browser-compatible `WsOut` sink without needing a TCP socket.
    fn headless_browser_out() -> WsOut {
        let (tx, _rx) = std::sync::mpsc::channel();
        WsOut::with_native_catalog(tx, Default::default())
    }

    /// Inject all non-checkpoint events scheduled for `tick` (in exact recorded order).
    pub fn inject_tick_events(&mut self, vm: &mut Vm, tick: u64) {
        while let Some(entry) = self.file.events.get(self.cursor) {
            if entry.tick > tick {
                break;
            }
            if matches!(entry.event, ReplayEvent::Checkpoint { .. } | ReplayEvent::WarmStart { .. }) {
                if entry.tick == tick {
                    // Leave checkpoints at `tick` for post-tick verification.
                    break;
                }
                // Checkpoints strictly before `tick` (e.g. tick 0) are checked separately.
                break;
            }
            let event = entry.event.clone();
            self.cursor += 1;
            self.dispatch_event(vm, event);
        }
    }

    fn lookup_client(&self, vm: &Vm, client_key: &str) -> Option<ObjId> {
        let ck = crate::world::ckey(client_key);
        if let Some(&id) = self.clients.get(&ck) {
            if vm.clients.contains_key(&id) {
                return Some(id);
            }
        }
        vm.client_by_key(client_key)
    }

    fn dispatch_event(&mut self, vm: &mut Vm, event: ReplayEvent) {
        match event {
            ReplayEvent::ClientConnect {
                client_key,
                ckey: _,
                addr,
                cid,
                locale,
            } => {
                let mut login = Login {
                    key: client_key.clone(),
                    locale,
                    token: String::new(),
                    cid,
                    address: addr,
                    view_delta: false,
                };
                if login.address.is_empty() {
                    login.address = "127.0.0.1".into();
                }
                if login.locale.is_empty() {
                    login.locale = "en".into();
                }
                if let Some(old) = vm.client_by_key(&login.key) {
                    vm.disconnect(old);
                }
                let out = Self::headless_browser_out();
                let client = vm.connect(&login, out);
                // Match browser client view/input behavior while discarding outbound packets.
                if let Some(conn) = vm.clients.get_mut(&client) {
                    conn.native = None;
                }
                self.clients.insert(crate::world::ckey(&client_key), client);
                self.input_events_replayed += 1;
            }
            ReplayEvent::ClientDisconnect { client_key } => {
                if let Some(client) = self.lookup_client(vm, &client_key) {
                    self.clients.remove(&crate::world::ckey(&client_key));
                    vm.disconnect(client);
                }
                self.input_events_replayed += 1;
            }
            ReplayEvent::Move { client_key, dir, held } => {
                if let Some(client) = self.lookup_client(vm, &client_key) {
                    let raw = serde_json::json!({ "t": "move", "dir": dir, "held": held }).to_string();
                    vm.handle_input(client, &raw);
                }
                self.input_events_replayed += 1;
            }
            ReplayEvent::Command { client_key, text } => {
                if let Some(client) = self.lookup_client(vm, &client_key) {
                    let raw = serde_json::json!({ "t": "command", "text": text }).to_string();
                    vm.handle_input(client, &raw);
                }
                self.input_events_replayed += 1;
            }
            ReplayEvent::Click { client_key, target_id, params } => {
                if let Some(client) = self.lookup_client(vm, &client_key) {
                    let raw = click_event_to_json(target_id, &params);
                    vm.handle_input(client, &raw);
                }
                self.input_events_replayed += 1;
            }
            ReplayEvent::Topic { client_key, href } => {
                if let Some(client) = self.lookup_client(vm, &client_key) {
                    let raw = serde_json::json!({ "t": "topic", "href": href }).to_string();
                    vm.handle_input(client, &raw);
                }
                self.input_events_replayed += 1;
            }
            ReplayEvent::RawInput { client_key, raw_json } => {
                if let Some(client) = self.lookup_client(vm, &client_key) {
                    vm.handle_input(client, &raw_json);
                }
                self.input_events_replayed += 1;
            }
            ReplayEvent::WorldTopic { query, addr } => {
                let world = Value::Ref(vm.world);
                vm.top_level(move |vm| {
                    vm.call_proc(
                        world,
                        "Topic",
                        vec![
                            (None, Value::str(&query)),
                            (None, Value::str(&addr)),
                            (None, Value::Null),
                            (None, Value::Null),
                        ],
                        Value::Null,
                    )
                });
                self.input_events_replayed += 1;
            }
            ReplayEvent::Checkpoint { .. } | ReplayEvent::WarmStart { .. } => {}
        }
    }

    fn flush_world_log_echo(&mut self, vm: &Vm) {
        if !self.echo_world_log {
            return;
        }
        if let Some(sink) = &vm.log_sink {
            let lines = sink.borrow();
            while self.printed_log_lines < lines.len() {
                println!("[world.log] {}", lines[self.printed_log_lines]);
                self.printed_log_lines += 1;
            }
        }
    }

    /// Verify all checkpoints scheduled at `tick` (consuming them from the stream).
    pub fn verify_tick_checkpoints(&mut self, vm: &Vm, tick: u64) -> std::result::Result<(), ReplayMismatch> {
        self.flush_world_log_echo(vm);
        while let Some(entry) = self.file.events.get(self.cursor) {
            if entry.tick > tick {
                break;
            }
            if let ReplayEvent::WarmStart { .. } = entry.event {
                seed_rng(self.file.header.random_seed);
                self.cursor += 1;
                continue;
            }
            let ReplayEvent::Checkpoint {
                tick: cp_tick,
                state_hash,
                obj_count,
                world_time,
            } = entry.event
            else {
                break;
            };
            self.cursor += 1;
            let actual_hash = compute_world_state_hash(vm);
            self.checkpoint_hashes.push((cp_tick, actual_hash));
            if self.verify {
                let actual_objs = live_obj_count(vm);
                if actual_hash != state_hash || actual_objs != obj_count || cp_tick != tick
                    || canonical_f32_bits(vm.time) != canonical_f32_bits(world_time)
                {
                    return Err(ReplayMismatch {
                        tick: cp_tick,
                        expected_hash: state_hash,
                        actual_hash,
                        expected_obj_count: obj_count,
                        actual_obj_count: actual_objs,
                        expected_world_time: world_time,
                        actual_world_time: vm.time,
                    });
                }
                self.checkpoints_verified += 1;
            }
        }
        Ok(())
    }

    /// Execute the replay loop against an already-booted `Vm` (seeded with `header.random_seed`)
    /// at maximum CPU speed.
    pub fn run(
        mut self,
        vm: &mut Vm,
        max_ticks: Option<u64>,
    ) -> Result<ReplayReport> {
        let start = std::time::Instant::now();
        // Verify any tick-0 checkpoint (post-boot, pre-tick).
        if let Err(mismatch) = self.verify_tick_checkpoints(vm, 0) {
            bail!("{mismatch}");
        }
        let target_ticks = max_ticks.unwrap_or_else(|| self.file.effective_total_ticks());
        for tick in 1..=target_ticks {
            if crate::shutdown::requested() {
                ensure!(!self.verify, "replay verification interrupted before tick {tick}");
                break;
            }
            vm.tick_start = std::time::Instant::now();
            let step=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
                self.inject_tick_events(vm,tick);
                vm.tick();
            }));
            if let Err(p)=step {
                if !p.is::<crate::standby::WorldReboot>(){std::panic::resume_unwind(p)}
                ensure!(tick==target_ticks,"unexpected reboot at tick {tick}");
            }
            vm.flush_extension_audit();
            if let Err(mismatch) = self.verify_tick_checkpoints(vm, tick) {
                bail!("{mismatch}");
            }
        }
        if self.verify {
            ensure!(!self.file.events.get(self.cursor).is_some_and(|e| e.tick <= target_ticks),
                "replay stopped before all requested checkpoints and inputs were processed");
        }
        let final_hash = compute_world_state_hash(vm);
        Ok(ReplayReport {
            ticks_executed: vm.tick_count,
            input_events_replayed: self.input_events_replayed,
            checkpoints_verified: self.checkpoints_verified,
            checkpoint_hashes: self.checkpoint_hashes,
            final_hash,
            elapsed: start.elapsed(),
        })
    }
}

// ---------------------------------------------------------------------------
// Tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fast::HashMap as FastHashMap;

    const DETERMINISTIC_WORLD_DM: &str = r#"
/world
    maxx = 12
    maxy = 12
    maxz = 1
    tick_lag = 1

/var/global/list/event_log = list()
/var/global/roll_sum = 0
/var/global/click_count = 0
/var/global/topic_count = 0

/turf
    name = "floor"

/obj/beacon
    name = "beacon"
    var/hits = 0
    Click(location, control, params)
        hits += 1
        click_count += 1
        var/r = rand(1, 100)
        roll_sum += r
        event_log += "[usr.key]:click:[hits]:[r]"
        world.log << "CLICK [usr.key] hits=[hits] roll=[r]"

/mob
    var/steps = 0
    var/score = 0
    var/list/bag = list()
    Login()
        ..()
        loc = locate(4, 4, 1)
        var/r = rand(1, 50)
        score += r
        event_log += "join:[key]:[r]"
        world.log << "JOIN [key] score=[score]"
    Logout()
        event_log += "leave:[key]"
        world.log << "LEAVE [key]"
        ..()
    Move(newloc, dir)
        . = ..()
        if(.)
            steps += 1
    verb/roll(n as num)
        var/v = rand(1, max(1, n))
        var/item = pick("alpha", "beta", "gamma", "delta")
        score += v
        bag += item
        roll_sum += v
        event_log += "roll:[key]:[v]:[item]"
        world.log << "ROLL [key] v=[v] item=[item]"
    verb/say_hi(msg as text)
        event_log += "say:[key]:[msg]"
        world.log << "SAY [key]: [msg]"

/client/Topic(href, href_list, hsrc)
    topic_count += 1
    var/act = href_list["action"]
    event_log += "topic:[key]:[act]"
    world.log << "TOPIC [key] act=[act]"

/world/New()
    ..()
    var/obj/beacon/B = new(locate(5, 4, 1))
    B.tag = "main_beacon"
    roll_sum = rand(1, 1000)
    world.log << "BOOT seed_roll=[roll_sum]"

/world/Tick()
    if(time && ((time % 5) == 0))
        var/r = rand(1, 20)
        roll_sum += r
        world.log << "TICK t=[time] r=[r] sum=[roll_sum]"
"#;

    struct TestWorld {
        _dir: tempfile::TempDir,
        dme: PathBuf,
        fingerprint: [u8; 32],
    }

    impl TestWorld {
        fn build(source: &str) -> Self {
            let dir = tempfile::tempdir().expect("tempdir");
            let dme = dir.path().join("replay_test.dme");
            std::fs::write(&dme, "#include \"main.dm\"\n").unwrap();
            std::fs::write(dir.path().join("main.dm"), source).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).expect("load test world");
            let fingerprint = compute_world_fingerprint(&dme, ctx, tree, &[], &[]);
            Self { _dir: dir, dme, fingerprint }
        }

        fn boot_vm(&self, seed: u64) -> Vm {
            // Load a fresh ObjectTree per VM so each run simulates a separate
            // process cleanly under post-compile AST pruning.
            let (ctx, tree, _) = crate::load(&self.dme, false, None).expect("reload test world");
            seed_rng(seed);
            let mut vm = Vm::new(
                ctx,
                tree,
                self._dir.path().to_path_buf(),
                FastHashMap::default(),
            );
            vm.headless = true;
            vm.log_sink = Some(RefCell::new(Vec::new()));
            vm.boot(&[]).expect("boot");
            vm
        }
    }

    #[test]
    fn binary_format_round_trip_integrity_and_inspect_json() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("session.dmreplay");
        let original = ReplayFile {
            header: ReplayHeader {
                version: REPLAY_VERSION,
                dme_path: "examples/hello/hello.dme".into(),
                dme_fingerprint: [0xAB; 32],
                random_seed: 0xDEAD_BEEF_CAFE_BABE,
                tick_lag: 0.5,
                defines: vec![("CBT".into(), String::new())],
                created_unix_ms: 1_700_000_000_000,
                checkpoint_interval: 10,
                total_ticks: 25,
            },
            events: vec![
                ReplayEntry {
                    tick: 1,
                    event: ReplayEvent::ClientConnect {
                        client_key: "Alice".into(),
                        ckey: "alice".into(),
                        addr: "127.0.0.1".into(),
                        cid: "1234567890".into(),
                        locale: "en".into(),
                    },
                },
                ReplayEntry {
                    tick: 2,
                    event: ReplayEvent::Move { client_key: "Alice".into(), dir: 4, held: true },
                },
                ReplayEntry {
                    tick: 3,
                    event: ReplayEvent::Command { client_key: "Alice".into(), text: "roll 20".into() },
                },
                ReplayEntry {
                    tick: 4,
                    event: ReplayEvent::Click {
                        client_key: "Alice".into(),
                        target_id: 99,
                        params: r#"{"button":"left","ix":16,"iy":16}"#.into(),
                    },
                },
                ReplayEntry {
                    tick: 5,
                    event: ReplayEvent::Topic { client_key: "Alice".into(), href: "?action=ping".into() },
                },
                ReplayEntry {
                    tick: 10,
                    event: ReplayEvent::Checkpoint {
                        tick: 10,
                        state_hash: [0x42; 32],
                        obj_count: 150,
                        world_time: 5.0,
                    },
                },
                ReplayEntry {
                    tick: 25,
                    event: ReplayEvent::ClientDisconnect { client_key: "Alice".into() },
                },
            ],
        };

        let written = original.save(&path).expect("save replay");
        assert!(written > 44);
        let loaded = ReplayFile::load(&path).expect("load replay");
        assert_eq!(loaded, original);

        // Tampering a single byte must fail SHA-256 verification.
        let mut raw = std::fs::read(&path).unwrap();
        let mid = raw.len() / 2;
        raw[mid] ^= 0x01;
        assert!(ReplayFile::from_bytes(&raw).is_err());

        // Truncation must fail.
        let raw_orig = std::fs::read(&path).unwrap();
        assert!(ReplayFile::from_bytes(&raw_orig[..20]).is_err());

        // Inspect JSON includes all summary fields.
        let json_str = inspect_file_json(&path).expect("inspect");
        let parsed: serde_json::Value = serde_json::from_str(&json_str).unwrap();
        assert_eq!(parsed["format"], "DMRPLAY1");
        assert_eq!(parsed["random_seed"], 0xDEAD_BEEF_CAFE_BABEu64);
        assert_eq!(parsed["ticks"], 25);
        assert_eq!(parsed["events"], 7);
        assert_eq!(parsed["input_events"], 6);
        assert_eq!(parsed["checkpoints"], 1);
    }

    #[test]
    fn world_state_hash_handles_cyclic_lists_and_ignores_wall_clock_cpu() {
        let world = TestWorld::build(r#"
/world
    maxx = 4
    maxy = 4
    maxz = 1
/var/global/list/cycle_a = list()
/var/global/list/cycle_b = list()
/world/New()
    ..()
    cycle_a += list(cycle_b)
    cycle_b += list(cycle_a)
    cycle_a["self"] = cycle_a
"#);
        let mut vm1 = world.boot_vm(777);
        let mut vm2 = world.boot_vm(777);
        // Simulate different host CPU timings on world.cpu / world.map_cpu.
        vm1.obj_mut(vm1.world).unwrap().vars.insert_sym(sym::CPU, Value::Num(12.34));
        vm2.obj_mut(vm2.world).unwrap().vars.insert_sym(sym::CPU, Value::Num(87.65));
        vm1.obj_mut(vm1.world).unwrap().vars.insert_sym(sym::MAP_CPU, Value::Num(1.2));
        vm2.obj_mut(vm2.world).unwrap().vars.insert_sym(sym::MAP_CPU, Value::Num(9.8));

        let h1 = compute_world_state_hash(&vm1);
        let h2 = compute_world_state_hash(&vm2);
        assert_eq!(h1, h2, "state hash must be invariant to wall-clock CPU telemetry and heap addresses: {}", diff_world_states(&vm1, &vm2));

        // Mutating a deterministic global must change the hash.
        let extra_sym = vm2.intern("extra_flag");
        vm2.globals.insert(extra_sym, Value::Num(1.0));
        assert_ne!(h1, compute_world_state_hash(&vm2));
    }

    #[test]
    fn multi_client_record_and_double_replay_produce_bit_exact_checkpoints() {
        let world = TestWorld::build(DETERMINISTIC_WORLD_DM);
        let seed = 0x2026_1208_0000_0042;
        let tmp = tempfile::tempdir().unwrap();
        let replay_path = tmp.path().join("multi_client.dmreplay");

        // ---- Phase 1: Record a live multi-client session ----
        let mut vm = world.boot_vm(seed);
        let beacon_id = *vm.tags.get("main_beacon").expect("beacon tag");

        let recorder = ReplayRecorder::new(
            replay_path.clone(),
            world.dme.to_string_lossy().into_owned(),
            world.fingerprint,
            seed,
            vm.tick_lag(),
            Vec::new(),
            5, // checkpoint every 5 ticks
            false,
        );
        install_recorder(recorder);

        // Tick 1: Alice and Bob join.
        let connect_client = |vm: &mut Vm, key: &str| -> ObjId {
            let mut login = Login {
                key: key.into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "127.0.0.1".into(),
                view_delta: false,
            };
            login.prepare_identity();
            record_connect(vm, &login);
            let (tx, _rx) = std::sync::mpsc::channel();
            let c = vm.connect(&login, WsOut::from_channel(tx));
            c
        };

        let alice = connect_client(&mut vm, "Alice");
        let bob = connect_client(&mut vm, "Bob");
        vm.tick(); // tick 1 (populates views for click authorization!)

        // Tick 2: Alice moves east, Bob rolls dice and says hello.
        vm.handle_input(alice, r#"{"t":"move","dir":4,"held":false}"#);
        vm.handle_input(bob, r#"{"t":"command","text":"roll 100"}"#);
        vm.handle_input(bob, r#"{"t":"command","text":"say_hi hello station"}"#);
        vm.tick(); // tick 2

        // Tick 3: Alice clicks the beacon and sends a Topic; Bob moves north.
        vm.handle_input(
            alice,
            &serde_json::json!({"t": "click", "id": beacon_id.0, "button": "left", "ix": 12, "iy": 20}).to_string(),
        );
        vm.handle_input(alice, r#"{"t":"topic","href":"?action=inspect_core"}"#);
        vm.handle_input(bob, r#"{"t":"move","dir":1,"held":true}"#);
        vm.tick(); // tick 3

        // Ticks 4..=12: interleaved commands, moves, RNG rolls, and Bob disconnecting at tick 9.
        for tick in 4..=12 {
            if tick % 2 == 0 {
                vm.handle_input(alice, r#"{"t":"command","text":"roll 50"}"#);
            }
            if tick == 6 {
                vm.handle_input(alice, r#"{"t":"move","dir":2,"held":false}"#);
                vm.handle_input(
                    bob,
                    &serde_json::json!({"t": "click", "id": beacon_id.0, "button": "left"}).to_string(),
                );
            }
            if tick == 9 {
                record_disconnect(&vm, bob);
                vm.disconnect(bob);
            }
            vm.tick();
        }

        let rec = take_recorder().expect("recorder installed");
        let rec_summary = rec.finish(&vm).expect("finish recording");
        let recorded_log = vm.log_sink.as_ref().unwrap().borrow().clone();
        let recorded_file = ReplayFile::load(&replay_path).expect("load recorded replay");
        let recorded_checkpoints: Vec<(u64, [u8; 32])> = recorded_file
            .events
            .iter()
            .filter_map(|e| match &e.event {
                ReplayEvent::Checkpoint { tick, state_hash, .. } => Some((*tick, *state_hash)),
                _ => None,
            })
            .collect();
        assert!(
            recorded_checkpoints.len() >= 3,
            "expected checkpoints at ticks 5, 10, 12; got {}",
            recorded_checkpoints.len()
        );
        assert!(rec_summary.bytes_written > 0);
        let click_sym = vm.intern("click_count");
        let topic_sym = vm.intern("topic_count");
        assert_eq!(vm.globals[&click_sym].as_num(), Some(2.0));
        assert_eq!(vm.globals[&topic_sym].as_num(), Some(1.0));

        // ---- Phase 2: Replay TWICE from scratch and verify bit-exact SHA-256 checkpoints ----
        let mut reports = Vec::new();
        for run_idx in 0..2 {
            let loaded = ReplayFile::load(&replay_path).expect("load replay");
            assert_eq!(loaded.header.random_seed, seed);
            let mut replay_vm = world.boot_vm(loaded.header.random_seed);
            let player = ReplayPlayer::new(loaded, true, false);
            let report = player
                .run(&mut replay_vm, None)
                .unwrap_or_else(|e| {
                    let objs_dump: Vec<_> = replay_vm.objs.iter_live().map(|(i, o)| (i, replay_vm.type_path(o.ty))).collect::<Vec<_>>().into_iter().rev().take(10).collect();
                    let rec_objs_dump: Vec<_> = vm.objs.iter_live().map(|(i, o)| (i, vm.type_path(o.ty))).collect::<Vec<_>>().into_iter().rev().take(10).collect();
                    panic!("replay run #{run_idx} failed: {e:#}\n  rec_tail={rec_objs_dump:?}\n  rep_tail={objs_dump:?}\n  rec_log={:?}\n  rep_log={:?}",
                        recorded_log, replay_vm.log_sink.as_ref().unwrap().borrow().clone());
                });
            assert_eq!(report.ticks_executed, 12);
            assert_eq!(report.checkpoints_verified as usize, recorded_checkpoints.len());
            assert_eq!(report.checkpoint_hashes, recorded_checkpoints);
            assert_eq!(report.final_hash, rec_summary.final_hash);
            let replayed_log = replay_vm.log_sink.as_ref().unwrap().borrow().clone();
            assert_eq!(replayed_log, recorded_log, "world.log must match line-for-line");
            reports.push(report);
        }
        assert_eq!(reports[0].checkpoint_hashes, reports[1].checkpoint_hashes);
        assert_eq!(reports[0].final_hash, reports[1].final_hash);

        // ---- Phase 3: Time-travel partial replay (--ticks 5) ----
        let partial_file = ReplayFile::load(&replay_path).unwrap();
        let mut partial_vm = world.boot_vm(partial_file.header.random_seed);
        let partial_report = ReplayPlayer::new(partial_file, true, false)
            .run(&mut partial_vm, Some(5))
            .expect("partial replay to tick 5");
        assert_eq!(partial_report.ticks_executed, 5);
        assert_eq!(partial_report.checkpoints_verified, 1);
        assert_eq!(partial_report.final_hash, recorded_checkpoints[0].1);

        // ---- Phase 4: Verify --replay-verify catches exact diverging tick on mismatch ----
        let mut tampered = ReplayFile::load(&replay_path).unwrap();
        // Perturb seed so RNG diverges before checkpoint at tick 5.
        tampered.header.random_seed ^= 1;
        let mut bad_vm = world.boot_vm(tampered.header.random_seed);
        let err = ReplayPlayer::new(tampered, true, false)
            .run(&mut bad_vm, None)
            .expect_err("tampered seed must trigger checkpoint mismatch");
        let msg = err.to_string();
        assert!(
            msg.contains("tick 5"),
            "expected divergence reported at first checkpoint tick 5, got: {msg}"
        );
    }

    #[test]
    fn verify_file_and_enriched_inspect_json_report_timeline_checkpoints_and_compression() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("enriched.dmreplay");
        let replay = ReplayFile {
            header: ReplayHeader {
                version: REPLAY_VERSION,
                dme_path: "station/tg.dme".into(),
                dme_fingerprint: [0x11; 32],
                random_seed: 99_001,
                tick_lag: 0.5,
                defines: vec![],
                created_unix_ms: 1_710_000_000_000,
                checkpoint_interval: 10,
                total_ticks: 35,
            },
            events: vec![
                ReplayEntry {
                    tick: 1,
                    event: ReplayEvent::ClientConnect {
                        client_key: "Alice".into(),
                        ckey: "alice".into(),
                        addr: "127.0.0.1".into(),
                        cid: "1".into(),
                        locale: "en".into(),
                    },
                },
                ReplayEntry {
                    tick: 2,
                    event: ReplayEvent::Command {
                        client_key: "Alice".into(),
                        text: "say hello crew".into(),
                    },
                },
                ReplayEntry {
                    tick: 3,
                    event: ReplayEvent::Topic {
                        client_key: "Alice".into(),
                        href: "?src=1;act=open".into(),
                    },
                },
                ReplayEntry {
                    tick: 10,
                    event: ReplayEvent::Checkpoint {
                        tick: 10,
                        state_hash: [0x10; 32],
                        obj_count: 100,
                        world_time: 5.0,
                    },
                },
                ReplayEntry {
                    tick: 15,
                    event: ReplayEvent::Move {
                        client_key: "Alice".into(),
                        dir: 1,
                        held: false,
                    },
                },
                ReplayEntry {
                    tick: 20,
                    event: ReplayEvent::Checkpoint {
                        tick: 20,
                        state_hash: [0x20; 32],
                        obj_count: 105,
                        world_time: 10.0,
                    },
                },
                ReplayEntry {
                    tick: 35,
                    event: ReplayEvent::ClientDisconnect {
                        client_key: "Alice".into(),
                    },
                },
                ReplayEntry {
                    tick: 35,
                    event: ReplayEvent::Checkpoint {
                        tick: 35,
                        state_hash: [0x35; 32],
                        obj_count: 104,
                        world_time: 17.5,
                    },
                },
            ],
        };
        replay.save(&path).unwrap();

        let report = verify_file(&path).expect("verify_file I/O ok");
        assert!(report.ok, "valid replay should pass: {report:?}");
        assert!(report.integrity.ok);
        assert!(report.integrity.magic_valid);
        assert!(report.integrity.version_valid);
        assert!(report.integrity.sha256_valid);
        assert!(report.integrity.non_truncated);
        assert!(report.integrity.monotonic_ticks);
        assert!(report.integrity.checkpoint_continuity);
        assert!(report.integrity.errors.is_empty());
        assert!(report.integrity.warnings.is_empty(), "expected no warnings: {:?}", report.integrity.warnings);

        let tl = report.timeline.as_ref().expect("timeline present");
        assert_eq!(tl.first_tick, Some(1));
        assert_eq!(tl.last_tick, Some(35));
        assert_eq!(tl.total_ticks, 35);
        assert_eq!(tl.tick_span, 34);
        assert_eq!(tl.duration_secs, 1.75);
        assert_eq!(tl.checkpoint_count, 3);
        // Checkpoints at 10, 20, 35 -> gaps 10 and 15 -> min=10, max=15, avg=12.5
        assert_eq!(tl.checkpoint_spacing.min, Some(10));
        assert_eq!(tl.checkpoint_spacing.max, Some(15));
        assert_eq!(tl.checkpoint_spacing.avg, Some(12.5));
        assert_eq!(tl.event_histogram["inputs"], 5);
        assert_eq!(tl.event_histogram["connects"], 1);
        assert_eq!(tl.event_histogram["disconnects"], 1);
        assert_eq!(tl.event_histogram["commands"], 1);
        assert_eq!(tl.event_histogram["chats"], 1);
        assert_eq!(tl.event_histogram["topics"], 1);
        assert_eq!(tl.event_histogram["moves"], 1);
        assert_eq!(tl.event_histogram["checkpoints"], 3);
        assert!(tl.compressed_bytes > 0);
        assert!(tl.uncompressed_bytes > 0);
        assert!(tl.compression_ratio > 0.0);

        let inspected: serde_json::Value =
            serde_json::from_str(&inspect_file_json(&path).unwrap()).unwrap();
        assert_eq!(inspected["integrity"]["ok"], true);
        assert_eq!(inspected["timeline"]["checkpoint_count"], 3);
        assert_eq!(inspected["timeline"]["checkpoint_spacing"]["min"], 10);
        assert_eq!(inspected["timeline"]["checkpoint_spacing"]["max"], 15);
        assert_eq!(inspected["timeline"]["checkpoint_spacing"]["avg"], 12.5);
        assert_eq!(inspected["timeline"]["event_histogram"]["chats"], 1);
        assert_eq!(
            inspected["timeline"]["compressed_bytes"].as_u64().unwrap(),
            tl.compressed_bytes
        );
        assert_eq!(
            inspected["timeline"]["uncompressed_bytes"].as_u64().unwrap(),
            tl.uncompressed_bytes
        );
    }

    #[test]
    fn verify_file_detects_truncated_corrupted_and_semantic_errors_without_panicking() {
        let tmp = tempfile::tempdir().unwrap();
        let valid_path = tmp.path().join("valid.dmreplay");
        let valid = ReplayFile {
            header: ReplayHeader {
                version: REPLAY_VERSION,
                dme_path: "test.dme".into(),
                dme_fingerprint: [0x22; 32],
                random_seed: 7,
                tick_lag: 1.0,
                defines: vec![],
                created_unix_ms: 1_700_000_000_000,
                checkpoint_interval: 5,
                total_ticks: 5,
            },
            events: vec![ReplayEntry {
                tick: 5,
                event: ReplayEvent::Checkpoint {
                    tick: 5,
                    state_hash: [0xAA; 32],
                    obj_count: 10,
                    world_time: 5.0,
                },
            }],
        };
        valid.save(&valid_path).unwrap();
        let raw = std::fs::read(&valid_path).unwrap();

        // 1. Empty and short truncated buffers never panic.
        for cut in [0, 3, 8, 12, 24, 43, raw.len() - 1] {
            let rep = verify_bytes(&raw[..cut]);
            assert!(!rep.ok, "cut={cut} must fail verification");
            assert!(!rep.integrity.errors.is_empty());
        }

        // 2. Bad magic & unsupported version.
        let mut bad_magic = raw.clone();
        bad_magic[0] = b'X';
        let r_magic = verify_bytes(&bad_magic);
        assert!(!r_magic.ok);
        assert!(!r_magic.integrity.magic_valid);

        let mut bad_ver = raw.clone();
        bad_ver[8..12].copy_from_slice(&99u32.to_le_bytes());
        let r_ver = verify_bytes(&bad_ver);
        assert!(!r_ver.ok);
        assert!(!r_ver.integrity.version_valid);
        assert_eq!(r_ver.version, Some(99));

        // 3. Bit-flipped payload fails SHA-256 without panicking, and inspect_file_json returns Err.
        let mut tampered = raw.clone();
        tampered[16] ^= 0xFF;
        let tampered_path = tmp.path().join("tampered.dmreplay");
        std::fs::write(&tampered_path, &tampered).unwrap();
        let r_tampered = verify_file(&tampered_path).unwrap();
        assert!(!r_tampered.ok);
        assert!(!r_tampered.integrity.sha256_valid);
        assert!(inspect_file_json(&tampered_path).is_err());

        // 4. Valid container with semantic errors: out-of-order ticks & mismatched checkpoint tick.
        let bad_semantic = ReplayFile {
            header: valid.header.clone(),
            events: vec![
                ReplayEntry {
                    tick: 10,
                    event: ReplayEvent::Move {
                        client_key: "Alice".into(),
                        dir: 2,
                        held: false,
                    },
                },
                ReplayEntry {
                    tick: 4,
                    event: ReplayEvent::Checkpoint {
                        tick: 99,
                        state_hash: [0xBB; 32],
                        obj_count: 10,
                        world_time: 4.0,
                    },
                },
            ],
        };
        let bad_sem_path = tmp.path().join("bad_semantic.dmreplay");
        bad_semantic.save(&bad_sem_path).unwrap();
        let r_sem = verify_file(&bad_sem_path).unwrap();
        assert!(!r_sem.ok);
        assert!(r_sem.integrity.sha256_valid);
        assert!(!r_sem.integrity.monotonic_ticks);
        assert!(!r_sem.integrity.checkpoint_continuity);
        assert!(r_sem.integrity.errors.len() >= 2);

        let sem_json: serde_json::Value =
            serde_json::from_str(&inspect_file_json(&bad_sem_path).unwrap()).unwrap();
        assert_eq!(sem_json["integrity"]["ok"], false);
        assert_eq!(sem_json["integrity"]["monotonic_ticks"], false);
        assert_eq!(sem_json["integrity"]["checkpoint_continuity"], false);
    }
}
