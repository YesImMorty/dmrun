//! /savefile: BYOND's database directories. Each directory has a buffer of
//! values and child directories; `F["path"] << v` replaces a buffer, `F << v`
//! appends to the current one, `>>` reads. Objects become a hidden `.N`
//! child directory holding their `type` and what their Write() saves, and
//! references within one operation as relative `object("..")` paths.
//!
//! Files are kept on disk in BYOND's ExportText format behind a marker line
//! for new saves. Stock 516 binary files are decoded into a shared in-memory
//! tree. Even an explicit Flush after a mutation preserves the binary original.
//! tests/diff/savefile*.dme.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::fast::{HashMap, HashSet};

use crate::interp::{err, Kind, RtResult, Vm};
use crate::value::{ObjId, Value};

const LEGACY_APPEARANCE_FIELDS: [&str; 8] = ["icon", "icon_state", "layer", "dir", "pixel_x", "pixel_y", "text", "pixel_z"];
const MAX_SAVE_BYTES: usize = 64 << 20;
const MAX_NODES: usize = 1_000_000;
const MAX_VALUES: usize = 2_000_000;
const MAX_NESTING: usize = 128;
pub(crate) const MARKER: &str = "// dmrun savefile (BYOND ExportText format)";

#[derive(Clone, Debug, PartialEq)]
pub enum SVal {
    Null,
    Num(f32),
    Text(String),
    Path(String),
    /// Items with optional associated values.
    List(Vec<(SVal, Option<SVal>)>),
    File { name: String, data: Vec<u8>, kind: u8 },
    ByteText(Vec<u8>),
    Unrecognized,
    // A partially written second value after a stock terminal empty alist.
    DamagedAlistTail(u8),
    LegacyAppearance(Vec<Option<SVal>>),
    Alist(Vec<(SVal, Option<SVal>)>),
    Appearance(Box<SVal>, Vec<(String, SVal)>),
    Matrix([f32; 6]),
    Vector([f32; 3], usize),
    Pixloc(f32, f32, i32),
    Located(u32, Rc<SVal>),
    Reference(String, u32),
    /// An object directory, relative to the directory holding the value.
    Obj(String),
}

#[derive(Default, Debug, Clone)]
pub struct Node {
    pub buf: Vec<SVal>,
    pub kids: Vec<(String, Node)>,
    /// Made by dir.Add(): saved even while empty. Directories that were only
    /// read or changed into are not.
    pub keep: bool,
    locations: HashMap<u32, Rc<SVal>>,
}

impl Node {
    fn child(&self, name: &str) -> Option<&Node> {
        self.kids.iter().find(|(k, _)| k == name).map(|(_, n)| n)
    }

    fn child_mut(&mut self, name: &str) -> &mut Node {
        if let Some(i) = self.kids.iter().position(|(k, _)| k == name) {
            return &mut self.kids[i].1;
        }
        self.kids.push((name.to_string(), Node::default()));
        &mut self.kids.last_mut().unwrap().1
    }

    fn at(&self, path: &[String]) -> Option<&Node> {
        path.iter().try_fold(self, |n, k| n.child(k))
    }

    fn at_mut(&mut self, path: &[String]) -> &mut Node {
        path.iter().fold(self, |n, k| n.child_mut(k))
    }

    /// Whether anything is stored here or below (empty directories are not saved).
    fn has_data(&self) -> bool {
        self.keep || !self.buf.is_empty() || self.kids.iter().any(|(_, n)| n.has_data())
    }
}

#[derive(Default)]
pub struct Data {
    pub root: Node,
    /// The file on disk; None for temporary savefiles.
    pub disk: Option<PathBuf>,
    binary_version: Option<(u16, u16)>,
    binary_mutation_warned: Cell<bool>,
    retry_after: Option<std::time::Instant>,
}

pub struct Handle {
    pub data: Rc<RefCell<Data>>,
    pub name: String,
    pub cd: Vec<String>,
    version: Cell<(f32, f32)>,
    pending_version: Cell<Option<(u16, u16)>>,
    /// Read position in the current buffer.
    pub pos: usize,
    /// The current buffer is replaced by the next `F << v` (cd was set).
    pub fresh: bool,
}

impl Data {
    fn load(&mut self, bytes: &[u8]) -> Result<(), String> {
        if let Some(body) = bytes.strip_prefix(MARKER.as_bytes()) {
            import(std::str::from_utf8(body).map_err(|e| e.to_string())?, &mut self.root)?;
        } else if !bytes.is_empty() {
            let (root, version) = binary::decode(bytes)?;
            self.root = root;
            self.binary_version = Some(version);
            self.disk = None; // No binary writer. Never enqueue this path for text persistence.
        }
        Ok(())
    }
}

impl Handle {
    // Stock exposes the header version after the first directory operation.
    fn touch(&self) {
        if let Some((v, b)) = self.pending_version.take() {
            self.version.set((f32::from(v), f32::from(b)));
        }
    }

    fn queue_write(&self, data: &Data, pending: &mut HashMap<PathBuf, Rc<RefCell<Data>>>) {
        if let Some(path) = &data.disk {
            if !pending.contains_key(path) {
                pending.insert(path.clone(), self.data.clone());
            }
        } else if data.binary_version.is_some() && !data.binary_mutation_warned.replace(true) {
            eprintln!("[savefile] changes to binary savefile {} are in memory only", self.name);
        }
    }
}

#[derive(Default)]
pub struct Savefiles {
    pub handles: HashMap<ObjId, Handle>,
    /// Open files by path: handles on one file share its data.
    pub files: HashMap<PathBuf, std::rc::Weak<RefCell<Data>>>,
    /// Hold modified disk-backed data until a write is handed to the I/O worker
    /// (or succeeds synchronously on an explicit Flush).
    pending: HashMap<PathBuf, Rc<RefCell<Data>>>,
    /// Lazily spawned background disk writer shared by savefile persistence and
    /// buffered `text2file()` appends so the tick thread never stalls on disk sync.
    io: OnceCell<AsyncIo>,
    /// Objects written and read during the current top-level operation.
    pub(crate) written: HashMap<ObjId, Vec<String>>,
    pub(crate) read: HashMap<(ObjId, Vec<String>, Option<u32>), Value>,
    depth: usize,
}

const MAX_OPEN_APPEND_FILES: usize = 64;
const MAX_PENDING_APPEND_BYTES: usize = 4 << 20;

/// Normalize a path (including one that does not exist yet) into a stable
/// absolute key so savefile writes and `text2file`/`fdel`/`fexists` match.
pub(crate) fn canonical_io_key(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut clean = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                clean.pop();
            }
            other => clean.push(other.as_os_str()),
        }
    }
    // Resolve symlinks on the deepest existing ancestor while preserving
    // non-existent trailing components.
    let mut tail = Vec::new();
    let mut cur = clean.as_path();
    loop {
        if let Ok(canon) = std::fs::canonicalize(cur) {
            let mut out = canon;
            for part in tail.into_iter().rev() {
                out.push(part);
            }
            return out;
        }
        let Some(name) = cur.file_name() else {
            return clean;
        };
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            return clean;
        };
        cur = parent;
    }
}

/// Atomic file replacement without synchronous fsync for background tick writes.
/// Readers never observe a partial write; explicit `Flush()` / shutdown syncs.
fn replace_atomic_fast(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let mut temporary = tempfile::NamedTempFile::new_in(dir)?;
    if let Ok(previous) = std::fs::metadata(path) {
        temporary
            .as_file()
            .set_permissions(previous.permissions())?;
    }
    temporary.write_all(bytes)?;
    temporary.persist(path).map_err(|e| e.error)?;
    Ok(())
}

struct PendingSave {
    seq: u64,
    bytes: Arc<[u8]>,
    durable: bool,
}

struct FailedSave {
    seq: u64,
    bytes: Arc<[u8]>,
    error: String,
    logged: bool,
    retry_after: Instant,
}

#[derive(Default)]
struct IoState {
    save_order: VecDeque<PathBuf>,
    save_pending: HashMap<PathBuf, PendingSave>,
    save_in_flight: HashMap<PathBuf, (u64, Arc<[u8]>)>,
    failed_saves: HashMap<PathBuf, FailedSave>,
    undurable_saves: HashSet<PathBuf>,

    append_order: VecDeque<PathBuf>,
    append_pending: HashMap<PathBuf, Vec<u8>>,
    append_in_flight: HashSet<PathBuf>,
    known_append_ok: HashSet<PathBuf>,
    new_handles: HashMap<PathBuf, std::fs::File>,
    close_handles: HashSet<PathBuf>,

    next_seq: u64,
    shutdown: bool,
}

impl IoState {
    fn path_matches(candidate: &Path, target: &Path) -> bool {
        candidate == target || candidate.starts_with(target)
    }

    fn path_overlaps(candidate: &Path, target: &Path) -> bool {
        candidate == target || candidate.starts_with(target) || target.starts_with(candidate)
    }

    fn any_pending_or_in_flight_matching(&self, target: &Path) -> bool {
        self.save_pending.keys().any(|p| Self::path_matches(p, target))
            || self.save_in_flight.keys().any(|p| Self::path_matches(p, target))
            || self.append_pending.keys().any(|p| Self::path_matches(p, target))
            || self.append_in_flight.iter().any(|p| Self::path_matches(p, target))
            || self.close_handles.iter().any(|p| Self::path_matches(p, target))
    }

    fn any_pending_or_in_flight_overlapping(&self, target: &Path) -> bool {
        self.save_pending.keys().any(|p| Self::path_overlaps(p, target))
            || self.save_in_flight.keys().any(|p| Self::path_overlaps(p, target))
            || self.append_pending.keys().any(|p| Self::path_overlaps(p, target))
            || self.append_in_flight.iter().any(|p| Self::path_overlaps(p, target))
            || self.close_handles.iter().any(|p| Self::path_overlaps(p, target))
    }

    fn all_idle(&self) -> bool {
        self.save_pending.is_empty()
            && self.save_in_flight.is_empty()
            && self.append_pending.is_empty()
            && self.append_in_flight.is_empty()
            && self.close_handles.is_empty()
    }
}

enum IoJob {
    CloseHandle(PathBuf),
    Append {
        path: PathBuf,
        bytes: Vec<u8>,
        handle: Option<std::fs::File>,
    },
    Save {
        path: PathBuf,
        seq: u64,
        bytes: Arc<[u8]>,
        durable: bool,
    },
}

