use crate::protocol::{HttpClient, ServerEndpoint};
use crate::render::maptext::parse_skin_font_faces;
use crate::scene::dmi::{DmiMetadata, parse_dmi_from_png};
use lru::LruCache;
use parking_lot::{Mutex, RwLock};
use ring::digest::{SHA256, digest};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::{Semaphore, mpsc};

const MAX_ASSET_RETRIES: u32 = 6;
const BASE_RETRY_BACKOFF_MS: u64 = 1_000;
const MAX_RETRY_BACKOFF_MS: u64 = 30_000;

/// Maximum concurrent HTTP requests issued by `AssetManager` (sprites + fonts combined)
/// so burst loads reuse keep-alive connections instead of opening 30+ parallel sockets.
const MAX_CONCURRENT_ASSET_HTTP: usize = 4;
/// Maximum helper threads used by `std::thread::scope` when parallel-decoding an HTTP sprite batch.
const MAX_BATCH_DECODE_THREADS: usize = 4;
/// Bounded queue depth for asynchronous background disk-cache writes (`DiskWriteQueue`).
const MAX_DISK_WRITE_QUEUE: usize = 256;

/// Default persistent on-disk cache budget for sprites & fonts (`<cache_dir>/dmrun-assets/`).
const MAX_ASSET_DISK_CACHE_BYTES: u64 = 512 * 1024 * 1024;
/// Default decoded-RGBA RAM budget for live streamed sprite sheets (`128 MiB`, down from `256 MiB`).
/// Sheets already uploaded into the GPU Mega-Atlas remain resident on GPU, and evicted sheets
/// reload in <2 ms from the persistent local disk cache if a new sub-cell is ever needed.
pub const DEFAULT_ASSET_RAM_BYTES: usize = 128 * 1024 * 1024;
/// Tighter decoded-RGBA RAM budget for `GpuMemoryTier::Low` devices (`64 MiB`).
pub const LOW_VRAM_ASSET_RAM_BYTES: usize = 64 * 1024 * 1024;
/// Upper bound on any single file stored in disk cache (64 MiB).
const MAX_SINGLE_DISK_CACHE_FILE_BYTES: usize = 64 * 1024 * 1024;
/// Cumulative newly written bytes before triggering another background prune pass.
const DISK_PRUNE_WRITE_THRESHOLD_BYTES: u64 = 32 * 1024 * 1024;
/// Stale `.tmp` files older than this are swept during background pruning.
const STALE_TMP_MAX_AGE: Duration = Duration::from_secs(600);

static TMP_WRITE_SEQ: AtomicU64 = AtomicU64::new(1);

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

