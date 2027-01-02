use crate::protocol::http::{
    AssetHttpError, MAX_BATCH_QUERY_BYTES, RscManifestFetch, encode_batch_path_value,
};
use crate::protocol::{HttpClient, ServerEndpoint};
use crate::render::maptext::parse_skin_font_faces;
use crate::scene::dmi::{DmiMetadata, parse_dmi_from_png};
use lru::LruCache;
use parking_lot::{Mutex, RwLock};
use ring::digest::{SHA256, digest};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::Read as _;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::{Notify, Semaphore, mpsc};

const MAX_ASSET_RETRIES: u32 = 6;
const BASE_RETRY_BACKOFF_MS: u64 = 1_000;
const MAX_RETRY_BACKOFF_MS: u64 = 30_000;
const MAX_RETRY_AFTER_MS: u64 = 120_000;

/// Maximum concurrent sprite HTTP requests issued by `AssetManager` so burst loads
/// reuse keep-alive connections instead of opening 30+ parallel sockets.
const MAX_CONCURRENT_ASSET_HTTP: usize = 4;
/// Dedicated HTTP concurrency semaphore for game fonts so large `.ttf`/`.otf` downloads
/// can never starve all sprite HTTP permits.
const MAX_CONCURRENT_FONT_HTTP: usize = 2;
/// Maximum sprite paths coalesced into a single `/rsc-batch` request.
const MAX_SPRITE_BATCH_SIZE: usize = 32;
/// Maximum helper threads used by `std::thread::scope` when parallel-decoding an HTTP sprite batch.
const MAX_BATCH_DECODE_THREADS: usize = 4;
/// Bounded queue depth for asynchronous background disk-cache writes (`DiskWriteQueue`).
const MAX_DISK_WRITE_QUEUE: usize = 2048;
/// Bounded per-path invalidation journal depth before falling back to a full compositor wipe.
const MAX_INVALIDATION_LOG: usize = 512;
/// Minimum interval between `tracing::warn!` logs for repeated asset HTTP failures.
const ASSET_WARN_MIN_INTERVAL: Duration = Duration::from_secs(5);

/// Granular asset-invalidation delta consumed by `WgpuCompositor` so single-path
/// hot reloads or stale-cache refreshes purge ONLY affected sheets instead of wiping
/// the entire GPU Mega-Atlas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetInvalidationDelta {
    None,
    Paths(Vec<String>),
    Full,
}

/// Default persistent on-disk cache budget for sprites & fonts (`<cache_dir>/dmrun-assets/`).
pub const MAX_ASSET_DISK_CACHE_BYTES: u64 = 512 * 1024 * 1024;

/// Returns `true` when `DMRUN_DISK_CACHE` is explicitly set to `0`, `false`, `off`, or `no`.
pub fn is_disk_cache_disabled_by_env() -> bool {
    if let Ok(v) = std::env::var("DMRUN_DISK_CACHE") {
        let trimmed = v.trim();
        return trimmed == "0"
            || trimmed.eq_ignore_ascii_case("false")
            || trimmed.eq_ignore_ascii_case("off")
            || trimmed.eq_ignore_ascii_case("no");
    }
    false
}
/// Default decoded-RGBA RAM budget for live streamed sprite sheets (`128 MiB`, down from `256 MiB`).
/// Sheets already uploaded into the GPU Mega-Atlas remain resident on GPU, and evicted sheets
/// reload in <2 ms from the persistent local disk cache if a new sub-cell is ever needed.
pub const DEFAULT_ASSET_RAM_BYTES: usize = 128 * 1024 * 1024;
/// Tighter decoded-RGBA RAM budget for `GpuMemoryTier::Low` devices (`64 MiB`).
pub const LOW_VRAM_ASSET_RAM_BYTES: usize = 64 * 1024 * 1024;
/// Sheets at or below this decoded RGBA byte size (`64 KiB`, e.g. 1.5 KiB `lighting_object.dmi`
/// or `<= 128×128` effect/lighting DMIs) stay protected from CPU RAM LRU eviction while larger
/// sheets can satisfy the budget and total tiny-sheet bytes stay under `TINY_SHEET_EXEMPT_BUDGET_BYTES`.
const TINY_SHEET_EXEMPT_MAX_BYTES: usize = 64 * 1024;
/// Upper cap on total CPU RAM bytes protected for tiny sheets (`8 MiB`) so pathological scenes
/// with thousands of tiny sheets cannot OOM.
const TINY_SHEET_EXEMPT_BUDGET_BYTES: usize = 8 * 1024 * 1024;
/// Default RAM budget for compact 1-bit alpha hit-test masks retained after RGBA eviction (`16 MiB`).
pub const DEFAULT_HIT_MASK_RAM_BYTES: usize = 16 * 1024 * 1024;
/// Tighter 1-bit hit-test mask RAM budget for `GpuMemoryTier::Low` devices (`8 MiB`).
pub const LOW_VRAM_HIT_MASK_RAM_BYTES: usize = 8 * 1024 * 1024;
/// Upper bound on any single file stored in disk cache (64 MiB).
const MAX_SINGLE_DISK_CACHE_FILE_BYTES: usize = 64 * 1024 * 1024;
/// Cumulative newly written bytes before triggering another background prune pass.
const DISK_PRUNE_WRITE_THRESHOLD_BYTES: u64 = 32 * 1024 * 1024;
/// Stale `.tmp` files older than this are swept during background pruning.
const STALE_TMP_MAX_AGE: Duration = Duration::from_secs(600);

static TMP_WRITE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Magic header for version-tagged `/rsc/` entries stored inside `DiskCache`.
/// Format: `[DISK_CACHE_VER_MAGIC: 8B][ver_hash_le: 8B][raw_payload...]`.
/// Legacy untagged `.bin` files have `cached_ver = None` and auto-refresh once a server
/// provides a matching `/rsc-manifest` version entry.
const DISK_CACHE_VER_MAGIC: &[u8; 8] = b"DMRCV1\0\0";

/// Binary `/rsc-manifest` header magic (`DMRM`) and wire version (`1`).
pub const RSC_MANIFEST_MAGIC: &[u8; 4] = b"DMRM";
pub const RSC_MANIFEST_VERSION: u16 = 1;

/// Deterministic 64-bit resource path hash matching the DMRun server's `/rsc-manifest` table.
pub fn rsc_manifest_path_hash(raw_path: &str) -> u64 {
    let norm = normalize_cache_path(raw_path).to_ascii_lowercase();
    let d = digest(&SHA256, norm.as_bytes());
    u64::from_le_bytes(d.as_ref()[..8].try_into().unwrap())
}

/// Parsed server `/rsc-manifest` mapping `rsc_manifest_path_hash(rel_path) -> version_hash`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RscManifest {
    versions: HashMap<u64, u64>,
}

impl RscManifest {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 12 || &bytes[0..4] != RSC_MANIFEST_MAGIC {
            return None;
        }
        let version = u16::from_le_bytes(bytes[4..6].try_into().ok()?);
        if version != RSC_MANIFEST_VERSION {
            return None;
        }
        let count = u32::from_le_bytes(bytes[8..12].try_into().ok()?) as usize;
        let expected_len = 12usize.checked_add(count.checked_mul(16)?)?;
        if bytes.len() != expected_len {
            return None;
        }
        let mut versions = HashMap::with_capacity(count);
        for i in 0..count {
            let off = 12 + i * 16;
            let ph = u64::from_le_bytes(bytes[off..off + 8].try_into().ok()?);
            let vh = u64::from_le_bytes(bytes[off + 8..off + 16].try_into().ok()?);
            if vh != 0 {
                versions.insert(ph, vh);
            }
        }
        Some(Self { versions })
    }

    pub fn version_for(&self, raw_path: &str) -> Option<u64> {
        self.versions.get(&rsc_manifest_path_hash(raw_path)).copied()
    }

    pub fn version_for_hash(&self, path_hash: u64) -> Option<u64> {
        self.versions.get(&path_hash).copied()
    }

    pub fn len(&self) -> usize {
        self.versions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.versions.is_empty()
    }

    #[cfg(test)]
    pub fn from_entries(entries: &[(&str, u64)]) -> Self {
        let mut versions = HashMap::with_capacity(entries.len());
        for &(path, ver) in entries {
            if ver != 0 {
                versions.insert(rsc_manifest_path_hash(path), ver);
            }
        }
        Self { versions }
    }
}

fn encode_disk_payload(ver: Option<u64>, bytes: &[u8]) -> Cow<'_, [u8]> {
    let tag = ver.filter(|&v| v != 0);
    if tag.is_none() && !bytes.starts_with(DISK_CACHE_VER_MAGIC) {
        return Cow::Borrowed(bytes);
    }
    let mut out = Vec::with_capacity(16 + bytes.len());
    out.extend_from_slice(DISK_CACHE_VER_MAGIC);
    out.extend_from_slice(&tag.unwrap_or(0).to_le_bytes());
    out.extend_from_slice(bytes);
    Cow::Owned(out)
}