struct AsyncIo {
    shared: Arc<(Mutex<IoState>, Condvar)>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl AsyncIo {
    fn spawn() -> Self {
        let shared = Arc::new((Mutex::new(IoState::default()), Condvar::new()));
        let bg = shared.clone();
        let worker = std::thread::Builder::new()
            .name("dmrun-disk-io".into())
            .spawn(move || Self::worker_loop(bg))
            .ok();
        Self { shared, worker }
    }

    fn lru_touch(lru: &mut VecDeque<PathBuf>, path: &Path) {
        if let Some(pos) = lru.iter().position(|p| p == path) {
            lru.remove(pos);
        }
        lru.push_back(path.to_path_buf());
    }

    fn worker_loop(shared: Arc<(Mutex<IoState>, Condvar)>) {
        let (lock, cond) = &*shared;
        let mut open_files: HashMap<PathBuf, std::fs::File> = HashMap::default();
        let mut open_lru: VecDeque<PathBuf> = VecDeque::new();
        loop {
            let job = {
                let mut st = lock.lock().unwrap();
                loop {
                    if let Some(path) = st.close_handles.iter().next().cloned() {
                        st.close_handles.remove(&path);
                        st.new_handles.remove(&path);
                        st.known_append_ok.remove(&path);
                        break IoJob::CloseHandle(path);
                    }
                    if let Some(path) = st.append_order.pop_front() {
                        if let Some(bytes) = st.append_pending.remove(&path) {
                            let handle = st.new_handles.remove(&path);
                            st.append_in_flight.insert(path.clone());
                            break IoJob::Append { path, bytes, handle };
                        }
                        continue;
                    }
                    if let Some(path) = st.save_order.pop_front() {
                        if let Some(save) = st.save_pending.remove(&path) {
                            st.save_in_flight
                                .insert(path.clone(), (save.seq, save.bytes.clone()));
                            break IoJob::Save {
                                path,
                                seq: save.seq,
                                bytes: save.bytes,
                                durable: save.durable,
                            };
                        }
                        continue;
                    }
                    if st.shutdown {
                        return;
                    }
                    st = cond.wait(st).unwrap();
                }
            };

            match job {
                IoJob::CloseHandle(path) => {
                    open_files.remove(&path);
                    if let Some(pos) = open_lru.iter().position(|p| p == &path) {
                        open_lru.remove(pos);
                    }
                    let _guard = lock.lock().unwrap();
                    cond.notify_all();
                }
                IoJob::Append { path, bytes, handle } => {
                    if let Some(fh) = handle {
                        open_files.insert(path.clone(), fh);
                        Self::lru_touch(&mut open_lru, &path);
                    }
                    let res = (|| -> std::io::Result<()> {
                        let fh = match open_files.get_mut(&path) {
                            Some(fh) => {
                                Self::lru_touch(&mut open_lru, &path);
                                fh
                            }
                            None => {
                                if let Some(parent) = path.parent() {
                                    std::fs::create_dir_all(parent)?;
                                }
                                let fh = std::fs::OpenOptions::new()
                                    .create(true)
                                    .append(true)
                                    .open(&path)?;
                                open_files.insert(path.clone(), fh);
                                Self::lru_touch(&mut open_lru, &path);
                                open_files.get_mut(&path).unwrap()
                            }
                        };
                        fh.write_all(&bytes)
                    })();
                    let mut evicted = Vec::new();
                    while open_files.len() > MAX_OPEN_APPEND_FILES {
                        if let Some(oldest) = open_lru.pop_front() {
                            if oldest != path {
                                open_files.remove(&oldest);
                                evicted.push(oldest);
                            } else {
                                open_lru.push_back(oldest);
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                    let mut st = lock.lock().unwrap();
                    for old in evicted {
                        st.known_append_ok.remove(&old);
                    }
                    st.append_in_flight.remove(&path);
                    if res.is_err() {
                        open_files.remove(&path);
                        if let Some(pos) = open_lru.iter().position(|p| p == &path) {
                            open_lru.remove(pos);
                        }
                        st.known_append_ok.remove(&path);
                    }
                    cond.notify_all();
                }
                IoJob::Save { path, seq, bytes, durable } => {
                    if open_files.remove(&path).is_some() {
                        if let Some(pos) = open_lru.iter().position(|p| p == &path) {
                            open_lru.remove(pos);
                        }
                    }
                    let res = if durable {
                        crate::persistence::replace(&path, &bytes)
                    } else {
                        replace_atomic_fast(&path, &bytes)
                    };
                    let mut st = lock.lock().unwrap();
                    st.known_append_ok.remove(&path);
                    if st.save_in_flight.get(&path).is_some_and(|(s, _)| *s == seq) {
                        st.save_in_flight.remove(&path);
                    }
                    match res {
                        Ok(()) => {
                            if st.failed_saves.get(&path).is_some_and(|f| f.seq <= seq) {
                                st.failed_saves.remove(&path);
                            }
                            if durable {
                                st.undurable_saves.remove(&path);
                            } else if !st.save_pending.contains_key(&path) {
                                st.undurable_saves.insert(path);
                            }
                        }
                        Err(err) => {
                            if !st.save_pending.contains_key(&path) {
                                st.failed_saves.insert(
                                    path,
                                    FailedSave {
                                        seq,
                                        bytes,
                                        error: err.to_string(),
                                        logged: false,
                                        retry_after: Instant::now() + Duration::from_secs(1),
                                    },
                                );
                            }
                        }
                    }
                    cond.notify_all();
                }
            }
        }
    }

    fn enqueue_save(&self, path: PathBuf, bytes: Arc<[u8]>, durable: bool) -> Result<(), String> {
        if self.worker.is_none() {
            let res = if durable {
                crate::persistence::replace(&path, &bytes)
            } else {
                replace_atomic_fast(&path, &bytes)
            };
            return res.map_err(|e| format!("write savefile {}: {e}", path.display()));
        }
        let (lock, cond) = &*self.shared;
        let mut st = lock.lock().unwrap();
        st.next_seq += 1;
        let seq = st.next_seq;
        // Close any open text2file handle on the same path before replacing it.
        if st.known_append_ok.remove(&path) {
            st.close_handles.insert(path.clone());
        }
        st.new_handles.remove(&path);
        match st.save_pending.get_mut(&path) {
            Some(existing) => {
                existing.seq = seq;
                existing.bytes = bytes;
                existing.durable |= durable;
            }
            None => {
                st.save_pending.insert(
                    path.clone(),
                    PendingSave { seq, bytes, durable },
                );
                st.save_order.push_back(path);
            }
        }
        cond.notify_one();
        Ok(())
    }

    fn append_text_result(&self, key: PathBuf, bytes: Vec<u8>) -> std::io::Result<()> {
        if self.worker.is_none() {
            if let Some(parent) = key.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent)?;
            }
            let mut fh = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&key)?;
            return fh.write_all(&bytes);
        }
        let (lock, cond) = &*self.shared;
        let mut st = lock.lock().unwrap();
        // Keep exact ordering if a savefile write or close is pending on this path.
        if st.save_pending.contains_key(&key)
            || st.save_in_flight.contains_key(&key)
            || st.close_handles.contains(&key)
        {
            while st.save_pending.contains_key(&key)
                || st.save_in_flight.contains_key(&key)
                || st.close_handles.contains(&key)
            {
                st = cond.wait(st).unwrap();
            }
        }
        if st.known_append_ok.contains(&key) {
            // Backpressure guard so an extreme burst stays bounded in memory.
            while st
                .append_pending
                .get(&key)
                .is_some_and(|buf| buf.len() >= MAX_PENDING_APPEND_BYTES)
            {
                st = cond.wait(st).unwrap();
            }
            if st.known_append_ok.contains(&key) {
                match st.append_pending.get_mut(&key) {
                    Some(buf) => buf.extend_from_slice(&bytes),
                    None => {
                        st.append_pending.insert(key.clone(), bytes);
                        st.append_order.push_back(key);
                        cond.notify_one();
                    }
                }
                return Ok(());
            }
        }
        drop(st);

        // First write to a new (or evicted/reopened) path: validate and create
        // the file once so invalid paths fail immediately and parent directories
        // exist right away, then hand the open descriptor to the worker.
        if let Some(parent) = key.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let fh = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&key)?;

        let mut st = lock.lock().unwrap();
        st.known_append_ok.insert(key.clone());
        st.new_handles.insert(key.clone(), fh);
        match st.append_pending.get_mut(&key) {
            Some(buf) => buf.extend_from_slice(&bytes),
            None => {
                st.append_pending.insert(key.clone(), bytes);
                st.append_order.push_back(key);
            }
        }
        cond.notify_one();
        Ok(())
    }

    fn append_text(&self, key: PathBuf, bytes: Vec<u8>) -> bool {
        self.append_text_result(key, bytes).is_ok()
    }

    fn mark_undurable(&self, key: PathBuf) {
        let (lock, _) = &*self.shared;
        lock.lock().unwrap().undurable_saves.insert(key);
    }

    fn latest_savefile_bytes(&self, key: &Path) -> Option<Arc<[u8]>> {
        let (lock, _) = &*self.shared;
        let st = lock.lock().unwrap();
        if st.append_pending.contains_key(key) || st.append_in_flight.contains(key) {
            return None;
        }
        if let Some(p) = st.save_pending.get(key) {
            return Some(p.bytes.clone());
        }
        if let Some((_, bytes)) = st.save_in_flight.get(key) {
            return Some(bytes.clone());
        }
        if let Some(failed) = st.failed_saves.get(key) {
            return Some(failed.bytes.clone());
        }
        None
    }

    fn path_pending_exists(&self, key: &Path) -> bool {
        let (lock, _) = &*self.shared;
        let st = lock.lock().unwrap();
        st.save_pending.keys().any(|p| IoState::path_matches(p, key))
            || st.save_in_flight.keys().any(|p| IoState::path_matches(p, key))
            || st.append_pending.keys().any(|p| IoState::path_matches(p, key))
            || st.append_in_flight.iter().any(|p| IoState::path_matches(p, key))
    }

    fn flush_matching(&self, key: &Path) {
        let (lock, cond) = &*self.shared;
        let mut st = lock.lock().unwrap();
        while st.any_pending_or_in_flight_matching(key) {
            st = cond.wait(st).unwrap();
        }
    }

    fn flush_overlapping(&self, key: &Path) {
        let (lock, cond) = &*self.shared;
        let mut st = lock.lock().unwrap();
        while st.any_pending_or_in_flight_overlapping(key) {
            st = cond.wait(st).unwrap();
        }
    }

    /// Cancel queued writes to `key` (or children of `key`), close any cached
    /// worker file descriptors, and wait for any overlapping in-flight I/O.
    /// Returns true if a queued savefile creation for `key` itself was cancelled.
    fn before_delete(&self, key: &Path) -> bool {
        let (lock, cond) = &*self.shared;
        let mut st = lock.lock().unwrap();
        let mut cancelled_exact = false;

        let match_save: Vec<PathBuf> = st
            .save_pending
            .keys()
            .filter(|p| IoState::path_matches(p, key))
            .cloned()
            .collect();
        for p in match_save {
            if p == key {
                cancelled_exact = true;
            }
            st.save_pending.remove(&p);
        }
        let match_failed: Vec<PathBuf> = st
            .failed_saves
            .keys()
            .filter(|p| IoState::path_matches(p, key))
            .cloned()
            .collect();
        for p in match_failed {
            st.failed_saves.remove(&p);
        }
        st.undurable_saves.retain(|p| !IoState::path_matches(p, key));

        let match_append: Vec<PathBuf> = st
            .append_pending
            .keys()
            .filter(|p| IoState::path_matches(p, key))
            .cloned()
            .collect();
        for p in match_append {
            st.append_pending.remove(&p);
        }

        let match_open: Vec<PathBuf> = st
            .known_append_ok
            .iter()
            .filter(|p| IoState::path_matches(p, key))
            .cloned()
            .collect();
        let mut need_notify = false;
        for p in match_open {
            st.known_append_ok.remove(&p);
            st.new_handles.remove(&p);
            st.close_handles.insert(p);
            need_notify = true;
        }
        if need_notify {
            cond.notify_one();
        }
        while st.save_in_flight.keys().any(|p| IoState::path_matches(p, key))
            || st.append_in_flight.iter().any(|p| IoState::path_matches(p, key))
            || st.close_handles.iter().any(|p| IoState::path_matches(p, key))
        {
            st = cond.wait(st).unwrap();
        }
        cancelled_exact
    }

    /// Before overwriting `key`, ensure any ancestor file writes finish and any
    /// queued write/open fd for `key` itself is cancelled and closed.
    fn before_overwrite(&self, key: &Path) {
        let (lock, cond) = &*self.shared;
        let mut st = lock.lock().unwrap();
        st.save_pending.remove(key);
        st.failed_saves.remove(key);
        st.undurable_saves.remove(key);
        st.append_pending.remove(key);
        if st.known_append_ok.remove(key) {
            st.new_handles.remove(key);
            st.close_handles.insert(key.to_path_buf());
            cond.notify_one();
        }
        while st.any_pending_or_in_flight_overlapping(key) {
            st = cond.wait(st).unwrap();
        }
    }

    fn poll_background_failures(&self, now: Instant) {
        let (lock, cond) = &*self.shared;
        let mut st = lock.lock().unwrap();
        if st.failed_saves.is_empty() {
            return;
        }
        let mut retry = Vec::new();
        for (path, failed) in &mut st.failed_saves {
            if !failed.logged {
                eprintln!("[savefile] write savefile {}: {}", path.display(), failed.error);
                failed.logged = true;
            }
            if now >= failed.retry_after {
                retry.push((path.clone(), failed.bytes.clone()));
            }
        }
        for (path, bytes) in retry {
            st.failed_saves.remove(&path);
            st.next_seq += 1;
            let seq = st.next_seq;
            if !st.save_pending.contains_key(&path) {
                st.save_pending.insert(
                    path.clone(),
                    PendingSave { seq, bytes, durable: false },
                );
                st.save_order.push_back(path);
                cond.notify_one();
            }
        }
    }

