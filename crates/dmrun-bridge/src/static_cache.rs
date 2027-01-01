//! Per-server (`host:port`) isolated on-disk CRC-32 cache for static BYOND
//! resources. Each server endpoint gets its own normalized `<host>_<port>`
//! namespace so a CRC-32 collision or malicious server can never poison
//! another server's cached icons, sounds, or browser resources.
//!
//! Layout (`v2/<sanitized_host>_<port>/`):
//! - Each cached entry stores raw resource bytes (no prepended header), so
//!   restoring into a session directory and storing newly installed files can
//!   use zero-copy `std::fs::hard_link` with atomic `copy` fallback on `EXDEV`.
//! - `ICON (3)` -> `03-{id:08x}`
//! - `SOUND (2)` -> `02-{id:08x}.{ext}`
//! - Browser media -> `{kind:02x}-{id:08x}`
//! - `index.v2` caches `(kind, id, ext_idx, size, mtime, ino)` with a CRC-32
//!   trailer for O(1) sound extension lookup; `restore()` always stream-verifies
//!   the file's BYOND CRC-32 content integrity and auto-deletes corrupt entries.
//! - A bounded total LRU disk budget (`MAX_BYTES = 1 GiB` by default) is
//!   enforced across all per-server cache directories under the cache root.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

use super::resources::{
    is_preloaded_kind, ICON, MAX_BROWSER_MEDIA, MAX_ICON, MAX_SOUND, SOUND, SOUND_EXTENSIONS,
};
use dmrun_protocol::byond_resources::update_content_id;

pub const MAX_BYTES: u64 = 1 << 30;
const INDEX_FILE: &str = "index.v2";
const HTTP_PRELOAD_MARKER_FILE: &str = "http_preloads.txt";
const MAX_HTTP_PRELOAD_MARKERS: usize = 16;
const INDEX_MAGIC: &[u8; 8] = b"DMSC\x02\0\0\0";
const INDEX_RECORD_LEN: usize = 34;

/// Normalize a BYOND server target (`host:port`, `byond://host:port`, IPv6
/// `[addr]:port`, or Hub world reference) into a safe, filesystem-portable,
/// collision-free `<sanitized_host>_<port>` directory name.
pub fn normalize_server_scope(upstream: &str) -> String {
    let mut trimmed = upstream.trim();
    if trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("byond://") {
        trimmed = &trimmed[8..];
    }
    trimmed = trimmed.split(['/', '?', '#']).next().unwrap_or("").trim();
    let lower = trimmed.to_ascii_lowercase();

    let (raw_host, raw_port, explicit_port) = if let Some(rest) = lower.strip_prefix('[') {
        if let Some((host, tail)) = rest.split_once(']') {
            if let Some(port) = tail.strip_prefix(':') {
                (host, port, true)
            } else {
                (host, "", false)
            }
        } else {
            (lower.as_str(), "", false)
        }
    } else if let Some((host, port)) = lower.rsplit_once(':') {
        if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) {
            (host, port, true)
        } else {
            (lower.as_str(), "", false)
        }
    } else {
        (lower.as_str(), "", false)
    };

    let valid_port = explicit_port
        && !raw_port.is_empty()
        && raw_port.len() <= 5
        && raw_port.parse::<u16>().is_ok_and(|p| p > 0)
        && (!raw_port.starts_with('0'));

    let is_windows_reserved = |s: &str| {
        let stem = s.split('.').next().unwrap_or(s);
        matches!(
            stem,
            "con"
                | "prn"
                | "aux"
                | "nul"
                | "com1"
                | "com2"
                | "com3"
                | "com4"
                | "com5"
                | "com6"
                | "com7"
                | "com8"
                | "com9"
                | "lpt1"
                | "lpt2"
                | "lpt3"
                | "lpt4"
                | "lpt5"
                | "lpt6"
                | "lpt7"
                | "lpt8"
                | "lpt9"
        )
    };

    let canonical_host = !raw_host.is_empty()
        && raw_host.len() <= 80
        && !raw_host.starts_with('.')
        && !raw_host.ends_with('.')
        && !raw_host.contains("..")
        && !is_windows_reserved(raw_host)
        && raw_host
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'));

    if canonical_host && valid_port {
        return format!("{raw_host}_{raw_port}");
    }

    let mut sanitized = String::with_capacity(raw_host.len().min(48));
    let mut prev_sep = false;
    for ch in raw_host.chars() {
        if sanitized.len() >= 48 {
            break;
        }
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' {
            sanitized.push(ch);
            prev_sep = false;
        } else if ch == '.' {
            if !prev_sep && !sanitized.is_empty() {
                sanitized.push('.');
                prev_sep = true;
            }
        } else if !prev_sep && !sanitized.is_empty() {
            sanitized.push('_');
            prev_sep = true;
        }
    }
    let sanitized = sanitized.trim_matches(|c| c == '.' || c == '_');
    let host_part = if sanitized.is_empty() || is_windows_reserved(sanitized) {
        "server"
    } else {
        sanitized
    };
    let port_part = if valid_port {
        raw_port
    } else {
        "0"
    };
    let digest = Sha256::digest(lower.as_bytes());
    let mut short_hash = String::with_capacity(12);
    for b in &digest[..6] {
        use std::fmt::Write as _;
        let _ = write!(&mut short_hash, "{b:02x}");
    }
    format!("{host_part}_{port_part}-{short_hash}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct IndexEntry {
    ext_idx: u8,
    size: u64,
    mtime_secs: i64,
    mtime_nanos: u32,
    ino: u64,
}