fn sha256_hex(data: &[u8]) -> String {
    let d = digest(&SHA256, data);
    let mut out = String::with_capacity(64);
    for b in d.as_ref() {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn normalize_cache_path(raw: &str) -> String {
    raw.trim()
        .replace('\\', "/")
        .trim_start_matches('/')
        .to_string()
}

/// Returns `true` when `path` contains a 32-char (128-bit) or 64-char (256-bit)
/// hexadecimal content hash token (allowing immutable `/cache/` blobs to be cached safely).
fn contains_hex_content_hash(path: &str) -> bool {
    path.split(['/', '.', '_', '-']).any(|tok| {
        (tok.len() == 32 || tok.len() == 64) && tok.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

#[cfg(any(target_os = "windows", test))]
fn is_windows_defender_rename_error(raw_os_error: Option<i32>) -> bool {
    matches!(raw_os_error, Some(5) | Some(32))
}

#[cfg(any(target_os = "windows", test))]
const WINDOWS_RENAME_BACKOFF_MS: &[u64] = &[10, 20, 40, 60, 80, 100, 150, 200];

fn rename_atomic_file(tmp: &Path, dst: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        let mut last_err = None;
        for attempt in 0..=WINDOWS_RENAME_BACKOFF_MS.len() {
            match fs::rename(tmp, dst) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    let retryable = is_windows_defender_rename_error(e.raw_os_error());
                    last_err = Some(e);
                    if !retryable || attempt == WINDOWS_RENAME_BACKOFF_MS.len() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(WINDOWS_RENAME_BACKOFF_MS[attempt]));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| std::io::Error::other("rename failed")))
    }
    #[cfg(not(target_os = "windows"))]
    {
        fs::rename(tmp, dst)
    }
}

/// Returns `true` when `path` is eligible for `/rsc-batch` (matching `server/src/net.rs`
/// and `client/src/sprites.ts`): must end with `.dmi` or `.png` (case-insensitive), contain
/// no `?`, `\`, `:`, `#`, or control characters, and have no empty/`.`/`..` path segments.
pub(crate) fn is_batch_eligible_path(path: &str) -> bool {
    if path.is_empty()
        || path.contains(['?', '\\', ':', '#'])
        || path.chars().any(char::is_control)
    {
        return false;
    }
    if path.split('/').any(|seg| matches!(seg, "" | "." | "..")) {
        return false;
    }
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".dmi") || lower.ends_with(".png")
}

fn batch_param_byte_len(path: &str) -> usize {
    5 + encode_batch_path_value(path).len()
}

/// Pop the next HTTP dispatch unit `(paths, use_batch)` from the Stage-2 queues while
/// honoring `effective_batch_size`, `batch_unsupported`, and `MAX_BATCH_QUERY_BYTES`.
fn pop_next_http_dispatch(
    batchable: &mut VecDeque<String>,
    singles: &mut VecDeque<String>,
    max_batch: usize,
    batch_unsupported: bool,
) -> Option<(Vec<String>, bool)> {
    if let Some(path) = singles.pop_front() {
        return Some((vec![path], false));
    }
    if batchable.is_empty() {
        return None;
    }
    let cap = max_batch.clamp(1, MAX_SPRITE_BATCH_SIZE);
    if batch_unsupported || cap <= 1 {
        let path = batchable.pop_front()?;
        return Some((vec![path], false));
    }
    let mut batch = Vec::with_capacity(cap.min(batchable.len()));
    let mut query_bytes = 0usize;
    while batch.len() < cap {
        let Some(front) = batchable.front() else {
            break;
        };
        let param_len = batch_param_byte_len(front);
        let added = if batch.is_empty() {
            param_len
        } else {
            1 + param_len
        };
        if !batch.is_empty() && query_bytes + added > MAX_BATCH_QUERY_BYTES {
            break;
        }
        let path = batchable.pop_front().expect("checked non-empty front");
        query_bytes += added;
        batch.push(path);
        if batch.len() == 1 && query_bytes > MAX_BATCH_QUERY_BYTES {
            return Some((batch, false));
        }
    }
    let use_batch = batch.len() > 1;
    Some((batch, use_batch))
}

struct BatchAdaptiveState {
    effective_batch_size: AtomicUsize,
    batch_unsupported: AtomicBool,
    consecutive_batch_successes: AtomicU32,
    consecutive_single_successes: AtomicU32,
    last_warn_at: Mutex<Option<Instant>>,
}

impl BatchAdaptiveState {
    fn new() -> Self {
        Self {
            effective_batch_size: AtomicUsize::new(MAX_SPRITE_BATCH_SIZE),
            batch_unsupported: AtomicBool::new(false),
            consecutive_batch_successes: AtomicU32::new(0),
            consecutive_single_successes: AtomicU32::new(0),
            last_warn_at: Mutex::new(None),
        }
    }

    fn effective_batch_size(&self) -> usize {
        self.effective_batch_size
            .load(Ordering::Acquire)
            .clamp(1, MAX_SPRITE_BATCH_SIZE)
    }

    fn is_batch_unsupported(&self) -> bool {
        self.batch_unsupported.load(Ordering::Acquire)
    }

    fn mark_batch_unsupported(&self) {
        self.batch_unsupported.store(true, Ordering::Release);
    }

    /// Halve future batch size (`32 -> 16 -> 8 -> 4 -> 1`) on transient `/rsc-batch` errors.
    fn record_batch_transient(&self) -> usize {
        self.consecutive_batch_successes.store(0, Ordering::Release);
        self.consecutive_single_successes
            .store(0, Ordering::Release);
        let mut cur = self.effective_batch_size.load(Ordering::Acquire);
        loop {
            let next = match cur {
                17..=usize::MAX => 16,
                9..=16 => 8,
                5..=8 => 4,
                _ => 1,
            };
            match self.effective_batch_size.compare_exchange_weak(
                cur,
                next,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return next,
                Err(actual) => cur = actual,
            }
        }
    }

    /// Gradually recover batch size (`1 -> 4 -> 8 -> 16 -> 32`) after consecutive successful batches.
    fn record_batch_success(&self) {
        if self.is_batch_unsupported() {
            return;
        }
        self.consecutive_single_successes
            .store(0, Ordering::Release);
        let streak = self
            .consecutive_batch_successes
            .fetch_add(1, Ordering::AcqRel)
            + 1;
        if streak >= 2 {
            self.consecutive_batch_successes.store(0, Ordering::Release);
            let mut cur = self.effective_batch_size.load(Ordering::Acquire);
            loop {
                let next = match cur {
                    0..=3 => 4,
                    4..=7 => 8,
                    8..=15 => 16,
                    _ => MAX_SPRITE_BATCH_SIZE,
                };
                match self.effective_batch_size.compare_exchange_weak(
                    cur,
                    next,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                ) {
                    Ok(_) => break,
                    Err(actual) => cur = actual,
                }
            }
        }
    }

    /// After shrinking all the way to single fetches (`effective_batch_size == 1`), recover
    /// back to batch size `4` once several consecutive single fetches succeed cleanly.
    fn record_single_success(&self) {
        if self.is_batch_unsupported() || self.effective_batch_size() > 1 {
            return;
        }
        let streak = self
            .consecutive_single_successes
            .fetch_add(1, Ordering::AcqRel)
            + 1;
        if streak >= 4 {
            self.consecutive_single_successes
                .store(0, Ordering::Release);
            let _ = self.effective_batch_size.compare_exchange(
                1,
                4,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
    }

    fn should_warn(&self) -> bool {
        let now = Instant::now();
        let mut last = self.last_warn_at.lock();
        if last.is_none_or(|t| now.saturating_duration_since(t) >= ASSET_WARN_MIN_INTERVAL) {
            *last = Some(now);
            true
        } else {
            false
        }
    }
}

/// RAII cleanup guard ensuring every path inserted into `in_flight` / `fonts_in_flight` is
/// always removed on normal completion, early return, cancellation, or panic.
struct InFlightGuard {
    inner: Arc<RwLock<AssetCacheInner>>,
    paths: Vec<String>,
    is_font: bool,
}

impl InFlightGuard {
    fn new(inner: Arc<RwLock<AssetCacheInner>>, paths: Vec<String>, is_font: bool) -> Self {
        Self {
            inner,
            paths,
            is_font,
        }
    }

    fn paths(&self) -> &[String] {
        &self.paths
    }

    fn disarm(&mut self) -> Vec<String> {
        std::mem::take(&mut self.paths)
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if self.paths.is_empty() {
            return;
        }
        let mut guard = self.inner.write();
        if self.is_font {
            for p in &self.paths {
                guard.fonts_in_flight.remove(p);
            }
        } else {
            for p in &self.paths {
                guard.in_flight.remove(p);
            }
        }
    }
}

struct PendingHttpQueues {
    inner: Arc<RwLock<AssetCacheInner>>,
    batchable: VecDeque<String>,
    singles: VecDeque<String>,
}

impl PendingHttpQueues {
    fn new(inner: Arc<RwLock<AssetCacheInner>>) -> Self {
        Self {
            inner,
            batchable: VecDeque::new(),
            singles: VecDeque::new(),
        }
    }

    fn is_empty(&self) -> bool {
        self.batchable.is_empty() && self.singles.is_empty()
    }

    fn push(&mut self, path: String) {
        if is_batch_eligible_path(&path) && batch_param_byte_len(&path) <= MAX_BATCH_QUERY_BYTES {
            self.batchable.push_back(path);
        } else {
            self.singles.push_back(path);
        }
    }
}

impl Drop for PendingHttpQueues {
    fn drop(&mut self) {
        if self.batchable.is_empty() && self.singles.is_empty() {
            return;
        }
        let mut guard = self.inner.write();
        for p in self.batchable.drain(..) {
            guard.in_flight.remove(&p);
        }
        for p in self.singles.drain(..) {
            guard.in_flight.remove(&p);
        }
    }
}

/// Bounded, crash-safe persistent on-disk raw-byte cache shared by `AssetManager`
/// (`<cache_dir>/dmrun-assets/`, 512 MiB) and `AudioHost` (`<cache_dir>/dmrun-audio/`, 256 MiB).
///
/// Layout: `<root>/<server_hash_16>/<entry_sha256_64>.bin`.
/// Writes atomically via sibling `.tmp` + `rename` and lazily prunes oldest files when
/// total size exceeds `max_bytes`.
pub(crate) struct DiskCache {
    root: PathBuf,
    max_bytes: u64,
    written_since_prune: AtomicU64,
    pruning: AtomicBool,
    initial_prune_scheduled: AtomicBool,
    created_dirs: Mutex<HashSet<PathBuf>>,
    invalidation_epoch: AtomicU64,
}

impl DiskCache {
    /// Resolve `<cache_dir>/<subdir>` honoring `DMRUN_DISK_CACHE=0` opt-out.
    pub(crate) fn default_for_subdir(subdir: &str, max_bytes: u64) -> Option<Self> {
        if is_disk_cache_disabled_by_env() {
            return None;
        }
        let base = dirs::cache_dir()
            .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
            .or_else(|| std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from))?;
        Some(Self::new(base.join(subdir), max_bytes))
    }

    pub(crate) fn new(root: PathBuf, max_bytes: u64) -> Self {
        Self {
            root,
            max_bytes: max_bytes.max(1024),
            written_since_prune: AtomicU64::new(0),
            pruning: AtomicBool::new(false),
            initial_prune_scheduled: AtomicBool::new(false),
            created_dirs: Mutex::new(HashSet::new()),
            invalidation_epoch: AtomicU64::new(0),
        }
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn invalidation_epoch(&self) -> u64 {
        self.invalidation_epoch.load(Ordering::Acquire)
    }

    pub(crate) fn bump_invalidation_epoch(&self) {
        self.invalidation_epoch.fetch_add(1, Ordering::AcqRel);
    }

    fn ensure_dir(&self, dir: &Path) -> std::io::Result<()> {
        if self.created_dirs.lock().contains(dir) {
            return Ok(());
        }
        fs::create_dir_all(dir)?;
        self.created_dirs.lock().insert(dir.to_path_buf());
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn cached_dir_count(&self) -> usize {
        self.created_dirs.lock().len()
    }

    /// Canonicalize a server base URL while stripping userinfo, query tokens, and fragments.
    pub(crate) fn sanitize_base_url(base_url: &str) -> String {
        if let Ok(mut u) = url::Url::parse(base_url.trim()) {
            let _ = u.set_username("");
            let _ = u.set_password(None);
            u.set_query(None);
            u.set_fragment(None);
            return u.to_string();
        }
        base_url
            .split(['?', '#'])
            .next()
            .unwrap_or(base_url)
            .trim()
            .to_ascii_lowercase()
    }

    /// Determine whether `(is_cache_endpoint, raw_path)` is safe to store on disk.
    ///
    /// - Skips dynamic/query-parameterized URLs (e.g. `?v=...`, auth tokens).
    /// - Skips `/cache/` dynamic files unless they contain a 32- or 64-char hex content hash.
    /// - Caches static `/rsc/` sprites, fonts, and audio files.
    pub(crate) fn is_cacheable(is_cache_endpoint: bool, raw_path: &str) -> bool {
        let trimmed = raw_path.trim();
        if trimmed.is_empty() || trimmed.contains('?') || trimmed.contains('#') {
            return false;
        }
        let norm = normalize_cache_path(trimmed);
        if norm.is_empty() || norm.split('/').any(|seg| seg == "..") {
            return false;
        }
        if is_cache_endpoint || norm.starts_with("cache/") {
            return contains_hex_content_hash(&norm);
        }
        true
    }

    fn server_dir(&self, base_url: &str) -> PathBuf {
        let clean = Self::sanitize_base_url(base_url);
        let hash = sha256_hex(clean.as_bytes());
        self.root.join(&hash[..16])
    }

    fn entry_path(&self, base_url: &str, kind: &str, raw_path: &str) -> PathBuf {
        let clean = Self::sanitize_base_url(base_url);
        let norm = normalize_cache_path(raw_path);
        let mut key_input = String::with_capacity(clean.len() + kind.len() + norm.len() + 2);
        key_input.push_str(&clean);
        key_input.push('\0');
        key_input.push_str(kind);
        key_input.push('\0');
        key_input.push_str(&norm);
        let key_hash = sha256_hex(key_input.as_bytes());
        self.server_dir(base_url).join(format!("{key_hash}.bin"))
    }

    fn prune_trigger_bytes(&self) -> u64 {
        DISK_PRUNE_WRITE_THRESHOLD_BYTES.min((self.max_bytes / 4).max(4096))
    }

    #[cfg(test)]
    pub(crate) fn get(
        &self,
        base_url: &str,
        kind: &str,
        raw_path: &str,
        is_cache_endpoint: bool,
    ) -> Option<Vec<u8>> {
        self.get_with_version(base_url, kind, raw_path, is_cache_endpoint, None)
            .map(|(bytes, _)| bytes)
    }

    /// Read a cached payload and validate its embedded `/rsc-manifest` version tag when
    /// `expected_ver` is known for a non-content-addressed `/rsc/` entry.
    ///
    /// Legacy untagged `.bin` files (`cached_ver == None`) are rejected as stale when
    /// `expected_ver` is `Some(_)`, triggering a one-time refresh from the server while
    /// remaining readable against legacy servers that do not expose `/rsc-manifest`.
    pub(crate) fn get_with_version(
        &self,
        base_url: &str,
        kind: &str,
        raw_path: &str,
        is_cache_endpoint: bool,
        expected_ver: Option<u64>,
    ) -> Option<(Vec<u8>, Option<u64>)> {
        if !Self::is_cacheable(is_cache_endpoint, raw_path) {
            return None;
        }
        let path = self.entry_path(base_url, kind, raw_path);
        let mut file = fs::File::open(&path).ok()?;
        let file_len = file.metadata().ok().map(|m| m.len() as usize);
        let mut header = [0u8; 16];
        let mut hdr_len = 0usize;
        while hdr_len < header.len() {
            match file.read(&mut header[hdr_len..]) {
                Ok(0) => break,
                Ok(n) => hdr_len += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return None,
            }
        }
        if hdr_len == 0 {
            drop(file);
            let _ = fs::remove_file(&path);
            return None;
        }
        let expected_nonzero = if is_cache_endpoint {
            None
        } else {
            expected_ver.filter(|&v| v != 0)
        };
        if hdr_len == 16 && &header[..8] == DISK_CACHE_VER_MAGIC {
            let v = u64::from_le_bytes(header[8..16].try_into().unwrap());
            let cached_ver = (v != 0).then_some(v);
            if let Some(exp) = expected_nonzero {
                if cached_ver != Some(exp) {
                    drop(file);
                    let _ = fs::remove_file(&path);
                    return None;
                }
            }
            let cap = file_len.map_or(0, |l| l.saturating_sub(16));
            let mut payload = Vec::with_capacity(cap);
            if file.read_to_end(&mut payload).is_err() || payload.is_empty() {
                drop(file);
                let _ = fs::remove_file(&path);
                return None;
            }
            Some((payload, cached_ver))
        } else {
            if expected_nonzero.is_some() {
                drop(file);
                let _ = fs::remove_file(&path);
                return None;
            }
            let cap = file_len.unwrap_or(hdr_len).max(hdr_len);
            let mut payload = Vec::with_capacity(cap);
            payload.extend_from_slice(&header[..hdr_len]);
            if hdr_len == header.len() && file.read_to_end(&mut payload).is_err() {
                return None;
            }
            if payload.is_empty() {
                drop(file);
                let _ = fs::remove_file(&path);
                return None;
            }
            Some((payload, None))
        }
    }

    /// Persist raw bytes atomically. Returns `true` when cumulative writes crossed the
    /// lazy-prune threshold and a background prune should be scheduled.
    #[cfg(test)]
    pub(crate) fn put(
        &self,
        base_url: &str,
        kind: &str,
        raw_path: &str,
        is_cache_endpoint: bool,
        bytes: &[u8],
    ) -> bool {
        self.put_with_version(base_url, kind, raw_path, is_cache_endpoint, None, bytes)
    }

    /// Persist raw bytes atomically, optionally embedding a `/rsc-manifest` version tag for
    /// non-content-addressed `/rsc/` resources.
    pub(crate) fn put_with_version(
        &self,
        base_url: &str,
        kind: &str,
        raw_path: &str,
        is_cache_endpoint: bool,
        ver: Option<u64>,
        bytes: &[u8],
    ) -> bool {
        if bytes.is_empty()
            || bytes.len() > MAX_SINGLE_DISK_CACHE_FILE_BYTES
            || !Self::is_cacheable(is_cache_endpoint, raw_path)
        {
            return false;
        }
        let dir = self.server_dir(base_url);
        if self.ensure_dir(&dir).is_err() {
            return false;
        }
        let final_path = self.entry_path(base_url, kind, raw_path);
        let seq = TMP_WRITE_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let file_name = final_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("asset");
        let tmp_path = dir.join(format!("{file_name}.{pid}.{seq}.tmp"));
        let stored_ver = if is_cache_endpoint { None } else { ver };
        let encoded = encode_disk_payload(stored_ver, bytes);

        let write_ok = match fs::write(&tmp_path, encoded.as_ref()) {
            Ok(()) => true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Directory was removed externally; refresh cache entry and retry once.
                self.created_dirs.lock().remove(&dir);
                self.ensure_dir(&dir).is_ok() && fs::write(&tmp_path, encoded.as_ref()).is_ok()
            }
            Err(_) => false,
        };
        if !write_ok {
            let _ = fs::remove_file(&tmp_path);
            return false;
        }
        if rename_atomic_file(&tmp_path, &final_path).is_err() {
            let _ = fs::remove_file(&tmp_path);
            return false;
        }
        let written = self
            .written_since_prune
            .fetch_add(encoded.len() as u64, Ordering::Relaxed)
            .saturating_add(encoded.len() as u64);
        written >= self.prune_trigger_bytes()
    }

    fn manifest_paths(&self, base_url: &str) -> (PathBuf, PathBuf) {
        let dir = self.server_dir(base_url);
        (dir.join("manifest.dmrm"), dir.join("manifest.etag"))
    }

    pub(crate) fn load_manifest(&self, base_url: &str) -> Option<(Vec<u8>, Option<String>)> {
        let (body_path, etag_path) = self.manifest_paths(base_url);
        let bytes = fs::read(&body_path).ok()?;
        if bytes.is_empty() {
            return None;
        }
        let etag = fs::read_to_string(&etag_path)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Some((bytes, etag))
    }

    pub(crate) fn save_manifest(&self, base_url: &str, bytes: &[u8], etag: Option<&str>) {
        if bytes.is_empty() {
            return;
        }
        let dir = self.server_dir(base_url);
        if self.ensure_dir(&dir).is_err() {
            return;
        }
        let (body_path, etag_path) = self.manifest_paths(base_url);
        let seq = TMP_WRITE_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let body_tmp = dir.join(format!("manifest.dmrm.{pid}.{seq}.tmp"));
        if fs::write(&body_tmp, bytes).is_ok() {
            if rename_atomic_file(&body_tmp, &body_path).is_err() {
                let _ = fs::remove_file(&body_tmp);
            }
        } else {
            let _ = fs::remove_file(&body_tmp);
        }
        if let Some(tag) = etag.map(str::trim).filter(|s| !s.is_empty()) {
            let etag_tmp = dir.join(format!("manifest.etag.{pid}.{seq}.tmp"));
            if fs::write(&etag_tmp, tag.as_bytes()).is_ok() {
                if rename_atomic_file(&etag_tmp, &etag_path).is_err() {
                    let _ = fs::remove_file(&etag_tmp);
                }
            } else {
                let _ = fs::remove_file(&etag_tmp);
            }
        } else {
            let _ = fs::remove_file(&etag_path);
        }
    }

    pub(crate) fn clear_all(&self) {
        self.invalidation_epoch.fetch_add(1, Ordering::AcqRel);
        self.created_dirs.lock().clear();
        if let Ok(entries) = fs::read_dir(&self.root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    let _ = fs::remove_dir_all(&path);
                } else {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }

    pub(crate) fn remove(&self, base_url: &str, kind: &str, raw_path: &str) {
        self.invalidation_epoch.fetch_add(1, Ordering::AcqRel);
        let path = self.entry_path(base_url, kind, raw_path);
        let _ = fs::remove_file(path);
    }

    pub(crate) fn remove_server(&self, base_url: &str) {
        self.invalidation_epoch.fetch_add(1, Ordering::AcqRel);
        let dir = self.server_dir(base_url);
        self.created_dirs.lock().remove(&dir);
        let _ = fs::remove_dir_all(dir);
    }

    pub(crate) fn maybe_schedule_prune(
        self: &Arc<Self>,
        rt: &tokio::runtime::Handle,
        force_initial: bool,
    ) {
        let trigger = if force_initial {
            !self.initial_prune_scheduled.swap(true, Ordering::AcqRel)
        } else {
            self.written_since_prune.load(Ordering::Relaxed) >= self.prune_trigger_bytes()
        };
        if !trigger {
            return;
        }
        if self.pruning.swap(true, Ordering::AcqRel) {
            return;
        }
        let cache = Arc::clone(self);
        rt.spawn_blocking(move || {
            cache.prune_now();
        });
    }

    /// Sweep stale `.tmp` files and evict oldest `.bin` entries whenever total cache size
    /// exceeds `self.max_bytes` (pruning down to 80% of budget).
    pub(crate) fn prune_now(&self) {
        struct ResetGuard<'a>(&'a AtomicBool);
        impl Drop for ResetGuard<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let _guard = ResetGuard(&self.pruning);
        self.written_since_prune.store(0, Ordering::Relaxed);

        let Ok(root_entries) = fs::read_dir(&self.root) else {
            return;
        };
        let now = SystemTime::now();
        let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
        let mut subdirs: Vec<PathBuf> = Vec::new();
        let mut total_bytes: u64 = 0;

        fn scan_dir(
            dir: &Path,
            now: SystemTime,
            files: &mut Vec<(PathBuf, u64, SystemTime)>,
            total_bytes: &mut u64,
        ) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if !meta.is_file() {
                    continue;
                }
                let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
                let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                if name.ends_with(".tmp") {
                    if now.duration_since(mtime).unwrap_or_default() >= STALE_TMP_MAX_AGE {
                        let _ = fs::remove_file(&path);
                    }
                    continue;
                }
                if name.ends_with(".bin") {
                    let len = meta.len();
                    *total_bytes = total_bytes.saturating_add(len);
                    files.push((path, len, mtime));
                }
            }
        }

        for entry in root_entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                scan_dir(&path, now, &mut files, &mut total_bytes);
                subdirs.push(path);
            } else if path.is_file() {
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
                let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                if name.ends_with(".tmp") {
                    if now.duration_since(mtime).unwrap_or_default() >= STALE_TMP_MAX_AGE {
                        let _ = fs::remove_file(&path);
                    }
                } else if name.ends_with(".bin") {
                    let len = meta.len();
                    total_bytes = total_bytes.saturating_add(len);
                    files.push((path, len, mtime));
                }
            }
        }

        if total_bytes > self.max_bytes {
            let target_bytes = (self.max_bytes.saturating_mul(4)) / 5;
            files.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(&b.0)));
            for (path, len, _) in files {
                if total_bytes <= target_bytes {
                    break;
                }
                if fs::remove_file(&path).is_ok() {
                    total_bytes = total_bytes.saturating_sub(len);
                }
            }
            for dir in subdirs {
                // `remove_dir` only removes empty directories; ignore non-empty errors.
                if fs::remove_dir(&dir).is_ok() {
                    self.created_dirs.lock().remove(&dir);
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct FailedAsset {
    attempts: u32,
    retry_after: Instant,
    permanent: bool,
}

impl FailedAsset {
    /// Permanent failure (`HTTP 404/410` or non-image corrupt payload): never retried until
    /// explicitly invalidated, cleared, or reconnected.
    fn permanent(now: Instant) -> Self {
        Self {
            attempts: MAX_ASSET_RETRIES,
            retry_after: now,
            permanent: true,
        }
    }

    /// Transient network/proxy/timeout/429/5xx failure: exponential backoff capped at 30s
    /// (`1, 2, 4, 8, 16, 30, 30, ...`), honoring server `Retry-After` (up to 120s), and
    /// NEVER permanently blacklisting the sprite during a session so recovering networks
    /// self-heal automatically.
    fn transient(prev: Option<Self>, now: Instant, retry_after_secs: Option<u64>) -> Self {
        let attempts = prev.map_or(1, |p| p.attempts.saturating_add(1));
        let shift = attempts.saturating_sub(1).min(5);
        let backoff_ms = (BASE_RETRY_BACKOFF_MS << shift).min(MAX_RETRY_BACKOFF_MS);
        let server_ms = retry_after_secs.unwrap_or(0).saturating_mul(1_000);
        let delay_ms = backoff_ms.max(server_ms).min(MAX_RETRY_AFTER_MS);
        Self {
            attempts,
            retry_after: now + Duration::from_millis(delay_ms),
            permanent: false,
        }
    }

    fn can_retry(&self, now: Instant) -> bool {
        !self.permanent && now >= self.retry_after
    }
}

#[derive(Debug, Clone)]
struct FailedFont {
    failure: FailedAsset,
    job: FontFetchJob,
}

/// Decoded RGBA8 sprite sheet + parsed DMI metadata kept off-thread from GPU upload.
#[derive(Debug, Clone)]
pub struct DecodedSpriteSheet {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub meta: DmiMetadata,
}

/// Compact 1-bit alpha hit-test mask + DMI metadata retained after a decoded RGBA8 sprite sheet
/// (e.g. a 4800×4320 fullscreen HUD sheet = 79 MiB RGBA8 -> ~2.47 MiB mask) is evicted from CPU
/// RAM under budget pressure while remaining resident in the GPU Mega-Atlas.
#[derive(Debug, Clone)]
pub struct SpriteHitMask {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub meta: DmiMetadata,
    alpha_bits: Vec<u64>,
}

impl SpriteHitMask {
    pub fn from_sheet(sheet: &DecodedSpriteSheet) -> Self {
        let pixel_count = (sheet.width as usize).saturating_mul(sheet.height as usize);
        let avail_pixels = sheet.rgba.len() / 4;
        let n = pixel_count.min(avail_pixels);
        let words = n.div_ceil(64);
        let mut alpha_bits = vec![0u64; words];
        let mut i = 0usize;
        while i < n {
            let word_idx = i >> 6;
            let end = (i + 64).min(n);
            let mut word = 0u64;
            let mut bit = 0u32;
            while i < end {
                if sheet.rgba[i * 4 + 3] > 0 {
                    word |= 1u64 << bit;
                }
                bit += 1;
                i += 1;
            }
            alpha_bits[word_idx] = word;
        }
        Self {
            path: sheet.path.clone(),
            width: sheet.width,
            height: sheet.height,
            meta: sheet.meta.clone(),
            alpha_bits,
        }
    }

    #[inline]
    pub fn byte_len(&self) -> usize {
        self.alpha_bits
            .len()
            .saturating_mul(std::mem::size_of::<u64>())
    }

    #[inline]
    pub fn pixel_opaque(&self, x: u32, y: u32) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        let idx = (y as usize)
            .saturating_mul(self.width as usize)
            .saturating_add(x as usize);
        let word_idx = idx >> 6;
        let bit = idx & 63;
        self.alpha_bits
            .get(word_idx)
            .is_some_and(|w| (w & (1u64 << bit)) != 0)
    }
}

/// Sheet interface consumed by `hit_test` / `HitTestCache::hit_test` so hit-testing can sample
/// either a full decoded RGBA8 sheet or an eviction-retained 1-bit `SpriteHitMask`.
pub trait HitTestSpriteSheet {
    fn meta(&self) -> &DmiMetadata;
    fn sheet_width(&self) -> u32;
    fn sheet_height(&self) -> u32;
    fn sample_rgba(&self, x: u32, y: u32) -> Option<[u8; 4]>;
}

impl HitTestSpriteSheet for DecodedSpriteSheet {
    #[inline]
    fn meta(&self) -> &DmiMetadata {
        &self.meta
    }
    #[inline]
    fn sheet_width(&self) -> u32 {
        self.width
    }
    #[inline]
    fn sheet_height(&self) -> u32 {
        self.height
    }
    #[inline]
    fn sample_rgba(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        if idx + 3 < self.rgba.len() {
            Some([
                self.rgba[idx],
                self.rgba[idx + 1],
                self.rgba[idx + 2],
                self.rgba[idx + 3],
            ])
        } else {
            None
        }
    }
}

impl HitTestSpriteSheet for SpriteHitMask {
    #[inline]
    fn meta(&self) -> &DmiMetadata {
        &self.meta
    }
    #[inline]
    fn sheet_width(&self) -> u32 {
        self.width
    }
    #[inline]
    fn sheet_height(&self) -> u32 {
        self.height
    }
    #[inline]
    fn sample_rgba(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        Some(if self.pixel_opaque(x, y) {
            [255, 255, 255, 255]
        } else {
            [0, 0, 0, 0]
        })
    }
}

impl<T: HitTestSpriteSheet> HitTestSpriteSheet for Arc<T> {
    #[inline]
    fn meta(&self) -> &DmiMetadata {
        (**self).meta()
    }
    #[inline]
    fn sheet_width(&self) -> u32 {
        (**self).sheet_width()
    }
    #[inline]
    fn sheet_height(&self) -> u32 {
        (**self).sheet_height()
    }
    #[inline]
    fn sample_rgba(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        (**self).sample_rgba(x, y)
    }
}

/// Handle returned by `AssetManager::get_hit_sheet_or_request`.
#[derive(Debug, Clone)]
pub enum HitTestSheet {
    Full(Arc<DecodedSpriteSheet>),
    Mask(Arc<SpriteHitMask>),
}

impl HitTestSpriteSheet for HitTestSheet {
    #[inline]
    fn meta(&self) -> &DmiMetadata {
        match self {
            Self::Full(s) => s.meta(),
            Self::Mask(m) => m.meta(),
        }
    }
    #[inline]
    fn sheet_width(&self) -> u32 {
        match self {
            Self::Full(s) => s.sheet_width(),
            Self::Mask(m) => m.sheet_width(),
        }
    }
    #[inline]
    fn sheet_height(&self) -> u32 {
        match self {
            Self::Full(s) => s.sheet_height(),
            Self::Mask(m) => m.sheet_height(),
        }
    }
    #[inline]
    fn sample_rgba(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        match self {
            Self::Full(s) => s.sample_rgba(x, y),
            Self::Mask(m) => m.sample_rgba(x, y),
        }
    }
}

/// Game font resource discovered from `/skin` (`skin.fonts` + `@font-face` rules).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontFetchSpec {
    pub path: String,
    pub aliases: Vec<String>,
}

/// Downloaded binary font resource ready to register into `MaptextEngine`.
#[derive(Debug, Clone)]
pub struct LoadedFontResource {
    pub path: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
struct FontFetchJob {
    path: String,
    name: String,
    aliases: Vec<String>,
    cache_scope: Option<String>,
}

#[derive(Debug, Clone, Copy, Default)]
struct SheetCacheMeta {
    loaded_from_disk: bool,
    cached_ver: Option<u64>,
}

#[derive(Debug, Clone)]
struct SpriteFetchReq {
    path: String,
    bypass_disk: bool,
}

struct AssetCacheInner {
    attached_http_base: Option<String>,
    // Mark hits without taking a write lock. Eviction promotes recently read
    // entries under the writer lock, in the order established by the LRU.
    sheets: LruCache<String, (Arc<DecodedSpriteSheet>, SheetCacheMeta, AtomicBool)>,
    sheets_bytes: usize,
    tiny_sheets_bytes: usize,
    max_ram_bytes: usize,
    hit_masks: LruCache<String, (Arc<SpriteHitMask>, AtomicBool)>,
    hit_masks_bytes: usize,
    max_hit_mask_bytes: usize,
    cache_epoch: u64,
    in_flight: HashSet<String>,
    failed: HashMap<String, FailedAsset>,
    rsc_manifest: Option<Arc<RscManifest>>,
    invalidated_manifest_hashes: HashSet<u64>,
    refreshed_stale_paths: HashSet<String>,
    invalidation_seq: u64,
    full_invalidation_seq: u64,
    invalidation_log: VecDeque<(u64, String)>,
    fonts_loaded: HashSet<String>,
    fonts_cached_ver: HashMap<String, (bool, Option<u64>)>,
    fonts_in_flight: HashSet<String>,
    fonts_failed: HashMap<String, FailedFont>,
    ready_fonts: Vec<LoadedFontResource>,
}

impl AssetCacheInner {
    fn expected_ver_for(&self, raw_path: &str) -> Option<u64> {
        let manifest = self.rsc_manifest.as_ref()?;
        let ph = rsc_manifest_path_hash(raw_path);
        if self.invalidated_manifest_hashes.contains(&ph) {
            return None;
        }
        manifest.version_for_hash(ph)
    }

    fn record_full_invalidation(&mut self, invalidation_gen: &AtomicU64) {
        self.invalidation_seq = self.invalidation_seq.saturating_add(1);
        self.full_invalidation_seq = self.invalidation_seq;
        self.invalidation_log.clear();
        invalidation_gen.store(self.invalidation_seq, Ordering::Release);
    }

    fn record_path_invalidations<I, S>(&mut self, invalidation_gen: &AtomicU64, paths: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut added = false;
        for raw in paths {
            let path = raw.into();
            if path.is_empty() {
                continue;
            }
            self.invalidation_seq = self.invalidation_seq.saturating_add(1);
            self.invalidation_log
                .push_back((self.invalidation_seq, path));
            while self.invalidation_log.len() > MAX_INVALIDATION_LOG {
                self.invalidation_log.pop_front();
            }
            added = true;
        }
        if added {
            invalidation_gen.store(self.invalidation_seq, Ordering::Release);
        }
    }

    fn clear_sheets(&mut self) -> Vec<Arc<DecodedSpriteSheet>> {
        let mut removed = Vec::with_capacity(self.sheets.len());
        while let Some((_, (sheet, _, _))) = self.sheets.pop_lru() {
            removed.push(sheet);
        }
        self.sheets_bytes = 0;
        self.tiny_sheets_bytes = 0;
        self.hit_masks.clear();
        self.hit_masks_bytes = 0;
        self.cache_epoch = self.cache_epoch.wrapping_add(1);
        removed
    }

    fn pop_hit_mask(&mut self, key: &str) -> bool {
        if let Some((removed, _)) = self.hit_masks.pop(key) {
            self.hit_masks_bytes = self.hit_masks_bytes.saturating_sub(removed.byte_len());
            true
        } else {
            false
        }
    }