    fn flush_all_durable(&self) -> Result<(), String> {
        let (lock, cond) = &*self.shared;
        let mut st = lock.lock().unwrap();
        for save in st.save_pending.values_mut() {
            save.durable = true;
        }
        if !st.all_idle() {
            cond.notify_one();
            while !st.all_idle() {
                st = cond.wait(st).unwrap();
            }
        }
        let failed: Vec<(PathBuf, FailedSave)> = st.failed_saves.drain().collect();
        let undurable: Vec<PathBuf> = st.undurable_saves.drain().collect();
        drop(st);

        let mut first_error: Option<String> = None;
        let mut still_failed = Vec::new();
        for (path, mut f) in failed {
            match crate::persistence::replace(&path, &f.bytes) {
                Ok(()) => {}
                Err(error) => {
                    let message = format!("write savefile {}: {error}", path.display());
                    if !f.logged {
                        eprintln!("[savefile] {message}");
                        f.logged = true;
                    }
                    f.error = error.to_string();
                    f.retry_after = Instant::now() + Duration::from_secs(1);
                    first_error.get_or_insert(message);
                    still_failed.push((path, f));
                }
            }
        }
        if !still_failed.is_empty() {
            let mut st = lock.lock().unwrap();
            for (path, f) in still_failed {
                st.failed_saves.insert(path, f);
            }
        }
        // Sync any previously written non-durable savefiles that still exist.
        #[cfg(unix)]
        let mut synced_dirs: HashSet<PathBuf> = HashSet::default();
        for path in undurable {
            if let Ok(file) = std::fs::File::open(&path) {
                let _ = file.sync_all();
                #[cfg(unix)]
                if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    if synced_dirs.insert(dir.to_path_buf()) {
                        if let Ok(d) = std::fs::File::open(dir) {
                            let _ = d.sync_all();
                        }
                    }
                }
            }
        }
        match first_error {
            Some(msg) => Err(msg),
            None => Ok(()),
        }
    }

    fn drain_on_drop(&self) {
        let (lock, cond) = &*self.shared;
        let mut st = lock.lock().unwrap();
        st.shutdown = true;
        cond.notify_all();
        drop(st);
    }
}

impl Drop for AsyncIo {
    fn drop(&mut self) {
        self.drain_on_drop();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Savefiles {
    fn io_worker(&self) -> &AsyncIo {
        self.io.get_or_init(AsyncIo::spawn)
    }

    pub(crate) fn io_append_text(&self, path: &Path, bytes: Vec<u8>) -> bool {
        let key = canonical_io_key(path);
        self.io_worker().append_text(key, bytes)
    }

    pub(crate) fn io_append_text_result(&self, path: &Path, bytes: Vec<u8>) -> std::io::Result<()> {
        let key = canonical_io_key(path);
        self.io_worker().append_text_result(key, bytes)
    }

    pub(crate) fn io_mark_undurable(&self, path: &Path) {
        let key = canonical_io_key(path);
        self.io_worker().mark_undurable(key);
    }

    pub(crate) fn io_path_pending_exists(&self, path: &Path) -> bool {
        let Some(io) = self.io.get() else { return false };
        io.path_pending_exists(&canonical_io_key(path))
    }

    pub(crate) fn io_latest_savefile_bytes(&self, path: &Path) -> Option<Arc<[u8]>> {
        let io = self.io.get()?;
        io.latest_savefile_bytes(&canonical_io_key(path))
    }

    pub(crate) fn io_flush_path(&self, path: &Path) {
        if let Some(io) = self.io.get() {
            io.flush_overlapping(&canonical_io_key(path));
        }
    }

    pub(crate) fn io_flush_dir(&self, dir: &Path) {
        if let Some(io) = self.io.get() {
            io.flush_matching(&canonical_io_key(dir));
        }
    }

    pub(crate) fn io_before_delete(&self, path: &Path) -> bool {
        let Some(io) = self.io.get() else { return false };
        io.before_delete(&canonical_io_key(path))
    }

    pub(crate) fn io_before_overwrite(&self, path: &Path) {
        if let Some(io) = self.io.get() {
            io.before_overwrite(&canonical_io_key(path));
        }
    }

    pub(crate) fn io_flush_all_on_drop(&self) {
        if let Some(io) = self.io.get() {
            let (lock, cond) = &*io.shared;
            let mut st = lock.lock().unwrap();
            if !st.all_idle() {
                cond.notify_one();
                while !st.all_idle() {
                    st = cond.wait(st).unwrap();
                }
            }
        }
    }
}

pub fn base64_decode(s: &str) -> Vec<u8> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let bits: Vec<u8> = s.bytes().filter_map(val).collect();
    let mut out = Vec::with_capacity(bits.len() * 3 / 4);
    for chunk in bits.chunks(4) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (18 - 6 * i));
        out.extend_from_slice(&n.to_be_bytes()[1..chunk.len()]);
    }
    out
}

/// "a/b", "/a", "..", "." relative to `cd`.
fn resolve(cd: &[String], path: &str) -> Vec<String> {
    let mut out: Vec<String> = if path.starts_with('/') { Vec::new() } else { cd.to_vec() };
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            p => out.push(p.to_string()),
        }
    }
    out
}

fn relative(from: &[String], to: &[String]) -> String {
    let common = from.iter().zip(to).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<&str> = vec![".."; from.len() - common];
    parts.extend(to[common..].iter().map(String::as_str));
    if parts.is_empty() { ".".into() } else { parts.join("/") }
}

/// The exact decimal value of a float, as BYOND's ExportText writes numbers.
pub fn exact_decimal(n: f32) -> String {
    if n.is_nan() {
        return "nan".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if n == n.trunc() && n.abs() < 1e15 {
        return format!("{}", n as i64);
    }
    let bits = n.to_bits();
    let neg = bits >> 31 != 0;
    let exp = ((bits >> 23) & 0xff) as i32;
    let frac = bits & 0x7f_ffff;
    let (mant, e) = if exp == 0 { (frac as u64, -149) } else { ((frac | 0x80_0000) as u64, exp - 150) };
    // value = mant * 2^e; digits in base 10^9, least significant first.
    let mut digits: Vec<u64> = vec![mant];
    let mul = |d: &mut Vec<u64>, k: u64| {
        let mut carry = 0;
        for x in d.iter_mut() {
            let v = *x * k + carry;
            *x = v % 1_000_000_000;
            carry = v / 1_000_000_000;
        }
        while carry > 0 {
            d.push(carry % 1_000_000_000);
            carry /= 1_000_000_000;
        }
    };
    let mut scale = 0;
    if e >= 0 {
        for _ in 0..e {
            mul(&mut digits, 2);
        }
    } else {
        // mant / 2^k = mant * 5^k / 10^k
        for _ in 0..-e {
            mul(&mut digits, 5);
        }
        scale = (-e) as usize;
    }
    let mut s = digits.last().unwrap().to_string();
    for d in digits.iter().rev().skip(1) {
        s += &format!("{d:09}");
    }
    if scale > 0 {
        if s.len() <= scale {
            s = "0".repeat(scale - s.len() + 1) + &s;
        }
        let (int, fr) = s.split_at(s.len() - scale);
        let fr = fr.trim_end_matches('0');
        s = if fr.is_empty() { int.to_string() } else { format!("{int}.{fr}") };
    }
    if neg { format!("-{s}") } else { s }
}

// DM text may contain two-byte 0xff formatting macros outside UTF-8.
// Preserve those bytes in ExportText(file), and translate name markers when
// the interpreter requests a string.
fn dm_text(bytes: &[u8]) -> String {
    let mut result = String::new();
    let mut rest = bytes;
    while let Some(i) = rest.iter().position(|&b| b == 0xff) {
        result.push_str(&String::from_utf8_lossy(&rest[..i]));
        match rest.get(i + 1) {
            Some(0x15) => result.push(crate::text::PROPER),
            Some(0x16) => result.push(crate::text::IMPROPER),
            None => {
                result.push(char::REPLACEMENT_CHARACTER);
                return result;
            }
            Some(_) => {}
        }
        rest = &rest[i + 2..];
    }
    result.push_str(&String::from_utf8_lossy(rest));
    result
}

fn quoted(out: &mut Vec<u8>, bytes: &[u8]) {
    out.push(b'"');
    for &c in bytes {
        match c {
            b'"' | b'\\' | b'[' | b']' => {
                out.push(b'\\');
                out.push(c);
            }
            b'\n' => out.extend_from_slice(b"\\n"),
            _ => out.push(c),
        }
    }
    out.push(b'"');
}

fn value_newline(out: &mut Vec<u8>, indent: Option<usize>) {
    if let Some(tabs) = indent {
        out.push(b'\n');
        out.resize(out.len() + tabs, b'\t');
    }
}

fn values_text(out: &mut Vec<u8>, values: &[SVal], indent: Option<usize>) {
    for (i, v) in values.iter().enumerate() {
        if i != 0 {
            out.push(b',');
        }
        value_text(out, v, indent);
        if matches!(v, SVal::Unrecognized) {
            break;
        }
    }
}

fn value_text(out: &mut Vec<u8>, v: &SVal, indent: Option<usize>) {
    use std::io::Write;
    match v {
        SVal::Null => out.extend_from_slice(b"null"),
        SVal::Unrecognized => out.extend_from_slice(b"null /*unrecognized data*/"),
        SVal::DamagedAlistTail(tag) => {
            // Stock exports these truncated trailing tags using zero-filled
            // fields. Reading the damaged value itself reports an error.
            let text = match tag {
                2 => "null /*invalid data*/",
                3 => "",
                5 | 10 | 13 => "list()",
                6..=8 => "null /*old format*/",
                9 => "appearance()",
                11 => "object(\"\")",
                12 => "object(\"\",0)",
                14 => "mutable_appearance()",
                15 => "matrix(0,0,0,0,0,0)",
                16 => "pixloc(1,1,1)",
                17 => "vector()",
                18 => "alist()",
                _ => unreachable!(),
            };
            out.extend_from_slice(text.as_bytes());
        }
        SVal::LegacyAppearance(slots) => {
            out.extend_from_slice(b"appearance(");
            for (i, slot) in slots.iter().enumerate() {
                if i != 0 {
                    out.push(b',');
                }
                if let Some(v) = slot {
                    value_text(out, v, indent);
                }
            }
            out.push(b')');
        }
        SVal::Num(n) => out.extend_from_slice(exact_decimal(*n).as_bytes()),
        SVal::Text(t) => quoted(out, t.as_bytes()),
        SVal::ByteText(t) => quoted(out, t),
        SVal::Path(p) => out.extend_from_slice(p.as_bytes()),
        SVal::List(items) | SVal::Alist(items) => {
            if matches!(v, SVal::Alist(_)) {
                out.push(b'a');
            }
            out.extend_from_slice(b"list(");
            let mut end = 0;
            let mut associated = false;
            let mut multiline = false;
            for (i, (key, val)) in items.iter().enumerate() {
                if i == end {
                    // The shared boundary key is printed with the preceding run.
                    let start = i.saturating_sub(1);
                    end = if matches!(v, SVal::Alist(_)) {
                        items.len()
                    } else {
                        items[start..]
                            .iter()
                            .position(|(_, a)| a.is_some() != associated)
                            .map_or(items.len(), |n| start + n + 1)
                    };
                    multiline = end - start > 10;
                    associated = !associated;
                }
                if i != 0 {
                    out.push(b',');
                }
                if multiline {
                    value_newline(out, indent);
                }
                value_text(out, key, indent);
                if let Some(val) = val {
                    out.extend_from_slice(b" = ");
                    value_text(out, val, indent);
                }
            }
            out.push(b')');
        }
        SVal::File { name, data, kind } => {
            let ext = if name.is_empty() && *kind == 3 { ";ext=.dmi" } else { "" };
            let crc = crate::byond_auth::byond_crc32(data);
            let name = crate::natives::url_encode(name);
            write!(
                out,
                "filedata(\"name={name}{ext};length={};crc32=0x{crc:08x};encoding=base64\",{{\"\n",
                data.len()
            )
            .unwrap();
            for line in crate::natives::base64(data).as_bytes().chunks(76) {
                out.extend_from_slice(line);
                out.push(b'\n');
            }
            out.extend_from_slice(b"\"})");
        }
        SVal::Obj(path) | SVal::Reference(path, _) => {
            out.extend_from_slice(b"object(");
            quoted(out, path.as_bytes());
            if let SVal::Reference(_, offset) = v {
                write!(out, ",{offset}").unwrap();
            }
            out.push(b')');
        }
        SVal::Appearance(base, fields) => {
            out.extend_from_slice(b"mutable_appearance(");
            let multiline = fields.len() > 5;
            let base = (!matches!(**base, SVal::Null)).then_some(("appearance", base.as_ref()));
            let fields = base.into_iter().chain(fields.iter().map(|(name, val)| (name.as_str(), val)));
            for (i, (name, val)) in fields.enumerate() {
                if i != 0 {
                    out.push(b',');
                    if !multiline || indent.is_none() {
                        out.push(b' ');
                    }
                }
                if multiline {
                    value_newline(out, indent);
                }
                out.extend_from_slice(name.as_bytes());
                out.extend_from_slice(b" = ");
                value_text(out, val, indent);
            }
            out.push(b')');
        }
        SVal::Matrix(m) => write!(out, "matrix({})", m.map(exact_decimal).join(",")).unwrap(),
        SVal::Pixloc(x, y, z) => write!(out, "pixloc({},{},{z})", exact_decimal(*x), exact_decimal(*y)).unwrap(),
        SVal::Vector(v, n) => {
            write!(out, "vector({})", v[..*n].iter().map(|x| exact_decimal(*x)).collect::<Vec<_>>().join(","))
                .unwrap()
        }
        SVal::Located(_, v) => value_text(out, v, indent),
    }
}

fn export_bytes(node: &Node, persist: bool) -> Vec<u8> {
    fn walk(node: &Node, depth: usize, persist: bool, out: &mut Vec<u8>) {
        if !node.buf.is_empty() {
            out.extend_from_slice(b" = ");
            values_text(out, &node.buf, (!persist).then_some(depth + 1));
        }
        out.push(b'\n');
        for (name, kid) in &node.kids {
            if persist && !kid.has_data() {
                continue;
            }
            out.resize(out.len() + depth, b'\t');
            for c in name.bytes() {
                if !persist && !c.is_ascii_alphanumeric() && !matches!(c, b'.' | b'_') {
                    out.push(b'\\');
                }
                out.push(c);
            }
            walk(kid, depth + 1, persist, out);
        }
    }
    let mut out = Vec::new();
    if !node.buf.is_empty() {
        out.push(b'.');
    }
    walk(node, 0, persist, &mut out);
    out
}

pub fn export(node: &Node, persist: bool) -> String {
    dm_text(&export_bytes(node, persist))
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    remaining: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\r') {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.s.get(self.i) == Some(&c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn string(&mut self) -> Option<String> {
        // "..." or {"..."} (multi-line)
        let braced = self.eat(b'{');
        if !self.eat(b'"') {
            return None;
        }
        let mut out = Vec::new();
        while self.i < self.s.len() {
            let c = self.s[self.i];
            self.i += 1;
            match c {
                b'\\' if self.i < self.s.len() => {
                    let e = self.s[self.i];
                    self.i += 1;
                    out.push(match e {
                        b'n' => b'\n',
                        b't' => b'\t',
                        other => other,
                    });
                }
                b'"' if !braced || self.s.get(self.i) == Some(&b'}') => {
                    if braced {
                        self.i += 1;
                    }
                    return Some(String::from_utf8_lossy(&out).into_owned());
                }
                c => out.push(c),
            }
        }
        None
    }

    fn word(&mut self) -> String {
        self.ws();
        let start = self.i;
        while self.i < self.s.len() && !matches!(self.s[self.i], b',' | b')' | b'(' | b'=' | b'\n' | b' ' | b'\t' | b'\r') {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[start..self.i]).into_owned()
    }

    fn value(&mut self, depth: usize) -> Option<SVal> {
        if depth > MAX_NESTING { return None; }
        self.remaining = self.remaining.checked_sub(1)?;
        self.ws();
        match self.s.get(self.i)? {
            b'"' | b'{' => self.string().map(SVal::Text),
            _ => {
                let w = self.word();
                match w.as_str() {
                    "null" => Some(SVal::Null),
                    "list" | "alist" => {
                        let list = if w == "alist" { SVal::Alist } else { SVal::List };
                        self.eat(b'(');
                        let mut items = Vec::new();
                        if self.eat(b')') {
                            return Some(list(items));
                        }
                        loop {
                            let k = self.value(depth + 1)?;
                            let v = if self.eat(b'=') { Some(self.value(depth + 1)?) } else { None };
                            items.push((k, v));
                            if self.eat(b')') {
                                break;
                            }
                            if !self.eat(b',') {
                                return None;
                            }
                        }
                        Some(list(items))
                    }
                    "object" => {
                        self.eat(b'(');
                        let p = self.string()?;
                        self.eat(b')');
                        Some(SVal::Obj(p))
                    }
                    "filedata" => {
                        if !self.eat(b'(') { return None; }
                        let header = self.string()?;
                        if !self.eat(b',') { return None; }
                        let body = self.string()?;
                        if !self.eat(b')') { return None; }
                        let length = header.split(';').find_map(|p| p.strip_prefix("length="));
                        let length = length.map(str::parse::<usize>).transpose().ok()?;
                        if length.is_some_and(|len| len > body.len()) { return None; }
                        let name = header.split(';').find_map(|p| p.strip_prefix("name=")).unwrap_or("").to_string();
                        let data = base64_decode(&body);
                        if length.is_some_and(|len| len != data.len()) { return None; }
                        let kind = if header.split(';').any(|p| p == "ext=.dmi") { 3 } else { 0 };
                        // Older dmrun files preceded the crc32 header and stored raw filenames.
                        let name = if header.contains(";crc32=") { crate::natives::url_decode(&name) } else { name };
                        Some(SVal::File { name, data, kind })
                    }
                    w if w.starts_with('/') => Some(SVal::Path(w.to_string())),
                    w => {
                        let n = if let Some(h) = w.strip_prefix("0x").or_else(|| w.strip_prefix("0X")) {
                            i64::from_str_radix(h, 16).ok()? as f32
                        } else {
                            w.parse::<f32>().ok()?
                        };
                        Some(SVal::Num(n))
                    }
                }
            }
        }
    }
}