fn rename_atomic_file(tmp: &Path, dst: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        let mut last_err = None;
        for attempt in 0..=3 {
            match fs::rename(tmp, dst) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    let retryable = is_windows_defender_rename_error(e.raw_os_error());
                    last_err = Some(e);
                    if !retryable || attempt == 3 {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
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
        if let Ok(v) = std::env::var("DMRUN_DISK_CACHE") {
            let trimmed = v.trim();
            if trimmed == "0"
                || trimmed.eq_ignore_ascii_case("false")
                || trimmed.eq_ignore_ascii_case("off")
                || trimmed.eq_ignore_ascii_case("no")
            {
                return None;
            }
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

    pub(crate) fn get(
        &self,
        base_url: &str,
        kind: &str,
        raw_path: &str,
        is_cache_endpoint: bool,
    ) -> Option<Vec<u8>> {
        if !Self::is_cacheable(is_cache_endpoint, raw_path) {
            return None;
        }
        let path = self.entry_path(base_url, kind, raw_path);
        let bytes = fs::read(&path).ok()?;
        if bytes.is_empty() {
            let _ = fs::remove_file(&path);
            return None;
        }
        Some(bytes)
    }

    /// Persist raw bytes atomically. Returns `true` when cumulative writes crossed the
    /// lazy-prune threshold and a background prune should be scheduled.
    pub(crate) fn put(
        &self,
        base_url: &str,
        kind: &str,
        raw_path: &str,
        is_cache_endpoint: bool,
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

        let write_ok = match fs::write(&tmp_path, bytes) {
            Ok(()) => true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Directory was removed externally; refresh cache entry and retry once.
                self.created_dirs.lock().remove(&dir);
                self.ensure_dir(&dir).is_ok() && fs::write(&tmp_path, bytes).is_ok()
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
            .fetch_add(bytes.len() as u64, Ordering::Relaxed)
            .saturating_add(bytes.len() as u64);
        written >= self.prune_trigger_bytes()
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
}

impl FailedAsset {
    fn next(prev: Option<Self>, now: Instant) -> Self {
        let attempts = prev.map_or(1, |p| p.attempts.saturating_add(1));
        let shift = attempts.saturating_sub(1).min(5);
        let delay_ms = (BASE_RETRY_BACKOFF_MS << shift).min(MAX_RETRY_BACKOFF_MS);
        Self {
            attempts,
            retry_after: now + Duration::from_millis(delay_ms),
        }
    }

    fn can_retry(&self, now: Instant) -> bool {
        self.attempts < MAX_ASSET_RETRIES && now >= self.retry_after
    }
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

struct AssetCacheInner {
    attached_http_base: Option<String>,
    // Mark hits without taking a write lock. Eviction promotes recently read
    // entries under the writer lock, in the order established by the LRU.
    sheets: LruCache<String, (Arc<DecodedSpriteSheet>, AtomicBool)>,
    sheets_bytes: usize,
    max_ram_bytes: usize,
    in_flight: HashSet<String>,
    failed: HashMap<String, FailedAsset>,
    fonts_loaded: HashSet<String>,
    fonts_in_flight: HashSet<String>,
    fonts_failed: HashMap<String, FailedAsset>,
    ready_fonts: Vec<LoadedFontResource>,
}

impl AssetCacheInner {
    fn clear_sheets(&mut self) -> Vec<Arc<DecodedSpriteSheet>> {
        let mut removed = Vec::with_capacity(self.sheets.len());
        while let Some((_, (sheet, _))) = self.sheets.pop_lru() {
            removed.push(sheet);
        }
        self.sheets_bytes = 0;
        removed
    }

    fn pop_sheet(&mut self, key: &str) -> Option<Arc<DecodedSpriteSheet>> {
        if let Some((removed, _)) = self.sheets.pop(key) {
            self.sheets_bytes = self.sheets_bytes.saturating_sub(removed.rgba.len());
            Some(removed)
        } else {
            None
        }
    }

    #[cfg(test)]
    fn put_sheet(&mut self, key: String, sheet: Arc<DecodedSpriteSheet>, enforce_byte_budget: bool) {
        let mut evicted = Vec::new();
        self.put_sheet_deferred(key, sheet, enforce_byte_budget, &mut evicted);
    }

    fn put_sheet_deferred(
        &mut self,
        key: String,
        sheet: Arc<DecodedSpriteSheet>,
        enforce_byte_budget: bool,
        evicted: &mut Vec<Arc<DecodedSpriteSheet>>,
    ) {
        let added = sheet.rgba.len();
        if let Some(prev) = self.pop_sheet(&key) {
            evicted.push(prev);
        } else if self.sheets.len() == self.sheets.cap().get() {
            if let Some(cold) = self.evict_cold_sheet() {
                evicted.push(cold);
            }
        }
        self.sheets.put(key, (sheet, AtomicBool::new(false)));
        self.sheets_bytes = self.sheets_bytes.saturating_add(added);
        if enforce_byte_budget {
            self.evict_to_ram_budget(evicted);
        }
    }

    fn evict_cold_sheet(&mut self) -> Option<Arc<DecodedSpriteSheet>> {
        while let Some((key, (sheet, mut touched))) = self.sheets.pop_lru() {
            if !*touched.get_mut() {
                self.sheets_bytes = self.sheets_bytes.saturating_sub(sheet.rgba.len());
                return Some(sheet);
            }
            *touched.get_mut() = false;
            self.sheets.put(key, (sheet, touched));
        }
        None
    }

    fn evict_to_ram_budget(&mut self, evicted: &mut Vec<Arc<DecodedSpriteSheet>>) {
        while self.sheets_bytes > self.max_ram_bytes && self.sheets.len() > 8 {
            if let Some(cold) = self.evict_cold_sheet() {
                evicted.push(cold);
            } else {
                break;
            }
        }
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
                            bytes,
                            epoch,
                            rt,
                        } => {
                            if disk.invalidation_epoch.load(Ordering::Acquire) != epoch {
                                continue;
                            }
                            if disk.put(&base_url, kind, &raw_path, is_cache_endpoint, &bytes) {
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

    fn enqueue(
        &self,
        base_url: String,
        kind: &'static str,
        raw_path: String,
        is_cache_endpoint: bool,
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

#[derive(Clone)]
pub struct AssetManager {
    inner: Arc<RwLock<AssetCacheInner>>,
    revision: Arc<AtomicU64>,
    has_ready_fonts: Arc<AtomicBool>,
    req_tx: Arc<Mutex<Option<mpsc::UnboundedSender<String>>>>,
    font_req_tx: Arc<Mutex<Option<mpsc::UnboundedSender<FontFetchJob>>>>,
    http: HttpClient,
    http_sem: Arc<Semaphore>,
    disk_cache: Option<Arc<DiskCache>>,
    disk_writer: Option<Arc<DiskWriteQueue>>,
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
        Self::with_disk_cache_inner(capacity, disk_cache)
    }

    /// Construct an `AssetManager` backed by an explicit disk cache directory and byte budget
    /// (or `None` to disable disk caching).
    pub fn with_disk_cache_dir(
        capacity: usize,
        cache_dir: Option<PathBuf>,
        max_disk_bytes: u64,
    ) -> Self {
        let disk_cache = cache_dir.map(|dir| Arc::new(DiskCache::new(dir, max_disk_bytes)));
        Self::with_disk_cache_inner(capacity, disk_cache)
    }

    fn with_disk_cache_inner(capacity: usize, disk_cache: Option<Arc<DiskCache>>) -> Self {
        let cap = NonZeroUsize::new(capacity.max(16)).expect("non-zero cache capacity");
        let disk_writer = disk_cache
            .as_ref()
            .map(|dc| Arc::new(DiskWriteQueue::new(Arc::clone(dc))));
        Self {
            inner: Arc::new(RwLock::new(AssetCacheInner {
                attached_http_base: None,
                sheets: LruCache::new(cap),
                sheets_bytes: 0,
                max_ram_bytes: DEFAULT_ASSET_RAM_BYTES,
                in_flight: HashSet::new(),
                failed: HashMap::new(),
                fonts_loaded: HashSet::new(),
                fonts_in_flight: HashSet::new(),
                fonts_failed: HashMap::new(),
                ready_fonts: Vec::new(),
            })),
            revision: Arc::new(AtomicU64::new(1)),
            has_ready_fonts: Arc::new(AtomicBool::new(false)),
            req_tx: Arc::new(Mutex::new(None)),
            font_req_tx: Arc::new(Mutex::new(None)),
            http: HttpClient::new(),
            http_sem: Arc::new(Semaphore::new(MAX_CONCURRENT_ASSET_HTTP)),
            disk_cache,
            disk_writer,
        }
    }

    #[cfg(test)]
    pub(crate) fn flush_disk_writes(&self) {
        if let Some(writer) = &self.disk_writer {
            writer.flush();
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
                guard.fonts_loaded.clear();
                guard.ready_fonts.clear();
                self.has_ready_fonts.store(false, Ordering::Release);
                self.revision.fetch_add(1, Ordering::Relaxed);
            }
            // Drop stale in-flight & failure backoff markers from previous channels so any
            // interrupted downloads retry cleanly on the newly spawned workers.
            guard.in_flight.clear();
            guard.failed.clear();
            guard.fonts_in_flight.clear();
            guard.fonts_failed.clear();
            guard.attached_http_base = Some(endpoint.http_base.clone());
        }
        drop(cleared_sheets);

        if let Some(dc) = &self.disk_cache {
            dc.maybe_schedule_prune(rt, true);
        }

        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let (font_tx, mut font_rx) = mpsc::unbounded_channel::<FontFetchJob>();
        *self.req_tx.lock() = Some(tx);
        *self.font_req_tx.lock() = Some(font_tx);

        let inner = Arc::clone(&self.inner);
        let revision = Arc::clone(&self.revision);
        let http_sprites = self.http.clone();
        let ep_sprites = endpoint.clone();
        let sem_sprites = Arc::clone(&self.http_sem);
        let dc_sprites = self.disk_cache.clone();
        let dw_sprites = self.disk_writer.clone();
        let rt_sprites = rt.clone();

        rt.spawn(async move {
            while let Some(first) = rx.recv().await {
                // Coalesce burst requests up to 32 paths into a single `/rsc-batch` round-trip.
                let mut batch = vec![first];
                while batch.len() < 32 {
                    match rx.try_recv() {
                        Ok(p) => batch.push(p),
                        Err(_) => break,
                    }
                }

                // Serve persistent disk-cache hits first without consuming an HTTP permit.
                let missed = if let Some(dc) = dc_sprites.clone() {
                    let ep_disk = ep_sprites.clone();
                    let inner_disk = Arc::clone(&inner);
                    let rev_disk = Arc::clone(&revision);
                    match tokio::task::spawn_blocking(move || {
                        load_batch_from_disk_blocking(&dc, &ep_disk, batch, &inner_disk, &rev_disk)
                    })
                    .await
                    {
                        Ok(rem) => rem,
                        Err(_) => continue,
                    }
                } else {
                    batch
                };
                if missed.is_empty() {
                    continue;
                }

                // Bound concurrent HTTP requests across sprites & fonts via shared Semaphore.
                // The permit is dropped inside `load_batch_http_blocking` right after network
                // bytes arrive — NEVER held across parallel CPU decoding or disk writes!
                let Ok(permit) = Arc::clone(&sem_sprites).acquire_owned().await else {
                    break;
                };
                let http_cl = http_sprites.clone();
                let ep_cl = ep_sprites.clone();
                let inner_cl = Arc::clone(&inner);
                let rev_cl = Arc::clone(&revision);
                let dw_cl = dw_sprites.clone();
                let rt_cl = rt_sprites.clone();

                tokio::task::spawn_blocking(move || {
                    load_batch_http_blocking(
                        &http_cl,
                        &ep_cl,
                        &missed,
                        &inner_cl,
                        &rev_cl,
                        permit,
                        dw_cl.as_deref(),
                        &rt_cl,
                    );
                });
            }
        });

        let inner_fonts = Arc::clone(&self.inner);
        let revision_fonts = Arc::clone(&self.revision);
        let ready_fonts_flag = Arc::clone(&self.has_ready_fonts);
        let http_fonts = self.http.clone();
        let sem_fonts = Arc::clone(&self.http_sem);
        let dc_fonts = self.disk_cache.clone();
        let dw_fonts = self.disk_writer.clone();
        let rt_fonts = rt.clone();
        rt.spawn(async move {
            while let Some(job) = font_rx.recv().await {
                if let Some(dc) = dc_fonts.clone() {
                    let ep_disk = endpoint.clone();
                    let inner_disk = Arc::clone(&inner_fonts);
                    let rev_disk = Arc::clone(&revision_fonts);
                    let flag_disk = Arc::clone(&ready_fonts_flag);
                    let job_disk = job.clone();
                    if let Ok(true) = tokio::task::spawn_blocking(move || {
                        try_load_font_from_disk_blocking(
                            &dc,
                            &ep_disk,
                            job_disk,
                            &inner_disk,
                            &rev_disk,
                            &flag_disk,
                        )
                    })
                    .await
                    {
                        continue;
                    }
                }

                let Ok(permit) = Arc::clone(&sem_fonts).acquire_owned().await else {
                    break;
                };
                let http_cl = http_fonts.clone();
                let ep_cl = endpoint.clone();
                let inner_cl = Arc::clone(&inner_fonts);
                let rev_cl = Arc::clone(&revision_fonts);
                let flag_cl = Arc::clone(&ready_fonts_flag);
                let dw_cl = dw_fonts.clone();
                let rt_cl = rt_fonts.clone();
                tokio::task::spawn_blocking(move || {
                    load_font_http_blocking(
                        &http_cl,
                        &ep_cl,
                        job,
                        &inner_cl,
                        &rev_cl,
                        &flag_cl,
                        permit,
                        dw_cl.as_deref(),
                        &rt_cl,
                    );
                });
            }
        });
    }

    pub fn detach(&self) {
        *self.req_tx.lock() = None;
        *self.font_req_tx.lock() = None;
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
            guard.fonts_in_flight.clear();
            guard.fonts_failed.clear();
            guard.ready_fonts.clear();
            self.has_ready_fonts.store(false, Ordering::Release);
            self.revision.fetch_add(1, Ordering::Relaxed);
            cleared
        };
        drop(cleared_sheets);
    }

    /// Invalidate all cached and failed assets (for full `ReloadAssets` with empty path list).
    pub fn invalidate_all(&self) {
        let base = self.inner.read().attached_http_base.clone();
        self.clear();
        if let (Some(dc), Some(base)) = (&self.disk_cache, base) {
            dc.remove_server(&base);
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
            let mut changed = false;
            for raw in paths {
                let norm = raw.replace('\\', "/");
                if let Some(s) = guard.pop_sheet(raw) {
                    dropped_sheets.push(s);
                    changed = true;
                }
                if let Some(s) = guard.pop_sheet(&norm) {
                    dropped_sheets.push(s);
                    changed = true;
                }
                guard.in_flight.remove(raw);
                guard.in_flight.remove(&norm);
                if guard.failed.remove(raw).is_some() || guard.failed.remove(&norm).is_some() {
                    changed = true;
                }
                if guard.fonts_loaded.remove(raw) || guard.fonts_loaded.remove(&norm) {
                    changed = true;
                }
                guard.fonts_in_flight.remove(raw);
                guard.fonts_in_flight.remove(&norm);
                if guard.fonts_failed.remove(raw).is_some()
                    || guard.fonts_failed.remove(&norm).is_some()
                {
                    changed = true;
                }
            }
            if changed {
                self.revision.fetch_add(1, Ordering::Relaxed);
            }
            guard.attached_http_base.clone()
        };
        drop(dropped_sheets);
        if let (Some(dc), Some(base)) = (&self.disk_cache, base) {
            for raw in paths {
                dc.remove(&base, "rsc", raw);
                dc.remove(&base, "font_rsc", raw);
                dc.remove(&base, "font_cache", raw);
            }
        }
    }

    /// Configure the decoded-RGBA sprite sheet RAM budget in bytes (immediately trimming LRU
    /// entries if current residency exceeds the new cap).
    pub fn set_ram_budget_bytes(&self, max_bytes: usize) {
        let mut evicted = Vec::new();
        {
            let mut guard = self.inner.write();
            guard.max_ram_bytes = max_bytes.max(4 * 1024 * 1024);
            guard.evict_to_ram_budget(&mut evicted);
        }
        drop(evicted);
    }

    /// Active decoded-RGBA sprite sheet RAM budget in bytes.
    pub fn ram_budget_bytes(&self) -> usize {
        self.inner.read().max_ram_bytes
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }

    /// Look up a decoded sprite sheet immediately; if absent, enqueue an async fetch
    /// (with exponential backoff retries after transient network errors) without blocking.
    pub fn get_or_request(&self, path: &str) -> Option<Arc<DecodedSpriteSheet>> {
        if path.is_empty() {
            return None;
        }
        {
            let guard = self.inner.read();
            if let Some((sheet, touched)) = guard.sheets.peek(path) {
                touched.store(true, Ordering::Relaxed);
                return Some(Arc::clone(sheet));
            }
            if guard.in_flight.contains(path) {
                return None;
            }
        }
        // Recheck after upgrading to exclusive access; another requester may have won.
        let mut guard = self.inner.write();
        if let Some((sheet, _)) = guard.sheets.get(path) {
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
        guard.in_flight.insert(path.to_string());
        if let Some(tx) = self.req_tx.lock().as_ref() {
            let _ = tx.send(path.to_string());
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
            if !fail.can_retry(now) {
                return;
            }
        }
        guard.fonts_in_flight.insert(norm.clone());
        let display_name = name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| norm.clone());
        let _ = tx.send(FontFetchJob {
            path: norm,
            name: display_name,
            aliases,
            cache_scope,
        });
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
        {
            let mut guard = self.inner.write();
            guard.in_flight.remove(&sheet.path);
            guard.failed.remove(&sheet.path);
            guard.put_sheet_deferred(sheet.path.clone(), Arc::new(sheet), false, &mut evicted);
            self.revision.fetch_add(1, Ordering::Relaxed);
        }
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

    pub fn in_flight_count(&self) -> usize {
        self.inner.read().in_flight.len()
    }

    pub fn failed_count(&self) -> usize {
        self.inner.read().failed.len()
    }

    /// Record a failed fetch attempt for unit testing retry backoff behavior.
    #[cfg(test)]
    pub fn mark_failed_at(&self, path: &str, now: Instant) {
        let mut guard = self.inner.write();
        guard.in_flight.remove(path);
        let prev = guard.failed.get(path).copied();
        guard
            .failed
            .insert(path.to_string(), FailedAsset::next(prev, now));
    }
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
    let cached = if let Some(sc) = job.cache_scope.as_deref().filter(|s| !s.is_empty()) {
        let scoped = format!("{sc}/{}", job.path);
        disk.get(&endpoint.http_base, "font_cache", &scoped, true)
            .or_else(|| disk.get(&endpoint.http_base, "font_rsc", &job.path, false))
    } else {
        disk.get(&endpoint.http_base, "font_rsc", &job.path, false)
            .or_else(|| disk.get(&endpoint.http_base, "font_cache", &job.path, true))
    };

    let Some(bytes) = cached else {
        return false;
    };

    let mut guard = inner.write();
    if guard.attached_http_base.as_deref() != Some(endpoint.http_base.as_str()) {
        return true;
    }
    guard.fonts_in_flight.remove(&job.path);
    guard.fonts_failed.remove(&job.path);
    guard.fonts_loaded.insert(job.path.clone());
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

fn load_font_http_blocking(
    http: &HttpClient,
    endpoint: &ServerEndpoint,
    job: FontFetchJob,
    inner: &Arc<RwLock<AssetCacheInner>>,
    revision: &Arc<AtomicU64>,
    has_ready_fonts: &Arc<AtomicBool>,
    permit: tokio::sync::OwnedSemaphorePermit,
    disk_writer: Option<&DiskWriteQueue>,
    rt: &tokio::runtime::Handle,
) {
    // Track which endpoint supplied the bytes so `/cache/` fonts are only disk-cached if
    // content-hashed while `/rsc/` fonts (e.g. `fusion_pixel_12px_zh_hans.ttf`) are always cached.
    let fetched: Option<(Vec<u8>, &'static str, String, bool)> =
        if let Some(sc) = job.cache_scope.as_deref().filter(|s| !s.is_empty()) {
            let scoped = format!("{sc}/{}", job.path);
            match http.fetch_cache(endpoint, &scoped) {
                Ok(b) if !b.is_empty() => Some((b, "font_cache", scoped, true)),
                _ => match http.fetch_rsc(endpoint, &job.path) {
                    Ok(b) if !b.is_empty() => Some((b, "font_rsc", job.path.clone(), false)),
                    _ => None,
                },
            }
        } else {
            match http.fetch_rsc(endpoint, &job.path) {
                Ok(b) if !b.is_empty() => Some((b, "font_rsc", job.path.clone(), false)),
                _ => match http.fetch_cache(endpoint, &job.path) {
                    Ok(b) if !b.is_empty() => Some((b, "font_cache", job.path.clone(), true)),
                    _ => None,
                },
            }
        };
    // Release HTTP concurrency permit immediately once network transfer finishes!
    drop(permit);

    let disk_job = fetched.as_ref().map(|(bytes, kind, cache_key, is_cache_ep)| {
        (bytes.clone(), *kind, cache_key.clone(), *is_cache_ep)
    });

    {
        let mut guard = inner.write();
        if guard.attached_http_base.as_deref() == Some(endpoint.http_base.as_str()) {
            guard.fonts_in_flight.remove(&job.path);
            match fetched {
                Some((bytes, _, _, _)) => {
                    guard.fonts_failed.remove(&job.path);
                    guard.fonts_loaded.insert(job.path.clone());
                    guard.ready_fonts.push(LoadedFontResource {
                        path: job.path,
                        name: job.name,
                        aliases: job.aliases,
                        bytes,
                    });
                    has_ready_fonts.store(true, Ordering::Release);
                    revision.fetch_add(1, Ordering::Relaxed);
                }
                None => {
                    let prev = guard.fonts_failed.get(&job.path).copied();
                    guard
                        .fonts_failed
                        .insert(job.path, FailedAsset::next(prev, Instant::now()));
                }
            }
        }
    }

    if let (Some((bytes, kind, cache_key, is_cache_ep)), Some(writer)) = (disk_job, disk_writer) {
        writer.enqueue(
            endpoint.http_base.clone(),
            kind,
            cache_key,
            is_cache_ep,
            bytes,
            rt.clone(),
        );
    }
}

fn load_batch_from_disk_blocking(
    disk: &DiskCache,
    endpoint: &ServerEndpoint,
    paths: Vec<String>,
    inner: &Arc<RwLock<AssetCacheInner>>,
    revision: &Arc<AtomicU64>,
) -> Vec<String> {
    let mut missed = Vec::new();
    let mut decoded_hits: Vec<(String, DecodedSpriteSheet)> = Vec::new();

    let decode = |path: &String| {
        let raw = disk.get(&endpoint.http_base, "rsc", path, false)?;
        let sheet = decode_sprite_sheet(path, &raw);
        if sheet.is_none() {
            disk.remove(&endpoint.http_base, "rsc", path);
        }
        sheet
    };
    let mut results: Vec<_> = paths.iter().map(|_| None).collect();
    let chunk = paths.len().div_ceil(4).max(8);
    std::thread::scope(|scope| {
        for (paths, results) in paths.chunks(chunk).zip(results.chunks_mut(chunk)) {
            let work = move || {
                for (path, out) in paths.iter().zip(results) {
                    *out = decode(path);
                }
            };
            if paths.len() < 8 {
                work();
            } else {
                scope.spawn(work);
            }
        }
    });
    for (path, result) in paths.into_iter().zip(results) {
        if let Some(sheet) = result {
            decoded_hits.push((path, sheet));
        } else {
            missed.push(path);
        }
    }

    if !decoded_hits.is_empty() {
        let mut evicted = Vec::new();
        {
            let mut guard = inner.write();
            if guard.attached_http_base.as_deref() == Some(endpoint.http_base.as_str()) {
                for (path, sheet) in decoded_hits {
                    guard.in_flight.remove(&path);
                    guard.failed.remove(&path);
                    guard.put_sheet_deferred(path, Arc::new(sheet), false, &mut evicted);
                }
                guard.evict_to_ram_budget(&mut evicted);
                revision.fetch_add(1, Ordering::Relaxed);
            }
        }
        // Drop evicted RGBA buffers outside the write lock so render-thread readers never stall.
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

fn load_batch_http_blocking(
    http: &HttpClient,
    endpoint: &ServerEndpoint,
    paths: &[String],
    inner: &Arc<RwLock<AssetCacheInner>>,
    revision: &Arc<AtomicU64>,
    permit: tokio::sync::OwnedSemaphorePermit,
    disk_writer: Option<&DiskWriteQueue>,
    rt: &tokio::runtime::Handle,
) {
    // 1. Network fetch ONLY under `permit`: fetch `/rsc-batch` plus any single-item fallback.
    let mut raw_batch: Vec<Option<Vec<u8>>> = if paths.len() > 1 {
        http.fetch_rsc_batch(endpoint, paths)
            .unwrap_or_else(|_| vec![None; paths.len()])
    } else {
        vec![None; paths.len()]
    };
    raw_batch.resize_with(paths.len(), || None);
    for (path, slot) in paths.iter().zip(raw_batch.iter_mut()) {
        if slot.is_none() {
            *slot = http.fetch_rsc(endpoint, path).ok();
        }
    }
    // Release HTTP concurrency permit IMMEDIATELY after network bytes arrive so CPU decoding
    // and disk writes never stall other HTTP batches!
    drop(permit);

    // 2. Parallel-decode all sheets strictly OUTSIDE the write lock and HTTP permit.
    let decoded_batch = decode_sprite_batch_parallel(paths, &raw_batch);

    let mut loaded: Vec<(String, Arc<DecodedSpriteSheet>)> = Vec::with_capacity(paths.len());
    let mut failed: Vec<String> = Vec::new();
    let mut to_persist: Vec<(String, Vec<u8>)> = Vec::with_capacity(paths.len());
    for ((path, raw_opt), decoded_opt) in paths
        .iter()
        .zip(raw_batch.into_iter())
        .zip(decoded_batch.into_iter())
    {
        match decoded_opt {
            Some(sheet) => {
                loaded.push((path.clone(), Arc::new(sheet)));
                if let Some(raw) = raw_opt {
                    to_persist.push((path.clone(), raw));
                }
            }
            None => failed.push(path.clone()),
        }
    }

    // 3. Acquire the write lock ONCE per batch, insert all decoded sheets, run LRU eviction once,
    //    and bump `revision` ONCE so GPU uploads start immediately without waiting on disk writes.
    let mut evicted = Vec::new();
    {
        let mut guard = inner.write();
        if guard.attached_http_base.as_deref() == Some(endpoint.http_base.as_str()) {
            let any_loaded = !loaded.is_empty();
            for (path, sheet) in loaded {
                guard.in_flight.remove(&path);
                guard.failed.remove(&path);
                guard.put_sheet_deferred(path, sheet, false, &mut evicted);
            }
            if !failed.is_empty() {
                let now = Instant::now();
                for path in failed {
                    guard.in_flight.remove(&path);
                    let prev = guard.failed.get(&path).copied();
                    guard.failed.insert(path, FailedAsset::next(prev, now));
                }
            }
            if any_loaded {
                guard.evict_to_ram_budget(&mut evicted);
                revision.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    // Drop evicted decoded RGBA buffers strictly outside the write lock.
    drop(evicted);

    // 4. Offload persistent disk cache writes off the decode critical path onto the bounded
    //    background writer thread so 32 NTFS+Defender renames never delay GPU rendering.
    if let Some(writer) = disk_writer {
        for (path, raw) in to_persist {
            writer.enqueue(
                endpoint.http_base.clone(),
                "rsc",
                path,
                false,
                raw,
                rt.clone(),
            );
        }
    }
}

/// Decode raw PNG/DMI/WebP/GIF bytes into RGBA8 pixels + parsed BYOND DMI metadata.
pub fn decode_sprite_sheet(path: &str, raw: &[u8]) -> Option<DecodedSpriteSheet> {
    let img = image::load_from_memory(raw).ok()?.to_rgba8();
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
        let f1 = FailedAsset::next(None, now);
        assert_eq!(f1.attempts, 1);
        assert!(!f1.can_retry(now));
        assert!(f1.can_retry(now + Duration::from_millis(1100)));

        let mut cur = f1;
        for _ in 0..5 {
            cur = FailedAsset::next(Some(cur), now);
        }
        assert_eq!(cur.attempts, MAX_ASSET_RETRIES);
        assert!(!cur.can_retry(now + Duration::from_secs(3600)));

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

    fn tiny_valid_png() -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 128, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut out, image::ImageFormat::Png)
            .expect("encode test png");
        out.into_inner()
    }

    fn unique_temp_dir(label: &str) -> PathBuf {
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
        cache.put_sheet_deferred(format!("s{i}.dmi"), mk(&format!("s{i}.dmi")), true, &mut evicted);
    }
    drop(cache);
    assert_eq!(evicted.len(), 4);
    drop(evicted);
}