    fn put_hit_mask(&mut self, key: String, mask: Arc<SpriteHitMask>) {
        if self.sheets.contains(&key) || self.in_flight.contains(&key) {
            return;
        }
        let added = mask.byte_len();
        if added > self.max_hit_mask_bytes {
            return;
        }
        self.pop_hit_mask(&key);
        if self.hit_masks.len() == self.hit_masks.cap().get() {
            self.evict_cold_hit_mask();
        }
        self.hit_masks.put(key, (mask, AtomicBool::new(false)));
        self.hit_masks_bytes = self.hit_masks_bytes.saturating_add(added);
        self.evict_hit_masks_to_budget();
    }

    fn evict_cold_hit_mask(&mut self) -> bool {
        while let Some((key, (mask, mut touched))) = self.hit_masks.pop_lru() {
            if !*touched.get_mut() {
                self.hit_masks_bytes = self.hit_masks_bytes.saturating_sub(mask.byte_len());
                return true;
            }
            *touched.get_mut() = false;
            self.hit_masks.put(key, (mask, touched));
        }
        false
    }

    fn evict_hit_masks_to_budget(&mut self) {
        while self.hit_masks_bytes > self.max_hit_mask_bytes && self.hit_masks.len() > 1 {
            if !self.evict_cold_hit_mask() {
                break;
            }
        }
    }

    #[inline]
    fn is_tiny_sheet(sheet: &DecodedSpriteSheet) -> bool {
        sheet.rgba.len() <= TINY_SHEET_EXEMPT_MAX_BYTES
    }

    fn pop_sheet(&mut self, key: &str) -> Option<Arc<DecodedSpriteSheet>> {
        self.pop_hit_mask(key);
        if let Some((removed, _, _)) = self.sheets.pop(key) {
            let len = removed.rgba.len();
            self.sheets_bytes = self.sheets_bytes.saturating_sub(len);
            if Self::is_tiny_sheet(&removed) {
                self.tiny_sheets_bytes = self.tiny_sheets_bytes.saturating_sub(len);
            }
            Some(removed)
        } else {
            None
        }
    }

    #[cfg(test)]
    fn put_sheet(&mut self, key: String, sheet: Arc<DecodedSpriteSheet>, enforce_byte_budget: bool) {
        let mut evicted = Vec::new();
        self.put_sheet_deferred(
            key,
            sheet,
            SheetCacheMeta::default(),
            enforce_byte_budget,
            &mut evicted,
        );
    }

    fn put_sheet_deferred(
        &mut self,
        key: String,
        sheet: Arc<DecodedSpriteSheet>,
        meta: SheetCacheMeta,
        enforce_byte_budget: bool,
        evicted: &mut Vec<Arc<DecodedSpriteSheet>>,
    ) {
        let added = sheet.rgba.len();
        let added_tiny = Self::is_tiny_sheet(&sheet);
        if let Some(prev) = self.pop_sheet(&key) {
            evicted.push(prev);
        } else if self.sheets.len() == self.sheets.cap().get() {
            let protect_tiny = self.tiny_sheets_bytes
                <= TINY_SHEET_EXEMPT_BUDGET_BYTES.min(self.max_ram_bytes)
                && self.sheets_bytes > self.tiny_sheets_bytes;
            let cold = if protect_tiny {
                self.evict_cold_sheet(true)
                    .or_else(|| self.evict_cold_sheet(false))
            } else {
                self.evict_cold_sheet(false)
            };
            if let Some(cold) = cold {
                evicted.push(cold);
            }
        }
        self.sheets.put(key, (sheet, meta, AtomicBool::new(false)));
        self.sheets_bytes = self.sheets_bytes.saturating_add(added);
        if added_tiny {
            self.tiny_sheets_bytes = self.tiny_sheets_bytes.saturating_add(added);
        }
        if enforce_byte_budget {
            self.evict_to_ram_budget(evicted);
        }
    }

    fn evict_cold_sheet(&mut self, protect_tiny: bool) -> Option<Arc<DecodedSpriteSheet>> {
        let max_steps = self.sheets.len().saturating_mul(2);
        for _ in 0..max_steps {
            let Some((key, (sheet, meta, mut touched))) = self.sheets.pop_lru() else {
                return None;
            };
            let is_tiny = Self::is_tiny_sheet(&sheet);
            if protect_tiny && is_tiny {
                *touched.get_mut() = false;
                self.sheets.put(key, (sheet, meta, touched));
                continue;
            }
            if !*touched.get_mut() {
                let len = sheet.rgba.len();
                self.sheets_bytes = self.sheets_bytes.saturating_sub(len);
                if is_tiny {
                    self.tiny_sheets_bytes = self.tiny_sheets_bytes.saturating_sub(len);
                }
                return Some(sheet);
            }
            *touched.get_mut() = false;
            self.sheets.put(key, (sheet, meta, touched));
        }
        None
    }

    fn evict_to_ram_budget(&mut self, evicted: &mut Vec<Arc<DecodedSpriteSheet>>) {
        while self.sheets_bytes > self.max_ram_bytes && self.sheets.len() > 8 {
            let protect_tiny = self.tiny_sheets_bytes
                <= TINY_SHEET_EXEMPT_BUDGET_BYTES.min(self.max_ram_bytes)
                && self.sheets_bytes > self.tiny_sheets_bytes;
            if let Some(cold) = self.evict_cold_sheet(protect_tiny) {
                evicted.push(cold);
            } else {
                break;
            }
        }
    }
}

/// Build compact 1-bit `SpriteHitMask`s strictly outside `AssetCacheInner`'s write lock and
/// stash them back into `hit_masks` if no invalidation/reload occurred in the meantime.
fn stash_evicted_hit_masks(
    inner: &Arc<RwLock<AssetCacheInner>>,
    expected_epoch: u64,
    evicted: &[Arc<DecodedSpriteSheet>],
) {
    if evicted.is_empty() {
        return;
    }
    let masks: Vec<(String, Arc<SpriteHitMask>)> = evicted
        .iter()
        .filter(|s| !s.path.is_empty() && s.width > 0 && s.height > 0 && !s.rgba.is_empty())
        .map(|s| (s.path.clone(), Arc::new(SpriteHitMask::from_sheet(s))))
        .collect();
    if masks.is_empty() {
        return;
    }
    let mut guard = inner.write();
    if guard.cache_epoch != expected_epoch {
        return;
    }
    for (key, mask) in masks {
        guard.put_hit_mask(key, mask);
    }
}

/// Asynchronous background asset loader decoding DMI/PNG sprites and game font resources
/// (`.ttf`/`.otf`/`.ttc`/`.woff`/`.woff2`) off the main render thread.
///
/// Supports batching via DMRun's `/rsc-batch` endpoint with transparent fallback to
/// `/rsc/<path>` (and `/cache/<scope>/<path>` for `browse_rsc` fonts), persistent 512 MiB
/// on-disk caching, same-server reconnect RAM retention, bounded HTTP concurrency (max 4),
/// shared keep-alive HTTP pooling, LRU memory budgeting, exponential retry backoff, live
/// `ReloadAssets` invalidation, in-flight deduplication, and monotonic revision tracking.
enum DiskWriteMsg {
    Write {
        base_url: String,
        kind: &'static str,
        raw_path: String,
        is_cache_endpoint: bool,
        ver: Option<u64>,
        bytes: Vec<u8>,
        epoch: u64,
        rt: tokio::runtime::Handle,
    },
    #[cfg(test)]
    Flush(std::sync::mpsc::SyncSender<()>),
}

/// Bounded asynchronous disk-cache writer so HTTP batch decoding publishes textures to GPU
/// immediately without waiting for 32 NTFS `.tmp` + `rename` + Windows Defender scans.
struct DiskWriteQueue {
    disk: Arc<DiskCache>,
    tx: Mutex<Option<std::sync::mpsc::SyncSender<DiskWriteMsg>>>,
}

impl DiskWriteQueue {
    fn new(disk: Arc<DiskCache>) -> Self {
        Self {
            disk,
            tx: Mutex::new(None),
        }
    }

    fn sender(&self) -> Option<std::sync::mpsc::SyncSender<DiskWriteMsg>> {
        let mut guard = self.tx.lock();
        if let Some(tx) = guard.as_ref() {
            return Some(tx.clone());
        }
        let (tx, rx) = std::sync::mpsc::sync_channel::<DiskWriteMsg>(MAX_DISK_WRITE_QUEUE);
        let disk = Arc::clone(&self.disk);
        let spawned = std::thread::Builder::new()
            .name("dmrun-asset-disk-writer".into())
            .spawn(move || {
                while let Ok(msg) = rx.recv() {
                    match msg {
                        DiskWriteMsg::Write {
                            base_url,
                            kind,
                            raw_path,
                            is_cache_endpoint,
                            ver,
                            bytes,
                            epoch,
                            rt,
                        } => {
                            if disk.invalidation_epoch.load(Ordering::Acquire) != epoch {
                                continue;
                            }
                            if disk.put_with_version(
                                &base_url,
                                kind,
                                &raw_path,
                                is_cache_endpoint,
                                ver,
                                &bytes,
                            ) {
                                disk.maybe_schedule_prune(&rt, false);
                            }
                        }
                        #[cfg(test)]
                        DiskWriteMsg::Flush(done) => {
                            let _ = done.send(());
                        }
                    }
                }
            });
        if spawned.is_ok() {
            *guard = Some(tx.clone());
            Some(tx)
        } else {
            None
        }
    }

    fn enqueue_with_version(
        &self,
        base_url: String,
        kind: &'static str,
        raw_path: String,
        is_cache_endpoint: bool,
        ver: Option<u64>,
        bytes: Vec<u8>,
        rt: tokio::runtime::Handle,
    ) {
        if bytes.is_empty()
            || bytes.len() > MAX_SINGLE_DISK_CACHE_FILE_BYTES
            || !DiskCache::is_cacheable(is_cache_endpoint, &raw_path)
        {
            return;
        }
        let epoch = self.disk.invalidation_epoch.load(Ordering::Acquire);
        if let Some(tx) = self.sender() {
            let _ = tx.try_send(DiskWriteMsg::Write {
                base_url,
                kind,
                raw_path,
                is_cache_endpoint,
                ver,
                bytes,
                epoch,
                rt,
            });
        }
    }

    #[cfg(test)]
    fn flush(&self) {
        let maybe_tx = self.tx.lock().clone();
        if let Some(tx) = maybe_tx {
            let (done_tx, done_rx) = std::sync::mpsc::sync_channel(1);
            if tx.send(DiskWriteMsg::Flush(done_tx)).is_ok() {
                let _ = done_rx.recv_timeout(Duration::from_secs(5));
            }
        }
    }
}

struct DiskCacheSlot {
    cache: Arc<DiskCache>,
    writer: Arc<DiskWriteQueue>,
}

impl DiskCacheSlot {
    fn from_cache(cache: Arc<DiskCache>) -> Arc<Self> {
        let writer = Arc::new(DiskWriteQueue::new(Arc::clone(&cache)));
        Arc::new(Self { cache, writer })
    }
}

#[derive(Clone)]
pub struct AssetManager {
    inner: Arc<RwLock<AssetCacheInner>>,
    revision: Arc<AtomicU64>,
    invalidation_generation: Arc<AtomicU64>,
    has_ready_fonts: Arc<AtomicBool>,
    req_tx: Arc<Mutex<Option<mpsc::UnboundedSender<SpriteFetchReq>>>>,
    font_req_tx: Arc<Mutex<Option<mpsc::UnboundedSender<FontFetchJob>>>>,
    http: HttpClient,
    http_sem: Arc<Semaphore>,
    font_http_sem: Arc<Semaphore>,
    batch_state: Arc<RwLock<Arc<BatchAdaptiveState>>>,
    retry_notify: Arc<Notify>,
    retry_stop: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    disk_slot: Arc<RwLock<Option<Arc<DiskCacheSlot>>>>,
}

impl Default for AssetManager {
    fn default() -> Self {
        Self::new(512)
    }
}

impl AssetManager {
    pub fn new(capacity: usize) -> Self {
        let disk_cache =
            DiskCache::default_for_subdir("dmrun-assets", MAX_ASSET_DISK_CACHE_BYTES).map(Arc::new);
        Self::with_disk_cache_inner(capacity, disk_cache, HttpClient::new())
    }

    /// Construct an `AssetManager` backed by an explicit disk cache directory and byte budget
    /// (or `None` to disable disk caching).
    pub fn with_disk_cache_dir(
        capacity: usize,
        cache_dir: Option<PathBuf>,
        max_disk_bytes: u64,
    ) -> Self {
        let disk_cache = cache_dir.map(|dir| Arc::new(DiskCache::new(dir, max_disk_bytes)));
        Self::with_disk_cache_inner(capacity, disk_cache, HttpClient::new())
    }

    fn with_disk_cache_inner(
        capacity: usize,
        disk_cache: Option<Arc<DiskCache>>,
        http: HttpClient,
    ) -> Self {
        let cap = NonZeroUsize::new(capacity.max(16)).expect("non-zero cache capacity");
        let slot = disk_cache.map(DiskCacheSlot::from_cache);
        Self {
            inner: Arc::new(RwLock::new(AssetCacheInner {
                attached_http_base: None,
                sheets: LruCache::new(cap),
                sheets_bytes: 0,
                tiny_sheets_bytes: 0,
                max_ram_bytes: DEFAULT_ASSET_RAM_BYTES,
                hit_masks: LruCache::new(NonZeroUsize::new(2048).expect("non-zero hit mask cap")),
                hit_masks_bytes: 0,
                max_hit_mask_bytes: DEFAULT_HIT_MASK_RAM_BYTES,
                cache_epoch: 0,
                in_flight: HashSet::new(),
                failed: HashMap::new(),
                rsc_manifest: None,
                invalidated_manifest_hashes: HashSet::new(),
                refreshed_stale_paths: HashSet::new(),
                invalidation_seq: 0,
                full_invalidation_seq: 0,
                invalidation_log: VecDeque::new(),
                fonts_loaded: HashSet::new(),
                fonts_cached_ver: HashMap::new(),
                fonts_in_flight: HashSet::new(),
                fonts_failed: HashMap::new(),
                ready_fonts: Vec::new(),
            })),
            revision: Arc::new(AtomicU64::new(1)),
            invalidation_generation: Arc::new(AtomicU64::new(0)),
            has_ready_fonts: Arc::new(AtomicBool::new(false)),
            req_tx: Arc::new(Mutex::new(None)),
            font_req_tx: Arc::new(Mutex::new(None)),
            http,
            http_sem: Arc::new(Semaphore::new(MAX_CONCURRENT_ASSET_HTTP)),
            font_http_sem: Arc::new(Semaphore::new(MAX_CONCURRENT_FONT_HTTP)),
            batch_state: Arc::new(RwLock::new(Arc::new(BatchAdaptiveState::new()))),
            retry_notify: Arc::new(Notify::new()),
            retry_stop: Arc::new(Mutex::new(None)),
            disk_slot: Arc::new(RwLock::new(slot)),
        }
    }

    /// Hot-swap the persistent on-disk sprite & font cache directory (or disable it with `None`).
    /// Bumps the previous `DiskCache`'s invalidation epoch so any queued writes to the old
    /// directory are dropped cleanly without touching the old path.
    pub fn set_disk_cache_dir(&self, cache_dir: Option<PathBuf>, max_disk_bytes: u64) {
        let next = cache_dir.map(|dir| DiskCacheSlot::from_cache(Arc::new(DiskCache::new(dir, max_disk_bytes))));
        let prev = {
            let mut guard = self.disk_slot.write();
            std::mem::replace(&mut *guard, next)
        };
        if let Some(old) = prev {
            old.cache.bump_invalidation_epoch();
        }
    }

    /// Currently configured on-disk cache root directory, if enabled.
    pub fn disk_cache_dir(&self) -> Option<PathBuf> {
        self.disk_slot
            .read()
            .as_ref()
            .map(|slot| slot.cache.root().to_path_buf())
    }

    #[cfg(test)]
    pub(crate) fn flush_disk_writes(&self) {
        if let Some(slot) = self.disk_slot.read().clone() {
            slot.writer.flush();
        }
    }

    /// Bind this asset manager to a live server endpoint and spawn background loader workers.
    ///
    /// Retains decoded RAM sprites and loaded fonts when reconnecting to the **same**
    /// `endpoint.http_base`, clearing RAM caches only when switching to a different server URL.
    pub fn attach_endpoint(&self, rt: &tokio::runtime::Handle, endpoint: ServerEndpoint) {
        let mut cleared_sheets = Vec::new();
        {
            let mut guard = self.inner.write();
            let switching_server = guard
                .attached_http_base
                .as_deref()
                .is_some_and(|prev| prev != endpoint.http_base);
            if switching_server {
                cleared_sheets = guard.clear_sheets();
                guard.rsc_manifest = None;
                guard.fonts_loaded.clear();
                guard.fonts_cached_ver.clear();
                guard.ready_fonts.clear();
                self.has_ready_fonts.store(false, Ordering::Release);
                guard.record_full_invalidation(&self.invalidation_generation);
                self.revision.fetch_add(1, Ordering::Relaxed);
            }
            // Drop stale in-flight & failure backoff markers from previous channels so any
            // interrupted downloads retry cleanly on the newly spawned workers.
            guard.in_flight.clear();
            guard.failed.clear();
            guard.invalidated_manifest_hashes.clear();
            guard.refreshed_stale_paths.clear();
            guard.fonts_in_flight.clear();
            guard.fonts_failed.clear();
            guard.attached_http_base = Some(endpoint.http_base.clone());
        }
        drop(cleared_sheets);

        if let Some(slot) = self.disk_slot.read().clone() {
            slot.cache.maybe_schedule_prune(rt, true);
        }

        // Stop any previous retry wakeup task and reset adaptive batch state for the new connection.
        if let Some(prev_stop) = self.retry_stop.lock().take() {
            prev_stop.store(true, Ordering::Release);
            self.retry_notify.notify_waiters();
        }
        let batch_state = Arc::new(BatchAdaptiveState::new());
        *self.batch_state.write() = Arc::clone(&batch_state);

        let (tx, mut rx) = mpsc::unbounded_channel::<SpriteFetchReq>();
        let (http_miss_tx, mut http_miss_rx) = mpsc::unbounded_channel::<String>();
        let (font_tx, mut font_rx) = mpsc::unbounded_channel::<FontFetchJob>();
        let (font_http_tx, mut font_http_rx) = mpsc::unbounded_channel::<FontFetchJob>();
        *self.req_tx.lock() = Some(tx);
        *self.font_req_tx.lock() = Some(font_tx);

        // Stage 1 (Sprite Disk-Read Worker): resolves ALL local `DiskCache` hits immediately
        // without EVER awaiting `http_sem`, forwarding ONLY HTTP misses to Stage 2.
        let inner_disk_stage = Arc::clone(&self.inner);
        let revision_disk_stage = Arc::clone(&self.revision);
        let ep_disk_stage = endpoint.clone();
        let disk_slot_stage = Arc::clone(&self.disk_slot);
        rt.spawn(async move {
            while let Some(first) = rx.recv().await {
                let mut batch = vec![first];
                while batch.len() < MAX_SPRITE_BATCH_SIZE {
                    match rx.try_recv() {
                        Ok(p) => batch.push(p),
                        Err(_) => break,
                    }
                }

                let mut disk_candidates = Vec::with_capacity(batch.len());
                let mut forced_http = Vec::new();
                for req in batch {
                    if req.bypass_disk {
                        forced_http.push(req.path);
                    } else {
                        disk_candidates.push(req.path);
                    }
                }

                let current_slot = disk_slot_stage.read().clone();
                let mut missed = if let (Some(slot), false) =
                    (current_slot.as_ref(), disk_candidates.is_empty())
                {
                    let dc = Arc::clone(&slot.cache);
                    let ep_disk = ep_disk_stage.clone();
                    let inner_disk = Arc::clone(&inner_disk_stage);
                    let rev_disk = Arc::clone(&revision_disk_stage);
                    let guard = InFlightGuard::new(Arc::clone(&inner_disk_stage), disk_candidates, false);
                    match tokio::task::spawn_blocking(move || {
                        load_batch_from_disk_blocking(&dc, &ep_disk, guard, &inner_disk, &rev_disk)
                    })
                    .await
                    {
                        Ok(rem) => rem,
                        Err(_) => Vec::new(),
                    }
                } else {
                    disk_candidates
                };
                missed.extend(forced_http);

                if !missed.is_empty() {
                    let mut failed_to_hand_off = Vec::new();
                    for path in missed {
                        if let Err(mpsc::error::SendError(unsent)) = http_miss_tx.send(path) {
                            failed_to_hand_off.push(unsent);
                        }
                    }
                    if !failed_to_hand_off.is_empty() {
                        let mut guard = inner_disk_stage.write();
                        for p in failed_to_hand_off {
                            guard.in_flight.remove(&p);
                        }
                        break;
                    }
                }
            }
        });

        // Stage 2 (Sprite HTTP Dispatch Worker): bounds concurrent sprite HTTP batches with
        // dedicated `http_sem` (4 permits), enforces `/rsc-batch` eligibility, query byte cap,
        // and adaptive batch size.
        let inner_http_stage = Arc::clone(&self.inner);
        let revision_http_stage = Arc::clone(&self.revision);
        let http_sprites = self.http.clone();
        let ep_sprites = endpoint.clone();
        let sem_sprites = Arc::clone(&self.http_sem);
        let disk_slot_http = Arc::clone(&self.disk_slot);
        let batch_state_sprites = Arc::clone(&batch_state);
        let retry_notify_sprites = Arc::clone(&self.retry_notify);
        let rt_sprites = rt.clone();
        rt.spawn(async move {
            let mut queues = PendingHttpQueues::new(Arc::clone(&inner_http_stage));
            loop {
                if queues.is_empty() {
                    let Some(first) = http_miss_rx.recv().await else {
                        break;
                    };
                    queues.push(first);
                }

                // Wait for an HTTP concurrency permit before slicing so burst misses that arrive
                // while all 4 permits are busy coalesce cleanly under the current adaptive cap.
                let Ok(permit) = Arc::clone(&sem_sprites).acquire_owned().await else {
                    break;
                };

                // Drain up to 256 ready misses into the batchable/single queues.
                for _ in 0..256 {
                    match http_miss_rx.try_recv() {
                        Ok(p) => queues.push(p),
                        Err(_) => break,
                    }
                }

                let max_batch = batch_state_sprites.effective_batch_size();
                let batch_unsupported = batch_state_sprites.is_batch_unsupported();
                let Some((dispatch_paths, use_batch)) = pop_next_http_dispatch(
                    &mut queues.batchable,
                    &mut queues.singles,
                    max_batch,
                    batch_unsupported,
                ) else {
                    drop(permit);
                    continue;
                };

                let http_cl = http_sprites.clone();
                let ep_cl = ep_sprites.clone();
                let inner_cl = Arc::clone(&inner_http_stage);
                let rev_cl = Arc::clone(&revision_http_stage);
                let dw_cl = disk_slot_http
                    .read()
                    .as_ref()
                    .map(|s| Arc::clone(&s.writer));
                let rt_cl = rt_sprites.clone();
                let batch_state_cl = Arc::clone(&batch_state_sprites);
                let retry_notify_cl = Arc::clone(&retry_notify_sprites);
                let in_flight_guard =
                    InFlightGuard::new(Arc::clone(&inner_http_stage), dispatch_paths, false);

                tokio::task::spawn_blocking(move || {
                    load_batch_http_blocking(
                        &http_cl,
                        &ep_cl,
                        in_flight_guard,
                        use_batch,
                        &inner_cl,
                        &rev_cl,
                        permit,
                        dw_cl.as_deref(),
                        &rt_cl,
                        &batch_state_cl,
                        &retry_notify_cl,
                    );
                });
            }
        });

        // Stage 1 (Font Disk-Read Worker): resolves cached fonts immediately without awaiting HTTP.
        let inner_font_disk = Arc::clone(&self.inner);
        let revision_font_disk = Arc::clone(&self.revision);
        let ready_fonts_disk = Arc::clone(&self.has_ready_fonts);
        let ep_font_disk = endpoint.clone();
        let disk_slot_font_disk = Arc::clone(&self.disk_slot);
        rt.spawn(async move {
            while let Some(job) = font_rx.recv().await {
                let font_slot = disk_slot_font_disk.read().clone();
                if let Some(slot) = font_slot {
                    let dc = Arc::clone(&slot.cache);
                    let ep_disk = ep_font_disk.clone();
                    let inner_disk = Arc::clone(&inner_font_disk);
                    let rev_disk = Arc::clone(&revision_font_disk);
                    let flag_disk = Arc::clone(&ready_fonts_disk);
                    let job_disk = job.clone();
                    let mut guard = InFlightGuard::new(
                        Arc::clone(&inner_font_disk),
                        vec![job.path.clone()],
                        true,
                    );
                    let disk_hit = tokio::task::spawn_blocking(move || {
                        let hit = try_load_font_from_disk_blocking(
                            &dc,
                            &ep_disk,
                            job_disk,
                            &inner_disk,
                            &rev_disk,
                            &flag_disk,
                        );
                        if !hit {
                            // Keep in `fonts_in_flight` while handing off to Stage 2 HTTP worker.
                            let _ = guard.disarm();
                        }
                        hit
                    })
                    .await;
                    match disk_hit {
                        Ok(true) => continue,
                        Ok(false) => {}
                        Err(_) => continue,
                    }
                }

                let path_for_cleanup = job.path.clone();
                if font_http_tx.send(job).is_err() {
                    inner_font_disk
                        .write()
                        .fonts_in_flight
                        .remove(&path_for_cleanup);
                    break;
                }
            }
        });

        // Stage 2 (Font HTTP Dispatch Worker): uses dedicated `font_http_sem` (2 permits) so
        // large `.ttf` downloads can never starve sprite HTTP permits.
        let inner_fonts = Arc::clone(&self.inner);
        let revision_fonts = Arc::clone(&self.revision);
        let ready_fonts_flag = Arc::clone(&self.has_ready_fonts);
        let http_fonts = self.http.clone();
        let sem_fonts = Arc::clone(&self.font_http_sem);
        let disk_slot_fonts = Arc::clone(&self.disk_slot);
        let batch_state_fonts = Arc::clone(&batch_state);
        let retry_notify_fonts = Arc::clone(&self.retry_notify);
        let rt_fonts = rt.clone();
        rt.spawn(async move {
            while let Some(job) = font_http_rx.recv().await {
                let in_flight_guard =
                    InFlightGuard::new(Arc::clone(&inner_fonts), vec![job.path.clone()], true);
                let Ok(permit) = Arc::clone(&sem_fonts).acquire_owned().await else {
                    break;
                };
                let http_cl = http_fonts.clone();
                let ep_cl = endpoint.clone();
                let inner_cl = Arc::clone(&inner_fonts);
                let rev_cl = Arc::clone(&revision_fonts);
                let flag_cl = Arc::clone(&ready_fonts_flag);
                let dw_cl = disk_slot_fonts
                    .read()
                    .as_ref()
                    .map(|s| Arc::clone(&s.writer));
                let rt_cl = rt_fonts.clone();
                let batch_state_cl = Arc::clone(&batch_state_fonts);
                let retry_notify_cl = Arc::clone(&retry_notify_fonts);
                tokio::task::spawn_blocking(move || {
                    load_font_http_blocking(
                        &http_cl,
                        &ep_cl,
                        job,
                        in_flight_guard,
                        &inner_cl,
                        &rev_cl,
                        &flag_cl,
                        permit,
                        dw_cl.as_deref(),
                        &rt_cl,
                        &batch_state_cl,
                        &retry_notify_cl,
                    );
                });
            }
        });

        // Lightweight Retry Wakeup Task: sleeps at 0% CPU until `next_retry_at()` and
        // re-enqueues due transient failures automatically even when the player stands still.
        let stop_flag = Arc::new(AtomicBool::new(false));
        *self.retry_stop.lock() = Some(Arc::clone(&stop_flag));
        let inner_retry = Arc::clone(&self.inner);
        let req_tx_retry = Arc::clone(&self.req_tx);
        let font_tx_retry = Arc::clone(&self.font_req_tx);
        let retry_notify = Arc::clone(&self.retry_notify);
        rt.spawn(async move {
            loop {
                if stop_flag.load(Ordering::Acquire) {
                    break;
                }
                let next = next_retry_at_inner(&inner_retry);
                match next {
                    None => {
                        retry_notify.notified().await;
                    }
                    Some(deadline) => {
                        let now = Instant::now();
                        if deadline <= now {
                            let enqueued = enqueue_due_retries_inner(
                                &inner_retry,
                                &req_tx_retry,
                                &font_tx_retry,
                                now,
                            );
                            if enqueued == 0 {
                                retry_notify.notified().await;
                            }
                        } else {
                            let sleep_dur = deadline.saturating_duration_since(now);
                            tokio::select! {
                                _ = tokio::time::sleep(sleep_dur) => {}
                                _ = retry_notify.notified() => {}
                            }
                        }
                    }
                }
            }
        });
    }