/// ImportText: lines of `name = value[,value...]` or `name`, nested by tabs.
pub fn import(text: &str, into: &mut Node) -> Result<(), String> {
    if text.len() > MAX_SAVE_BYTES { return Err("savefile exceeds size limit".into()); }
    let bytes = text.as_bytes();
    let mut p = Parser { s: bytes, i: 0, remaining: MAX_VALUES };
    let mut entries = 0;
    // The chain of directories at each indentation depth.
    let mut stack: Vec<Vec<String>> = vec![Vec::new()];
    while p.i < bytes.len() {
        let mut depth = 0;
        while p.i < bytes.len() && bytes[p.i] == b'\t' {
            depth += 1;
            p.i += 1;
        }
        p.ws();
        if p.i >= bytes.len() {
            break;
        }
        if bytes[p.i] == b'\n' {
            p.i += 1;
            continue;
        }
        if bytes[p.i..].starts_with(b"//") {
            while p.i < bytes.len() && bytes[p.i] != b'\n' {
                p.i += 1;
            }
            continue;
        }
        entries += 1;
        if entries > MAX_NODES { return Err("directory count limit exceeded".into()); }
        let name = p.word();
        if name.is_empty() { return Err("missing savefile entry name".into()); }
        let parent = stack[depth.min(stack.len() - 1)].clone();
        let path: Vec<String> = if name == "." { parent.clone() } else { parent.iter().cloned().chain([name]).collect() };
        if path.len() > MAX_NESTING { return Err("directory depth limit exceeded".into()); }
        let node = into.at_mut(&path);
        if p.eat(b'=') {
            let mut buf = vec![p.value(0).ok_or("bad savefile value")?];
            while p.eat(b',') {
                buf.push(p.value(0).ok_or("bad savefile value")?);
            }
            node.locations.clear();
            node.buf = buf;
        } else {
            node.keep = true;
        }
        p.ws();
        if p.i < bytes.len() && bytes[p.i] == b'\n' {
            p.i += 1;
        }
        stack.truncate(depth + 1);
        stack.push(path);
    }
    Ok(())
}

// Each allocation starts with a little-endian payload capacity and a live byte.
// A growing directory can move without moving its children. Its ID stays fixed.
mod binary {
    use super::*;