impl IndexEntry {
    fn from_meta(ext_idx: u8, meta: &fs::Metadata) -> Self {
        let (mtime_secs, mtime_nanos) = meta
            .modified()
            .ok()
            .map(|t| match t.duration_since(UNIX_EPOCH) {
                Ok(d) => (d.as_secs() as i64, d.subsec_nanos()),
                Err(e) => (-(e.duration().as_secs() as i64), e.duration().subsec_nanos()),
            })
            .unwrap_or((0, 0));
        #[cfg(unix)]
        let ino = {
            use std::os::unix::fs::MetadataExt;
            meta.ino()
        };
        #[cfg(not(unix))]
        let ino = 0;
        Self {
            ext_idx,
            size: meta.len(),
            mtime_secs,
            mtime_nanos,
            ino,
        }
    }
}

#[derive(Default)]
struct IndexFlushState {
    dirty: usize,
    last_flush: Option<Instant>,
}

const LIVE_INDEX_FLUSH_BATCH: usize = 16;
const LIVE_INDEX_FLUSH_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Clone)]
pub struct StaticCache {
    dir: PathBuf,
    budget_root: Option<PathBuf>,
    max_bytes: u64,
    index: Arc<Mutex<HashMap<(u8, u32), IndexEntry>>>,
    last_live_prune: Arc<Mutex<Option<Instant>>>,
    index_flush: Arc<Mutex<IndexFlushState>>,
}