    pub fn detach(&self) {
        *self.req_tx.lock() = None;
        *self.font_req_tx.lock() = None;
        if let Some(prev_stop) = self.retry_stop.lock().take() {
            prev_stop.store(true, Ordering::Release);
            self.retry_notify.notify_waiters();
        }
        let mut guard = self.inner.write();
        guard.in_flight.clear();
        guard.fonts_in_flight.clear();
    }

    pub fn clear(&self) {
        let cleared_sheets = {
            let mut guard = self.inner.write();
            let cleared = guard.clear_sheets();
            guard.in_flight.clear();
            guard.failed.clear();
            guard.fonts_loaded.clear();
            guard.fonts_cached_ver.clear();
            guard.fonts_in_flight.clear();
            guard.fonts_failed.clear();
            guard.ready_fonts.clear();
            guard.refreshed_stale_paths.clear();
            self.has_ready_fonts.store(false, Ordering::Release);
            guard.record_full_invalidation(&self.invalidation_generation);
            self.revision.fetch_add(1, Ordering::Relaxed);
            cleared
        };
        drop(cleared_sheets);
    }

    /// Invalidate all cached and failed assets (for full `ReloadAssets` with empty path list).
    pub fn invalidate_all(&self) {
        let base = {
            let mut guard = self.inner.write();
            guard.rsc_manifest = None;
            guard.invalidated_manifest_hashes.clear();
            guard.attached_http_base.clone()
        };
        self.clear();
        if let (Some(slot), Some(base)) = (self.disk_slot.read().clone(), base) {
            slot.cache.remove_server(&base);
        }
    }

    /// Clear all in-memory and persistent on-disk sprite/font caches across all servers
    /// (invoked by the user's "Clear local resource cache" action).
    pub fn clear_all_caches(&self) {
        {
            let mut guard = self.inner.write();
            guard.rsc_manifest = None;
            guard.invalidated_manifest_hashes.clear();
        }
        self.clear();
        if let Some(slot) = self.disk_slot.read().clone() {
            slot.cache.clear_all();
        }
    }

    /// Invalidate specific asset paths (for `ServerPacket::ReloadAssets { paths, .. }`).
    /// When `paths` is empty, invalidates every cached asset.
    pub fn invalidate_paths(&self, paths: &[String]) {
        if paths.is_empty() {
            self.invalidate_all();
            return;
        }
        let mut dropped_sheets = Vec::new();
        let base = {
            let mut guard = self.inner.write();
            let mut invalidated_sprite_paths = Vec::with_capacity(paths.len());
            for raw in paths {
                let norm = raw.replace('\\', "/");
                guard
                    .invalidated_manifest_hashes
                    .insert(rsc_manifest_path_hash(raw));
                guard.refreshed_stale_paths.remove(raw);
                guard.refreshed_stale_paths.remove(&norm);
                if let Some(s) = guard.pop_sheet(raw) {
                    dropped_sheets.push(s);
                } else {
                    guard.pop_hit_mask(raw);
                }
                if let Some(s) = guard.pop_sheet(&norm) {
                    dropped_sheets.push(s);
                } else {
                    guard.pop_hit_mask(&norm);
                }
                guard.in_flight.remove(raw);
                guard.in_flight.remove(&norm);
                guard.failed.remove(raw);
                guard.failed.remove(&norm);
                guard.fonts_loaded.remove(raw);
                guard.fonts_loaded.remove(&norm);
                guard.fonts_cached_ver.remove(raw);
                guard.fonts_cached_ver.remove(&norm);
                guard.fonts_in_flight.remove(raw);
                guard.fonts_in_flight.remove(&norm);
                guard.fonts_failed.remove(raw);
                guard.fonts_failed.remove(&norm);
                if !raw.is_empty() {
                    invalidated_sprite_paths.push(raw.clone());
                }
                if norm != *raw && !norm.is_empty() {
                    invalidated_sprite_paths.push(norm);
                }
            }
            if !invalidated_sprite_paths.is_empty() {
                guard.cache_epoch = guard.cache_epoch.wrapping_add(1);
                guard.record_path_invalidations(
                    &self.invalidation_generation,
                    invalidated_sprite_paths,
                );
                self.revision.fetch_add(1, Ordering::Relaxed);
            }
            guard.attached_http_base.clone()
        };
        drop(dropped_sheets);
        if let (Some(slot), Some(base)) = (self.disk_slot.read().clone(), base) {
            for raw in paths {
                slot.cache.remove(&base, "rsc", raw);
                slot.cache.remove(&base, "font_rsc", raw);
                slot.cache.remove(&base, "font_cache", raw);
            }
        }
    }

    /// Monotonic counter incremented whenever previously loaded sheets are evicted or
    /// invalidated (as opposed to newly streamed sheets), signaling `WgpuCompositor` to
    /// rebuild its `resolved_sheets` / `baked_cell_cache` / `Mega-Atlas` entries.
    pub fn invalidation_generation(&self) -> u64 {
        self.invalidation_generation.load(Ordering::Acquire)
    }

    /// Consume all asset invalidations since `cursor`, returning `Paths(...)` for targeted
    /// per-path reloads/refreshes and `Full` only on full cache clears or server switches.
    pub fn take_invalidation_delta(&self, cursor: &mut u64) -> AssetInvalidationDelta {
        let latest_atomic = self.invalidation_generation.load(Ordering::Acquire);
        if latest_atomic == *cursor {
            return AssetInvalidationDelta::None;
        }
        let guard = self.inner.read();
        let latest = guard.invalidation_seq;
        if latest == *cursor {
            return AssetInvalidationDelta::None;
        }
        let prev = *cursor;
        *cursor = latest;
        if guard.full_invalidation_seq > prev {
            return AssetInvalidationDelta::Full;
        }
        let Some(&(first_seq, _)) = guard.invalidation_log.front() else {
            return AssetInvalidationDelta::Full;
        };
        if first_seq > prev.saturating_add(1) {
            return AssetInvalidationDelta::Full;
        }
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for (seq, path) in &guard.invalidation_log {
            if *seq > prev && seen.insert(path.as_str()) {
                out.push(path.clone());
            }
        }
        if out.is_empty() {
            AssetInvalidationDelta::None
        } else {
            AssetInvalidationDelta::Paths(out)
        }
    }

    /// Apply a freshly validated `/rsc-manifest` for `base_url`.
    ///
    /// Evicts any already-loaded RAM sprite sheets (and cached disk entries) whose cached
    /// version does not match the server's manifest, and immediately re-enqueues them for
    /// HTTP-only fetch so stale sprites loaded before the manifest arrived self-correct.
    pub fn apply_rsc_manifest(&self, base_url: &str, manifest: Arc<RscManifest>) -> usize {
        let mut dropped_sheets = Vec::new();
        let mut stale_paths: Vec<String> = Vec::new();
        let mut stale_fonts: Vec<String> = Vec::new();

        {
            let mut guard = self.inner.write();
            if guard.attached_http_base.as_deref() != Some(base_url) {
                return 0;
            }
            guard.rsc_manifest = Some(Arc::clone(&manifest));
            guard.invalidated_manifest_hashes.clear();

            for (path, (_, meta, _)) in guard.sheets.iter_mut() {
                let Some(expected) = manifest.version_for(path) else {
                    continue;
                };
                if meta.cached_ver == Some(expected) {
                    continue;
                }
                if !meta.loaded_from_disk && meta.cached_ver.is_none() {
                    // Freshly fetched over HTTP during this session before the manifest arrived.
                    meta.cached_ver = Some(expected);
                } else {
                    stale_paths.push(path.clone());
                }
            }

            for path in &stale_paths {
                if let Some(sheet) = guard.pop_sheet(path) {
                    dropped_sheets.push(sheet);
                }
                guard.failed.remove(path);
                guard.refreshed_stale_paths.remove(path);
            }

            for (font_path, (from_disk, cached_ver)) in &mut guard.fonts_cached_ver {
                let Some(expected) = manifest.version_for(font_path) else {
                    continue;
                };
                if *cached_ver == Some(expected) {
                    continue;
                }
                if !*from_disk && cached_ver.is_none() {
                    *cached_ver = Some(expected);
                } else {
                    stale_fonts.push(font_path.clone());
                }
            }
            for font_path in &stale_fonts {
                guard.fonts_loaded.remove(font_path);
                guard.fonts_cached_ver.remove(font_path);
                guard.fonts_failed.remove(font_path);
            }

            if !stale_paths.is_empty() || !stale_fonts.is_empty() {
                guard.cache_epoch = guard.cache_epoch.wrapping_add(1);
                if !stale_paths.is_empty() {
                    guard.record_path_invalidations(
                        &self.invalidation_generation,
                        stale_paths.iter().cloned(),
                    );
                }
                self.revision.fetch_add(1, Ordering::Relaxed);
            }
        }

        drop(dropped_sheets);
        if let Some(slot) = self.disk_slot.read().clone() {
            for path in &stale_paths {
                slot.cache.remove(base_url, "rsc", path);
            }
            for font_path in &stale_fonts {
                slot.cache.remove(base_url, "font_rsc", font_path);
            }
        }
        if !stale_paths.is_empty() {
            if let Some(tx) = self.req_tx.lock().clone() {
                let mut to_send = Vec::with_capacity(stale_paths.len());
                {
                    let mut guard = self.inner.write();
                    for path in &stale_paths {
                        if guard.in_flight.insert(path.clone()) {
                            to_send.push(path.clone());
                        }
                    }
                }
                let mut failed_send = Vec::new();
                for path in to_send {
                    if tx
                        .send(SpriteFetchReq {
                            path: path.clone(),
                            bypass_disk: true,
                        })
                        .is_err()
                    {
                        failed_send.push(path);
                    }
                }
                if !failed_send.is_empty() {
                    let mut guard = self.inner.write();
                    for path in failed_send {
                        guard.in_flight.remove(&path);
                    }
                }
            }
        }
        stale_paths.len()
    }

    /// Fallback self-heal when a renderer encounters a non-empty `icon_state` missing from a
    /// DMI that was served directly from persistent local `DiskCache` (even when connected to
    /// an older server that does not expose `/rsc-manifest`).
    ///
    /// Evicts the stale cached sheet at most once per path per session and re-fetches it
    /// directly over HTTP. Returns `true` if a refresh was triggered.
    pub fn maybe_refresh_missing_state(&self, path: &str, state: &str) -> bool {
        if path.is_empty() || state.is_empty() {
            return false;
        }
        {
            let guard = self.inner.read();
            let Some((sheet, meta, _)) = guard.sheets.peek(path) else {
                return false;
            };
            let manifest_verified =
                meta.cached_ver.is_some() && guard.expected_ver_for(path) == meta.cached_ver;
            if !meta.loaded_from_disk
                || manifest_verified
                || sheet.meta.states.is_empty()
                || guard.refreshed_stale_paths.contains(path)
            {
                return false;
            }
        }

        let tx = self.req_tx.lock().clone();
        let (dropped, base, enqueued_in_flight) = {
            let mut guard = self.inner.write();
            let should_refresh = guard.sheets.peek(path).is_some_and(|(sheet, meta, _)| {
                let manifest_verified =
                    meta.cached_ver.is_some() && guard.expected_ver_for(path) == meta.cached_ver;
                meta.loaded_from_disk
                    && !manifest_verified
                    && !sheet.meta.states.is_empty()
                    && !guard.refreshed_stale_paths.contains(path)
            });
            if !should_refresh {
                return false;
            }
            guard.refreshed_stale_paths.insert(path.to_string());
            let dropped = guard.pop_sheet(path);
            guard.failed.remove(path);
            let enqueued = if tx.is_some() {
                guard.in_flight.insert(path.to_string())
            } else {
                false
            };
            guard.cache_epoch = guard.cache_epoch.wrapping_add(1);
            guard.record_path_invalidations(&self.invalidation_generation, [path.to_string()]);
            self.revision.fetch_add(1, Ordering::Relaxed);
            (dropped, guard.attached_http_base.clone(), enqueued)
        };
        drop(dropped);
        if let (Some(slot), Some(base)) = (self.disk_slot.read().clone(), base) {
            slot.cache.remove(&base, "rsc", path);
        }
        if enqueued_in_flight {
            if let Some(tx) = tx {
                if tx
                    .send(SpriteFetchReq {
                        path: path.to_string(),
                        bypass_disk: true,
                    })
                    .is_err()
                {
                    self.inner.write().in_flight.remove(path);
                }
            }
        }
        true
    }

    /// Fetch (or revalidate via `If-None-Match`) `/rsc-manifest` for `endpoint`, persisting
    /// updated manifests locally and returning the active `RscManifest` when supported.
    pub fn fetch_or_revalidate_manifest(
        &self,
        endpoint: &ServerEndpoint,
        bypass_etag: bool,
    ) -> Option<Arc<RscManifest>> {
        let slot = self.disk_slot.read().clone();
        let cached = if bypass_etag {
            None
        } else {
            slot.as_ref()
                .and_then(|s| s.cache.load_manifest(&endpoint.http_base))
        };
        let cached_etag = cached.as_ref().and_then(|(_, etag)| etag.as_deref());
        match self.http.fetch_rsc_manifest(endpoint, cached_etag) {
            Ok(RscManifestFetch::NotModified) => cached
                .and_then(|(bytes, _)| RscManifest::parse(&bytes))
                .map(Arc::new),
            Ok(RscManifestFetch::Updated { bytes, etag }) => {
                let parsed = RscManifest::parse(&bytes)?;
                if let Some(s) = self.disk_slot.read().clone() {
                    s.cache
                        .save_manifest(&endpoint.http_base, &bytes, etag.as_deref());
                }
                Some(Arc::new(parsed))
            }
            Ok(RscManifestFetch::Unsupported) | Err(_) => None,
        }
    }

    /// Configure the decoded-RGBA sprite sheet RAM budget in bytes (immediately trimming LRU
    /// entries if current residency exceeds the new cap, while preserving compact 1-bit hit masks).
    pub fn set_ram_budget_bytes(&self, max_bytes: usize) {
        let mut evicted = Vec::new();
        let epoch = {
            let mut guard = self.inner.write();
            guard.max_ram_bytes = max_bytes.max(4 * 1024 * 1024);
            guard.max_hit_mask_bytes = if guard.max_ram_bytes <= LOW_VRAM_ASSET_RAM_BYTES {
                LOW_VRAM_HIT_MASK_RAM_BYTES
            } else {
                DEFAULT_HIT_MASK_RAM_BYTES
            };
            guard.evict_hit_masks_to_budget();
            guard.evict_to_ram_budget(&mut evicted);
            guard.cache_epoch
        };
        stash_evicted_hit_masks(&self.inner, epoch, &evicted);
        drop(evicted);
    }

    /// Active decoded-RGBA sprite sheet RAM budget in bytes.
    pub fn ram_budget_bytes(&self) -> usize {
        self.inner.read().max_ram_bytes
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }

    /// Mark a resident CPU-RAM sprite sheet as recently used without cloning its `Arc` or
    /// enqueuing any fetch if absent (zero allocation, read-lock only).
    #[inline]
    pub fn touch_path(&self, path: &str) {
        if path.is_empty() {
            return;
        }
        let guard = self.inner.read();
        if let Some((_, _, touched)) = guard.sheets.peek(path) {
            touched.store(true, Ordering::Relaxed);
        }
    }