    struct Cursor<'a> {
        bytes: &'a [u8],
        pos: usize,
    }

    impl<'a> Cursor<'a> {
        fn new(bytes: &'a [u8]) -> Self {
            Self { bytes, pos: 0 }
        }

        fn take(&mut self, size: usize) -> Result<&'a [u8], String> {
            let end = self.pos.checked_add(size).ok_or("size overflow")?;
            let slice = self
                .bytes
                .get(self.pos..end)
                .ok_or_else(|| format!("truncated at byte {} (need {size})", self.pos))?;
            self.pos = end;
            Ok(slice)
        }

        fn byte(&mut self) -> Result<u8, String> {
            Ok(self.take(1)?[0])
        }
        fn short(&mut self) -> Result<u16, String> {
            Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
        }
        fn word(&mut self) -> Result<u32, String> {
            Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
        }
        fn number(&mut self) -> Result<f32, String> {
            Ok(f32::from_bits(self.word()?))
        }
        fn string_bytes(&mut self) -> Result<&'a [u8], String> {
            let n = self.short()?;
            let size = if n == u16::MAX { self.word()? as usize } else { usize::from(n) };
            self.take(size)
        }
        fn string(&mut self) -> Result<String, String> {
            std::str::from_utf8(self.string_bytes()?).map(str::to_owned).map_err(|e| e.to_string())
        }
    }

    fn unmask(bytes: &[u8], first: u8) -> Vec<u8> {
        let mut key = first;
        bytes
            .iter()
            .map(|byte| {
                let value = byte ^ key;
                key = key.wrapping_add(9);
                value
            })
            .collect()
    }

    struct Buffer<'a, 'b> {
        input: Cursor<'a>,
        node: &'b mut Node,
        references: &'b mut Vec<(u32, String, u32)>,
        id: u32,
        extended_strings: bool,
        legacy_tail_end: usize,
        remaining: &'b mut usize,
    }

    impl Buffer<'_, '_> {
        fn value(&mut self, depth: usize) -> Result<SVal, String> {
            if depth > MAX_NESTING {
                return Err("value nesting limit exceeded".into());
            }
            *self.remaining = self.remaining.checked_sub(1).ok_or("value count limit exceeded")?;
            let offset = self.input.pos as u32;
            let tag = self.input.byte()?;
            let value = match tag {
                0 => SVal::Null,
                1 => {
                    // Stock 516 can emit the extended length before updating
                    // the required-version header. On reopen its legacy reader
                    // takes 65535 bytes starting at the length word. The first
                    // NUL terminates the DM string, and the rest is a stream.
                    let bytes = if self.extended_strings {
                        self.input.string_bytes()?
                    } else {
                        let n = usize::from(self.input.short()?);
                        if n == 65535 {
                            let pos = self.input.pos;
                            if let Some(raw) = self.input.bytes.get(pos..pos + 4) {
                                let size = u32::from_le_bytes(raw.try_into().unwrap()) as usize;
                                if let Some(end) = pos.checked_add(4).and_then(|p| p.checked_add(size)) {
                                    if end <= self.input.bytes.len() {
                                        self.legacy_tail_end = end;
                                    }
                                }
                            }
                        }
                        self.input.take(n)?.split(|&b| b == 0).next().unwrap_or_default()
                    };
                    match std::str::from_utf8(bytes) {
                        Ok(text) => SVal::Text(text.to_owned()),
                        Err(_) => SVal::ByteText(bytes.to_vec()),
                    }
                }
                2 => {
                    let len = self.input.word()? as usize;
                    let crc = self.input.word()?;
                    let kind = self.input.byte()?;
                    let name = self.input.string()?;
                    let bytes = self.input.take(len)?;
                    if crate::byond_auth::byond_crc32(bytes) != crc {
                        return Err(format!("resource CRC mismatch at {offset}"));
                    }
                    SVal::File { name, data: bytes.to_vec(), kind }
                }
                3 => SVal::Path(self.input.string()?),
                4 => SVal::Num(self.input.number()?),
                9 => {
                    let mask = self.input.byte()?;
                    let mut slots = Vec::new();
                    for bit in 0..8 {
                        if mask >> bit == 0 {
                            break;
                        }
                        slots.push(if mask & (1 << bit) != 0 { Some(self.value(depth + 1)?) } else { None });
                    }
                    SVal::LegacyAppearance(slots)
                }
                11 => SVal::Obj(self.input.string()?),
                12 => {
                    let path = self.input.string()?;
                    let pos = self.input.word()?;
                    self.references.push((self.id, path.clone(), pos));
                    SVal::Reference(path, pos)
                }
                13 => self.list(depth + 1)?,
                14 => {
                    let base = self.value(depth + 1)?;
                    let n = self.input.word()?;
                    let mut fields = Vec::new();
                    for _ in 0..n {
                        fields.push((self.input.string()?, self.value(depth + 1)?));
                    }
                    SVal::Appearance(Box::new(base), fields)
                }
                15 => {
                    let mut m = [0.; 6];
                    for v in &mut m {
                        *v = self.input.number()?;
                    }
                    SVal::Matrix(m)
                }
                16 => SVal::Pixloc(
                    self.input.number()? + 1.,
                    self.input.number()? + 1.,
                    i32::from(self.input.short()?) + 1,
                ),
                17 => {
                    let n = usize::from(self.input.byte()?);
                    if !(2..=3).contains(&n) {
                        return Err(format!("bad vector dimension {n}"));
                    }
                    let mut v = [0.; 3];
                    for coord in &mut v[..n] {
                        *coord = self.input.number()?;
                    }
                    SVal::Vector(v, n)
                }
                18 => {
                    let n = self.input.word()?;
                    let mut items = Vec::new();
                    for _ in 0..n {
                        items.push((self.value(depth + 1)?, Some(self.value(depth + 1)?)));
                    }
                    SVal::Alist(items)
                }
                // A stock legacy-length string can leave text bytes exposed as
                // tags. >> consumes each unknown byte as null; ExportText stops.
                19..=255 if depth == 0 && (offset as usize) < self.legacy_tail_end => SVal::Unrecognized,
                _ => return Err(format!("unsupported value tag {tag:#04x} at buffer byte {offset}")),
            };
            if matches!(tag, 2 | 9 | 13..=18) {
                let value = Rc::new(value);
                self.node.locations.insert(offset, value.clone());
                Ok(SVal::Located(offset, value))
            } else {
                Ok(value)
            }
        }

        // Alternating runs of positional and associated items. When another
        // run follows, the current run includes its first key (without value).
        fn list(&mut self, depth: usize) -> Result<SVal, String> {
            let mut items = Vec::new();
            let mut carried = None;
            let mut assoc = false;
            loop {
                let n = self.input.word()?;
                let more = match self.input.byte()? {
                    0 => false,
                    1 => true,
                    _ => return Err("invalid list continuation".into()),
                };
                if n == 0 && (more || carried.is_some()) {
                    return Err("empty list run".into());
                }
                for i in 0..n {
                    let key = match carried.take() {
                        Some(key) => key,
                        None => self.value(depth)?,
                    };
                    if i == n - 1 && more {
                        carried = Some(key);
                    } else {
                        let value = if assoc { Some(self.value(depth)?) } else { None };
                        items.push((key, value));
                    }
                }
                if !more {
                    return Ok(SVal::List(items));
                }
                assoc = !assoc;
            }
        }
    }

    struct Entry {
        parent: u32,
        name: String,
        node: Node,
    }

    fn assemble(
        id: u32,
        entries: &mut HashMap<u32, Entry>,
        children: &mut HashMap<u32, HashMap<String, u32>>,
        depth: usize,
    ) -> Result<Entry, String> {
        if depth > MAX_NESTING {
            return Err("directory depth limit exceeded".into());
        }
        let mut entry = entries.remove(&id).ok_or("missing directory")?;
        let mut ids: Vec<_> = children.remove(&id).unwrap_or_default().into_values().collect();
        ids.sort_unstable(); // ExportText visits siblings in logical ID order.
        for child in ids {
            let child = assemble(child, entries, children, depth + 1)?;
            entry.node.kids.push((child.name, child.node));
        }
        Ok(entry)
    }

    pub(super) fn decode(bytes: &[u8]) -> Result<(Node, (u16, u16)), String> {
        if bytes.len() > MAX_SAVE_BYTES { return Err("savefile exceeds size limit".into()); }
        let mut input = Cursor::new(bytes);
        if input.word()? != 16 || input.byte()? != 1 || input.word()? != 516 {
            return Err("unrecognized savefile header (expected BYOND 516)".into());
        }
        let required = input.word()?;
        let _minimum_build = input.word()?;
        if required > 516 {
            return Err(format!("requires BYOND {required}"));
        }
        let version = (input.short()?, input.short()?);
        let mut entries = HashMap::default();
        let mut children = HashMap::<u32, HashMap<String, u32>>::default();
        let mut references = Vec::new();
        let mut remaining = MAX_VALUES;
        while input.pos < bytes.len() {
            let offset = input.pos;
            let capacity = input.word()? as usize;
            let flag = input.byte()?;
            let mut record = Cursor::new(input.take(capacity)?);
            match flag {
                0 => continue, // free block; even its old directory ID is stale
                1 => {}
                _ => return Err(format!("invalid block flag {flag} at byte {offset}")),
            }
            if entries.len() == MAX_NODES {
                return Err("directory count limit exceeded".into());
            }
            let id = record.word()?;
            let parent = record.word()?;
            let len = usize::from(record.byte()?);
            let name = String::from_utf8(unmask(record.take(len)?, 0x53)).map_err(|e| e.to_string())?;
            if id == 0 {
                if parent != u32::MAX || !name.is_empty() {
                    return Err("invalid root directory".into());
                }
            } else {
                if id == u32::MAX || name.is_empty() || name.contains('/') || matches!(name.as_str(), "." | "..") {
                    return Err(format!("invalid directory {id} at byte {offset}"));
                }
                if children.entry(parent).or_default().insert(name.clone(), id).is_some() {
                    return Err(format!("duplicate directory name {name:?} under {parent}"));
                }
            }
            let size = record.word()? as usize;
            let payload = unmask(record.take(size)?, 0x3a);
            // A reused allocation may have unused capacity beyond its payload.
            let mut node = Node { keep: true, ..Default::default() };
            let mut buffer = Buffer {
                input: Cursor::new(&payload),
                node: &mut node,
                remaining: &mut remaining,
                id,
                extended_strings: required >= 516,
                legacy_tail_end: 0,
                references: &mut references,
            };
            while buffer.input.pos < size {
                // 516 sometimes counts one stale scratch byte after a terminal
                // empty alist. These remnants have observable ExportText/stream
                // values. Keep strict truncation checks everywhere else.
                let last = buffer.input.pos;
                if last + 1 == size
                    && matches!(buffer.node.buf.last(),
                    Some(SVal::Located(_, v)) if matches!(v.as_ref(), SVal::Alist(l) if l.is_empty()))
                {
                    match payload[last] {
                        1 => {
                            buffer.node.buf.push(SVal::Text(String::new()));
                            break;
                        }
                        4 => {
                            buffer.node.buf.push(SVal::Num(0.));
                            break;
                        }
                        19..=255 => {
                            buffer.node.buf.push(SVal::Unrecognized);
                            break;
                        }
                        tag @ (2..=3 | 5..=18) => {
                            buffer.node.buf.push(SVal::DamagedAlistTail(tag));
                            break;
                        }
                        _ => {}
                    }
                }
                let value =
                    buffer.value(0).map_err(|e| format!("directory {id} ({name:?}), block at {offset}: {e}"))?;
                buffer.node.buf.push(value);
            }
            if entries.insert(id, Entry { name, node, parent }).is_some() {
                return Err(format!("duplicate live directory ID {id}"));
            }
        }
        // Resolve offsets only after scanning all allocations: a target may be in
        // a later block or in the middle of a nested list. Walk path components,
        // never follow the referenced value here (list cycles are legitimate).
        for (origin, path, offset) in references {
            let mut id = if path.starts_with('/') { 0 } else { origin };
            for part in path.split('/') {
                id = match part {
                    "" | "." => id,
                    ".." if id == 0 => 0,
                    ".." => entries.get(&id).ok_or("missing reference parent")?.parent,
                    name => {
                        *children.get(&id).and_then(|kids| kids.get(name)).ok_or("missing reference directory")?
                    }
                };
            }
            if !entries.get(&id).is_some_and(|e| e.node.locations.contains_key(&offset)) {
                return Err(format!(
                    "invalid reference in directory {origin} to {path:?} at buffer byte {offset}"
                ));
            }
        }
        let root = assemble(0, &mut entries, &mut children, 0)?.node;
        if !entries.is_empty() {
            return Err("orphaned directory or parent cycle".into());
        }
        Ok((root, version))
    }
}

/// Builtin vars a Write() saves when they differ from the initial value, in
/// BYOND's order (tests/diff/savefile_atom.dme).
const SAVED_BUILTINS: &[&str] = &[
    "screen_loc", "step_x", "step_y", "tag", "name", "desc", "suffix", "icon", "icon_state", "dir", "opacity", "density",
    "layer", "gender", "contents", "invisibility", "pixel_x", "pixel_y", "pixel_w", "pixel_z", "maptext", "maptext_width",
    "maptext_height", "maptext_x", "maptext_y", "alpha", "color", "plane", "key", "see_invisible", "see_in_dark", "sight",
    "luminosity", "infra_luminosity", "mouse_over_pointer", "mouse_drag_pointer", "mouse_drop_pointer", "bound_x",
    "bound_y", "bound_width", "bound_height", "step_size", "glide_size", "blend_mode", "render_source", "render_target",
    "vis_flags", "appearance_flags", "overlays", "underlays",
];

impl Vm {
    pub fn is_savefile(&self, v: &Value) -> bool {
        v.as_ref().is_some_and(|id| self.ext.sf.handles.contains_key(&id))
    }