impl StaticCache {
    pub fn default_root() -> Option<PathBuf> {
        let os_cache = std::env::var_os(if cfg!(windows) {
            "LOCALAPPDATA"
        } else {
            "XDG_CACHE_HOME"
        })
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".cache")))?;
        Some(os_cache.join("dmrun").join("bridge"))
    }

    fn resolve_root(
        env_override: Option<std::ffi::OsString>,
        root_override: Option<&Path>,
    ) -> Option<PathBuf> {
        env_override
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                root_override
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(Path::to_path_buf)
            })
            .or_else(Self::default_root)
    }

    pub fn for_upstream(upstream: &str) -> io::Result<Option<Self>> {
        Self::for_upstream_in(None, upstream)
    }

    pub fn for_upstream_in(
        root_override: Option<&Path>,
        upstream: &str,
    ) -> io::Result<Option<Self>> {
        let root = Self::resolve_root(
            dmrun_core::settings::env_var_os("DMRUN_BRIDGE_CACHE_DIR"),
            root_override,
        );
        let Some(root) = root else { return Ok(None) };
        Self::open_for_server(root.join("v2"), upstream).map(Some)
    }

    /// Open a per-server isolated static cache under `base_dir/<sanitized_host>_<port>`
    /// enforcing a bounded global LRU disk budget across all sibling server
    /// cache directories in `base_dir`.
    pub fn open_for_server(
        base_dir: impl AsRef<Path>,
        server_scope: &str,
    ) -> io::Result<Self> {
        let base_dir = base_dir.as_ref().to_path_buf();
        create_private_dir(&base_dir)?;
        let scope = normalize_server_scope(server_scope);
        let dir = base_dir.join(scope);
        create_private_dir(&dir)?;
        let index = load_index(&dir.join(INDEX_FILE));
        Ok(Self {
            dir,
            budget_root: Some(base_dir),
            max_bytes: MAX_BYTES,
            index: Arc::new(Mutex::new(index)),
            last_live_prune: Arc::default(),
            index_flush: Arc::default(),
        })
    }

    /// Re-scope an endpoint-isolated cache to a resolved `host:port` target
    /// (for example after resolving `byond://BYOND.world.<id>` via the Hub)
    /// while preserving explicit single-directory caches opened via [`Self::open`].
    pub fn scope_for_server(&self, server_scope: &str) -> io::Result<Self> {
        let Some(base_dir) = &self.budget_root else {
            return Ok(self.clone());
        };
        let target = base_dir.join(normalize_server_scope(server_scope));
        if self.dir == target {
            return Ok(self.clone());
        }
        Self::open_for_server(base_dir, server_scope).map(|cache| cache.with_max_bytes(self.max_bytes))
    }

    /// Override the total LRU disk budget enforced by [`Self::prune`].
    pub fn with_max_bytes(mut self, max_bytes: u64) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn open(dir: PathBuf) -> io::Result<Self> {
        create_private_dir(&dir)?;
        let index = load_index(&dir.join(INDEX_FILE));
        Ok(Self {
            dir,
            budget_root: None,
            max_bytes: MAX_BYTES,
            index: Arc::new(Mutex::new(index)),
            last_live_prune: Arc::default(),
            index_flush: Arc::default(),
        })
    }

    /// Create a temporary session root on the same filesystem as this cache
    /// (`<cache_root>/sessions/bridge-*`) so `hard_link` never hits `EXDEV`.
    pub fn sessions_tempdir(&self) -> io::Result<tempfile::TempDir> {
        let root = self
            .dir
            .parent()
            .and_then(Path::parent)
            .unwrap_or(&self.dir);
        let sessions = root.join("sessions");
        create_private_dir(&sessions)?;
        let mut builder = tempfile::Builder::new();
        builder.prefix("bridge-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        builder.tempdir_in(sessions)
    }

    fn path_with_ext(&self, (kind, id): (u8, u32), ext_idx: u8) -> Option<PathBuf> {
        if kind == SOUND {
            let ext = SOUND_EXTENSIONS.get(ext_idx as usize)?;
            Some(self.dir.join(format!("{kind:02x}-{id:08x}.{ext}")))
        } else {
            Some(self.dir.join(format!("{kind:02x}-{id:08x}")))
        }
    }

    fn dest_name((kind, id): (u8, u32), ext_idx: u8) -> Option<(usize, String)> {
        match kind {
            ICON => Some((MAX_ICON, format!("{id:08x}.dmi"))),
            SOUND => {
                let ext = SOUND_EXTENSIONS.get(ext_idx as usize)?;
                Some((MAX_SOUND, format!("{id:08x}.{ext}")))
            }
            _ => Some((MAX_BROWSER_MEDIA, format!("{kind:02x}-{id:08x}.bin"))),
        }
    }

    fn find_unindexed_sound(&self, id: u32) -> Option<(u8, PathBuf)> {
        for (idx, ext) in SOUND_EXTENSIONS.iter().enumerate() {
            let path = self.dir.join(format!("{SOUND:02x}-{id:08x}.{ext}"));
            if path.is_file() {
                return Some((idx as u8, path));
            }
        }
        None
    }

    fn evict_corrupt_entry(&self, key: (u8, u32), cache_path: &Path) {
        let _ = fs::remove_file(cache_path);
        let removed = self.index.lock().unwrap().remove(&key).is_some();
        if removed {
            let _ = self.flush_index();
        }
    }

    /// Restore to a private session directory using zero-copy `hard_link`
    /// (falling back to atomic `copy` on `EXDEV`). Always stream-verifies the
    /// cached file's BYOND CRC-32 content integrity before restoring; if a
    /// cached file is corrupted or mismatched, deletes it cleanly and returns
    /// `Ok(None)` so the resource pump re-declares it automatically.
    pub(super) fn restore(
        &self,
        key: (u8, u32),
        dir: &Path,
        _bytes: &mut Vec<u8>,
    ) -> io::Result<Option<String>> {
        let indexed = self.index.lock().unwrap().get(&key).copied();
        let (ext_idx, cache_path) = if let Some(entry) = indexed {
            let Some(path) = self.path_with_ext(key, entry.ext_idx) else {
                return Ok(None);
            };
            (entry.ext_idx, path)
        } else if key.0 == SOUND {
            let Some((ext_idx, path)) = self.find_unindexed_sound(key.1) else {
                return Ok(None);
            };
            (ext_idx, path)
        } else {
            let Some(path) = self.path_with_ext(key, 0) else {
                return Ok(None);
            };
            (0, path)
        };
        let Some((limit, name)) = Self::dest_name(key, ext_idx) else {
            return Ok(None);
        };

        let mut file = match File::open(&cache_path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if indexed.is_some() {
                    self.index.lock().unwrap().remove(&key);
                }
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let meta = file.metadata()?;
        if !meta.is_file() || meta.len() == 0 || meta.len() > limit as u64 {
            let is_file = meta.is_file();
            drop(file);
            if is_file {
                self.evict_corrupt_entry(key, &cache_path);
            } else if indexed.is_some() {
                self.index.lock().unwrap().remove(&key);
            }
            return Ok(None);
        }

        // Stream-verify CRC-32 content integrity using a fixed stack buffer so
        // callers' scratch buffers stay unallocated and corrupted/bit-rotted
        // files (even same-size/same-mtime edits) are caught and evicted.
        let mut crc = u32::MAX;
        let mut total = 0usize;
        let mut buf = [0u8; 32 * 1024];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            total = total.saturating_add(n);
            if total > limit {
                break;
            }
            crc = update_content_id(crc, &buf[..n]);
        }
        drop(file);

        if total == 0 || total > limit || crc != key.1 {
            self.evict_corrupt_entry(key, &cache_path);
            return Ok(None);
        }

        // Best-effort LRU touch so recently restored entries stay hot across prunes.
        touch_mtime(&cache_path);
        if let Ok(fresh_meta) = fs::metadata(&cache_path) {
            self.index
                .lock()
                .unwrap()
                .insert(key, IndexEntry::from_meta(ext_idx, &fresh_meta));
        }

        fs::create_dir_all(dir)?;
        match link_or_copy(&cache_path, &dir.join(&name)) {
            Ok(()) => Ok(Some(name)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.index.lock().unwrap().remove(&key);
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    /// Store a file whose content ID (`update_content_id(u32::MAX, bytes) == key.1`)
    /// and format have already been validated by the caller. Uses zero-copy
    /// `hard_link` (fallback to atomic copy on `EXDEV`) without re-reading the file.
    pub(super) fn store_verified(&self, key: (u8, u32), source: &Path) -> io::Result<bool> {
        let Some((ext_idx, limit)) = Self::ext_and_limit(key, source) else {
            return Ok(false);
        };
        let meta = fs::metadata(source)?;
        if !meta.is_file() || meta.len() == 0 || meta.len() > limit as u64 {
            return Ok(false);
        }
        let Some(dest) = self.path_with_ext(key, ext_idx) else {
            return Ok(false);
        };
        link_or_copy_into_cache(source, &self.dir, &dest)?;
        if let Ok(dest_meta) = fs::metadata(&dest) {
            self.index
                .lock()
                .unwrap()
                .insert(key, IndexEntry::from_meta(ext_idx, &dest_meta));
        }
        Ok(true)
    }

    /// Publish after reading and verifying the content ID of `source`.
    /// Still uses zero-copy `hard_link` into the cache when on the same filesystem.
    #[cfg(test)]
    pub(super) fn store(
        &self,
        key: (u8, u32),
        source: &Path,
        bytes: &mut Vec<u8>,
    ) -> io::Result<bool> {
        let Some((ext_idx, limit)) = Self::ext_and_limit(key, source) else {
            return Ok(false);
        };
        bytes.clear();
        File::open(source)?
            .take(limit as u64 + 1)
            .read_to_end(bytes)?;
        if bytes.is_empty() || bytes.len() > limit || update_content_id(u32::MAX, bytes) != key.1 {
            return Ok(false);
        }
        let Some(dest) = self.path_with_ext(key, ext_idx) else {
            return Ok(false);
        };
        if link_into_cache_atomic(source, &self.dir, &dest).is_err() {
            write_atomic_private(&self.dir, &dest, bytes)?;
        } else {
            set_private_file_permissions(&dest);
        }
        if let Ok(dest_meta) = fs::metadata(&dest) {
            self.index
                .lock()
                .unwrap()
                .insert(key, IndexEntry::from_meta(ext_idx, &dest_meta));
        }
        let _ = self.flush_index();
        Ok(true)
    }

    fn ext_and_limit(key: (u8, u32), source: &Path) -> Option<(u8, usize)> {
        let ext = source
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default();
        let ext_idx = if key.0 == SOUND {
            SOUND_EXTENSIONS.iter().position(|&item| item == ext)? as u8
        } else {
            0
        };
        let limit = match key.0 {
            ICON => MAX_ICON,
            SOUND => MAX_SOUND,
            _ => MAX_BROWSER_MEDIA,
        };
        Some((ext_idx, limit))
    }

    /// Debounce index rewrites for bursty live resource stores.
    pub(super) fn flush_index_debounced(&self) -> io::Result<()> {
        let should_flush = {
            let mut state = self.index_flush.lock().unwrap();
            state.dirty += 1;
            state.dirty >= LIVE_INDEX_FLUSH_BATCH
                || state
                    .last_flush
                    .is_none_or(|t| t.elapsed() >= LIVE_INDEX_FLUSH_INTERVAL)
        };
        if should_flush {
            self.flush_index()?;
        }
        Ok(())
    }

    pub(super) fn flush_if_dirty(&self) {
        let dirty = self.index_flush.lock().unwrap().dirty > 0;
        if dirty {
            let _ = self.flush_index();
        }
    }

    /// Atomically persist the metadata index so subsequent sessions know each
    /// cached sound's extension without probing the directory.
    pub(super) fn flush_index(&self) -> io::Result<()> {
        let entries: Vec<((u8, u32), IndexEntry)> = {
            let guard = self.index.lock().unwrap();
            guard.iter().map(|(&k, &v)| (k, v)).collect()
        };
        let mut buf = Vec::with_capacity(INDEX_MAGIC.len() + entries.len() * INDEX_RECORD_LEN + 4);
        buf.extend_from_slice(INDEX_MAGIC);
        for ((kind, id), entry) in entries {
            buf.push(kind);
            buf.extend_from_slice(&id.to_le_bytes());
            buf.push(entry.ext_idx);
            buf.extend_from_slice(&entry.size.to_le_bytes());
            buf.extend_from_slice(&entry.mtime_secs.to_le_bytes());
            buf.extend_from_slice(&entry.mtime_nanos.to_le_bytes());
            buf.extend_from_slice(&entry.ino.to_le_bytes());
        }
        let crc = update_content_id(u32::MAX, &buf);
        buf.extend_from_slice(&crc.to_le_bytes());
        write_atomic_private(&self.dir, &self.dir.join(INDEX_FILE), &buf)?;
        let mut state = self.index_flush.lock().unwrap();
        state.dirty = 0;
        state.last_flush = Some(Instant::now());
        Ok(())
    }

    /// Enforce the bounded total LRU disk budget across all per-server cache
    /// directories under `budget_root` (or `self.dir` when opened standalone).
    /// Session hard-links remain unaffected by pruning.
    pub(super) fn prune(&self) -> io::Result<()> {
        let mut scan_dirs = Vec::new();
        if let Some(root) = &self.budget_root {
            for entry in fs::read_dir(root)? {
                let entry = entry?;
                if !entry.file_type()?.is_dir() {
                    continue;
                }
                if entry.file_name().to_str() == Some("sessions") {
                    continue;
                }
                scan_dirs.push(entry.path());
            }
        } else {
            scan_dirs.push(self.dir.clone());
        }

        let mut entries = Vec::new();
        let mut size = 0u64;
        for server_dir in scan_dirs {
            let Ok(read_dir) = fs::read_dir(&server_dir) else {
                continue;
            };
            let is_own_dir = server_dir == self.dir;
            for entry in read_dir {
                let Ok(entry) = entry else { continue };
                let name = entry.file_name();
                let Some(key) = parse_cache_filename(name.to_str()) else {
                    continue;
                };
                if !entry.file_type().is_ok_and(|ft| ft.is_file()) {
                    continue;
                }
                let Ok(meta) = entry.metadata() else { continue };
                let modified = meta.modified().unwrap_or(UNIX_EPOCH);
                size = size.saturating_add(meta.len());
                entries.push((modified, meta.len(), is_own_dir, key, entry.path(), server_dir.clone()));
            }
        }
        if size <= self.max_bytes {
            return Ok(());
        }
        entries.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.4.cmp(&b.4)));
        let mut evicted_own = Vec::new();
        let mut touched_dirs = HashSet::new();
        for (_, bytes, is_own_dir, key, path, server_dir) in entries {
            match fs::remove_file(&path) {
                Ok(()) => {
                    if is_own_dir {
                        evicted_own.push(key);
                    }
                    touched_dirs.insert(server_dir);
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    if is_own_dir {
                        evicted_own.push(key);
                    }
                }
                Err(error) => return Err(error),
            }
            size = size.saturating_sub(bytes);
            if size <= self.max_bytes {
                break;
            }
        }
        for dir in touched_dirs {
            let _ = fs::remove_file(dir.join(HTTP_PRELOAD_MARKER_FILE));
        }
        if !evicted_own.is_empty() {
            let mut index = self.index.lock().unwrap();
            for key in evicted_own {
                index.remove(&key);
            }
            drop(index);
            let _ = self.flush_index();
        }
        Ok(())
    }

    pub(super) fn prune_live(&self) {
        let mut last = self.last_live_prune.lock().unwrap();
        if last.is_none_or(|at| at.elapsed() >= Duration::from_secs(30)) {
            *last = Some(Instant::now());
            drop(last);
            let cache = self.clone();
            let _ = std::thread::Builder::new()
                .name("dmrun-cache-prune".into())
                .spawn(move || {
                    let _ = cache.prune();
                });
        }
    }

    pub(super) fn has_imported_http_preload(&self, url: &str) -> bool {
        let Ok(content) = fs::read_to_string(self.dir.join(HTTP_PRELOAD_MARKER_FILE)) else {
            return false;
        };
        content.lines().any(|line| line.trim() == url)
    }

    pub(super) fn record_imported_http_preload(&self, url: &str) {
        if url.is_empty() || url.contains(['\r', '\n']) {
            return;
        }
        let path = self.dir.join(HTTP_PRELOAD_MARKER_FILE);
        let mut urls: Vec<String> = fs::read_to_string(&path)
            .ok()
            .map(|s| {
                s.lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && *l != url)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        urls.push(url.to_owned());
        if urls.len() > MAX_HTTP_PRELOAD_MARKERS {
            let drop_count = urls.len() - MAX_HTTP_PRELOAD_MARKERS;
            urls.drain(..drop_count);
        }
        let payload = urls.join("\n") + "\n";
        let _ = write_atomic_private(&self.dir, &path, payload.as_bytes());
    }
}

fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut dirs = fs::DirBuilder::new();
    dirs.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dirs.mode(0o700);
    }
    dirs.create(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

fn set_private_file_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

fn write_atomic_private(dir: &Path, dst: &Path, data: &[u8]) -> io::Result<()> {
    let mut staged = NamedTempFile::new_in(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = staged
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o600));
    }
    staged.write_all(data)?;
    staged.as_file().flush()?;
    staged.persist(dst).map_err(|e| e.error)?;
    Ok(())
}