    /// Mark a batch of resident CPU-RAM sprite sheets as recently used under a single read lock
    /// without cloning or triggering fetches (zero allocation).
    pub fn touch_paths<'a>(&self, paths: impl IntoIterator<Item = &'a str>) {
        let guard = self.inner.read();
        for path in paths {
            if path.is_empty() {
                continue;
            }
            if let Some((_, _, touched)) = guard.sheets.peek(path) {
                touched.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Look up a sprite sheet or compact 1-bit hit-test mask for pointer hit-testing.
    ///
    /// Returns `HitTestSheet::Full` when the RGBA8 sheet is resident in CPU RAM, falls back to
    /// `HitTestSheet::Mask` when the RGBA8 buffer was evicted under RAM pressure (avoiding 79 MiB
    /// disk-reload thrashing and click-through on fullscreen HUD sheets), and only triggers an
    /// asynchronous fetch when neither representation is cached.
    pub fn get_hit_sheet_or_request(&self, path: &str) -> Option<HitTestSheet> {
        if path.is_empty() {
            return None;
        }
        {
            let guard = self.inner.read();
            if let Some((sheet, _, touched)) = guard.sheets.peek(path) {
                touched.store(true, Ordering::Relaxed);
                return Some(HitTestSheet::Full(Arc::clone(sheet)));
            }
            if let Some((mask, touched)) = guard.hit_masks.peek(path) {
                touched.store(true, Ordering::Relaxed);
                return Some(HitTestSheet::Mask(Arc::clone(mask)));
            }
            if guard.in_flight.contains(path) {
                return None;
            }
        }
        self.get_or_request(path).map(HitTestSheet::Full)
    }

    /// Look up a decoded sprite sheet immediately; if absent, enqueue an async fetch
    /// (with exponential backoff retries after transient network errors) without blocking.
    pub fn get_or_request(&self, path: &str) -> Option<Arc<DecodedSpriteSheet>> {
        if path.is_empty() {
            return None;
        }
        {
            let guard = self.inner.read();
            if let Some((sheet, _, touched)) = guard.sheets.peek(path) {
                touched.store(true, Ordering::Relaxed);
                return Some(Arc::clone(sheet));
            }
            if guard.in_flight.contains(path) {
                return None;
            }
        }
        let tx = self.req_tx.lock().clone();
        // Recheck after upgrading to exclusive access; another requester may have won.
        let mut guard = self.inner.write();
        if let Some((sheet, _, _)) = guard.sheets.get(path) {
            return Some(Arc::clone(sheet));
        }
        if guard.in_flight.contains(path) {
            return None;
        }
        let now = Instant::now();
        if let Some(fail) = guard.failed.get(path) {
            if !fail.can_retry(now) {
                return None;
            }
        }
        let Some(tx) = tx else {
            return None;
        };
        guard.in_flight.insert(path.to_string());
        drop(guard);
        if tx
            .send(SpriteFetchReq {
                path: path.to_string(),
                bypass_disk: false,
            })
            .is_err()
        {
            self.inner.write().in_flight.remove(path);
        }
        None
    }

    /// Enqueue an asynchronous download of a game font resource (`.ttf`/`.otf`/`.ttc`/`.woff`).
    /// Deduplicates already-loaded and in-flight font paths. When `cache_scope` is provided,
    /// checks `/cache/<scope>/<path>` first and falls back to `/rsc/<path>`.
    pub fn request_font(
        &self,
        path: impl Into<String>,
        name: Option<String>,
        aliases: Vec<String>,
        cache_scope: Option<String>,
    ) {
        let raw = path.into();
        let norm = raw
            .trim()
            .replace('\\', "/")
            .trim_start_matches('/')
            .to_string();
        if norm.is_empty() {
            return;
        }
        let tx = {
            let guard = self.font_req_tx.lock();
            guard.clone()
        };
        let Some(tx) = tx else {
            return;
        };

        let mut guard = self.inner.write();
        if guard.fonts_loaded.contains(&norm) || guard.fonts_in_flight.contains(&norm) {
            return;
        }
        let now = Instant::now();
        if let Some(fail) = guard.fonts_failed.get(&norm) {
            if !fail.failure.can_retry(now) {
                return;
            }
        }
        guard.fonts_in_flight.insert(norm.clone());
        drop(guard);
        let display_name = name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| norm.clone());
        if tx
            .send(FontFetchJob {
                path: norm.clone(),
                name: display_name,
                aliases,
                cache_scope,
            })
            .is_err()
        {
            self.inner.write().fonts_in_flight.remove(&norm);
        }
    }

    /// Extract and asynchronously fetch every declared game font from a `/skin` JSON payload
    /// (`skin["fonts"]` plus `@font-face` rules inside `.dmf` MAP `style`).
    pub fn request_skin_fonts(&self, skin: &Value) {
        for spec in extract_skin_font_specs(skin) {
            self.request_font(spec.path, None, spec.aliases, None);
        }
    }

    /// Drain all newly downloaded font resources so the render thread can register them into
    /// `WgpuCompositor` / `MaptextEngine`.
    ///
    /// Lock-free fast path on 99.99% of frames via `has_ready_fonts` atomic check.
    pub fn take_loaded_fonts(&self) -> Vec<LoadedFontResource> {
        if !self.has_ready_fonts.load(Ordering::Acquire) {
            return Vec::new();
        }
        let mut guard = self.inner.write();
        let fonts = std::mem::take(&mut guard.ready_fonts);
        self.has_ready_fonts.store(false, Ordering::Release);
        fonts
    }

    /// Directly queue a pre-loaded font resource (for embedded fixtures or unit tests).
    pub fn insert_loaded_font(&self, font: LoadedFontResource) {
        let mut guard = self.inner.write();
        guard.fonts_in_flight.remove(&font.path);
        guard.fonts_failed.remove(&font.path);
        guard.fonts_loaded.insert(font.path.clone());
        guard.ready_fonts.push(font);
        self.has_ready_fonts.store(true, Ordering::Release);
        self.revision.fetch_add(1, Ordering::Relaxed);
    }

    /// Directly insert a pre-decoded sheet (for embedded icons or unit tests).
    pub fn insert_sheet(&self, sheet: DecodedSpriteSheet) {
        let mut evicted = Vec::new();
        let epoch = {
            let mut guard = self.inner.write();
            guard.in_flight.remove(&sheet.path);
            guard.failed.remove(&sheet.path);
            guard.put_sheet_deferred(
                sheet.path.clone(),
                Arc::new(sheet),
                SheetCacheMeta::default(),
                false,
                &mut evicted,
            );
            self.revision.fetch_add(1, Ordering::Relaxed);
            guard.cache_epoch
        };
        stash_evicted_hit_masks(&self.inner, epoch, &evicted);
        drop(evicted);
    }

    pub fn loaded_count(&self) -> usize {
        self.inner.read().sheets.len()
    }

    /// Returns `true` when `path` currently has an active background decode/download in flight.
    pub fn is_in_flight(&self, path: &str) -> bool {
        !path.is_empty() && self.inner.read().in_flight.contains(path)
    }

    pub fn loaded_font_count(&self) -> usize {
        self.inner.read().fonts_loaded.len()
    }

    /// Returns `true` when `path` recently failed and is still cooling down (or exhausted retries).
    pub fn is_failed(&self, path: &str) -> bool {
        let guard = self.inner.read();
        guard
            .failed
            .get(path)
            .is_some_and(|f| !f.can_retry(Instant::now()))
    }

    /// Earliest wall-clock `Instant` at which any non-permanent transiently failed sprite or
    /// font is eligible to retry (ignoring assets already `in_flight` or permanently failed).
    pub fn next_retry_at(&self) -> Option<Instant> {
        next_retry_at_inner(&self.inner)
    }

    /// Re-enqueue any transiently failed sprites/fonts whose `retry_after` deadline has arrived.
    /// Moves dispatched paths into `in_flight` immediately so subsequent `next_retry_at()` calls
    /// will not spin CPU while the retry is running. Returns the number of enqueued retries.
    pub fn enqueue_due_retries(&self, now: Instant) -> usize {
        enqueue_due_retries_inner(&self.inner, &self.req_tx, &self.font_req_tx, now)
    }

    pub fn in_flight_count(&self) -> usize {
        self.inner.read().in_flight.len()
    }

    pub fn failed_count(&self) -> usize {
        self.inner.read().failed.len()
    }

    #[cfg(test)]
    pub(crate) fn effective_batch_size_for_test(&self) -> usize {
        self.batch_state.read().effective_batch_size()
    }

    #[cfg(test)]
    pub(crate) fn http_sem_for_test(&self) -> Arc<Semaphore> {
        Arc::clone(&self.http_sem)
    }

    /// Record a transient failed fetch attempt for unit testing retry backoff behavior.
    #[cfg(test)]
    pub fn mark_failed_at(&self, path: &str, now: Instant) {
        let mut guard = self.inner.write();
        guard.in_flight.remove(path);
        let prev = guard.failed.get(path).copied();
        guard
            .failed
            .insert(path.to_string(), FailedAsset::transient(prev, now, None));
        drop(guard);
        self.retry_notify.notify_one();
    }

    /// Record a permanent failed fetch attempt (e.g. HTTP 404) for unit testing.
    #[cfg(test)]
    pub fn mark_permanently_failed_at(&self, path: &str, now: Instant) {
        let mut guard = self.inner.write();
        guard.in_flight.remove(path);
        guard
            .failed
            .insert(path.to_string(), FailedAsset::permanent(now));
    }
}

fn next_retry_at_inner(inner: &Arc<RwLock<AssetCacheInner>>) -> Option<Instant> {
    let guard = inner.read();
    if guard.failed.is_empty() && guard.fonts_failed.is_empty() {
        return None;
    }
    let mut earliest: Option<Instant> = None;
    for (path, fail) in &guard.failed {
        if fail.permanent || guard.in_flight.contains(path) {
            continue;
        }
        earliest = Some(match earliest {
            Some(cur) => cur.min(fail.retry_after),
            None => fail.retry_after,
        });
    }
    for (path, fail) in &guard.fonts_failed {
        if fail.failure.permanent || guard.fonts_in_flight.contains(path) {
            continue;
        }
        earliest = Some(match earliest {
            Some(cur) => cur.min(fail.failure.retry_after),
            None => fail.failure.retry_after,
        });
    }
    earliest
}

fn enqueue_due_retries_inner(
    inner: &Arc<RwLock<AssetCacheInner>>,
    req_tx_slot: &Arc<Mutex<Option<mpsc::UnboundedSender<SpriteFetchReq>>>>,
    font_tx_slot: &Arc<Mutex<Option<mpsc::UnboundedSender<FontFetchJob>>>>,
    now: Instant,
) -> usize {
    // Fast read-lock pre-check so steady-state callers avoid taking the write lock.
    {
        let guard = inner.read();
        let any_sprite_due = guard
            .failed
            .iter()
            .any(|(p, f)| !f.permanent && now >= f.retry_after && !guard.in_flight.contains(p));
        let any_font_due = guard.fonts_failed.iter().any(|(p, f)| {
            !f.failure.permanent && now >= f.failure.retry_after && !guard.fonts_in_flight.contains(p)
        });
        if !any_sprite_due && !any_font_due {
            return 0;
        }
    }

    let req_tx = req_tx_slot.lock().clone();
    let font_tx = font_tx_slot.lock().clone();
    if req_tx.is_none() && font_tx.is_none() {
        return 0;
    }

    let mut due_sprites = Vec::new();
    let mut due_fonts = Vec::new();
    {
        let mut guard = inner.write();
        if req_tx.is_some() {
            let candidates: Vec<String> = guard
                .failed
                .iter()
                .filter(|(p, f)| {
                    !f.permanent && now >= f.retry_after && !guard.in_flight.contains(*p)
                })
                .map(|(p, _)| p.clone())
                .collect();
            for path in candidates {
                if guard.in_flight.insert(path.clone()) {
                    due_sprites.push(path);
                }
            }
        }
        if font_tx.is_some() {
            let candidates: Vec<FontFetchJob> = guard
                .fonts_failed
                .iter()
                .filter(|(p, f)| {
                    !f.failure.permanent
                        && now >= f.failure.retry_after
                        && !guard.fonts_in_flight.contains(*p)
                })
                .map(|(_, f)| f.job.clone())
                .collect();
            for job in candidates {
                if guard.fonts_in_flight.insert(job.path.clone()) {
                    due_fonts.push(job);
                }
            }
        }
    }

    let mut enqueued = 0usize;
    let mut failed_sprites = Vec::new();
    if let Some(tx) = req_tx {
        for path in due_sprites {
            if tx
                .send(SpriteFetchReq {
                    path: path.clone(),
                    bypass_disk: false,
                })
                .is_ok()
            {
                enqueued += 1;
            } else {
                failed_sprites.push(path);
            }
        }
    } else {
        failed_sprites = due_sprites;
    }

    let mut failed_fonts = Vec::new();
    if let Some(tx) = font_tx {
        for job in due_fonts {
            let path = job.path.clone();
            if tx.send(job).is_ok() {
                enqueued += 1;
            } else {
                failed_fonts.push(path);
            }
        }
    } else {
        failed_fonts = due_fonts.into_iter().map(|j| j.path).collect();
    }

    if !failed_sprites.is_empty() || !failed_fonts.is_empty() {
        let mut guard = inner.write();
        for p in failed_sprites {
            guard.in_flight.remove(&p);
        }
        for p in failed_fonts {
            guard.fonts_in_flight.remove(&p);
        }
    }

    enqueued
}

/// Extract all game font resource paths and `@font-face` aliases from a DMRun `/skin` JSON payload.
/// Mirrors `client/src/main.ts::installSkin` (`skin.fonts` + `skinFontFaces(map.style)`).
pub fn extract_skin_font_specs(skin: &Value) -> Vec<FontFetchSpec> {
    let mut order: Vec<String> = Vec::new();
    let mut aliases: HashMap<String, Vec<String>> = HashMap::new();

    if let Some(arr) = skin.get("fonts").and_then(Value::as_array) {
        for item in arr {
            let Some(raw) = item.as_str() else {
                continue;
            };
            let norm = raw
                .trim()
                .replace('\\', "/")
                .trim_start_matches('/')
                .to_string();
            if norm.is_empty() || !is_loadable_font_path(&norm) {
                continue;
            }
            if !aliases.contains_key(&norm) {
                order.push(norm.clone());
                aliases.insert(norm, Vec::new());
            }
        }
    }

    // Also inspect `@font-face` declarations inside MAP elements' `style` (or `text-style`).
    if let Some(win_map) = skin.get("windows").and_then(Value::as_object) {
        for win in win_map.values() {
            let Some(elems) = win.get("elems").and_then(Value::as_array) else {
                continue;
            };
            for elem in elems {
                let is_map = elem
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|t| t.eq_ignore_ascii_case("MAP"));
                if !is_map {
                    continue;
                }
                let style_css = elem
                    .get("style")
                    .or_else(|| elem.get("text-style"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if style_css.is_empty() {
                    continue;
                }
                for (family, file) in parse_skin_font_faces(style_css) {
                    if file.starts_with("browse/") || !is_loadable_font_path(&file) {
                        continue;
                    }
                    let suffix = format!("/{file}");
                    let resolved = if aliases.contains_key(&file) {
                        file
                    } else if let Some(existing) =
                        order.iter().find(|p| p.ends_with(&suffix)).cloned()
                    {
                        existing
                    } else {
                        order.push(file.clone());
                        aliases.insert(file.clone(), Vec::new());
                        file
                    };
                    let list = aliases.entry(resolved).or_default();
                    if !list.contains(&family) {
                        list.push(family);
                    }
                }
            }
        }
    }

    order
        .into_iter()
        .map(|path| {
            let al = aliases.remove(&path).unwrap_or_default();
            FontFetchSpec { path, aliases: al }
        })
        .collect()
}

fn is_loadable_font_path(path: &str) -> bool {
    let low = path.to_ascii_lowercase();
    // Skip `.woff2` for native SFNT/WOFF1 rasterizer unless/until brotli WOFF2 decoding is added,
    // while keeping `.ttf`, `.otf`, `.ttc`, `.woff` supported directly by `MaptextEngine`.
    low.ends_with(".ttf")
        || low.ends_with(".otf")
        || low.ends_with(".ttc")
        || low.ends_with(".woff")
}

fn try_load_font_from_disk_blocking(
    disk: &DiskCache,
    endpoint: &ServerEndpoint,
    job: FontFetchJob,
    inner: &Arc<RwLock<AssetCacheInner>>,
    revision: &Arc<AtomicU64>,
    has_ready_fonts: &Arc<AtomicBool>,
) -> bool {
    let expected_rsc_ver = inner.read().expected_ver_for(&job.path);
    let cached = if let Some(sc) = job.cache_scope.as_deref().filter(|s| !s.is_empty()) {
        let scoped = format!("{sc}/{}", job.path);
        disk.get_with_version(&endpoint.http_base, "font_cache", &scoped, true, None)
            .or_else(|| {
                disk.get_with_version(
                    &endpoint.http_base,
                    "font_rsc",
                    &job.path,
                    false,
                    expected_rsc_ver,
                )
            })
    } else {
        disk.get_with_version(
            &endpoint.http_base,
            "font_rsc",
            &job.path,
            false,
            expected_rsc_ver,
        )
        .or_else(|| disk.get_with_version(&endpoint.http_base, "font_cache", &job.path, true, None))
    };

    let Some((bytes, cached_ver)) = cached else {
        return false;
    };

    let mut guard = inner.write();
    if guard.attached_http_base.as_deref() != Some(endpoint.http_base.as_str()) {
        return true;
    }
    guard.fonts_in_flight.remove(&job.path);
    guard.fonts_failed.remove(&job.path);
    guard.fonts_loaded.insert(job.path.clone());
    guard
        .fonts_cached_ver
        .insert(job.path.clone(), (true, cached_ver));
    guard.ready_fonts.push(LoadedFontResource {
        path: job.path,
        name: job.name,
        aliases: job.aliases,
        bytes,
    });
    has_ready_fonts.store(true, Ordering::Release);
    revision.fetch_add(1, Ordering::Relaxed);
    true
}

#[allow(clippy::too_many_arguments)]
fn load_font_http_blocking(
    http: &HttpClient,
    endpoint: &ServerEndpoint,
    job: FontFetchJob,
    mut in_flight_guard: InFlightGuard,
    inner: &Arc<RwLock<AssetCacheInner>>,
    revision: &Arc<AtomicU64>,
    has_ready_fonts: &Arc<AtomicBool>,
    permit: tokio::sync::OwnedSemaphorePermit,
    disk_writer: Option<&DiskWriteQueue>,
    rt: &tokio::runtime::Handle,
    batch_state: &BatchAdaptiveState,
    retry_notify: &Notify,
) {
    enum FontFetchOutcome {
        Loaded {
            bytes: Vec<u8>,
            kind: &'static str,
            cache_key: String,
            is_cache_ep: bool,
        },
        PermanentFail,
        TransientFail {
            retry_after_secs: Option<u64>,
            message: String,
        },
    }

    // Track which endpoint supplied the bytes so `/cache/` fonts are only disk-cached if
    // content-hashed while `/rsc/` fonts (e.g. `fusion_pixel_12px_zh_hans.ttf`) are always cached.
    let outcome = if let Some(sc) = job.cache_scope.as_deref().filter(|s| !s.is_empty()) {
        let scoped = format!("{sc}/{}", job.path);
        match http.fetch_cache_typed(endpoint, &scoped) {
            Ok(b) if !b.is_empty() => FontFetchOutcome::Loaded {
                bytes: b,
                kind: "font_cache",
                cache_key: scoped,
                is_cache_ep: true,
            },
            Ok(_) | Err(AssetHttpError::NotFound { .. }) => {
                match http.fetch_rsc_typed(endpoint, &job.path) {
                    Ok(b) if !b.is_empty() => FontFetchOutcome::Loaded {
                        bytes: b,
                        kind: "font_rsc",
                        cache_key: job.path.clone(),
                        is_cache_ep: false,
                    },
                    Ok(_) | Err(AssetHttpError::NotFound { .. }) => FontFetchOutcome::PermanentFail,
                    Err(e) => FontFetchOutcome::TransientFail {
                        retry_after_secs: e.retry_after_secs(),
                        message: e.to_string(),
                    },
                }
            }
            Err(first_err) => {
                // Only fall back to `/rsc/` if `/cache/` returned 404; on transient network errors,
                // avoid doubling timeout latency while holding the semaphore permit.
                FontFetchOutcome::TransientFail {
                    retry_after_secs: first_err.retry_after_secs(),
                    message: first_err.to_string(),
                }
            }
        }
    } else {
        match http.fetch_rsc_typed(endpoint, &job.path) {
            Ok(b) if !b.is_empty() => FontFetchOutcome::Loaded {
                bytes: b,
                kind: "font_rsc",
                cache_key: job.path.clone(),
                is_cache_ep: false,
            },
            Ok(_) | Err(AssetHttpError::NotFound { .. }) => {
                match http.fetch_cache_typed(endpoint, &job.path) {
                    Ok(b) if !b.is_empty() => FontFetchOutcome::Loaded {
                        bytes: b,
                        kind: "font_cache",
                        cache_key: job.path.clone(),
                        is_cache_ep: true,
                    },
                    Ok(_) | Err(AssetHttpError::NotFound { .. }) => FontFetchOutcome::PermanentFail,
                    Err(e) => FontFetchOutcome::TransientFail {
                        retry_after_secs: e.retry_after_secs(),
                        message: e.to_string(),
                    },
                }
            }
            Err(first_err) => FontFetchOutcome::TransientFail {
                retry_after_secs: first_err.retry_after_secs(),
                message: first_err.to_string(),
            },
        }
    };
    // Release HTTP concurrency permit immediately once network transfer finishes!
    drop(permit);

    if let FontFetchOutcome::TransientFail { ref message, .. } = outcome {
        if batch_state.should_warn() {
            tracing::warn!(
                font = %job.path,
                error = %message,
                "Font HTTP fetch failed transiently; scheduling retry"
            );
        }
    }

    let disk_job = match &outcome {
        FontFetchOutcome::Loaded {
            bytes,
            kind,
            cache_key,
            is_cache_ep,
        } => Some((bytes.clone(), *kind, cache_key.clone(), *is_cache_ep)),
        _ => None,
    };

    let mut notify_retry = false;
    let font_ver = {
        let mut guard = inner.write();
        let ver = guard.expected_ver_for(&job.path);
        guard.fonts_in_flight.remove(&job.path);
        let _ = in_flight_guard.disarm();
        if guard.attached_http_base.as_deref() == Some(endpoint.http_base.as_str()) {
            match outcome {
                FontFetchOutcome::Loaded {
                    bytes, is_cache_ep, ..
                } => {
                    guard.fonts_failed.remove(&job.path);
                    guard.fonts_loaded.insert(job.path.clone());
                    if !is_cache_ep {
                        guard
                            .fonts_cached_ver
                            .insert(job.path.clone(), (false, ver));
                    }
                    guard.ready_fonts.push(LoadedFontResource {
                        path: job.path,
                        name: job.name,
                        aliases: job.aliases,
                        bytes,
                    });
                    has_ready_fonts.store(true, Ordering::Release);
                    revision.fetch_add(1, Ordering::Relaxed);
                }
                FontFetchOutcome::PermanentFail => {
                    guard.fonts_failed.insert(
                        job.path.clone(),
                        FailedFont {
                            failure: FailedAsset::permanent(Instant::now()),
                            job,
                        },
                    );
                }
                FontFetchOutcome::TransientFail {
                    retry_after_secs, ..
                } => {
                    let prev = guard.fonts_failed.get(&job.path).map(|f| f.failure);
                    guard.fonts_failed.insert(
                        job.path.clone(),
                        FailedFont {
                            failure: FailedAsset::transient(prev, Instant::now(), retry_after_secs),
                            job,
                        },
                    );
                    notify_retry = true;
                }
            }
        }
        ver
    };

    if notify_retry {
        retry_notify.notify_one();
    }

    if let (Some((bytes, kind, cache_key, is_cache_ep)), Some(writer)) = (disk_job, disk_writer) {
        writer.enqueue_with_version(
            endpoint.http_base.clone(),
            kind,
            cache_key,
            is_cache_ep,
            if is_cache_ep { None } else { font_ver },
            bytes,
            rt.clone(),
        );
    }
}

fn load_batch_from_disk_blocking(
    disk: &DiskCache,
    endpoint: &ServerEndpoint,
    mut in_flight_guard: InFlightGuard,
    inner: &Arc<RwLock<AssetCacheInner>>,
    revision: &Arc<AtomicU64>,
) -> Vec<String> {
    let paths = in_flight_guard.paths();
    let mut missed = Vec::new();
    let mut decoded_hits: Vec<(String, DecodedSpriteSheet, Option<u64>)> = Vec::new();

    let expected_vers: Vec<Option<u64>> = {
        let guard = inner.read();
        paths.iter().map(|p| guard.expected_ver_for(p)).collect()
    };

    let decode = |(path, expected_ver): (&String, &Option<u64>)| {
        let (raw, cached_ver) =
            disk.get_with_version(&endpoint.http_base, "rsc", path, false, *expected_ver)?;
        let sheet = decode_sprite_sheet(path, &raw);
        if sheet.is_none() {
            disk.remove(&endpoint.http_base, "rsc", path);
        }
        sheet.map(|s| (s, cached_ver))
    };
    let mut results: Vec<Option<(DecodedSpriteSheet, Option<u64>)>> =
        (0..paths.len()).map(|_| None).collect();
    let chunk = paths.len().div_ceil(4).max(8);
    std::thread::scope(|scope| {
        for ((path_chunk, ver_chunk), res_chunk) in paths
            .chunks(chunk)
            .zip(expected_vers.chunks(chunk))
            .zip(results.chunks_mut(chunk))
        {
            let work = move || {
                for (pair, out) in path_chunk.iter().zip(ver_chunk).zip(res_chunk) {
                    *out = decode(pair);
                }
            };
            if paths.len() < 8 {
                work();
            } else {
                scope.spawn(work);
            }
        }
    });

    // Disarm guard ONLY after parallel decoding succeeds; hits are removed from `in_flight`
    // below while misses remain protected by Stage 1's handoff into Stage 2.
    let owned_paths = in_flight_guard.disarm();
    for (path, result) in owned_paths.into_iter().zip(results) {
        if let Some((sheet, cached_ver)) = result {
            decoded_hits.push((path, sheet, cached_ver));
        } else {
            missed.push(path);
        }
    }

    if !decoded_hits.is_empty() {
        let mut evicted = Vec::new();
        let epoch = {
            let mut guard = inner.write();
            if guard.attached_http_base.as_deref() == Some(endpoint.http_base.as_str()) {
                for (path, sheet, cached_ver) in decoded_hits {
                    guard.in_flight.remove(&path);
                    guard.failed.remove(&path);
                    guard.put_sheet_deferred(
                        path,
                        Arc::new(sheet),
                        SheetCacheMeta {
                            loaded_from_disk: true,
                            cached_ver,
                        },
                        false,
                        &mut evicted,
                    );
                }
                guard.evict_to_ram_budget(&mut evicted);
                revision.fetch_add(1, Ordering::Relaxed);
            } else {
                for (path, _, _) in decoded_hits {
                    guard.in_flight.remove(&path);
                }
            }
            guard.cache_epoch
        };
        // Compress evicted RGBA sheets into 1-bit hit masks and drop RGBA buffers strictly
        // outside the write lock so render-thread readers never stall.
        stash_evicted_hit_masks(inner, epoch, &evicted);
        drop(evicted);
    }

    missed
}

/// Parallel-decode a batch of raw sprite-sheet payloads using `std::thread::scope`
/// capped at `MAX_BATCH_DECODE_THREADS` (4), preserving input order.
fn decode_sprite_batch_parallel(
    paths: &[String],
    raw_batch: &[Option<Vec<u8>>],
) -> Vec<Option<DecodedSpriteSheet>> {
    let mut out: Vec<Option<DecodedSpriteSheet>> = (0..paths.len()).map(|_| None).collect();
    if paths.len() < 4 {
        for ((path, raw), dst) in paths.iter().zip(raw_batch.iter()).zip(out.iter_mut()) {
            if let Some(bytes) = raw.as_deref() {
                *dst = decode_sprite_sheet(path, bytes);
            }
        }
        return out;
    }
    let chunk_size = paths.len().div_ceil(MAX_BATCH_DECODE_THREADS).max(2);
    std::thread::scope(|scope| {
        let mut path_chunks = paths.chunks(chunk_size);
        let mut raw_chunks = raw_batch.chunks(chunk_size);
        let mut out_chunks = out.chunks_mut(chunk_size);
        let first = (path_chunks.next(), raw_chunks.next(), out_chunks.next());
        for ((pc, rc), oc) in path_chunks.zip(raw_chunks).zip(out_chunks) {
            scope.spawn(move || {
                for ((path, raw), dst) in pc.iter().zip(rc.iter()).zip(oc.iter_mut()) {
                    if let Some(bytes) = raw.as_deref() {
                        *dst = decode_sprite_sheet(path, bytes);
                    }
                }
            });
        }
        if let (Some(pc), Some(rc), Some(oc)) = first {
            for ((path, raw), dst) in pc.iter().zip(rc.iter()).zip(oc.iter_mut()) {
                if let Some(bytes) = raw.as_deref() {
                    *dst = decode_sprite_sheet(path, bytes);
                }
            }
        }
    });
    out
}

#[allow(clippy::too_many_arguments)]
fn load_batch_http_blocking(
    http: &HttpClient,
    endpoint: &ServerEndpoint,
    mut in_flight_guard: InFlightGuard,
    use_batch: bool,
    inner: &Arc<RwLock<AssetCacheInner>>,
    revision: &Arc<AtomicU64>,
    permit: tokio::sync::OwnedSemaphorePermit,
    disk_writer: Option<&DiskWriteQueue>,
    rt: &tokio::runtime::Handle,
    batch_state: &BatchAdaptiveState,
    retry_notify: &Notify,
) {
    #[derive(Clone, Copy)]
    enum FailureKind {
        Permanent,
        Transient { retry_after_secs: Option<u64> },
    }

    let paths: Vec<String> = in_flight_guard.paths().to_vec();
    let mut raw_batch: Vec<Option<Vec<u8>>> = vec![None; paths.len()];
    let mut failure_kinds: Vec<Option<FailureKind>> = vec![None; paths.len()];

    // Helper: fetch selected slots individually via `/rsc/<path>`, stopping EARLY on the
    // first transient network/timeout/rate-limit/5xx error so one outage never multiplies
    // into 32 serial timeouts while holding an HTTP semaphore permit!
    let fetch_singles_with_early_stop = |indices: &[usize],
                                         raw_batch: &mut [Option<Vec<u8>>],
                                         failure_kinds: &mut [Option<FailureKind>],
                                         record_single_recovery: bool| {
        for (pos, &idx) in indices.iter().enumerate() {
            let path = &paths[idx];
            match http.fetch_rsc_typed(endpoint, path) {
                Ok(bytes) => {
                    if record_single_recovery {
                        batch_state.record_single_success();
                    }
                    raw_batch[idx] = Some(bytes);
                }
                Err(AssetHttpError::NotFound { status, message }) => {
                    if batch_state.should_warn() {
                        tracing::warn!(
                            path = %path,
                            status = status,
                            error = %message,
                            "Sprite /rsc/ resource not found (permanent)"
                        );
                    }
                    failure_kinds[idx] = Some(FailureKind::Permanent);
                }
                Err(err) => {
                    let retry_after_secs = err.retry_after_secs();
                    if batch_state.should_warn() {
                        tracing::warn!(
                            path = %path,
                            remaining = indices.len().saturating_sub(pos),
                            retry_after_secs = ?retry_after_secs,
                            error = %err,
                            "Sprite /rsc/ fetch failed transiently; stopping serial fallback early"
                        );
                    }
                    for &rem_idx in &indices[pos..] {
                        failure_kinds[rem_idx] = Some(FailureKind::Transient { retry_after_secs });
                    }
                    break;
                }
            }
        }
    };

    // 1. Network fetch ONLY under `permit`.
    if use_batch && paths.len() > 1 && !batch_state.is_batch_unsupported() {
        match http.fetch_rsc_batch(endpoint, &paths) {
            Ok(mut items) => {
                batch_state.record_batch_success();
                items.resize_with(paths.len(), || None);
                let mut missing_indices = Vec::new();
                for (i, item) in items.into_iter().enumerate() {
                    if let Some(bytes) = item {
                        raw_batch[i] = Some(bytes);
                    } else {
                        missing_indices.push(i);
                    }
                }
                // Only fetch individual `/rsc/` for explicit `None` (`len == 0` oversize/missing)
                // slots, stopping early on the first transient network error.
                if !missing_indices.is_empty() {
                    fetch_singles_with_early_stop(
                        &missing_indices,
                        &mut raw_batch,
                        &mut failure_kinds,
                        false,
                    );
                }
            }
            Err(AssetHttpError::Transient {
                status,
                retry_after_secs,
                message,
            }) => {
                // NEVER amplify a transient `/rsc-batch` error into 32 serial `/rsc/` calls!
                // Release permit immediately and shrink future batch sizes adaptively.
                let next_batch_size = batch_state.record_batch_transient();
                if batch_state.should_warn() {
                    tracing::warn!(
                        batch_len = paths.len(),
                        status = ?status,
                        retry_after_secs = ?retry_after_secs,
                        next_batch_size = next_batch_size,
                        error = %message,
                        "Sprite /rsc-batch transient failure; skipping serial fallback and shrinking batch size"
                    );
                }
                for slot in &mut failure_kinds {
                    *slot = Some(FailureKind::Transient { retry_after_secs });
                }
            }
            Err(AssetHttpError::BatchUnsupported { status, message })
            | Err(AssetHttpError::NotFound { status, message }) => {
                batch_state.mark_batch_unsupported();
                if batch_state.should_warn() {
                    tracing::warn!(
                        batch_len = paths.len(),
                        status = status,
                        error = %message,
                        "Server does not support /rsc-batch; falling back to single /rsc/ requests"
                    );
                }
                let all: Vec<usize> = (0..paths.len()).collect();
                fetch_singles_with_early_stop(&all, &mut raw_batch, &mut failure_kinds, false);
            }
            Err(AssetHttpError::BadBatchRequest { status, message }) => {
                if status == 413 {
                    let _ = batch_state.record_batch_transient();
                }
                if batch_state.should_warn() {
                    tracing::warn!(
                        batch_len = paths.len(),
                        status = status,
                        error = %message,
                        "Sprite /rsc-batch rejected request; falling back cleanly to single /rsc/ fetches"
                    );
                }
                let all: Vec<usize> = (0..paths.len()).collect();
                fetch_singles_with_early_stop(&all, &mut raw_batch, &mut failure_kinds, false);
            }
        }
    } else {
        let all: Vec<usize> = (0..paths.len()).collect();
        fetch_singles_with_early_stop(&all, &mut raw_batch, &mut failure_kinds, true);
    }

    // Release HTTP concurrency permit IMMEDIATELY after network bytes arrive so CPU decoding
    // and disk writes never stall other HTTP batches!
    drop(permit);

    // 2. Parallel-decode all downloaded sheets strictly OUTSIDE the write lock and HTTP permit.
    let decoded_batch = decode_sprite_batch_parallel(&paths, &raw_batch);

    let mut loaded: Vec<(String, Arc<DecodedSpriteSheet>)> = Vec::with_capacity(paths.len());
    let mut failed: Vec<(String, FailureKind)> = Vec::new();
    let mut to_persist: Vec<(String, Vec<u8>)> = Vec::with_capacity(paths.len());
    for (((path, raw_opt), decoded_opt), fail_kind_opt) in paths
        .into_iter()
        .zip(raw_batch.into_iter())
        .zip(decoded_batch.into_iter())
        .zip(failure_kinds.into_iter())
    {
        match decoded_opt {
            Some(sheet) => {
                loaded.push((path.clone(), Arc::new(sheet)));
                if let Some(raw) = raw_opt {
                    to_persist.push((path, raw));
                }
            }
            None => {
                // If HTTP returned 200 OK bytes that failed image decoding, treat as permanent
                // corrupt/non-image failure; otherwise preserve the classified HTTP failure kind.
                let kind = match fail_kind_opt {
                    Some(k) => k,
                    None => {
                        if raw_opt.is_some() {
                            if batch_state.should_warn() {
                                tracing::warn!(
                                    path = %path,
                                    "Sprite payload failed image decoding (permanent)"
                                );
                            }
                            FailureKind::Permanent
                        } else {
                            FailureKind::Transient {
                                retry_after_secs: None,
                            }
                        }
                    }
                };
                failed.push((path, kind));
            }
        }
    }

    // 3. Acquire the write lock ONCE per batch, insert all decoded sheets, run LRU eviction once,
    //    and bump `revision` ONCE so GPU uploads start immediately without waiting on disk writes.
    let mut evicted = Vec::new();
    let mut persist_vers: Vec<Option<u64>> = Vec::with_capacity(to_persist.len());
    let mut any_transient_failure = false;
    let epoch = {
        let mut guard = inner.write();
        let guarded_paths = in_flight_guard.disarm();
        for p in &guarded_paths {
            guard.in_flight.remove(p);
        }
        if guard.attached_http_base.as_deref() == Some(endpoint.http_base.as_str()) {
            let any_loaded = !loaded.is_empty();
            for (path, sheet) in loaded {
                let cached_ver = guard.expected_ver_for(&path);
                guard.failed.remove(&path);
                guard.put_sheet_deferred(
                    path,
                    sheet,
                    SheetCacheMeta {
                        loaded_from_disk: false,
                        cached_ver,
                    },
                    false,
                    &mut evicted,
                );
            }
            for (path, _) in &to_persist {
                persist_vers.push(guard.expected_ver_for(path));
            }
            if !failed.is_empty() {
                let now = Instant::now();
                for (path, kind) in failed {
                    let entry = match kind {
                        FailureKind::Permanent => FailedAsset::permanent(now),
                        FailureKind::Transient { retry_after_secs } => {
                            any_transient_failure = true;
                            let prev = guard.failed.get(&path).copied();
                            FailedAsset::transient(prev, now, retry_after_secs)
                        }
                    };
                    guard.failed.insert(path, entry);
                }
            }
            if any_loaded {
                guard.evict_to_ram_budget(&mut evicted);
                revision.fetch_add(1, Ordering::Relaxed);
            }
        } else {
            to_persist.clear();
        }
        guard.cache_epoch
    };
    if any_transient_failure {
        retry_notify.notify_one();
    }
    // Preserve compact 1-bit hit masks and drop evicted RGBA buffers strictly outside the lock.
    stash_evicted_hit_masks(inner, epoch, &evicted);
    drop(evicted);

    // 4. Offload persistent disk cache writes off the decode critical path onto the bounded
    //    background writer thread so 32 NTFS+Defender renames never delay GPU rendering.
    if let Some(writer) = disk_writer {
        for ((path, raw), ver) in to_persist.into_iter().zip(persist_vers) {
            writer.enqueue_with_version(
                endpoint.http_base.clone(),
                "rsc",
                path,
                false,
                ver,
                raw,
                rt.clone(),
            );
        }
    }
}

/// Decode raw PNG/DMI/WebP/GIF bytes into RGBA8 pixels + parsed BYOND DMI metadata.
pub fn decode_sprite_sheet(path: &str, raw: &[u8]) -> Option<DecodedSpriteSheet> {
    let img = image::load_from_memory(raw).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    let meta = parse_dmi_from_png(raw).unwrap_or_else(|| DmiMetadata {
        version: "4.0".to_string(),
        width: width.max(1),
        height: height.max(1),
        states: Default::default(),
        total_frames: 1,
    });
    Some(DecodedSpriteSheet {
        path: path.to_string(),
        width,
        height,
        rgba: img.into_raw(),
        meta,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_manager_backoff_retry_and_invalidation() {
        let now = Instant::now();
        let f1 = FailedAsset::transient(None, now, None);
        assert_eq!(f1.attempts, 1);
        assert!(!f1.permanent);
        assert!(!f1.can_retry(now));
        assert!(f1.can_retry(now + Duration::from_millis(1100)));

        // Transient failures cap at 30s backoff and NEVER permanently blacklist during a session.
        let mut cur = f1;
        for _ in 0..9 {
            cur = FailedAsset::transient(Some(cur), now, None);
        }
        assert_eq!(cur.attempts, 10);
        assert!(!cur.permanent);
        assert!(!cur.can_retry(now + Duration::from_secs(29)));
        assert!(cur.can_retry(now + Duration::from_secs(31)));

        // Server Retry-After overrides shorter exponential backoff (capped at 120s).
        let with_ra = FailedAsset::transient(None, now, Some(15));
        assert!(!with_ra.can_retry(now + Duration::from_secs(14)));
        assert!(with_ra.can_retry(now + Duration::from_secs(16)));

        // Permanent failures (404 / corrupt non-image) never retry until invalidated/reconnected.
        let perm = FailedAsset::permanent(now);
        assert!(perm.permanent);
        assert!(!perm.can_retry(now + Duration::from_secs(3600)));

        let mgr = AssetManager::new(64);
        let sheet = DecodedSpriteSheet {
            path: "icons/mob/human.dmi".into(),
            width: 32,
            height: 32,
            rgba: vec![255; 32 * 32 * 4],
            meta: DmiMetadata {
                version: "4.0".into(),
                width: 32,
                height: 32,
                states: Default::default(),
                total_frames: 1,
            },
        };
        mgr.inner
            .write()
            .put_sheet("icons/mob/human.dmi".to_string(), Arc::new(sheet), false);
        assert!(mgr.get_or_request("icons/mob/human.dmi").is_some());
        let rev0 = mgr.revision();

        // Backslash-normalized targeted invalidation evicts the cached sheet & bumps revision.
        mgr.invalidate_paths(&["icons\\mob\\human.dmi".to_string()]);
        assert!(mgr.revision() > rev0);
        assert!(mgr.get_or_request("icons/mob/human.dmi").is_none());

        let rev1 = mgr.revision();
        mgr.invalidate_all();
        assert!(mgr.revision() > rev1);
    }

    #[test]
    fn extract_skin_font_specs_merges_skin_fonts_and_at_font_face_aliases() {
        let skin = serde_json::json!({
            "fonts": [
                "interface/fonts/TinyUnicode.ttf",
                "modular_zh/modules/i18n/fonts/fusion_pixel_12px_zh_hans.ttf",
                "tgui/packages/tgfont/dist/tgfont.woff2"
            ],
            "windows": {
                "map_screen": {
                    "elems": [{
                        "id": "map",
                        "type": "MAP",
                        "style": "@font-face { font-family: 'Custom LED'; src: url('TinyUnicode.ttf'); } @font-face { font-family: 'Extra'; src: url('/rsc/fonts/extra.otf'); } @font-face { font-family: 'Browse'; src: url('browse/skip.ttf'); }"
                    }]
                }
            }
        });
        let specs = extract_skin_font_specs(&skin);
        assert_eq!(
            specs,
            vec![
                FontFetchSpec {
                    path: "interface/fonts/TinyUnicode.ttf".into(),
                    aliases: vec!["custom led".into()],
                },
                FontFetchSpec {
                    path: "modular_zh/modules/i18n/fonts/fusion_pixel_12px_zh_hans.ttf".into(),
                    aliases: vec![],
                },
                FontFetchSpec {
                    path: "fonts/extra.otf".into(),
                    aliases: vec!["extra".into()],
                },
            ]
        );
    }

    #[test]
    fn asset_manager_font_queue_and_invalidation() {
        let mgr = AssetManager::new(32);
        let rev0 = mgr.revision();
        mgr.insert_loaded_font(LoadedFontResource {
            path: "interface/fonts/TinyUnicode.ttf".into(),
            name: "interface/fonts/TinyUnicode.ttf".into(),
            aliases: vec!["tinyunicode".into()],
            bytes: b"\x00\x01\x00\x00testfontdata".to_vec(),
        });
        assert!(mgr.revision() > rev0);
        assert_eq!(mgr.loaded_font_count(), 1);
        let drained = mgr.take_loaded_fonts();
        assert_eq!(drained.len(), 1);
        assert_eq!(drained[0].path, "interface/fonts/TinyUnicode.ttf");
        assert!(mgr.take_loaded_fonts().is_empty());

        mgr.invalidate_paths(&["interface\\fonts\\TinyUnicode.ttf".to_string()]);
        assert_eq!(mgr.loaded_font_count(), 0);
    }

    pub(super) fn tiny_valid_png() -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 128, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut out, image::ImageFormat::Png)
            .expect("encode test png");
        out.into_inner()
    }

    pub(super) fn unique_temp_dir(label: &str) -> PathBuf {
        let seq = TMP_WRITE_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("dmrun_test_{label}_{}_{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn disk_cache_rules_skip_dynamic_queries_and_unhashed_cache_paths_and_prune_budget() {
        // Static /rsc/ paths are cacheable; query strings and unhashed /cache/ are rejected.
        assert!(DiskCache::is_cacheable(false, "icons/mob/human.dmi"));
        assert!(DiskCache::is_cacheable(
            false,
            "modular_zh/modules/i18n/fonts/fusion_pixel_12px_zh_hans.ttf"
        ));
        assert!(!DiskCache::is_cacheable(false, "icons/mob/human.dmi?v=123"));
        assert!(!DiskCache::is_cacheable(
            false,
            "icons/mob/human.dmi?token=secret"
        ));
        assert!(!DiskCache::is_cacheable(true, "scope1/dynamic_map.png"));
        assert!(!DiskCache::is_cacheable(
            false,
            "cache/scope1/dynamic_map.png"
        ));
        // Content-hashed /cache/ paths (32-char or 64-char hex) ARE cacheable!
        assert!(DiskCache::is_cacheable(
            true,
            "scope1/9f86d081884c7d659a2feaa0c55ad015.png"
        ));
        assert!(DiskCache::is_cacheable(
            true,
            "scope1/gags_e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855.dmi"
        ));
        assert_eq!(
            DiskCache::sanitize_base_url("https://user:pass@Example.COM:8443/play/?token=abc#frag"),
            "https://example.com:8443/play/"
        );

        // Bounded disk pruning removes oldest files when budget is exceeded.
        let dir = unique_temp_dir("asset_prune");
        let dc = DiskCache::new(dir.clone(), 2048);
        let base = "http://127.0.0.1:8390/";
        let payload = vec![0xABu8; 700];
        for i in 0..5 {
            dc.put(base, "rsc", &format!("icons/f{i}.dmi"), false, &payload);
            std::thread::sleep(Duration::from_millis(15));
        }
        dc.prune_now();
        // 5 * 700 = 3500 > 2048 -> pruned down to <= 80% (1638) -> at most 2 files remain, newest kept!
        assert!(dc.get(base, "rsc", "icons/f4.dmi", false).is_some());
        assert!(dc.get(base, "rsc", "icons/f0.dmi", false).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn attach_endpoint_retains_same_server_ram_cache_persists_to_disk_and_caps_concurrency() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::sync::atomic::AtomicUsize;

        let rt = tokio::runtime::Runtime::new().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let png = tiny_valid_png();
        let font_bytes = b"\x00\x01\x00\x00FAKE_TTF_FONT_PAYLOAD_FOR_CACHE".to_vec();

        let http_hits = Arc::new(AtomicUsize::new(0));
        let active_reqs = Arc::new(AtomicUsize::new(0));
        let max_concurrent = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));

        let hits_srv = Arc::clone(&http_hits);
        let active_srv = Arc::clone(&active_reqs);
        let max_srv = Arc::clone(&max_concurrent);
        let stop_srv = Arc::clone(&stop);
        let png_srv = png.clone();
        let font_srv = font_bytes.clone();

        listener.set_nonblocking(true).unwrap();
        let srv_thread = std::thread::spawn(move || {
            while !stop_srv.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let hits = Arc::clone(&hits_srv);
                        let active = Arc::clone(&active_srv);
                        let max_c = Arc::clone(&max_srv);
                        let png_c = png_srv.clone();
                        let font_c = font_srv.clone();
                        std::thread::spawn(move || {
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                            let cur = active.fetch_add(1, Ordering::SeqCst) + 1;
                            max_c.fetch_max(cur, Ordering::SeqCst);
                            hits.fetch_add(1, Ordering::SeqCst);

                            let mut reader = BufReader::new(stream.try_clone().unwrap());
                            let mut line = String::new();
                            let _ = reader.read_line(&mut line);
                            loop {
                                let mut h = String::new();
                                if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty()
                                {
                                    break;
                                }
                            }
                            // Brief artificial latency to observe concurrency cap cleanly.
                            std::thread::sleep(Duration::from_millis(25));
                            let target = line.split_whitespace().nth(1).unwrap_or("");
                            let body = if target.ends_with(".ttf") {
                                font_c
                            } else if target.starts_with("/rsc-batch") {
                                // Count `path=` params and pack atlas batch
                                let count = target.matches("path=").count();
                                let mut buf = Vec::new();
                                for _ in 0..count {
                                    buf.extend_from_slice(&(png_c.len() as u32).to_le_bytes());
                                    buf.extend_from_slice(&png_c);
                                }
                                buf
                            } else {
                                png_c
                            };
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(resp.as_bytes());
                            let _ = stream.write_all(&body);
                            let _ = stream.flush();
                            active.fetch_sub(1, Ordering::SeqCst);
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let cache_dir = unique_temp_dir("asset_mgr");
        let ep_same = ServerEndpoint {
            http_base: format!("http://127.0.0.1:{port}/"),
            ws_base: format!("ws://127.0.0.1:{port}/"),
            ws_port_override: None,
            display_host: format!("127.0.0.1:{port}"),
            secure: false,
        };
        let ep_other = ServerEndpoint {
            http_base: format!("http://127.0.0.1:{}/", port.saturating_add(1)),
            ws_base: format!("ws://127.0.0.1:{}/", port.saturating_add(1)),
            ws_port_override: None,
            display_host: "other".into(),
            secure: false,
        };

        // 1. First launch: fetch sprites + 1 font from server, verify concurrency <= 4.
        let mgr1 = AssetManager::with_disk_cache_dir(
            128,
            Some(cache_dir.clone()),
            MAX_ASSET_DISK_CACHE_BYTES,
        );
        mgr1.attach_endpoint(rt.handle(), ep_same.clone());
        for i in 0..10 {
            assert!(mgr1.get_or_request(&format!("icons/s{i}.dmi")).is_none());
        }
        mgr1.request_font(
            "modular_zh/modules/i18n/fonts/fusion_pixel_12px_zh_hans.ttf",
            None,
            vec!["fusion".into()],
            None,
        );

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline
            && (mgr1.loaded_count() < 10 || mgr1.loaded_font_count() < 1)
        {
            std::thread::sleep(Duration::from_millis(15));
        }
        assert_eq!(mgr1.loaded_count(), 10);
        assert_eq!(mgr1.loaded_font_count(), 1);
        assert_eq!(mgr1.take_loaded_fonts().len(), 1);
        assert!(
            max_concurrent.load(Ordering::SeqCst) <= MAX_CONCURRENT_ASSET_HTTP,
            "exceeded HTTP concurrency cap: {}",
            max_concurrent.load(Ordering::SeqCst)
        );
        let hits_after_first = http_hits.load(Ordering::SeqCst);
        assert!(hits_after_first >= 2);

        // 2. Reconnect to SAME server: RAM cache MUST be preserved (zero clearing, zero HTTP!).
        mgr1.detach();
        mgr1.attach_endpoint(rt.handle(), ep_same.clone());
        assert_eq!(
            mgr1.loaded_count(),
            10,
            "same-server reconnect must retain RAM sheets"
        );
        assert_eq!(
            mgr1.loaded_font_count(),
            1,
            "same-server reconnect must retain loaded fonts"
        );
        assert!(mgr1.get_or_request("icons/s0.dmi").is_some());

        // 3. Switch to DIFFERENT server URL: RAM cache MUST be cleared!
        mgr1.attach_endpoint(rt.handle(), ep_other);
        assert_eq!(
            mgr1.loaded_count(),
            0,
            "switching servers must clear RAM sheets"
        );
        assert_eq!(
            mgr1.loaded_font_count(),
            0,
            "switching servers must clear loaded fonts"
        );

        // Flush background disk writer (modeling clean process exit before cold restart).
        mgr1.flush_disk_writes();

        // 4. Fresh AssetManager (cold restart) with same disk cache dir: ZERO HTTP requests!
        let mgr2 = AssetManager::with_disk_cache_dir(
            128,
            Some(cache_dir.clone()),
            MAX_ASSET_DISK_CACHE_BYTES,
        );
        mgr2.attach_endpoint(rt.handle(), ep_same.clone());
        for i in 0..10 {
            let _ = mgr2.get_or_request(&format!("icons/s{i}.dmi"));
        }
        mgr2.request_font(
            "modular_zh/modules/i18n/fonts/fusion_pixel_12px_zh_hans.ttf",
            None,
            vec!["fusion".into()],
            None,
        );
        let deadline2 = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline2
            && (mgr2.loaded_count() < 10 || mgr2.loaded_font_count() < 1)
        {
            std::thread::sleep(Duration::from_millis(15));
        }
        assert_eq!(mgr2.loaded_count(), 10);
        assert_eq!(mgr2.loaded_font_count(), 1);
        assert_eq!(mgr2.take_loaded_fonts()[0].bytes, font_bytes);
        assert_eq!(
            http_hits.load(Ordering::SeqCst),
            hits_after_first,
            "cold restart with populated disk cache must issue ZERO HTTP requests!"
        );

        stop.store(true, Ordering::Relaxed);
        let _ = srv_thread.join();
        let _ = fs::remove_dir_all(&cache_dir);
    }

    #[test]
    fn disk_cache_caches_created_directories_and_recovers_if_deleted() {
        let dir = unique_temp_dir("dir_cache");
        let dc = DiskCache::new(dir.clone(), 1024 * 1024);
        let base = "http://127.0.0.1:8390/";
        assert_eq!(dc.cached_dir_count(), 0);

        for i in 0..8 {
            dc.put(base, "rsc", &format!("icons/tile_{i}.dmi"), false, &[1, 2, 3, 4]);
        }
        assert_eq!(dc.cached_dir_count(), 1);
        assert_eq!(dc.get(base, "rsc", "icons/tile_7.dmi", false), Some(vec![1, 2, 3, 4]));

        // Simulate external deletion of the server directory: `put` recovers cleanly!
        let server_dir = dc.server_dir(base);
        fs::remove_dir_all(&server_dir).unwrap();
        assert_eq!(dc.cached_dir_count(), 1);
        dc.put(base, "rsc", "icons/recovered.dmi", false, &[9, 8, 7]);
        assert_eq!(dc.get(base, "rsc", "icons/recovered.dmi", false), Some(vec![9, 8, 7]));

        // `remove_server` clears the cached directory entry.
        dc.remove_server(base);
        assert_eq!(dc.cached_dir_count(), 0);

        // Windows Defender transient error classification (`ERROR_ACCESS_DENIED`=5, `ERROR_SHARING_VIOLATION`=32).
        assert!(is_windows_defender_rename_error(Some(5)));
        assert!(is_windows_defender_rename_error(Some(32)));
        assert!(!is_windows_defender_rename_error(Some(2)));
        assert!(!is_windows_defender_rename_error(None));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parallel_sprite_batch_decode_preserves_order_and_handles_corrupt_entries() {
        let valid_png = tiny_valid_png();
        let mut paths = Vec::with_capacity(32);
        let mut raw_batch = Vec::with_capacity(32);
        for i in 0..32 {
            paths.push(format!("icons/batch_{i:02}.dmi"));
            if i == 7 || i == 19 {
                raw_batch.push(Some(b"not-a-valid-png".to_vec()));
            } else if i == 25 {
                raw_batch.push(None);
            } else {
                raw_batch.push(Some(valid_png.clone()));
            }
        }
        let decoded = decode_sprite_batch_parallel(&paths, &raw_batch);
        assert_eq!(decoded.len(), 32);
        for (i, item) in decoded.iter().enumerate() {
            if matches!(i, 7 | 19 | 25) {
                assert!(item.is_none(), "index {i} should fail to decode");
            } else {
                let sheet = item.as_ref().expect("valid PNG must decode in parallel");
                assert_eq!(sheet.path, paths[i]);
                assert_eq!((sheet.width, sheet.height), (2, 2));
                assert_eq!(sheet.rgba.len(), 2 * 2 * 4);
            }
        }
    }
}

#[test]
fn read_hits_protect_hot_sheets_at_capacity() {
    let mgr = AssetManager::new(16);
    let mut cache = mgr.inner.write();
    let sheet = Arc::new(DecodedSpriteSheet {
        path: "test".into(),
        width: 1,
        height: 1,
        rgba: vec![255; 4],
        meta: DmiMetadata {
            version: "4.0".into(),
            width: 1,
            height: 1,
            states: Default::default(),
            total_frames: 1,
        },
    });
    for i in 0..16 {
        cache.put_sheet(i.to_string(), sheet.clone(), true);
    }
    drop(cache);
    assert!(mgr.get_or_request("0").is_some());
    let mut cache = mgr.inner.write();
    cache.put_sheet("16".to_owned(), sheet, true);
    assert_eq!(cache.sheets_bytes, 16 * 4);
    assert!(cache.sheets.contains("0") && !cache.sheets.contains("1"));
}

#[test]
fn take_loaded_fonts_atomic_guard_and_deferred_eviction_buffers() {
    let mgr = AssetManager::new(16);
    assert!(!mgr.has_ready_fonts.load(Ordering::Acquire));
    assert!(mgr.take_loaded_fonts().is_empty());

    // Pushing a ready font sets the atomic guard; taking drains and resets it lock-free.
    {
        let mut inner = mgr.inner.write();
        inner.ready_fonts.push(LoadedFontResource {
            path: "fonts/test.ttf".into(),
            name: "test".into(),
            aliases: vec!["test".into()],
            bytes: vec![1, 2, 3, 4],
        });
        mgr.has_ready_fonts.store(true, Ordering::Release);
    }
    assert!(mgr.has_ready_fonts.load(Ordering::Acquire));
    let taken = mgr.take_loaded_fonts();
    assert_eq!(taken.len(), 1);
    assert!(!mgr.has_ready_fonts.load(Ordering::Acquire));
    assert!(mgr.take_loaded_fonts().is_empty());

    // `put_sheet_deferred` collects evicted sheets for dropping OUTSIDE the write lock.
    let mut cache = mgr.inner.write();
    cache.max_ram_bytes = 10 * 4;
    let mk = |name: &str| {
        Arc::new(DecodedSpriteSheet {
            path: name.into(),
            width: 1,
            height: 1,
            rgba: vec![255; 4],
            meta: DmiMetadata {
                version: "4.0".into(),
                width: 1,
                height: 1,
                states: Default::default(),
                total_frames: 1,
            },
        })
    };
    let mut evicted = Vec::new();
    for i in 0..14 {
        cache.put_sheet_deferred(
            format!("s{i}.dmi"),
            mk(&format!("s{i}.dmi")),
            SheetCacheMeta::default(),
            true,
            &mut evicted,
        );
    }
    drop(cache);
    assert_eq!(evicted.len(), 4);
    drop(evicted);
}

#[test]
fn disk_cache_versioned_entries_invalidate_legacy_and_mismatched_rsc_versions() {
    let dir = tests::unique_temp_dir("disk_cache_ver");
    let dc = DiskCache::new(dir.clone(), 8 * 1024 * 1024);
    let base = "https://station.example.org";
    let path = "modular_zzplurt/icons/obj/service/bureaucracy.dmi";

    // Legacy untagged `.bin` (written by older clients before version headers existed).
    dc.put(base, "rsc", path, false, b"old-dmi-v1");
    // Older servers (no manifest => expected_ver = None) still get a disk hit.
    assert_eq!(
        dc.get_with_version(base, "rsc", path, false, None),
        Some((b"old-dmi-v1".to_vec(), None))
    );
    // Once a server provides a manifest version, the untagged legacy entry is evicted as stale!
    assert_eq!(dc.get_with_version(base, "rsc", path, false, Some(42)), None);

    // Writing with version 42 hits for expected_ver = Some(42) and None, but misses for 99.
    dc.put_with_version(base, "rsc", path, false, Some(42), b"new-dmi-v2");
    assert_eq!(
        dc.get_with_version(base, "rsc", path, false, Some(42)),
        Some((b"new-dmi-v2".to_vec(), Some(42)))
    );
    assert_eq!(
        dc.get_with_version(base, "rsc", path, false, None),
        Some((b"new-dmi-v2".to_vec(), Some(42)))
    );
    assert_eq!(dc.get_with_version(base, "rsc", path, false, Some(99)), None);

    // Manifest save/load roundtrip + clear_all removes everything cleanly.
    dc.save_manifest(base, b"DMRM\x01\x00\x00\x00\x00\x00\x00\x00", Some("\"etag-1\""));
    assert_eq!(
        dc.load_manifest(base),
        Some((
            b"DMRM\x01\x00\x00\x00\x00\x00\x00\x00".to_vec(),
            Some("\"etag-1\"".to_string())
        ))
    );
    dc.clear_all();
    assert!(dc.load_manifest(base).is_none());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn stale_disk_dmi_self_heals_via_manifest_and_missing_state_refresh() {
    use std::io::Write as _;

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xedb8_8320 & mask);
            }
        }
        !crc
    }

    fn make_dmi_png(states: &[&str]) -> Vec<u8> {
        let mut img = image::RgbaImage::new(32 * states.len().max(1) as u32, 32);
        for p in img.pixels_mut() {
            *p = image::Rgba([40, 180, 160, 255]);
        }
        let mut png_bytes = Vec::new();
        {
            let enc = image::codecs::png::PngEncoder::new(&mut png_bytes);
            image::ImageEncoder::write_image(
                enc,
                img.as_raw(),
                img.width(),
                img.height(),
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        }
        // Inject a standard `tEXt` DMI `Description` chunk right before `IEND` (last 12 bytes).
        let mut desc = String::from("# BEGIN DMI\nversion = 4.0\n\twidth = 32\n\theight = 32\n");
        for s in states {
            desc.push_str(&format!("state = \"{s}\"\n\tdirs = 1\n\tframes = 1\n"));
        }
        desc.push_str("# END DMI\n");
        let mut chunk_data = Vec::from(&b"Description\0"[..]);
        chunk_data.extend_from_slice(desc.as_bytes());
        let mut text_chunk = Vec::with_capacity(12 + chunk_data.len());
        text_chunk.extend_from_slice(&(chunk_data.len() as u32).to_be_bytes());
        let mut crc_input = Vec::with_capacity(4 + chunk_data.len());
        crc_input.extend_from_slice(b"tEXt");
        crc_input.extend_from_slice(&chunk_data);
        text_chunk.extend_from_slice(&crc_input);
        text_chunk.extend_from_slice(&crc32(&crc_input).to_be_bytes());

        let split = png_bytes.len() - 12;
        let mut out = Vec::with_capacity(png_bytes.len() + text_chunk.len());
        out.extend_from_slice(&png_bytes[..split]);
        out.extend_from_slice(&text_chunk);
        out.extend_from_slice(&png_bytes[split..]);
        out
    }

    let old_dmi = make_dmi_png(&["stamp-nanotrasen", "stamp-centcom"]);
    let new_dmi = make_dmi_png(&["stamp-nanotrasen", "stamp-centcom", "stamp-ntc"]);

    // Minimal HTTP server returning `new_dmi` for `/rsc/...` and counting requests.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let http_hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hits_srv = Arc::clone(&http_hits);
    let body_srv = new_dmi.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut buf = [0u8; 2048];
            let _ = std::io::Read::read(&mut stream, &mut buf);
            hits_srv.fetch_add(1, Ordering::SeqCst);
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body_srv.len()
            );
            let _ = stream.write_all(hdr.as_bytes());
            let _ = stream.write_all(&body_srv);
            let _ = stream.flush();
        }
    });

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let ep = ServerEndpoint {
        http_base: format!("http://{addr}/"),
        ws_base: format!("ws://{addr}/"),
        ws_port_override: None,
        display_host: format!("{addr}"),
        secure: false,
    };
    let path = "modular_zzplurt/icons/obj/service/bureaucracy.dmi";

    // Case 1: Missing-state self-heal against a legacy server (no `/rsc-manifest`).
    let cache_dir1 = tests::unique_temp_dir("self_heal_legacy");
    let seed_dc = DiskCache::new(cache_dir1.clone(), 8 * 1024 * 1024);
    seed_dc.put(&ep.http_base, "rsc", path, false, &old_dmi);

    let mgr1 = AssetManager::with_disk_cache_dir(32, Some(cache_dir1.clone()), 8 * 1024 * 1024);
    mgr1.attach_endpoint(rt.handle(), ep.clone());
    assert!(mgr1.get_or_request(path).is_none());
    let deadline = Instant::now() + Duration::from_secs(3);
    let sheet_v1 = loop {
        if let Some(s) = mgr1.get_or_request(path) {
            break s;
        }
        assert!(Instant::now() < deadline, "timed out loading legacy disk DMI");
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(!sheet_v1.meta.states.contains_key("stamp-ntc"));
    assert_eq!(http_hits.load(Ordering::SeqCst), 0);

    let inv0 = mgr1.invalidation_generation();
    assert!(mgr1.maybe_refresh_missing_state(path, "stamp-ntc"));
    assert!(mgr1.invalidation_generation() > inv0);
    // Repeated calls for a genuinely missing state must NOT trigger another refresh.
    assert!(!mgr1.maybe_refresh_missing_state(path, "nonexistent-state"));

    let deadline = Instant::now() + Duration::from_secs(3);
    let sheet_v2 = loop {
        if let Some(s) = mgr1.get_or_request(path) {
            if s.meta.states.contains_key("stamp-ntc") {
                break s;
            }
        }
        assert!(Instant::now() < deadline, "timed out self-healing updated DMI");
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(sheet_v2.meta.states.contains_key("stamp-ntc"));
    assert_eq!(http_hits.load(Ordering::SeqCst), 1);

    // Case 2: Applying `/rsc-manifest` evicts an already-loaded stale disk DMI immediately.
    let cache_dir2 = tests::unique_temp_dir("self_heal_manifest");
    let seed_dc2 = DiskCache::new(cache_dir2.clone(), 8 * 1024 * 1024);
    seed_dc2.put_with_version(&ep.http_base, "rsc", path, false, Some(100), &old_dmi);

    let mgr2 = AssetManager::with_disk_cache_dir(32, Some(cache_dir2.clone()), 8 * 1024 * 1024);
    mgr2.attach_endpoint(rt.handle(), ep.clone());
    let _ = mgr2.get_or_request(path);
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if mgr2.get_or_request(path).is_some() {
            break;
        }
        assert!(Instant::now() < deadline, "timed out loading v100 disk DMI");
        std::thread::sleep(Duration::from_millis(10));
    }
    let inv_before = mgr2.invalidation_generation();
    let manifest = Arc::new(RscManifest::from_entries(&[(path, 200)]));
    let evicted = mgr2.apply_rsc_manifest(&ep.http_base, manifest);
    assert_eq!(evicted, 1);
    assert!(mgr2.invalidation_generation() > inv_before);

    let deadline = Instant::now() + Duration::from_secs(3);
    let refreshed = loop {
        if let Some(s) = mgr2.get_or_request(path) {
            if s.meta.states.contains_key("stamp-ntc") {
                break s;
            }
        }
        assert!(Instant::now() < deadline, "timed out reloading manifest-invalidated DMI");
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(refreshed.meta.states.contains_key("stamp-ntc"));
    assert_eq!(http_hits.load(Ordering::SeqCst), 2);

    // Case 3: A disk-cached DMI already verified against `/rsc-manifest` must NEVER trigger
    // `maybe_refresh_missing_state()` for a game-side missing `icon_state` (no HTTP re-fetch,
    // no eviction, and no invalidation delta).
    let cache_dir3 = tests::unique_temp_dir("self_heal_manifest_verified");
    let seed_dc3 = DiskCache::new(cache_dir3.clone(), 8 * 1024 * 1024);
    seed_dc3.put_with_version(&ep.http_base, "rsc", path, false, Some(200), &new_dmi);

    let mgr3 = AssetManager::with_disk_cache_dir(32, Some(cache_dir3.clone()), 8 * 1024 * 1024);
    mgr3.attach_endpoint(rt.handle(), ep.clone());
    let manifest3 = Arc::new(RscManifest::from_entries(&[(path, 200)]));
    assert_eq!(mgr3.apply_rsc_manifest(&ep.http_base, manifest3), 0);
    let _ = mgr3.get_or_request(path);
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if mgr3.get_or_request(path).is_some() {
            break;
        }
        assert!(Instant::now() < deadline, "timed out loading verified v200 disk DMI");
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut cursor3 = mgr3.invalidation_generation();
    assert!(
        !mgr3.maybe_refresh_missing_state(path, "nonexistent-game-state"),
        "manifest-verified disk DMI must not re-fetch or invalidate on missing icon_state"
    );
    assert_eq!(
        mgr3.take_invalidation_delta(&mut cursor3),
        AssetInvalidationDelta::None
    );
    assert_eq!(http_hits.load(Ordering::SeqCst), 2);

    // Case 4: Granular per-path invalidation emits `Paths(...)` (not `Full`), while `clear()`
    // emits `Full`.
    let mut cursor4 = mgr3.invalidation_generation();
    mgr3.invalidate_paths(&[path.to_string()]);
    assert_eq!(
        mgr3.take_invalidation_delta(&mut cursor4),
        AssetInvalidationDelta::Paths(vec![path.to_string()])
    );
    assert_eq!(
        mgr3.take_invalidation_delta(&mut cursor4),
        AssetInvalidationDelta::None
    );
    mgr3.clear();
    assert_eq!(
        mgr3.take_invalidation_delta(&mut cursor4),
        AssetInvalidationDelta::Full
    );

    let _ = fs::remove_dir_all(cache_dir1);
    let _ = fs::remove_dir_all(cache_dir2);
    let _ = fs::remove_dir_all(cache_dir3);
}

#[test]
fn evicted_sheet_retains_compact_hit_mask_until_invalidated() {
    let mgr = AssetManager::with_disk_cache_dir(32, None, 0);
    // Insert a 480x480 HUD sheet (~900 KiB) plus 10 filler sheets (~512 KiB each = 5.1 MiB)
    // so reducing the RAM budget to 4 MiB evicts the oldest HUD sheet from CPU RGBA RAM.
    let mut hud_rgba = vec![0u8; 480 * 480 * 4];
    for y in 0..480usize {
        for x in 0..480usize {
            // Leave a transparent notch at top-left (0, 0) and make the rest opaque.
            let alpha = if x == 0 && y == 0 { 0 } else { 1 };
            let idx = (y * 480 + x) * 4;
            hud_rgba[idx + 3] = alpha;
        }
    }
    let hud_path = "icons/hud/screen_full.dmi";
    mgr.insert_sheet(DecodedSpriteSheet {
        path: hud_path.into(),
        width: 480,
        height: 480,
        rgba: hud_rgba,
        meta: DmiMetadata {
            version: "4.0".into(),
            width: 480,
            height: 480,
            states: Default::default(),
            total_frames: 1,
        },
    });
    for i in 0..10 {
        mgr.insert_sheet(DecodedSpriteSheet {
            path: format!("icons/filler_{i}.dmi"),
            width: 384,
            height: 384,
            rgba: vec![255u8; 384 * 384 * 4],
            meta: DmiMetadata {
                version: "4.0".into(),
                width: 32,
                height: 32,
                states: Default::default(),
                total_frames: 1,
            },
        });
    }

    // Trigger RAM budget eviction (minimum clamp is 4 MiB).
    mgr.set_ram_budget_bytes(4 * 1024 * 1024);

    // Full RGBA sheet is evicted from `sheets`, yet `get_hit_sheet_or_request` still serves
    // the compact 1-bit `SpriteHitMask` without triggering a re-fetch!
    assert!(
        mgr.inner.read().sheets.peek(hud_path).is_none(),
        "HUD RGBA sheet should have been evicted from CPU RAM"
    );
    let hit = mgr
        .get_hit_sheet_or_request(hud_path)
        .expect("evicted HUD sheet must stay hit-testable via SpriteHitMask");
    match &hit {
        HitTestSheet::Mask(mask) => {
            assert_eq!((mask.meta.width, mask.meta.height), (480, 480));
            assert!(!mask.pixel_opaque(0, 0));
            assert!(mask.pixel_opaque(240, 240));
            assert!(mask.byte_len() < 32 * 1024, "1-bit mask should be ~28.8 KiB");
        }
        HitTestSheet::Full(_) => panic!("expected compact Mask fallback after RGBA eviction"),
    }
    assert!(
        !mgr.inner.read().in_flight.contains(hud_path),
        "hit mask fallback must not trigger redundant re-fetch thrashing"
    );

    // Explicit invalidation clears the retained hit mask cleanly.
    mgr.invalidate_paths(&[hud_path.to_string()]);
    assert!(mgr.inner.read().hit_masks.peek(hud_path).is_none());
}

#[test]
fn tiny_sheets_survive_ram_budget_eviction_while_large_sheets_evict() {
    let mgr = AssetManager::new(64);
    let make_sheet = |path: &str, w: u32, h: u32| DecodedSpriteSheet {
        path: path.into(),
        width: w,
        height: h,
        rgba: vec![255u8; (w as usize) * (h as usize) * 4],
        meta: DmiMetadata {
            version: "4.0".into(),
            width: w.min(32),
            height: h.min(32),
            states: Default::default(),
            total_frames: 1,
        },
    };

    // 1. Insert tiny critical lighting sheet (~1.5 KiB <= 64 KiB) FIRST so it sits at the LRU tail.
    let light_path = "icons/effects/lighting_object.dmi";
    mgr.insert_sheet(DecodedSpriteSheet {
        path: light_path.into(),
        width: 32,
        height: 12,
        rgba: vec![255u8; 32 * 12 * 4], // 1,536 bytes
        meta: DmiMetadata {
            version: "4.0".into(),
            width: 32,
            height: 12,
            states: Default::default(),
            total_frames: 1,
        },
    });
    // Also insert a 128x128 (64 KiB exact boundary) tiny effect sheet.
    let boundary_path = "icons/effects/boundary_64k.dmi";
    mgr.insert_sheet(make_sheet(boundary_path, 128, 128));

    // Insert a large active sliced mega-DMI that we will keep warm via `touch_path`.
    let hair_path = "icons/mob/human_hair.dmi";
    mgr.insert_sheet(make_sheet(hair_path, 512, 512)); // 1 MiB

    // Insert 12 large 512x512 sheets (12 MiB total) to overflow a 4 MiB RAM budget.
    for i in 0..12 {
        mgr.insert_sheet(make_sheet(&format!("icons/large/room_{i}.dmi"), 512, 512));
    }
    mgr.touch_path(hair_path);
    mgr.touch_paths(["icons/nonexistent_never_queued.dmi"]);
    assert!(
        !mgr.inner.read().in_flight.contains("icons/nonexistent_never_queued.dmi"),
        "touch_paths must never enqueue fetches for absent paths"
    );

    // Enforce tight 4 MiB budget: old large room sheets must evict, while tiny sheets and the
    // touched active sliced hair mega-DMI must remain resident in CPU RAM.
    mgr.set_ram_budget_bytes(4 * 1024 * 1024);
    {
        let guard = mgr.inner.read();
        assert!(
            guard.sheets.peek(light_path).is_some(),
            "1.5 KiB lighting_object.dmi must survive CPU RAM eviction"
        );
        assert!(
            guard.sheets.peek(boundary_path).is_some(),
            "<= 64 KiB boundary sheet must survive CPU RAM eviction"
        );
        assert!(
            guard.sheets.peek(hair_path).is_some(),
            "touched active sliced mega-DMI must survive eviction before cold large sheets"
        );
        assert!(
            guard.sheets.peek("icons/large/room_0.dmi").is_none(),
            "cold large sheet must evict under RAM pressure"
        );
    }

    // 2. Bounded safety cap: when total tiny-sheet bytes exceed `min(8 MiB, max_ram_bytes)`,
    //    tiny sheets MUST evict so pathological scenes cannot OOM.
    let mgr_cap = AssetManager::new(256);
    {
        let mut cache = mgr_cap.inner.write();
        cache.max_ram_bytes = 512 * 1024; // 512 KiB budget
        let mut evicted = Vec::new();
        for i in 0..20 {
            let s = Arc::new(make_sheet(&format!("icons/tiny/t_{i}.dmi"), 128, 128)); // 64 KiB each
            cache.put_sheet_deferred(
                format!("icons/tiny/t_{i}.dmi"),
                s,
                SheetCacheMeta::default(),
                true,
                &mut evicted,
            );
        }
        assert!(
            cache.sheets_bytes <= 512 * 1024,
            "tiny sheets must evict once exceeding the bounded tiny-sheet cap (got {} bytes)",
            cache.sheets_bytes
        );
        assert_eq!(cache.tiny_sheets_bytes, cache.sheets_bytes);
        assert!(!evicted.is_empty());
    }
}

#[test]
fn set_disk_cache_dir_hot_swaps_live_workers_and_bumps_old_epoch() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let dir_a = tests::unique_temp_dir("asset_hotswap_a");
    let dir_b = tests::unique_temp_dir("asset_hotswap_b");
    let png_bytes = tests::tiny_valid_png();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let png_srv = png_bytes.clone();
    let srv = std::thread::spawn(move || {
        for _ in 0..4 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut req_buf = [0u8; 1024];
            let _ = stream.read(&mut req_buf);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                png_srv.len()
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.write_all(&png_srv);
        }
    });

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let ep = ServerEndpoint {
        http_base: format!("http://{addr}/"),
        ws_base: format!("ws://{addr}/"),
        ws_port_override: None,
        display_host: format!("{addr}"),
        secure: false,
    };
    let mgr = AssetManager::with_disk_cache_dir(32, Some(dir_a.clone()), 8 * 1024 * 1024);
    assert_eq!(mgr.disk_cache_dir().as_deref(), Some(dir_a.as_path()));
    let old_cache = Arc::clone(&mgr.disk_slot.read().as_ref().unwrap().cache);
    let old_epoch = old_cache.invalidation_epoch();

    mgr.attach_endpoint(rt.handle(), ep.clone());
    assert!(mgr.get_or_request("icons/first.dmi").is_none());
    let deadline = Instant::now() + Duration::from_secs(5);
    while mgr.get_or_request("icons/first.dmi").is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(mgr.get_or_request("icons/first.dmi").is_some());
    mgr.flush_disk_writes();
    assert!(
        old_cache
            .get(&ep.http_base, "rsc", "icons/first.dmi", false)
            .is_some(),
        "initial fetch must persist into dir_a"
    );

    // Hot-swap disk cache directory WITHOUT re-attaching endpoint!
    mgr.set_disk_cache_dir(Some(dir_b.clone()), 8 * 1024 * 1024);
    assert_eq!(mgr.disk_cache_dir().as_deref(), Some(dir_b.as_path()));
    assert!(
        old_cache.invalidation_epoch() > old_epoch,
        "hot-swap must bump old DiskCache invalidation_epoch"
    );

    assert!(mgr.get_or_request("icons/second.dmi").is_none());
    let deadline2 = Instant::now() + Duration::from_secs(5);
    while mgr.get_or_request("icons/second.dmi").is_none() && Instant::now() < deadline2 {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(mgr.get_or_request("icons/second.dmi").is_some());
    mgr.flush_disk_writes();

    let new_cache = DiskCache::new(dir_b.clone(), 8 * 1024 * 1024);
    assert!(
        new_cache
            .get(&ep.http_base, "rsc", "icons/second.dmi", false)
            .is_some(),
        "post-swap fetch must persist into dir_b"
    );
    assert!(
        old_cache
            .get(&ep.http_base, "rsc", "icons/second.dmi", false)
            .is_none(),
        "post-swap fetch must NOT write into old dir_a"
    );

    mgr.detach();
    drop(srv);
    let _ = fs::remove_dir_all(dir_a);
    let _ = fs::remove_dir_all(dir_b);
}

#[test]
fn disk_cache_hits_proceed_while_all_http_permits_are_blocked() {
    let dir = tests::unique_temp_dir("disk_decoupled_http");
    let png = tests::tiny_valid_png();
    let ep = ServerEndpoint {
        http_base: "http://127.0.0.1:1/".into(),
        ws_base: "ws://127.0.0.1:1/".into(),
        ws_port_override: None,
        display_host: "127.0.0.1:1".into(),
        secure: false,
    };

    // Populate disk cache with 8 sprites.
    let seed = DiskCache::new(dir.clone(), 8 * 1024 * 1024);
    for i in 0..8 {
        seed.put(&ep.http_base, "rsc", &format!("icons/cached_{i}.dmi"), false, &png);
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let mgr = AssetManager::with_disk_cache_dir(64, Some(dir.clone()), 8 * 1024 * 1024);

    // Exhaust ALL 4 sprite HTTP semaphore permits before attaching/requesting!
    let held_permits = rt
        .block_on(async {
            mgr.http_sem_for_test()
                .acquire_many_owned(MAX_CONCURRENT_ASSET_HTTP as u32)
                .await
                .unwrap()
        });
    assert_eq!(mgr.http_sem_for_test().available_permits(), 0);

    mgr.attach_endpoint(rt.handle(), ep);
    for i in 0..8 {
        assert!(mgr.get_or_request(&format!("icons/cached_{i}.dmi")).is_none());
    }

    let deadline = Instant::now() + Duration::from_secs(2);
    while mgr.loaded_count() < 8 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        mgr.loaded_count(),
        8,
        "all DiskCache hits must resolve immediately even when all 4 HTTP permits are blocked!"
    );

    drop(held_permits);
    mgr.detach();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn transient_batch_failure_skips_serial_fallback_and_shrinks_batch_size() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    // Verify BatchAdaptiveState progression directly (`32 -> 16 -> 8 -> 4 -> 1` and recovery).
    let state = BatchAdaptiveState::new();
    assert_eq!(state.effective_batch_size(), 32);
    assert_eq!(state.record_batch_transient(), 16);
    assert_eq!(state.record_batch_transient(), 8);
    assert_eq!(state.record_batch_transient(), 4);
    assert_eq!(state.record_batch_transient(), 1);
    assert_eq!(state.record_batch_transient(), 1);
    for _ in 0..4 {
        state.record_single_success();
    }
    assert_eq!(state.effective_batch_size(), 4);
    for _ in 0..2 {
        state.record_batch_success();
    }
    assert_eq!(state.effective_batch_size(), 8);
    for _ in 0..2 {
        state.record_batch_success();
    }
    assert_eq!(state.effective_batch_size(), 16);
    for _ in 0..2 {
        state.record_batch_success();
    }
    assert_eq!(state.effective_batch_size(), 32);

    // Live mock server returning 503 on `/rsc-batch` and counting `/rsc-batch` vs `/rsc/`.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let batch_hits = Arc::new(AtomicUsize::new(0));
    let single_hits = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let batch_hits_srv = Arc::clone(&batch_hits);
    let single_hits_srv = Arc::clone(&single_hits);
    let stop_srv = Arc::clone(&stop);

    listener.set_nonblocking(true).unwrap();
    let srv = std::thread::spawn(move || {
        while !stop_srv.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    let _ = reader.read_line(&mut line);
                    let target = line.split_whitespace().nth(1).unwrap_or("");
                    if target.starts_with("/rsc-batch") {
                        batch_hits_srv.fetch_add(1, Ordering::SeqCst);
                    } else if target.starts_with("/rsc/") {
                        single_hits_srv.fetch_add(1, Ordering::SeqCst);
                    }
                    let resp = "HTTP/1.1 503 Service Unavailable\r\nRetry-After: 5\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let ep = ServerEndpoint {
        http_base: format!("http://{addr}/"),
        ws_base: format!("ws://{addr}/"),
        ws_port_override: None,
        display_host: addr.to_string(),
        secure: false,
    };
    let mgr = AssetManager::with_disk_cache_dir(64, None, 0);
    mgr.attach_endpoint(rt.handle(), ep);

    for i in 0..16 {
        let _ = mgr.get_or_request(&format!("icons/burst_{i:02}.dmi"));
    }

    let deadline = Instant::now() + Duration::from_secs(3);
    while (mgr.failed_count() < 16 || mgr.in_flight_count() > 0) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(mgr.failed_count(), 16);
    assert_eq!(mgr.in_flight_count(), 0);
    assert!(
        batch_hits.load(Ordering::SeqCst) >= 1,
        "expected /rsc-batch request"
    );
    assert_eq!(
        single_hits.load(Ordering::SeqCst),
        0,
        "transient /rsc-batch 503 MUST NOT fall back to 16 serial /rsc/ calls!"
    );
    assert!(
        mgr.effective_batch_size_for_test() < MAX_SPRITE_BATCH_SIZE,
        "transient /rsc-batch failure must shrink effective_batch_size (got {})",
        mgr.effective_batch_size_for_test()
    );
    let next_retry = mgr
        .next_retry_at()
        .expect("transiently failed sprites must expose next_retry_at()");
    // Server sent `Retry-After: 5`, so deadline must be > 3s from now.
    assert!(
        next_retry.saturating_duration_since(Instant::now()) >= Duration::from_secs(3),
        "next_retry_at must honor server Retry-After header"
    );

    mgr.detach();
    stop.store(true, Ordering::Relaxed);
    let _ = srv.join();
}

#[test]
fn transient_failure_auto_recovers_via_retry_wakeup_while_permanent_404_does_not() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    let png = tests::tiny_valid_png();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let batch_attempt = Arc::new(AtomicUsize::new(0));
    let batch_attempt_srv = Arc::clone(&batch_attempt);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let png_srv = png.clone();

    listener.set_nonblocking(true).unwrap();
    let srv = std::thread::spawn(move || {
        while !stop_srv.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    let _ = reader.read_line(&mut line);
                    let target = line.split_whitespace().nth(1).unwrap_or("");
                    if target.starts_with("/rsc-batch") {
                        let attempt = batch_attempt_srv.fetch_add(1, Ordering::SeqCst);
                        if attempt == 0 {
                            let resp = "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                            let _ = stream.write_all(resp.as_bytes());
                        } else {
                            let count = target.matches("path=").count();
                            let mut body = Vec::new();
                            for _ in 0..count {
                                body.extend_from_slice(&(png_srv.len() as u32).to_le_bytes());
                                body.extend_from_slice(&png_srv);
                            }
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(resp.as_bytes());
                            let _ = stream.write_all(&body);
                        }
                    } else if target.contains("definitely_missing.dmi") {
                        let resp =
                            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = stream.write_all(resp.as_bytes());
                    } else {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            png_srv.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(&png_srv);
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let ep = ServerEndpoint {
        http_base: format!("http://{addr}/"),
        ws_base: format!("ws://{addr}/"),
        ws_port_override: None,
        display_host: addr.to_string(),
        secure: false,
    };
    let mgr = AssetManager::with_disk_cache_dir(64, None, 0);
    mgr.attach_endpoint(rt.handle(), ep);

    // 1. Permanent 404 must NOT appear in `next_retry_at()`.
    let _ = mgr.get_or_request("icons/definitely_missing.dmi");
    let d404 = Instant::now() + Duration::from_secs(2);
    while !mgr.is_failed("icons/definitely_missing.dmi") && Instant::now() < d404 {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(mgr.is_failed("icons/definitely_missing.dmi"));
    assert!(
        mgr.next_retry_at().is_none(),
        "permanent 404 must not schedule retry wakeups"
    );

    // 2. Transient 503 burst (requested ONCE, never re-requested by caller) MUST self-heal
    //    automatically via the retry wakeup timer after ~1s backoff!
    for i in 0..4 {
        let _ = mgr.get_or_request(&format!("icons/recover_{i}.dmi"));
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while mgr.loaded_count() < 4 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        mgr.loaded_count(),
        4,
        "transiently failed sprites must auto-recover after backoff without caller re-requesting"
    );
    assert!(
        mgr.next_retry_at().is_none(),
        "all transient retries recovered; next_retry_at must return None"
    );

    mgr.detach();
    stop.store(true, Ordering::Relaxed);
    let _ = srv.join();
}

#[test]
fn in_flight_raii_guard_cleans_up_on_drop_and_detached_requests_do_not_leak() {
    let mgr = AssetManager::with_disk_cache_dir(32, None, 0);

    // Calling get_or_request while detached must NEVER leak into `in_flight`.
    assert!(mgr.get_or_request("icons/before_attach.dmi").is_none());
    assert!(!mgr.is_in_flight("icons/before_attach.dmi"));
    assert_eq!(mgr.in_flight_count(), 0);

    // RAII InFlightGuard cleans up automatically when dropped (panic / early exit / cancel).
    {
        let mut g = mgr.inner.write();
        g.in_flight.insert("icons/panic_a.dmi".into());
        g.in_flight.insert("icons/panic_b.dmi".into());
        g.fonts_in_flight.insert("fonts/panic.ttf".into());
    }
    assert_eq!(mgr.in_flight_count(), 2);
    {
        let _sprite_guard = InFlightGuard::new(
            Arc::clone(&mgr.inner),
            vec!["icons/panic_a.dmi".into(), "icons/panic_b.dmi".into()],
            false,
        );
        let _font_guard = InFlightGuard::new(
            Arc::clone(&mgr.inner),
            vec!["fonts/panic.ttf".into()],
            true,
        );
    }
    assert_eq!(mgr.in_flight_count(), 0);
    assert!(mgr.inner.read().fonts_in_flight.is_empty());
}

#[test]
fn batch_path_filtering_query_cap_percent20_and_disk_queue_hardening() {
    // 1. Path eligibility filtering mirrors server/src/net.rs + client/src/sprites.ts.
    assert!(is_batch_eligible_path("icons/mob/human.dmi"));
    assert!(is_batch_eligible_path("icons/mob/Human Head.DMI"));
    assert!(is_batch_eligible_path("icons/ui/panel.PNG"));
    assert!(!is_batch_eligible_path("icons/anim.gif"));
    assert!(!is_batch_eligible_path("icons/photo.jpg"));
    assert!(!is_batch_eligible_path("icons/mob/human.dmi?v=2"));
    assert!(!is_batch_eligible_path("icons\\mob\\human.dmi"));
    assert!(!is_batch_eligible_path("C:icons/mob/human.dmi"));
    assert!(!is_batch_eligible_path("/icons/mob/human.dmi"));
    assert!(!is_batch_eligible_path("icons//mob/human.dmi"));
    assert!(!is_batch_eligible_path("icons/../mob/human.dmi"));

    // 2. Query byte cap slices batches strictly <= MAX_BATCH_QUERY_BYTES (6800 < 7000 server limit).
    let mut batchable = VecDeque::new();
    let mut singles = VecDeque::new();
    singles.push_back("icons/non_batch.gif".to_string());
    for i in 0..30 {
        // Each encoded param is ~300 bytes -> 30 * 300 = 9000 > 6800 -> must split into >= 2 batches.
        batchable.push_back(format!(
            "icons/long_dir/{}_sprite_{i:02}.dmi",
            "a".repeat(270)
        ));
    }
    let first = pop_next_http_dispatch(&mut batchable, &mut singles, 32, false).unwrap();
    assert_eq!(first, (vec!["icons/non_batch.gif".to_string()], false));

    let mut total_sliced = 0usize;
    let mut batch_count = 0usize;
    while let Some((paths, use_batch)) =
        pop_next_http_dispatch(&mut batchable, &mut singles, 32, false)
    {
        assert!(use_batch);
        let q = crate::protocol::http::encode_batch_query(&paths);
        assert!(
            q.len() <= MAX_BATCH_QUERY_BYTES,
            "sliced batch query {} exceeded MAX_BATCH_QUERY_BYTES ({})",
            q.len(),
            MAX_BATCH_QUERY_BYTES
        );
        total_sliced += paths.len();
        batch_count += 1;
    }
    assert_eq!(total_sliced, 30);
    assert!(batch_count >= 2);

    // 3. Hardened DiskWriteQueue depth & Windows Defender rename backoff window.
    assert_eq!(MAX_DISK_WRITE_QUEUE, 2048);
    assert_eq!(WINDOWS_RENAME_BACKOFF_MS.len(), 8);
    let total_backoff_ms: u64 = WINDOWS_RENAME_BACKOFF_MS.iter().sum();
    assert!(
        total_backoff_ms >= 600,
        "Windows rename backoff window should cover >=600ms (got {total_backoff_ms}ms)"
    );
}