    /// new /savefile(filename, timeout)
    pub fn savefile_open(&mut self, id: ObjId, args: &[Value]) -> RtResult<()> {
        let arg = args.first().cloned().unwrap_or(Value::Null);
        let (name, data) = match &arg {
            Value::Null => (format!("{:X}", crate::natives::rand_below(u32::MAX)), Rc::new(RefCell::new(Data::default()))),
            Value::Text(_) if self.flat(&arg).is_empty() => (format!("{:X}", crate::natives::rand_below(u32::MAX)), Rc::new(RefCell::new(Data::default()))),
            // A cached resource: a temporary copy of its data.
            Value::Resource(r) => {
                let mut data = Data::default();
                match self.read_resource_limited(r, MAX_SAVE_BYTES) {
                    Ok(bytes) => {
                        if let Err(e) = data.load(&bytes) { return err(format!("invalid resource savefile {r}: {e}")); }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return err(format!("open resource savefile {r}: {e}")),
                }
                (format!("{:X}", crate::natives::rand_below(u32::MAX)), Rc::new(RefCell::new(data)))
            }
            _ => {
                let name = self.flat(&arg).to_string();
                let norm = name.replace('\\', "/");
                let path = PathBuf::from(&norm);
                let key = canonical_io_key(&path);
                let shared = self.ext.sf.files.get(&key).and_then(|w| w.upgrade());
                let data = match shared {
                    Some(d) => d,
                    None => {
                        let mut data = Data { disk: Some(key.clone()), ..Default::default() };
                        if let Some(bytes) = self.ext.sf.io_latest_savefile_bytes(&key) {
                            if let Err(e) = data.load(&bytes) { return err(format!("invalid savefile {name}: {e}")); }
                        } else {
                            self.ext.sf.io_flush_path(&key);
                            match crate::net::CachedFile::from(path).read_vec(MAX_SAVE_BYTES) {
                                Ok(bytes) => {
                                    if let Err(e) = data.load(&bytes) { return err(format!("invalid savefile {name}: {e}")); }
                                }
                                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                                Err(e) => return err(format!("open savefile {name}: {e}")),
                            }
                        }
                        let d = Rc::new(RefCell::new(data));
                        self.ext.sf.files.insert(key, Rc::downgrade(&d));
                        d
                    }
                };
                (name, data)
            }
        };
        let pending_version = Cell::new(data.borrow().binary_version);
        self.ext.sf.handles.insert(id, Handle { data, name, version: Cell::default(), pending_version, cd: Vec::new(), pos: 0, fresh: true });
        Ok(())
    }

    /// Explicit flushes (`force = true`) drain all queued background I/O and
    /// fsync savefiles synchronously. Tick-loop / close flushes (`force = false`)
    /// snapshot modified savefiles in memory and dispatch disk writes to the
    /// background writer thread so the tick thread never blocks on fsync.
    pub fn flush_savefiles(&mut self, force: bool) -> RtResult<()> {
        let now = Instant::now();
        if !force {
            if let Some(io) = self.ext.sf.io.get() {
                io.poll_background_failures(now);
            }
            if self.ext.sf.pending.is_empty() {
                return Ok(());
            }
            let pending = std::mem::take(&mut self.ext.sf.pending);
            let mut keep = HashMap::default();
            for (path, data) in pending {
                let mut d = data.borrow_mut();
                if d.retry_after.is_some_and(|deadline| now < deadline) {
                    drop(d);
                    keep.insert(path, data);
                    continue;
                }
                let text = format!("{MARKER}{}", export(&d.root, true));
                let bytes: Arc<[u8]> = text.into_bytes().into();
                if let Err(message) = self.ext.sf.io_worker().enqueue_save(path.clone(), bytes, false) {
                    if d.retry_after.is_none() {
                        eprintln!("[savefile] {message}");
                    }
                    d.retry_after = Some(now + Duration::from_secs(1));
                    drop(d);
                    keep.insert(path, data);
                } else {
                    d.retry_after = None;
                }
            }
            self.ext.sf.pending = keep;
            return Ok(());
        }

        let mut first_error = None;
        let pending = std::mem::take(&mut self.ext.sf.pending);
        let mut keep = HashMap::default();
        if let Some(io) = self.ext.sf.io.get() {
            for (path, data) in pending {
                let mut d = data.borrow_mut();
                let text = format!("{MARKER}{}", export(&d.root, true));
                let bytes: Arc<[u8]> = text.into_bytes().into();
                if let Err(message) = io.enqueue_save(path.clone(), bytes, true) {
                    if d.retry_after.is_none() {
                        eprintln!("[savefile] {message}");
                    }
                    first_error.get_or_insert(message);
                    d.retry_after = Some(now + Duration::from_secs(1));
                    drop(d);
                    keep.insert(path, data);
                } else {
                    d.retry_after = None;
                }
            }
            if let Err(message) = io.flush_all_durable() {
                first_error.get_or_insert(message);
            }
        } else {
            for (path, data) in pending {
                let mut d = data.borrow_mut();
                let text = format!("{MARKER}{}", export(&d.root, true));
                match crate::persistence::replace(&path, text.as_bytes()) {
                    Ok(()) => {
                        d.retry_after = None;
                    }
                    Err(error) => {
                        let message = format!("write savefile {}: {error}", path.display());
                        if d.retry_after.is_none() {
                            eprintln!("[savefile] {message}");
                        }
                        first_error.get_or_insert(message);
                        d.retry_after = Some(now + Duration::from_secs(1));
                        drop(d);
                        keep.insert(path, data);
                    }
                }
            }
        }
        self.ext.sf.pending = keep;
        if let Some(message) = first_error {
            return err(message);
        }
        Ok(())
    }

    pub fn savefile_closed(&mut self, id: ObjId) {
        if self.ext.sf.handles.remove(&id).is_some() {
            let _ = self.flush_savefiles(false);
        }
    }

    pub fn savefile_var(&self, id: ObjId, name: &str) -> Option<Value> {
        let h = self.ext.sf.handles.get(&id)?;
        if matches!(name, "cd" | "dir" | "eof") { h.touch(); }
        Some(match name {
            "cd" => Value::str(&format!("/{}", h.cd.join("/"))),
            "name" => Value::str(&h.name),
            "eof" => {
                let d = h.data.borrow();
                let len = d.root.at(&h.cd).map_or(0, |n| n.buf.len());
                Value::bool(h.pos >= len)
            }
            "dir" => {
                let d = h.data.borrow();
                let names: Vec<Value> = d.root.at(&h.cd).map(|n| n.kids.iter().filter(|(k, _)| !k.starts_with('.')).map(|(k, _)| Value::str(k)).collect()).unwrap_or_default();
                let l = Value::list(names);
                if let Value::List(r) = &l {
                    r.borrow_mut().set_savedir_of(id);
                }
                l
            }
            "byond_version" => Value::Num(h.version.get().0),
            "byond_build" => Value::Num(h.version.get().1),
            _ => return None,
        })
    }

    /// Returns false when `name` is not a savefile var.
    pub fn savefile_set_var(&mut self, id: ObjId, name: &str, v: &Value) -> bool {
        let text = self.flat(v).to_string();
        let Some(h) = self.ext.sf.handles.get_mut(&id) else { return false };
        if matches!(name, "cd" | "eof") { h.touch(); }
        match name {
            "byond_version" => h.version.set((v.as_num().unwrap_or(0.0), h.version.get().1)),
            "byond_build" => h.version.set((h.version.get().0, v.as_num().unwrap_or(0.0))),
            "cd" => {
                h.cd = resolve(&h.cd, &text);
                h.pos = 0;
                h.fresh = true;
            }
            "eof" => {
                let n = v.as_num().unwrap_or(0.0);
                let mut d = h.data.borrow_mut();
                let node = d.root.at_mut(&h.cd);
                if n < 0.0 {
                    node.locations.clear();
                    node.buf.clear();
                    h.queue_write(&d, &mut self.ext.sf.pending);
                    h.pos = 0;
                } else if n > 0.0 {
                    h.pos = node.buf.len();
                    h.fresh = false;
                } else {
                    h.pos = 0;
                }
            }
            _ => return false,
        }
        true
    }

    /// `F.dir.Add(name)` / `F.dir.Remove(name)`.
    pub fn savefile_dir_edit(&mut self, id: ObjId, add: bool, names: &[Value]) {
        let names: Vec<String> = names.iter().map(|n| self.flat(n).to_string()).collect();
        let Some(h) = self.ext.sf.handles.get(&id) else { return };
        h.touch();
        let mut d = h.data.borrow_mut();
        let node = d.root.at_mut(&h.cd);
        for n in names {
            if add {
                node.child_mut(&n).keep = true;
            } else {
                node.kids.retain(|(k, _)| *k != n);
            }
        }
        h.queue_write(&d, &mut self.ext.sf.pending);
    }

    fn sf_begin(&mut self) {
        self.ext.sf.depth += 1;
    }

    fn sf_end(&mut self) {
        self.ext.sf.depth -= 1;
        if self.ext.sf.depth == 0 {
            let written = std::mem::take(&mut self.ext.sf.written);
            let read = std::mem::take(&mut self.ext.sf.read);
            for id in written.into_keys() {
                self.gc_release_id(id);
            }
            for (_, value) in read {
                self.gc_release(&value);
            }
        }
    }

    /// `F << v` (path None) or `F["path"] << v`.
    pub fn savefile_write(&mut self, id: ObjId, path: Option<&str>, v: &Value) -> RtResult<()> {
        let Some(h) = self.ext.sf.handles.get_mut(&id) else { return err("not a savefile") };
        h.touch();
        let target = match path {
            Some(p) => resolve(&h.cd, p),
            None => h.cd.clone(),
        };
        let replace = path.is_some() || h.fresh;
        if path.is_none() {
            h.fresh = false;
        }
        {
            let mut d = h.data.borrow_mut();
            let node = d.root.at_mut(&target);
            if replace {
                node.locations.clear();
                node.buf.clear();
                node.kids.retain(|(k, _)| !k.starts_with('.'));
            }
            h.queue_write(&d, &mut self.ext.sf.pending);
        }
        self.sf_begin();
        let r = self.to_sval(id, &target, v, self.ext.sf.depth);
        self.sf_end();
        let sval = r?;
        let h = self.ext.sf.handles.get_mut(&id).unwrap();
        let mut d = h.data.borrow_mut();
        d.root.at_mut(&target).buf.push(sval);
        // An object's DM Write() can sleep or flush while to_sval is running.
        h.queue_write(&d, &mut self.ext.sf.pending);
        if path.is_none() {
            h.pos = d.root.at(&target).map_or(0, |n| n.buf.len());
        }
        Ok(())
    }

    fn to_sval(&mut self, sf: ObjId, at: &[String], v: &Value, depth: usize) -> RtResult<SVal> {
        if depth > MAX_NESTING { return err("savefile value nesting limit exceeded"); }
        if let Value::Icon(id) = v {
            let file = self.icon_resource(*id);
            return self.to_sval(sf, at, &file, depth + 1);
        }
        Ok(match v {
            Value::Null => SVal::Null,
            Value::Num(n) => SVal::Num(*n),
            Value::Text(_) => SVal::Text(self.flat(v).to_string()),
            Value::Path(p) => SVal::Path(self.type_path(*p).to_string()),
            Value::Resource(r) => SVal::File {
                name: std::path::Path::new(r.as_ref()).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                data: self.read_resource(r).unwrap_or_default(),
                kind: 0,
            },
            Value::List(l) => {
                let (items, assoc) = if l.borrow().contents_of().is_some() {
                    let items = self.list_items_vec(l);
                    let len = items.len();
                    (items, vec![None; len])
                } else {
                    let l = l.borrow();
                    (l.items.to_vec(), l.items.iter().map(|k| l.assoc.get(&k.key()).cloned()).collect::<Vec<_>>())
                };
                let mut out = Vec::new();
                for (k, a) in items.iter().zip(assoc) {
                    let k = self.to_sval(sf, at, k, depth + 1)?;
                    let a = match a {
                        Some(a) => Some(self.to_sval(sf, at, &a, depth + 1)?),
                        None => None,
                    };
                    out.push((k, a));
                }
                if l.borrow().alist { SVal::Alist(out) } else { SVal::List(out) }
            }
            Value::Ref(oid) if self.obj(*oid).is_some() => {
                let oid = *oid;
                if let Some(dir) = self.ext.sf.written.get(&oid) {
                    return Ok(SVal::Obj(relative(at, dir)));
                }
                // A new hidden directory ".N" beside the value.
                let n = {
                    let h = &self.ext.sf.handles[&sf];
                    let d = h.data.borrow();
                    d.root.at(at).map_or(0, |n| n.kids.iter().filter(|(k, _)| k.starts_with('.')).count())
                };
                let name = format!(".{n}");
                let dir: Vec<String> = at.iter().cloned().chain([name.clone()]).collect();
                self.gc_retain_id(oid);
                self.ext.sf.written.insert(oid, dir.clone());
                let ty = self.type_path(self.obj(oid).unwrap().ty).to_string();
                let turf = self.obj(oid).filter(|o| o.kind == Kind::Turf).map(|o| o.xyz);
                {
                    let h = &self.ext.sf.handles[&sf];
                    let mut d = h.data.borrow_mut();
                    let node = d.root.at_mut(&dir);
                    *node = Node::default();
                    node.child_mut("type").buf = vec![SVal::Path(ty)];
                    // Turfs are recreated at their place.
                    if let Some((x, y, z)) = turf {
                        node.child_mut("x").buf = vec![SVal::Num(x as f32)];
                        node.child_mut("y").buf = vec![SVal::Num(y as f32)];
                        node.child_mut("z").buf = vec![SVal::Num(z as f32)];
                    }
                }
                if turf.is_none() {
                    self.object_io(sf, dir.clone(), Value::Ref(oid), "Write")?;
                }
                SVal::Obj(name)
            }
            _ => SVal::Null,
        })
    }

    /// Object callbacks operate in a hidden directory with their own stream cursor.
    fn object_io(&mut self, sf: ObjId, cd: Vec<String>, obj: Value, method: &str) -> RtResult<()> {
        let h = self.ext.sf.handles.get_mut(&sf).unwrap();
        let previous = (std::mem::replace(&mut h.cd, cd), h.pos, h.fresh);
        h.pos = 0;
        h.fresh = true;
        let result = self.call_proc(obj, method, vec![(None, Value::Ref(sf))], Value::Null);
        let h = self.ext.sf.handles.get_mut(&sf).unwrap();
        (h.cd, h.pos, h.fresh) = previous;
        result.map(|_| ())
    }

    /// `F >> v` (path None: the next value in the current buffer) or `F["path"] >> v`.
    pub fn savefile_read(&mut self, id: ObjId, path: Option<&str>) -> RtResult<Value> {
        let Some(h) = self.ext.sf.handles.get_mut(&id) else { return err("not a savefile") };
        h.touch();
        let (target, index) = match path {
            Some(p) => (resolve(&h.cd, p), 0),
            None => {
                h.pos += 1;
                h.fresh = false;
                (h.cd.clone(), h.pos - 1)
            }
        };
        let sval = {
            let mut d = h.data.borrow_mut();
            // Reading a missing directory creates it (it is not saved while empty).
            d.root.at_mut(&target).buf.get(index).cloned()
        };
        let Some(sval) = sval else { return Ok(Value::Null) };
        self.sf_begin();
        let r = self.from_sval(id, &target, &sval, self.ext.sf.depth);
        self.sf_end();
        r
    }

    fn from_sval(&mut self, sf: ObjId, at: &[String], v: &SVal, depth: usize) -> RtResult<Value> {
        if depth > MAX_NESTING { return err("savefile reference nesting limit exceeded"); }
        Ok(match v {
            SVal::Null | SVal::Unrecognized => Value::Null,
            SVal::Num(n) => Value::Num(*n),
            SVal::Text(t) => Value::str(t),
            SVal::Path(p) => {
                if let Some((owner, name)) = p.split_once("/proc/").or_else(|| p.split_once("/verb/")) {
                    let ty = if owner.is_empty() { Some(self.tree.root().index()) } else { self.find_type(owner) };
                    ty.filter(|&ty| if owner.is_empty() { self.ty(ty).procs.contains_key(name) } else { self.find_proc(ty, name).is_some() })
                        .map(|ty| Value::proc_ref((!owner.is_empty()).then_some(ty), name, owner.is_empty()))
                        .unwrap_or(Value::Null)
                } else {
                    self.find_type(p).map(Value::Path).unwrap_or(Value::Null)
                }
            }
            SVal::ByteText(t) => Value::str(&dm_text(t)),
            SVal::DamagedAlistTail(tag) => return err(format!("truncated value tag {tag:#04x} after empty alist")),
            SVal::File { name, data, kind } => {
                // Reuse a matching precompiled resource (including its DM identity).
                // Only look inside the compiled archive, never open a path from the save.
                let resource = crate::value::ResourceFile::Cached(name.as_str().into());
                if let Ok(Some((file, _))) = self.compiled_browser_resource(&resource) {
                    if file.read_vec(data.len()).is_ok_and(|bytes| bytes == *data) {
                        return Ok(Value::Resource(resource));
                    }
                }
                // Otherwise extract into the generated-resource directory.
                let base = name.rsplit(['/', '\\']).next().unwrap_or("");
                let base = if base.is_empty() && *kind == 3 { "icon.dmi" } else { base };
                let digest = crate::natives::hash("md5", data).unwrap_or_default();
                let file = PathBuf::from("data/dmrun-rsc").join(format!("sav-{digest}-{base}"));
                if !file.exists() {
                    if let Err(e) = replace_atomic_fast(&file, data) {
                        return err(format!("extract savefile resource: {e}"));
                    }
                }
                Value::Resource(file.to_string_lossy().into())
            }
            SVal::Matrix(m) => self.new_matrix(*m)?,
            SVal::Pixloc(x, y, z) => self.new_pixloc(*x, *y, *z)?,
            SVal::Vector(v, n) => self.new_vector(*v, *n)?,
            SVal::LegacyAppearance(slots) => {
                let _roots = crate::gc::TemporaryRoots::new(self);
                let app = self.new_builtin("/image", &[])?;
                self.gc_push_root(app.clone());
                for (name, slot) in LEGACY_APPEARANCE_FIELDS.iter().zip(slots) {
                    if let Some(slot) = slot {
                        let value = self.from_sval(sf, at, slot, depth + 1)?;
                        self.set_var(&app, name, value)?;
                    }
                }
                self.to_appearance(&app)?
            }
            SVal::Appearance(base, fields) => {
                let _roots = crate::gc::TemporaryRoots::new(self);
                let app = self.new_builtin("/mutable_appearance", &[])?;
                self.gc_push_root(app.clone());
                if !matches!(**base, SVal::Null) {
                    let base = self.from_sval(sf, at, base, depth + 1)?;
                    self.set_appearance(app.as_ref().unwrap(), &base)?;
                }
                for (name, field) in fields {
                    let value = self.from_sval(sf, at, field, depth + 1)?;
                    self.set_var(&app, name, value)?;
                }
                self.to_appearance(&app)?
            }
            SVal::Reference(rel, offset) => {
                let dir = resolve(at, rel);
                let target = self.ext.sf.handles[&sf].data.borrow().root.at(&dir)
                    .and_then(|node| node.locations.get(offset)).cloned();
                let Some(target) = target else { return err(format!("invalid savefile reference {rel:?} at byte {offset}")); };
                self.read_inline(sf, &dir, *offset, &target, depth + 1)?
            }
            SVal::Located(offset, value) => self.read_inline(sf, at, *offset, value, depth)?,
            SVal::List(_) | SVal::Alist(_) => self.read_list(sf, at, v, None, depth)?,
            SVal::Obj(rel) => {
                let dir = resolve(at, rel);
                if let Some(v) = self.ext.sf.read.get(&(sf, dir.clone(), None)) {
                    return Ok(v.clone());
                }
                let (ty, xyz) = {
                    let h = &self.ext.sf.handles[&sf];
                    let d = h.data.borrow();
                    let node = d.root.at(&dir);
                    let get = |k: &str| node.and_then(|n| n.child(k)).and_then(|n| n.buf.first()).cloned();
                    let num = |k: &str| match get(k) { Some(SVal::Num(n)) => n as i32, _ => 0 };
                    (get("type"), (num("x"), num("y"), num("z")))
                };
                let Some(SVal::Path(ty)) = ty else { return Ok(Value::Null) };
                let Some(t) = self.find_type(&ty) else { return Ok(Value::Null) };
                if self.type_path(t).starts_with("/turf") {
                    return Ok(self.grid.get(&xyz).map(|t| Value::Ref(*t)).unwrap_or(Value::Null));
                }
                let obj = self.new_value(t, crate::interp::CallArgs::Pos(&[]), Value::Null, None)?;
                self.gc_retain(&obj);
                self.ext.sf.read.insert((sf, dir.clone(), None), obj.clone());
                self.object_io(sf, dir, obj.clone(), "Read")?;
                obj
            }
        })
    }

    fn read_inline(&mut self, sf: ObjId, dir: &[String], offset: u32, value: &SVal, depth: usize) -> RtResult<Value> {
        let key = (sf, dir.to_vec(), Some(offset));
        if let Some(v) = self.ext.sf.read.get(&key) { return Ok(v.clone()); }
        if matches!(value, SVal::List(_) | SVal::Alist(_)) {
            return self.read_list(sf, dir, value, Some(offset), depth);
        }
        self.ext.sf.read.insert(key.clone(), Value::Null);
        let result = self.from_sval(sf, dir, value, depth)?;
        self.gc_retain(&result);
        self.ext.sf.read.insert(key, result.clone());
        Ok(result)
    }

    fn read_list(&mut self, sf: ObjId, at: &[String], value: &SVal, offset: Option<u32>, depth: usize) -> RtResult<Value> {
        let (alist, items) = match value {
            SVal::List(items) => (false, items),
            SVal::Alist(items) => (true, items),
            _ => unreachable!(),
        };
        let list = Value::list(Vec::new());
        let Value::List(r) = &list else { unreachable!() };
        r.borrow_mut().alist = alist;
        let _roots = crate::gc::TemporaryRoots::new(self);
        self.gc_push_root(list.clone());
        if let Some(offset) = offset {
            // Publish the shell before decoding children, including a reference to itself.
            self.gc_retain(&list);
            self.ext.sf.read.insert((sf, at.to_vec(), Some(offset)), list.clone());
        }
        for (k, a) in items {
            let k = self.from_sval(sf, at, k, depth + 1)?;
            self.gc_list_retain_item(r, &k);
            r.borrow_mut().items.push(k.clone());
            if let Some(a) = a {
                let a = self.from_sval(sf, at, a, depth + 1)?;
                self.gc_list_retain_item(r, &a);
                let previous = r.borrow_mut().assoc.insert(k.key(), a);
                if let Some(old) = previous { self.gc_list_release_item(r, &old); }
            }
        }
        Ok(list)
    }

    /// The default datum Write(): each saved var that differs from its
    /// initial value, user vars (most derived type first) then builtins.
    pub fn default_write(&mut self, obj: ObjId, sf: ObjId) -> RtResult<()> {
        if self.obj(obj).is_some_and(|o| Some(o.ty) == self.ty_icon) {
            let resource = self.icon_resource(obj);
            return self.savefile_write(sf, Some("icon"), &resource);
        }
        let snapshot = self.obj(obj).is_some_and(|o| o.kind == Kind::Appearance);
        for name in self.saved_var_names(obj) {
            // Stock rebuilds an inline appearance with dir 0 if its direction
            // was fixed, or the image default if it inherited its direction.
            // A standalone /image goes through ordinary datum Write()/Read().
            let v = if snapshot && name == "dir" {
                if !self.appearance_has_explicit_dir(obj)
                    || self.get_var(&Value::Ref(obj), &name)?.as_num() == Some(0.0)
                {
                    continue;
                }
                Value::Num(0.0)
            } else {
                self.get_var(&Value::Ref(obj), &name)?
            };
            let initial = self.initial_var(obj, &name);
            let changed = match (&v, &initial) {
                (Value::List(l), _) => self.list_len(l) > 0 || !matches!(initial, Value::Null),
                _ => !v.dm_eq(&initial),
            };
            if !changed || (name == "contents" && matches!(&v, Value::List(l) if self.list_len(l) == 0)) {
                continue;
            }
            self.savefile_write(sf, Some(&name), &v)?;
        }
        Ok(())
    }

    /// The default datum Read(): each saved var that has a directory.
    pub fn default_read(&mut self, obj: ObjId, sf: ObjId) -> RtResult<()> {
        if self.obj(obj).is_some_and(|o| Some(o.ty) == self.ty_icon) {
            let resource = self.savefile_read(sf, Some("icon"))?;
            return self.icon_init(obj, &[resource]);
        }
        let present: Vec<String> = {
            let Some(h) = self.ext.sf.handles.get(&sf) else { return Ok(()) };
            let d = h.data.borrow();
            d.root.at(&h.cd).map(|n| n.kids.iter().filter(|(_, k)| !k.buf.is_empty()).map(|(k, _)| k.clone()).collect()).unwrap_or_default()
        };
        for name in self.saved_var_names(obj) {
            if !present.contains(&name) {
                continue;
            }
            let v = self.savefile_read(sf, Some(&name))?;
            if name == "contents" {
                if let Value::List(l) = &v {
                    for item in l.borrow().items.clone() {
                        if let Some(i) = item.as_ref() {
                            self.relocate(i, Some(obj));
                        }
                    }
                }
                continue;
            }
            self.set_var(&Value::Ref(obj), &name, v)?;
        }
        Ok(())
    }

    fn saved_var_names(&self, obj: ObjId) -> Vec<String> {
        let Some(o) = self.obj(obj) else { return Vec::new() };
        let root = self.tree.root().index();
        let mut names = Vec::new();
        let mut cur = Some(o.ty);
        while let Some(t) = cur.filter(|t| *t != root) {
            for (name, var) in self.ty(t).vars.iter() {
                let Some(decl) = var.declaration.as_ref() else { continue };
                if decl.location.is_builtins() || names.contains(name) {
                    continue;
                }
                let flags = &decl.var_type.flags;
                if flags.is_tmp() || flags.is_const() || flags.is_static() {
                    continue;
                }
                names.push(name.clone());
            }
            cur = self.ty(t).parent_type_index();
        }
        let atom = o.kind.is_atom();
        let mob = o.kind == Kind::Mob;
        let image = o.kind == Kind::Appearance
            || self.find_type("/image").is_some_and(|t| self.is_subtype(o.ty, t));
        let snapshot = o.kind == Kind::Appearance;
        for b in SAVED_BUILTINS {
            // Appearance snapshots stored in overlay lists keep their basic
            // icon geometry, but BYOND rebuilds alpha and nested overlay lists.
            if snapshot && matches!(*b, "alpha" | "overlays" | "underlays") {
                continue;
            }
            let image_var = image && crate::appearance::APPEARANCE_VARS.contains(b);
            if (!atom && !image_var) || names.iter().any(|n| n == b) {
                continue;
            }
            if matches!(*b, "key" | "see_invisible" | "see_in_dark" | "sight") && !mob {
                continue;
            }
            names.push(b.to_string());
        }
        names
    }

    fn initial_var(&mut self, obj: ObjId, name: &str) -> Value {
        let Some(o) = self.obj(obj) else { return Value::Null };
        if name == "name" {
            return Value::Text(o.initial_name.clone());
        }
        self.type_var_default(o.ty, name).unwrap_or(Value::Null)
    }

    /// ExportText(path = cd, file)
    pub fn savefile_export(&mut self, id: ObjId, args: &[Value]) -> RtResult<Value> {
        let Some(h) = self.ext.sf.handles.get(&id) else { return Ok(Value::Null) };
        h.touch();
        let path = match args.first() {
            Some(v @ Value::Text(_)) => resolve(&h.cd, &self.flat(v)),
            _ => h.cd.clone(),
        };
        let text = {
            let d = h.data.borrow();
            d.root.at(&path).map(|n| export_bytes(n, false)).unwrap_or_else(|| vec![b'\n'])
        };
        match args.get(1) {
            Some(f @ (Value::Resource(_) | Value::Text(_))) => {
                let file = self.flat(f).to_string().replace('\\', "/");
                self.ext.sf.io_before_overwrite(Path::new(&file));
                if let Err(e) = std::fs::write(&file, &text) {
                    return err(format!("export savefile to {file}: {e}"));
                }
                Ok(Value::Num(1.0))
            }
            _ => Ok(Value::str(&dm_text(&text))),
        }
    }

    /// ImportText(path = cd, source): text, or a file() to read.
    pub fn savefile_import(&mut self, id: ObjId, args: &[Value]) -> RtResult<Value> {
        let Some(h) = self.ext.sf.handles.get(&id) else { return Ok(Value::Null) };
        h.touch();
        let (path, source) = match args {
            [p, s, ..] => (resolve(&h.cd, &self.flat(p)), s.clone()),
            [s] => (h.cd.clone(), s.clone()),
            [] => return Ok(Value::Null),
        };
        let text = match &source {
            Value::Resource(r) => match self.read_resource_text(r) {
                Ok(text) => text,
                Err(_) => return Ok(Value::Num(0.0)),
            },
            v => self.flat(v).to_string(),
        };
        let mut d = h.data.borrow_mut();
        let mut imported = d.root.at(&path).cloned().unwrap_or_default();
        if let Err(e) = import(&text, &mut imported) {
            return err(e);
        }
        *d.root.at_mut(&path) = imported;
        h.queue_write(&d, &mut self.ext.sf.pending);
        Ok(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Generated in an empty directory by tests/savefile/generate.dme (without
    // LONG_TEXT). The expected bytes are stock's ExportText("/", file).
    const STOCK: &[u8] = include_bytes!("../../tests/savefile/stock-516.1689.sav");
    const EXPECTED: &[u8] = include_bytes!("../../tests/savefile/stock-516.1689.export");


    #[test]
    fn savefile_text_limits_nesting_and_rejects_truncated_filedata() {
        let text = format!(". = {}null{}", "list(".repeat(MAX_NESTING + 1), ")".repeat(MAX_NESTING + 1));
        assert!(import(&text, &mut Node::default()).is_err());

        let mut dirs = String::new();
        for depth in 0..=MAX_NESTING {
            dirs.push_str(&"\t".repeat(depth));
            dirs.push_str("dir\n");
        }
        assert!(import(&dirs, &mut Node::default()).is_err());
        for value in [
            r#"filedata("length=1","eA==""#,
            r#"filedata("length=2","eA==")"#,
            r#"filedata("length=4294967295","eA==")"#,
        ] {
            assert!(import(&format!(". = {value}"), &mut Node::default()).is_err());
        }
        let mut node = Node::default();
        import(r#". = filedata("name=test;length=1","eA==")"#, &mut node).unwrap();
        assert!(matches!(&node.buf[..], [SVal::File { data, .. }] if data == b"x"));
    }

    #[test]
    fn savefile_binary_rejects_incomplete_headers_and_oversized_values() {
        for end in 0..21 {
            assert!(binary::decode(&STOCK[..end]).is_err());
        }
        let mut header = STOCK[..21].to_vec();
        header[9..13].copy_from_slice(&516u32.to_le_bytes());
        let record = record(0, u32::MAX, b"", &[1, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
        assert!(binary::decode(&[header.clone(), record].concat()).is_err());
        header[5] = 0;
        assert!(binary::decode(&header).is_err());
    }

    #[test]
    fn savefile_binary_stock_tree() {
        let (root, version) = binary::decode(STOCK).unwrap();
        assert_eq!(version, (514, 0));
        assert_eq!(export_bytes(&root, false), EXPECTED);
        assert_eq!(root.buf, [SVal::Text("root".into()), SVal::Num(23.)]);
        assert!(root.child("gone").is_none() && root.child("temporary").is_none());
        assert!(root.child("empty").unwrap().keep);
        assert_eq!(
            root.child("moved").unwrap().buf,
            [SVal::Text("the replacement outgrows the original allocation".into())]
        );
        let objects = root.child("objects").unwrap();
        let a = objects.child(".0").unwrap();
        assert_eq!(a.child("peer").unwrap().buf, [SVal::Obj("../../.1".into())]);
        assert_eq!(a.child("shared").unwrap().buf, [SVal::Reference("../..".into(), 84)]);
        assert!(matches!(objects.locations[&84].as_ref(), SVal::List(l) if l.len() == 3));
        let files = root.child("files").unwrap();
        assert!(matches!(files.locations[&6].as_ref(), SVal::File { name, data, .. }
            if name == "payload.dat" && data == b"payload\0\xffembedded\n"));
        assert!(matches!(root.child("alist").unwrap().locations[&0].as_ref(), SVal::Alist(l)
            if l.contains(&(SVal::Num(17.), Some(SVal::Text("numeric".into()))))));
    }

    #[test]
    fn savefile_binary_disk_shared_and_original_preserved_after_flush() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("player.sav");
        std::fs::write(&path, STOCK).unwrap();
        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            tmp.path().into(),
            Default::default(),
        );
        let arg = Value::str(path.to_str().unwrap());
        let (first, second) = (ObjId(100), ObjId(101));
        vm.savefile_open(first, std::slice::from_ref(&arg)).unwrap();
        vm.savefile_open(second, std::slice::from_ref(&arg)).unwrap();
        assert_eq!(vm.savefile_read(first, Some("last")).unwrap().as_num(), Some(9.));
        vm.flush_savefiles(true).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), STOCK);
        vm.savefile_write(first, Some("last"), &Value::Num(27.)).unwrap();
        assert_eq!(vm.savefile_read(second, Some("last")).unwrap().as_num(), Some(27.));
        assert!(vm.ext.sf.pending.is_empty());
        vm.flush_savefiles(true).unwrap();
        vm.savefile_closed(first);
        vm.savefile_closed(second);
        assert_eq!(std::fs::read(&path).unwrap(), STOCK);
        vm.savefile_open(first, &[arg]).unwrap();
        assert_eq!(vm.savefile_read(first, Some("last")).unwrap().as_num(), Some(9.));
    }

    // Minimal live record with a caller-supplied unmasked value stream, used
    // only to vary one malformed field at a time. Stock supplies the header.
    fn record(id: u32, parent: u32, name: &[u8], buf: &[u8]) -> Vec<u8> {
        let mut block = ((13 + name.len() + buf.len()) as u32).to_le_bytes().to_vec();
        block.push(1);
        block.extend(id.to_le_bytes());
        block.extend(parent.to_le_bytes());
        block.push(name.len() as u8);
        for (bytes, first) in [(name, 0x53_u8), (buf, 0x3a)] {
            if first == 0x3a {
                block.extend((buf.len() as u32).to_le_bytes());
            }
            block.extend(bytes.iter().enumerate().map(|(i, c)| c ^ first.wrapping_add((i as u8).wrapping_mul(9))));
        }
        block
    }

    #[test]
    fn savefile_binary_invalid_records_and_directory_graphs() {
        let root = record(0, u32::MAX, b"", &[]);
        let child = record(1, 0, b"x", &[0]);
        let base = [STOCK[..21].to_vec(), root.clone()].concat();
        for extra in [
            vec![1],
            vec![255, 255, 255, 255, 0],
            vec![0, 0, 0, 0, 7],
            root,
            record(1, 77, b"x", &[]),
            record(1, 1, b"x", &[]),
            [record(1, 2, b"a", &[]), record(2, 1, b"b", &[])].concat(),
            [child.clone(), record(2, 0, b"x", &[])].concat(),
            [child.clone(), record(1, 0, b"y", &[])].concat(),
        ] {
            assert!(binary::decode(&[base.as_slice(), &extra].concat()).is_err());
        }
        for end in 1..child.len() {
            assert!(binary::decode(&[base.as_slice(), &child[..end]].concat()).is_err());
        }
        let mut free = child.clone();
        free[4] = 0;
        assert!(binary::decode(&[base.as_slice(), &free, &child].concat()).is_ok());
        let mut deep = base;
        for id in 1..=150 {
            deep.extend(record(id, id - 1, b"x", &[]));
        }
        assert!(binary::decode(&deep).unwrap_err().contains("depth"));
    }

    #[test]
    fn savefile_binary_invalid_payloads() {
        for payload in [
            vec![0xfe],
            vec![4, 1],
            vec![12, 0, 0, 41, 0, 0, 0],
            vec![1, 255, 255, 255, 255, 255, 127],
            vec![2, 255, 255, 255, 255],
            vec![13, 255, 255, 255, 255, 0],
            vec![13, 0, 0, 0, 0, 1],
            vec![13, 1, 0, 0, 0, 9],
            vec![18, 255, 255, 255, 255],
            vec![17, 200],
            vec![14, 0, 255, 255, 255, 255],
            [vec![13, 1, 0, 0, 0, 0].repeat(150), vec![0]].concat(),
            // One available byte, but the CRC field is wrong.
            vec![2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 42],
        ] {
            let file = [STOCK[..21].to_vec(), record(0, u32::MAX, b"", &payload)].concat();
            assert!(binary::decode(&file).is_err(), "accepted {payload:?}");
        }
    }

    #[test]
    fn async_savefile_preserves_ordering_coherence_and_delete_cancellation() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("async.sav");
        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            tmp.path().into(),
            Default::default(),
        );
        let arg = Value::str(path.to_str().unwrap());

        // Write multiple versions rapidly via non-blocking tick/close flushes.
        for v in 1..=25u32 {
            let id = ObjId(200 + v);
            vm.savefile_open(id, std::slice::from_ref(&arg)).unwrap();
            vm.savefile_write(id, Some("counter"), &Value::Num(v as f32)).unwrap();
            vm.savefile_closed(id);
        }
        // Reopening immediately must observe the latest value even before explicit Flush().
        let reader = ObjId(300);
        vm.savefile_open(reader, std::slice::from_ref(&arg)).unwrap();
        assert_eq!(vm.savefile_read(reader, Some("counter")).unwrap().as_num(), Some(25.0));
        vm.savefile_closed(reader);

        // Explicit durable flush writes the latest snapshot to disk.
        vm.flush_savefiles(true).unwrap();
        let on_disk = std::fs::read_to_string(&path).unwrap();
        assert!(on_disk.contains("counter = 25"), "unexpected disk snapshot: {on_disk}");

        // Dummy savefile pattern (SPLURT icon2base64): create, write, close, fexists, fdel, reopen.
        let dummy = tmp.path().join("dummy-0.sav");
        let dummy_arg = Value::str(dummy.to_str().unwrap());
        let id = ObjId(301);
        vm.savefile_open(id, std::slice::from_ref(&dummy_arg)).unwrap();
        vm.savefile_write(id, Some("icon_data"), &Value::str("payload")).unwrap();
        vm.savefile_closed(id);
        assert!(vm.ext_io("fexists", std::slice::from_ref(&dummy_arg)).unwrap().unwrap().truthy());
        assert!(vm.ext_io("fdel", std::slice::from_ref(&dummy_arg)).unwrap().unwrap().truthy());
        assert!(!vm.ext_io("fexists", std::slice::from_ref(&dummy_arg)).unwrap().unwrap().truthy());

        // Reopening after fdel must see an empty savefile, never stale data.
        let id2 = ObjId(302);
        vm.savefile_open(id2, std::slice::from_ref(&dummy_arg)).unwrap();
        assert!(matches!(vm.savefile_read(id2, Some("icon_data")).unwrap(), Value::Null));
        vm.savefile_closed(id2);
        vm.flush_savefiles(true).unwrap();
        assert!(!dummy.exists());
    }
}