fn touch_mtime(path: &Path) {
    if let Ok(file) = OpenOptions::new().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

fn parse_cache_filename(name: Option<&str>) -> Option<(u8, u32)> {
    let (kind_hex, rest) = name?.split_once('-')?;
    if kind_hex.len() != 2 {
        return None;
    }
    let kind = u8::from_str_radix(kind_hex, 16).ok()?;
    if kind != 0 && !is_preloaded_kind(kind) {
        return None;
    }
    let id_hex = if kind == SOUND {
        let (id, ext) = rest.split_once('.')?;
        if !SOUND_EXTENSIONS.contains(&ext) {
            return None;
        }
        id
    } else {
        rest
    };
    if id_hex.len() != 8 || !id_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let id = u32::from_str_radix(id_hex, 16).ok()?;
    Some((kind, id))
}

fn load_index(path: &Path) -> HashMap<(u8, u32), IndexEntry> {
    let Ok(data) = fs::read(path) else {
        return HashMap::new();
    };
    if data.len() < INDEX_MAGIC.len() + 4 || !data.starts_with(INDEX_MAGIC) {
        return HashMap::new();
    }
    let payload = &data[..data.len() - 4];
    let stored_crc = u32::from_le_bytes(data[data.len() - 4..].try_into().unwrap());
    if update_content_id(u32::MAX, payload) != stored_crc {
        return HashMap::new();
    }
    let records = &payload[INDEX_MAGIC.len()..];
    if records.len() % INDEX_RECORD_LEN != 0 {
        return HashMap::new();
    }
    let mut map = HashMap::with_capacity(records.len() / INDEX_RECORD_LEN);
    for rec in records.chunks_exact(INDEX_RECORD_LEN) {
        let kind = rec[0];
        let id = u32::from_le_bytes(rec[1..5].try_into().unwrap());
        let ext_idx = rec[5];
        let size = u64::from_le_bytes(rec[6..14].try_into().unwrap());
        let mtime_secs = i64::from_le_bytes(rec[14..22].try_into().unwrap());
        let mtime_nanos = u32::from_le_bytes(rec[22..26].try_into().unwrap());
        let ino = u64::from_le_bytes(rec[26..34].try_into().unwrap());
        map.insert(
            (kind, id),
            IndexEntry {
                ext_idx,
                size,
                mtime_secs,
                mtime_nanos,
                ino,
            },
        );
    }
    map
}

fn link_or_copy(src: &Path, dst: &Path) -> io::Result<()> {
    match fs::hard_link(src, dst) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Err(err),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            let _ = fs::remove_file(dst);
            match fs::hard_link(src, dst) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Err(e),
                Err(_) => atomic_copy(src, dst),
            }
        }
        Err(_) => atomic_copy(src, dst),
    }
}

fn link_into_cache_atomic(src: &Path, cache_dir: &Path, dst: &Path) -> io::Result<()> {
    match fs::hard_link(src, dst) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            // Atomically swap a new hard link over the old directory entry so
            // existing readers/sessions keep their old inode untouched.
            let tmp = cache_dir.join(format!(".link-{}", uuid::Uuid::new_v4()));
            fs::hard_link(src, &tmp)?;
            if let Err(err) = fs::rename(&tmp, dst) {
                let _ = fs::remove_file(&tmp);
                return Err(err);
            }
            Ok(())
        }
        Err(err) => Err(err),
    }
}

fn link_or_copy_into_cache(src: &Path, cache_dir: &Path, dst: &Path) -> io::Result<()> {
    match link_into_cache_atomic(src, cache_dir, dst) {
        Ok(()) => {
            set_private_file_permissions(dst);
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Err(err),
        Err(_) => atomic_copy(src, dst),
    }
}

fn atomic_copy(src: &Path, dst: &Path) -> io::Result<()> {
    let dir = dst.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "destination path has no parent")
    })?;
    let mut reader = File::open(src)?;
    let mut staged = NamedTempFile::new_in(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = staged
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o600));
    }
    io::copy(&mut reader, &mut staged)?;
    staged.as_file().flush()?;
    staged.persist(dst).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hard_link_store_and_restore_share_inode_and_evict_corrupt_entries() -> io::Result<()> {
        let base = tempfile::tempdir()?;
        let cache_dir = base.path().join("cache");
        let src_dir = base.path().join("src");
        let restore_dir = base.path().join("restore");
        fs::create_dir_all(&src_dir)?;

        let icon_bytes = include_bytes!("../../../tests/native/equipment.dmi");
        let icon_id = update_content_id(u32::MAX, icon_bytes);
        let src_icon = src_dir.join(format!("{icon_id:08x}.dmi"));
        fs::write(&src_icon, icon_bytes)?;

        let sound_bytes = b"OggS hardlink test audio";
        let sound_id = update_content_id(u32::MAX, sound_bytes);
        let src_sound = src_dir.join(format!("{sound_id:08x}.ogg"));
        fs::write(&src_sound, sound_bytes)?;

        let cache = StaticCache::open(cache_dir.clone())?;
        assert!(cache.store_verified((ICON, icon_id), &src_icon)?);
        assert!(cache.store_verified((SOUND, sound_id), &src_sound)?);
        cache.flush_index()?;

        // Reopen from disk and restore via verified hard-link.
        let warm = StaticCache::open(cache_dir.clone())?;
        let mut scratch = Vec::new();
        let restored_icon = warm.restore((ICON, icon_id), &restore_dir, &mut scratch)?.unwrap();
        let restored_sound = warm.restore((SOUND, sound_id), &restore_dir, &mut scratch)?.unwrap();
        assert_eq!(restored_icon, format!("{icon_id:08x}.dmi"));
        assert_eq!(restored_sound, format!("{sound_id:08x}.ogg"));
        // Streaming CRC verification must not allocate into `scratch`.
        assert!(scratch.is_empty());

        let cached_icon = cache_dir.join(format!("03-{icon_id:08x}"));
        let restored_icon_path = restore_dir.join(&restored_icon);
        assert_eq!(fs::read(&restored_icon_path)?, icon_bytes);
        assert_eq!(fs::read(restore_dir.join(&restored_sound))?, sound_bytes);

        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            assert_eq!(
                fs::metadata(&src_icon)?.ino(),
                fs::metadata(&cached_icon)?.ino(),
                "store_verified should hard-link on the same filesystem"
            );
            assert_eq!(
                fs::metadata(&cached_icon)?.ino(),
                fs::metadata(&restored_icon_path)?.ino(),
                "restore should hard-link on the same filesystem"
            );
            assert_eq!(fs::metadata(&cache_dir)?.permissions().mode() & 0o777, 0o700);
            assert_eq!(fs::metadata(&cached_icon)?.permissions().mode() & 0o777, 0o600);
        }

        // Corrupting a cached file on disk (even with identical size) triggers CRC mismatch,
        // auto-deletes the corrupt cache file, and returns Ok(None).
        let _ = fs::remove_file(&cached_icon);
        let mut flipped = icon_bytes.to_vec();
        let mid = flipped.len() / 2;
        flipped[mid] ^= 0x55;
        fs::write(&cached_icon, &flipped)?;
        let after_corrupt = StaticCache::open(cache_dir.clone())?;
        assert_eq!(after_corrupt.restore((ICON, icon_id), &restore_dir, &mut scratch)?, None);
        assert!(
            !cached_icon.exists(),
            "corrupted cached file must be deleted on CRC-32 mismatch"
        );

        // `store` verifies content ID, rejects mismatched IDs, and re-populates via hard-link.
        assert!(!after_corrupt.store((ICON, icon_id ^ 1), &src_icon, &mut scratch)?);
        assert!(after_corrupt.store((ICON, icon_id), &src_icon, &mut scratch)?);
        let reloaded = StaticCache::open(cache_dir)?;
        scratch.clear();
        assert_eq!(
            reloaded.restore((ICON, icon_id), &restore_dir, &mut scratch)?.as_deref(),
            Some(format!("{icon_id:08x}.dmi").as_str())
        );
        assert!(scratch.is_empty());
        Ok(())
    }

    #[test]
    fn per_host_port_isolation_prevents_cross_server_crc32_poisoning() -> io::Result<()> {
        let base = tempfile::tempdir()?;
        let cache_root = base.path().join("v2");
        let src_dir = base.path().join("src");
        let restore_a = base.path().join("restore_a");
        let restore_b = base.path().join("restore_b");
        fs::create_dir_all(&src_dir)?;

        let bytes = include_bytes!("../../../tests/native/equipment.dmi");
        let crc_id = update_content_id(u32::MAX, bytes);
        let src_file = src_dir.join(format!("{crc_id:08x}.dmi"));
        fs::write(&src_file, bytes)?;

        let server_a = StaticCache::open_for_server(&cache_root, "byond://StationA.Example:1337")?;
        let server_b = StaticCache::open_for_server(&cache_root, "byond://StationA.Example:1338")?;
        let server_c = StaticCache::open_for_server(&cache_root, "byond://StationB.Example:1337")?;
        assert_ne!(server_a.dir(), server_b.dir());
        assert_ne!(server_a.dir(), server_c.dir());
        assert_eq!(server_a.dir(), cache_root.join("stationa.example_1337"));
        assert_eq!(server_b.dir(), cache_root.join("stationa.example_1338"));
        assert_eq!(server_c.dir(), cache_root.join("stationb.example_1337"));

        // Store resource under server A only.
        assert!(server_a.store_verified((ICON, crc_id), &src_file)?);
        server_a.flush_index()?;

        let mut scratch = Vec::new();
        // Server A hits its own cache.
        assert!(server_a.restore((ICON, crc_id), &restore_a, &mut scratch)?.is_some());
        // Different port (server B) and different host (server C) MUST NOT receive server A's entry!
        assert_eq!(server_b.restore((ICON, crc_id), &restore_b, &mut scratch)?, None);
        assert_eq!(server_c.restore((ICON, crc_id), &restore_b, &mut scratch)?, None);

        // Re-scoping from a Hub world ref to resolved host:port isolates strictly under the resolved server.
        let hub_cache = StaticCache::open_for_server(&cache_root, "byond://BYOND.world.99999")?;
        let scoped = hub_cache.scope_for_server("stationa.example:1337")?;
        assert_eq!(scoped.dir(), server_a.dir());
        assert!(scoped.restore((ICON, crc_id), &restore_a, &mut scratch)?.is_some());
        Ok(())
    }

    #[test]
    fn normalize_server_scope_sanitizes_tricky_hosts_without_collisions() {
        assert_eq!(
            normalize_server_scope("byond://Station.Example:1337/"),
            "station.example_1337"
        );
        assert_eq!(normalize_server_scope("127.0.0.1:2506"), "127.0.0.1_2506");
        let ipv6 = normalize_server_scope("byond://[::1]:2506");
        assert!(!ipv6.contains([':', '/', '\\', '[', ']']));
        let traversal = normalize_server_scope("byond://../../etc/passwd:1337");
        assert!(!traversal.contains("..") && !traversal.contains('/'));
        assert_ne!(
            normalize_server_scope("foo_bar:1337"),
            normalize_server_scope("foo/bar:1337")
        );
        assert_ne!(
            normalize_server_scope("127.0.0.1:1337"),
            normalize_server_scope("127.0.0.1:1338")
        );
    }

    #[test]
    fn bounded_lru_pruning_enforces_global_budget_across_server_dirs() -> io::Result<()> {
        let base = tempfile::tempdir()?;
        let cache_root = base.path().join("v2");
        let src_dir = base.path().join("src");
        let restore_dir = base.path().join("restore");
        fs::create_dir_all(&src_dir)?;

        let payload_a = vec![b'A'; 600];
        let payload_b = vec![b'B'; 600];
        let payload_c = vec![b'C'; 600];
        let id_a = update_content_id(u32::MAX, &payload_a);
        let id_b = update_content_id(u32::MAX, &payload_b);
        let id_c = update_content_id(u32::MAX, &payload_c);

        let file_a = src_dir.join(format!("{id_a:08x}.ogg"));
        let file_b = src_dir.join(format!("{id_b:08x}.ogg"));
        let file_c = src_dir.join(format!("{id_c:08x}.ogg"));
        fs::write(&file_a, &payload_a)?;
        fs::write(&file_b, &payload_b)?;
        fs::write(&file_c, &payload_c)?;

        // Total budget across BOTH server directories = 1300 bytes (fits 2 x 600, evicts 1).
        let srv1 = StaticCache::open_for_server(&cache_root, "alpha.example:1337")?.with_max_bytes(1300);
        let srv2 = StaticCache::open_for_server(&cache_root, "beta.example:2506")?.with_max_bytes(1300);

        assert!(srv1.store_verified((SOUND, id_a), &file_a)?);
        assert!(srv2.store_verified((SOUND, id_b), &file_b)?);
        assert!(srv2.store_verified((SOUND, id_c), &file_c)?);

        // Make timestamps strictly ordered: A oldest, B middle, C newest.
        let now = SystemTime::now();
        let path_a = srv1.dir().join(format!("02-{id_a:08x}.ogg"));
        let path_b = srv2.dir().join(format!("02-{id_b:08x}.ogg"));
        let path_c = srv2.dir().join(format!("02-{id_c:08x}.ogg"));
        OpenOptions::new().write(true).open(&path_a)?.set_modified(now - Duration::from_secs(300))?;
        OpenOptions::new().write(true).open(&path_b)?.set_modified(now - Duration::from_secs(200))?;
        OpenOptions::new().write(true).open(&path_c)?.set_modified(now - Duration::from_secs(100))?;

        // Restoring A touches its mtime to now, making B the oldest across both servers!
        let mut scratch = Vec::new();
        assert!(srv1.restore((SOUND, id_a), &restore_dir, &mut scratch)?.is_some());

        // Pruning from srv1 enforces the cross-server 1300-byte budget and evicts B from srv2!
        srv1.prune()?;
        assert!(path_a.exists(), "recently restored A must survive LRU prune");
        assert!(!path_b.exists(), "oldest entry B in sibling server dir must be evicted");
        assert!(path_c.exists(), "newer entry C must survive LRU prune");
        Ok(())
    }

    #[test]
    fn parse_cache_filename_handles_icons_sounds_and_ignores_index() {
        assert_eq!(parse_cache_filename(Some("03-1234abcd")), Some((ICON, 0x1234_abcd)));
        assert_eq!(parse_cache_filename(Some("02-deadbeef.ogg")), Some((SOUND, 0xdead_beef)));
        assert_eq!(parse_cache_filename(Some("06-00000001")), Some((6, 1)));
        assert_eq!(parse_cache_filename(Some("index.v2")), None);
        assert_eq!(parse_cache_filename(Some("02-deadbeef.exe")), None);
        assert_eq!(parse_cache_filename(Some("02-deadbeef")), None);
    }

    #[test]
    fn root_resolution_precedence_and_for_upstream_in_namespace_layout() -> io::Result<()> {
        let base = tempfile::tempdir()?;
        let env_dir = base.path().join("env-bridge");
        let override_dir = base.path().join("override-bridge");

        // Precedence: env > root_override > default_root()
        assert_eq!(
            StaticCache::resolve_root(
                Some(env_dir.as_os_str().to_owned()),
                Some(override_dir.as_path()),
            ),
            Some(env_dir.clone())
        );
        assert_eq!(
            StaticCache::resolve_root(
                Some(std::ffi::OsString::new()),
                Some(override_dir.as_path()),
            ),
            Some(override_dir.clone())
        );
        assert_eq!(
            StaticCache::resolve_root(None, Some(Path::new(""))),
            StaticCache::default_root()
        );
        assert_eq!(
            StaticCache::resolve_root(None, None),
            StaticCache::default_root()
        );

        // When DMRUN_BRIDGE_CACHE_DIR is unset, for_upstream_in places v2/<host>_<port> and sessions/ under override_dir.
        if dmrun_core::settings::env_var_os("DMRUN_BRIDGE_CACHE_DIR")
            .filter(|p| !p.is_empty())
            .is_none()
        {
            let cache = StaticCache::for_upstream_in(
                Some(override_dir.as_path()),
                "byond://Station.Example:1337",
            )?
            .expect("static cache opens under override dir");
            assert_eq!(cache.dir(), override_dir.join("v2").join("station.example_1337"));
            assert!(cache.dir().is_dir());

            let session_tmp = cache.sessions_tempdir()?;
            assert!(
                session_tmp.path().starts_with(override_dir.join("sessions")),
                "sessions_tempdir must sit under <root>/sessions, got {}",
                session_tmp.path().display()
            );
        }
        Ok(())
    }
}
