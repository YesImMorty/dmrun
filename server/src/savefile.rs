//! /savefile: BYOND's database directories. Each directory has a buffer of
//! values and child directories; `F["path"] << v` replaces a buffer, `F << v`
//! appends to the current one, `>>` reads. Objects become a hidden `.N`
//! child directory holding their `type` and what their Write() saves, and
//! references within one operation as relative `object("..")` paths.
//!
//! Files are kept on disk in BYOND's ExportText format behind a marker line
//! for new saves. Stock 516 binary files are decoded into a shared in-memory
//! tree. The original remains immutable. Opt-in sidecars and migrated snapshots
//! preserve stock buffers in full, including bytes not representable as text.
//! tests/diff/savefile*.dme.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::fast::{HashMap, HashSet};

mod generation;
mod snapshot;

#[derive(Clone)]
enum SaveGuard {
    Snapshot(Arc<snapshot::Guard>),
    Text(Arc<generation::Guard>),
}

use crate::interp::{err, Kind, RtResult, Vm};
use dm::ast::AssignOp;
use crate::value::{ListRef, ObjId, Value};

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
    stock_prefix: usize,
}

impl Node {
    fn clear_buffer(&mut self) {
        self.stock_prefix = 0;
        self.locations.clear();
        self.buf.clear();
    }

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

    /// Drops a directory with everything below it (the root is only emptied).
    fn remove(&mut self, path: &[String]) -> bool {
        let Some((name, parent)) = path.split_last() else {
            let stored = self.has_data();
            *self = Node::default();
            return stored;
        };
        if self.at(parent).is_none() { return false; }
        let kids = &mut self.at_mut(parent).kids;
        let before = kids.len();
        kids.retain(|(k, _)| k != name);
        kids.len() != before
    }

    /// Whether anything is stored here or below (empty directories are not saved).
    fn has_data(&self) -> bool {
        self.keep || !self.buf.is_empty() || self.kids.iter().any(|(_, n)| n.has_data())
    }
}

// Only values that actually allocate a hidden .N directory need an undo
// record. Keep ordinary values off the callback path, including flat lists.
// Moving the old buffer avoids copying file contents or unrelated subtrees.
type GraphId = (u64, ObjId);

#[derive(Default)]
struct Graph {
    depth: usize,
    // A callback can close the handle before unwinding. Keep the original
    // buffer alive independently until its last provisional record is gone.
    writing: Option<Rc<RefCell<Data>>>,
    written: HashMap<ObjId, Vec<String>>,
    read: HashMap<(Vec<String>, Option<u32>), Value>,
}

impl Graph {
    fn is_object_type(&self, path: &[String]) -> bool {
        path.split_last().is_some_and(|(key, parent)| {
            key == "type" && self.written.values().any(|dir| dir.as_slice() == parent)
        })
    }

    // Relative object references may already have escaped into other buffers
    // of this operation. Replacing their .N directories would silently make
    // them resolve to null or to a different object. A value replacement
    // preserves named children, whereas dir.Remove drops the whole subtree.
    fn protects(&self, root: &Node, path: &[String], subtree: bool) -> bool {
        if self.written.is_empty() { return false; }
        if self.is_object_type(path) { return true; }
        // Do not scan aliases when writing ordinary scalar fields.
        if !subtree && !root.at(path).is_some_and(|n| n.kids.iter().any(|(k, _)| k.starts_with('.'))) {
            return false;
        }
        self.written.values().any(|dir| {
            dir.strip_prefix(path).is_some_and(|rest| {
                subtree || rest.first().is_some_and(|part| part.starts_with('.'))
            })
        })
    }
}

struct ActiveWrite {
    owner: GraphId,
    path: Vec<String>,
    failed: bool,
    undo: ObjectUndo,
}

struct WritePlan {
    owner: GraphId,
    replace: bool,
    remaining: usize,
    started: bool,
}

struct ObjectUndo {
    old: Option<Node>,
    children: usize,
    missing: Option<usize>,
}

impl ObjectUndo {
    fn begin(data: &mut Data, owner: GraphId, path: &[String], replace: bool) {
        let mut missing = None;
        let mut node = &mut data.root;
        for (i, key) in path.iter().enumerate() {
            if missing.is_none() && node.child(key).is_none() { missing = Some(i); }
            node = node.child_mut(key);
        }
        let old = replace.then(|| {
            let mut saved = std::mem::take(node);
            node.keep = saved.keep;
            for (key, child) in &mut saved.kids {
                if !key.starts_with('.') {
                    node.kids.push((key.clone(), std::mem::take(child)));
                }
            }
            saved
        });
        let undo = Self { old, children: node.kids.len(), missing };
        data.writes.push(ActiveWrite { owner, path: path.to_vec(), failed: false, undo });
    }

    fn restore(self, root: &mut Node, path: &[String]) {
        let node = root.at_mut(path);
        if let Some(mut saved) = self.old {
            let mut visible = node.kids.drain(..).filter(|(k, _)| !k.starts_with('.'));
            saved.kids.retain_mut(|item| {
                if item.0.starts_with('.') { return true; }
                if let Some(child) = visible.next() { *item = child; true } else { false }
            });
            saved.kids.extend(visible);
            *node = saved;
        } else {
            node.kids.truncate(self.children);
        }
        if let Some(i) = self.missing {
            root.at_mut(&path[..i]).kids.retain(|(k, n)| k != &path[i] || n.has_data());
        }
    }
}

#[derive(Default)]
pub struct Data {
    writes: Vec<ActiveWrite>,
    object_flush: bool,
    pub root: Node,
    /// The file on disk; None for temporary savefiles.
    pub disk: Option<PathBuf>,
    binary_version: Option<(u16, u16)>,
    read_only_binary: bool,
    binary_mutation_warned: Cell<bool>,
    snapshot: Option<snapshot::Snapshot>,
    text_guard: Option<Arc<generation::Guard>>,
    retry_after: Option<std::time::Instant>,
}

pub struct Handle {
    pub data: Rc<RefCell<Data>>,
    pub name: String,
    cursor: Stream,
    // A sleeping .N callback cannot redirect other tasks into its subtree.
    callbacks: HashMap<u64, Stream>,
    version: Cell<(f32, f32)>,
    pending_version: Cell<Option<(u16, u16)>>,
}

struct Stream {
    cd: Vec<String>,
    /// Read position in the current buffer.
    pub pos: usize,
    /// The current buffer is replaced by the next `F << v` (cd was set).
    pub fresh: bool,
}

impl Data {
    fn fail(&mut self, owner: GraphId) {
        for w in &mut self.writes {
            if w.owner == owner { w.failed = true; }
        }
    }

    fn conflicts(&self, owner: GraphId, path: &[String]) -> bool {
        self.writes.iter().any(|w| w.owner != owner
            && (path.starts_with(&w.path) || w.path.starts_with(path)))
    }

    fn text_bytes(&self) -> Result<Vec<u8>, String> {
        let mut bytes = MARKER.as_bytes().to_vec();
        let format = disk_format(&self.root, MAX_NODES, MAX_VALUES)?;
        bytes.extend_from_slice(&write_text(&self.root, format));
        if bytes.len() > MAX_SAVE_BYTES { return Err("savefile exceeds size limit".into()); }
        std::str::from_utf8(&bytes).map_err(|e| format!("cannot encode text savefile: {e}"))?;
        Ok(bytes)
    }

    fn persist(&self, path: &Path, io: Option<&AsyncIo>, durable: bool) -> Result<(), String> {
        if self.read_only_binary {
            return Err(format!("read-only binary savefile {}", path.display()));
        }
        let (bytes, guard) = if let Some(snapshot) = &self.snapshot {
            let bytes = snapshot.encode(&self.root).map_err(|e| format!("encode {}: {e}", path.display()))?;
            (bytes, Some(SaveGuard::Snapshot(snapshot.guard.clone())))
        } else {
            (self.text_bytes()?, self.text_guard.clone().map(SaveGuard::Text))
        };
        if let Some(io) = io {
            io.enqueue_save(path.to_path_buf(), bytes.into(), durable, guard)
        } else {
            persist_bytes(path, &bytes, true, guard.as_ref())
                .map_err(|e| format!("write savefile {}: {e}", path.display()))
        }
    }

    fn load(&mut self, bytes: &[u8]) -> Result<(), String> {
        if snapshot::is_snapshot(bytes) {
            snapshot::load(self, bytes, None)?;
        } else if let Some(body) = bytes.strip_prefix(MARKER.as_bytes()) {
            if let Some(quoted) = body.strip_prefix(QUOTED_KEYS) {
                read_text(quoted, &mut self.root, TextFormat::Quoted)?;
            } else {
                read_text(body, &mut self.root, TextFormat::Legacy)?;
            }
        } else if !bytes.is_empty() {
            let (root, version) = binary::decode(bytes)?;
            self.root = root;
            self.binary_version = Some(version);
            // A resource handle is deliberately temporary, even for a binary file.
            self.read_only_binary = self.disk.take().is_some();
        }
        Ok(())
    }
}

impl Handle {
    fn stream(&self, task: u64) -> &Stream {
        self.callbacks.get(&task).unwrap_or(&self.cursor)
    }

    fn stream_mut(&mut self, task: u64) -> &mut Stream {
        self.callbacks.get_mut(&task).unwrap_or(&mut self.cursor)
    }

    // The VM may log and absorb a DM runtime error at a callback boundary.
    // Propagate rejected writes to the outer object operation on this file.
    fn reject<T>(&self, owner: GraphId, message: &str) -> RtResult<T> {
        self.data.borrow_mut().fail(owner);
        err(message.to_owned())
    }

    // Stock exposes the header version after the first directory operation.
    fn touch(&self) {
        if let Some((v, b)) = self.pending_version.take() {
            self.version.set((f32::from(v), f32::from(b)));
        }
    }

    fn queue_write(&self, data: &Data, at: &[String], pending: &mut HashMap<PathBuf, Rc<RefCell<Data>>>) {
        // Changes inside .N are provisional. A rejected callback must not
        // even create an empty sidecar or rewrite a legacy text file.
        if data.writes.iter().any(|w| at.strip_prefix(w.path.as_slice())
            .and_then(|rest| rest.first()).is_some_and(|k| k.starts_with('.')))
        {
            return;
        }
        if let Some(path) = &data.disk {
            if !pending.contains_key(path) {
                pending.insert(path.clone(), self.data.clone());
            }
        } else if data.read_only_binary && !data.binary_mutation_warned.replace(true) {
            crate::metrics::global().inc_binary_savefile_warnings();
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
    // Only recursive calls on the same task and handle share aliases.
    graphs: HashMap<GraphId, Graph>,
    pub(crate) deferred_exit: Option<(u64, bool)>,
}

impl Savefiles {
    pub(crate) fn read_values(&self) -> impl Iterator<Item = &Value> {
        self.graphs.values().flat_map(|g| g.read.values())
    }

    pub(crate) fn written_ids(&self) -> impl Iterator<Item = &ObjId> {
        self.graphs.values().flat_map(|g| g.written.keys())
    }

    pub(crate) fn busy(&self) -> bool {
        self.deferred_exit.is_some() || !self.graphs.is_empty()
    }

    pub(crate) fn cancel_exit(&mut self, task: u64) {
        if self.deferred_exit.is_some_and(|(owner, _)| owner == task) {
            self.deferred_exit = None;
            eprintln!("[savefile] deferred world stop cancelled after failed operation");
        }
    }
}

const MAX_OPEN_APPEND_FILES: usize = 64;
const MAX_PENDING_APPEND_BYTES: usize = 4 << 20;

/// Normalize a path (including one that does not exist yet) into a stable
/// absolute key so savefile writes and `text2file`/`fdel`/`fexists` match.
pub(crate) fn canonical_io_key(path: &Path) -> PathBuf {
    // Cache lookups for an invalid path must not match a different file.
    resolve_io_key(path).unwrap_or_else(|_| path.to_path_buf())
}

pub(crate) fn resolve_io_key(path: &Path) -> std::io::Result<PathBuf> {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return Ok(canon);
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    // Only strip ordinary names. Resolve "link/.." as a unit even when the
    // leaf is new: dropping it lexically could alias another player's handle.
    // If ".." itself cannot resolve, do not guess which tree to write into.
    let mut tail = Vec::new();
    let mut cur = abs.as_path();
    while let Some(name) = cur.file_name() {
        tail.push(name);
        let Some(parent) = cur.parent() else { break };
        cur = parent;
        if let Ok(canon) = std::fs::canonicalize(cur) {
            let mut out = canon;
            for part in tail.into_iter().rev() {
                out.push(part);
            }
            return Ok(out);
        }
    }
    Err(std::io::Error::other("cannot resolve parent of savefile or I/O path"))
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

fn persist_bytes(
    path: &Path, bytes: &[u8], durable: bool, guard: Option<&SaveGuard>,
) -> std::io::Result<()> {
    if let Some(guard) = guard {
        return match guard {
            SaveGuard::Snapshot(s) => s.commit(path, bytes),
            SaveGuard::Text(t) => t.commit(path, bytes, durable),
        };
    }
    if bytes.starts_with(MARKER.as_bytes()) {
        snapshot::check_text_target(path)?;
    }
    if durable {
        crate::persistence::replace(path, bytes)
    } else {
        replace_atomic_fast(path, bytes)
    }
}

struct PendingSave {
    guard: Option<SaveGuard>,
    seq: u64,
    bytes: Arc<[u8]>,
    durable: bool,
}

struct FailedSave {
    guard: Option<SaveGuard>,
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
    save_in_flight: HashMap<PathBuf, (u64, Arc<[u8]>, Option<SaveGuard>)>,
    failed_saves: HashMap<PathBuf, FailedSave>,
    undurable_saves: HashMap<PathBuf, Option<Arc<generation::Guard>>>,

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
        guard: Option<SaveGuard>,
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
                                .insert(path.clone(), (save.seq, save.bytes.clone(), save.guard.clone()));
                            break IoJob::Save {
                                guard: save.guard,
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
                IoJob::Save { path, seq, bytes, durable, guard } => {
                    if open_files.remove(&path).is_some() {
                        if let Some(pos) = open_lru.iter().position(|p| p == &path) {
                            open_lru.remove(pos);
                        }
                    }
                    let res = persist_bytes(&path, &bytes, durable, guard.as_ref());
                    let mut st = lock.lock().unwrap();
                    st.known_append_ok.remove(&path);
                    if st.save_in_flight.get(&path).is_some_and(|(s, _, _)| *s == seq) {
                        st.save_in_flight.remove(&path);
                    }
                    match res {
                        Ok(()) => {
                            if st.failed_saves.get(&path).is_some_and(|f| f.seq <= seq) {
                                st.failed_saves.remove(&path);
                            }
                            if durable || matches!(guard, Some(SaveGuard::Snapshot(_))) {
                                st.undurable_saves.remove(&path);
                            } else if !st.save_pending.contains_key(&path) {
                                let text = match guard { Some(SaveGuard::Text(g)) => Some(g), _ => None };
                                st.undurable_saves.insert(path, text);
                            }
                        }
                        Err(err) => {
                            if !st.save_pending.contains_key(&path) {
                                st.failed_saves.insert(
                                    path,
                                    FailedSave {
                                        guard,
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

    fn enqueue_save(
        &self, path: PathBuf, bytes: Arc<[u8]>, durable: bool, guard: Option<SaveGuard>,
    ) -> Result<(), String> {
        if self.worker.is_none() {
            // Without a worker there is no completion callback to track files
            // that still need a sync. Finish the synchronous fallback here.
            return persist_bytes(&path, &bytes, true, guard.as_ref())
                .map_err(|e| format!("write savefile {}: {e}", path.display()));
        }
        let (lock, cond) = &*self.shared;
        let mut st = lock.lock().unwrap();
        st.next_seq += 1;
        let seq = st.next_seq;
        // A newer snapshot supersedes the failed one even while the worker
        // is still writing it. Never enqueue the stale retry behind it.
        st.failed_saves.remove(&path);
        // Close any open text2file handle on the same path before replacing it.
        if st.known_append_ok.remove(&path) {
            st.close_handles.insert(path.clone());
        }
        st.new_handles.remove(&path);
        match st.save_pending.get_mut(&path) {
            Some(existing) => {
                existing.seq = seq;
                existing.bytes = bytes;
                existing.guard = guard;
                existing.durable |= durable;
            }
            None => {
                st.save_pending.insert(
                    path.clone(),
                    PendingSave { seq, bytes, durable, guard },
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

    fn overwrite_completed(&self, key: PathBuf, sync: bool) {
        let (lock, _) = &*self.shared;
        let mut st = lock.lock().unwrap();
        // A paired binary writes a different file. Keep its retry and let
        // the original fingerprint decide whether the pair is still valid.
        let replaced = st.failed_saves.get(&key).is_some_and(|f| !snapshot::is_sidecar(&f.bytes));
        if replaced { st.failed_saves.remove(&key); }
        // Outstanding sync obligations follow the replacement. The previous
        // text generation guard no longer describes this file.
        if sync || replaced || st.undurable_saves.contains_key(&key) {
            st.undurable_saves.insert(key, None);
        }
    }

    fn latest_savefile_bytes(&self, key: &Path) -> Option<Arc<[u8]>> {
        self.latest_write(key).map(|(bytes, _)| bytes)
    }

    fn latest_write(&self, key: &Path) -> Option<(Arc<[u8]>, Option<SaveGuard>)> {
        let (lock, _) = &*self.shared;
        let st = lock.lock().unwrap();
        if st.append_pending.contains_key(key) || st.append_in_flight.contains(key) {
            return None;
        }
        if let Some(p) = st.save_pending.get(key) {
            return Some((p.bytes.clone(), p.guard.clone()));
        }
        if let Some((_, bytes, guard)) = st.save_in_flight.get(key) {
            return Some((bytes.clone(), guard.clone()));
        }
        if let Some(failed) = st.failed_saves.get(key) {
            return Some((failed.bytes.clone(), failed.guard.clone()));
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

    /// Pause queued writes without discarding their data until removal succeeds.
    fn delete(
        &self, key: &Path, matches: impl Fn(&Path) -> bool,
        remove: impl FnOnce() -> std::io::Result<bool>,
    ) -> std::io::Result<bool> {
        let (lock, cond) = &*self.shared;
        let mut st = lock.lock().unwrap();
        st.save_order.retain(|p| !matches(p));
        st.append_order.retain(|p| !matches(p));

        let match_open: Vec<PathBuf> = st
            .known_append_ok
            .iter()
            .filter(|p| matches(p))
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
        while st.save_in_flight.keys().any(|p| matches(p))
            || st.append_in_flight.iter().any(|p| matches(p))
            || st.close_handles.iter().any(|p| matches(p))
        {
            st = cond.wait(st).unwrap();
        }
        // remove_dir_all can unlink children and then fail to remove the
        // directory itself (e.g. a writable mount under a read-only parent).
        // After draining the worker, record only actual files below this
        // directory. An earlier external loss must still fail a strict flush.
        let mut children: Vec<_> = st.undurable_saves.keys()
            .filter(|p| p.as_path() != key && matches(p))
            .cloned()
            .collect();
        drop(st);
        children.retain(|p| p.symlink_metadata().is_ok_and(|m| m.is_file()));
        let result = remove();
        if result.is_err() {
            children.retain(|p| p.symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound));
        }
        let mut guard = lock.lock().unwrap();
        let st = &mut *guard;
        if result.is_err() {
            // Only the completed unlinks waive sync. Retain every failed
            // write and resume queued writes as for any other failed delete.
            for path in children {
                st.undurable_saves.remove(&path);
            }
            st.save_order.extend(st.save_pending.keys().filter(|p| matches(p)).cloned());
            for path in st.append_pending.keys().filter(|p| matches(p)) {
                st.known_append_ok.insert(path.clone());
                st.append_order.push_back(path.clone());
            }
            cond.notify_one();
            return result;
        }
        let cancelled_exact = st.save_pending.contains_key(key);
        st.save_pending.retain(|p, _| !matches(p));
        st.append_pending.retain(|p, _| !matches(p));
        // An in-flight save may have failed or become undurable while we waited.
        st.failed_saves.retain(|p, _| !matches(p));
        // Cancelling an unpublished write to a missing path is allowed, but a
        // no-op fdel is not proof that it unlinked a published save.
        if matches!(result, Ok(true)) {
            st.undurable_saves.retain(|p, _| !matches(p));
        }
        result.map(|removed| removed || cancelled_exact)
    }

    /// Wait for prior writes, then close the append descriptor. An overwrite
    /// attempt is not proof that any newer bytes reached the destination.
    fn before_overwrite(&self, key: &Path) {
        self.flush_overlapping(key);
        let (lock, cond) = &*self.shared;
        let mut st = lock.lock().unwrap();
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
                retry.push((path.clone(), failed.bytes.clone(), failed.guard.clone()));
            }
        }
        for (path, bytes, guard) in retry {
            st.failed_saves.remove(&path);
            st.next_seq += 1;
            let seq = st.next_seq;
            if !st.save_pending.contains_key(&path) {
                st.save_pending.insert(
                    path.clone(),
                    PendingSave { seq, bytes, durable: false, guard },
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
        let mut undurable = std::mem::take(&mut st.undurable_saves);
        drop(st);

        let mut first_error: Option<String> = None;
        let mut still_failed = Vec::new();
        for (path, mut f) in failed {
            match persist_bytes(&path, &f.bytes, true, f.guard.as_ref()) {
                // A successful durable retry supersedes an older background
                // rename, possibly made by a now-closed handle.
                Ok(()) => { undurable.remove(&path); }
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
        // A fast replacement is not durable until both file and directory
        // sync succeed. Preserve failed paths for the next explicit flush.
        #[cfg(unix)]
        let mut synced_dirs: HashSet<PathBuf> = HashSet::default();
        for (path, text) in undurable {
            let result = (|| -> std::io::Result<()> {
                #[cfg(unix)]
                let (mut file, _) = crate::net::open_regular(&path)?
                    .ok_or_else(|| std::io::Error::other("expected a regular file"))?;
                #[cfg(not(unix))]
                let mut file = std::fs::OpenOptions::new().read(true).write(cfg!(windows)).open(&path)?;
                if let Some(g) = &text { g.verify_sync(&mut file, &path)?; }
                if !file.metadata()?.is_file() {
                    return Err(std::io::Error::other("expected a regular file"));
                }
                file.sync_all()?;
                #[cfg(unix)]
                if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    if !synced_dirs.contains(dir) {
                        std::fs::File::open(dir)?.sync_all()?;
                        synced_dirs.insert(dir.to_path_buf());
                    }
                }
                Ok(())
            })();
            if let Err(error) = result {
                first_error.get_or_insert_with(|| format!("sync savefile {}: {error}", path.display()));
                lock.lock().unwrap().undurable_saves.insert(path, text);
            }
        }
        match first_error {
            Some(msg) => Err(msg),
            None => Ok(()),
        }
    }

    fn drain_on_drop(&self) {
        let (lock, cond) = &*self.shared;
        let Ok(mut st) = lock.lock() else { return; };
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
        let Ok(key) = resolve_io_key(path) else { return false };
        self.io_worker().append_text(key, bytes)
    }

    pub(crate) fn io_append_text_result(&self, path: &Path, bytes: Vec<u8>) -> std::io::Result<()> {
        let key = resolve_io_key(path)?;
        self.io_worker().append_text_result(key, bytes)
    }

    pub(crate) fn io_path_pending_exists(&self, path: &Path) -> bool {
        let Some(io) = self.io.get() else { return false };
        io.path_pending_exists(&canonical_io_key(path))
    }

    pub(crate) fn io_latest_savefile_bytes(&self, path: &Path) -> Option<Arc<[u8]>> {
        let io = self.io.get()?;
        io.latest_savefile_bytes(&canonical_io_key(path)).filter(|b| !snapshot::is_sidecar(b))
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

    pub(crate) fn io_delete(&mut self, path: &Path) -> bool {
        // An empty path would otherwise normalize to the entire working tree.
        if path.file_name().is_none() {
            return false;
        }
        let metadata = match std::fs::symlink_metadata(path) {
            Ok(m) if m.is_symlink() => {
                // Unlinking a symlink must not cancel writes to its target.
                #[cfg(windows)]
                {
                    use std::os::windows::fs::FileTypeExt;
                    if m.file_type().is_symlink_dir() {
                        return std::fs::remove_dir(path).is_ok();
                    }
                }
                return std::fs::remove_file(path).is_ok();
            }
            Ok(m) => Some(m),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return false,
        };
        let remove = || {
            let result = if path.is_dir() {
                std::fs::remove_dir_all(path)
            } else {
                std::fs::remove_file(path)
            };
            match result {
                Ok(()) => Ok(true),
                Err(e) if metadata.is_none() && e.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(e) => Err(e),
            }
        };
        if self.pending.is_empty() && self.io.get().is_none() && self.handles.is_empty() {
            return remove().unwrap_or(false);
        }
        let Ok(key) = resolve_io_key(path) else { return false };
        // A regular file can be blocking creation of a save directory. Removing
        // that file must let queued child writes retry. For directories and
        // not-yet-created trees, fdel still cancels the whole subtree.
        let recursive = metadata.as_ref().is_none_or(|m| m.is_dir());
        let matches = |p: &Path| p == key || (recursive && p.starts_with(&key));
        let result = match self.io.get() {
            Some(io) => io.delete(&key, matches, remove),
            None => remove(),
        };
        let Ok(removed) = result else { return false };
        let cancelled = self.pending.contains_key(&key);
        self.pending.retain(|p, _| !matches(p));
        // Explicit fdel cancels queued writes and allows an existing handle
        // to create a fresh file on the next mutation. Failed deletes do not.
        let reset = |data: &RefCell<Data>| {
            let mut d = data.borrow_mut();
            if d.text_guard.is_some() { d.text_guard = Some(Arc::default()); }
        };
        if recursive {
            // Iterate live handles, not every filename ever opened.
            for handle in self.handles.values() {
                if handle.data.borrow().disk.as_deref().is_some_and(&matches) {
                    reset(&handle.data);
                }
            }
        } else if let Some(data) = self.files.get(&key).and_then(std::rc::Weak::upgrade) {
            reset(&data);
        }
        removed || cancelled
    }

    pub(crate) fn io_before_overwrite(&self, path: &Path) {
        if let Some(io) = self.io.get() {
            io.before_overwrite(&canonical_io_key(path));
        }
    }

    /// Only a successful direct write supersedes pending data. Resolve again
    /// because an atomic rename can replace a symlink rather than its target.
    pub(crate) fn io_overwrite_completed(&mut self, path: &Path, sync: bool) {
        if !sync && self.pending.is_empty() && self.io.get().is_none() { return; }
        let key = canonical_io_key(path);
        let replaced = self.pending.get(&key).is_some_and(|d| {
            !d.borrow().snapshot.as_ref().is_some_and(snapshot::Snapshot::is_paired)
        });
        if replaced { self.pending.remove(&key); }
        if sync || replaced {
            self.io_worker().overwrite_completed(key, true);
        } else if let Some(io) = self.io.get() {
            io.overwrite_completed(key, false);
        }
    }

    pub(crate) fn io_flush_all(&self) {
        if let Some(io) = self.io.get() {
            if io.worker.as_ref().is_none_or(|w| w.is_finished()) {
                return;
            }
            let (lock, cond) = &*io.shared;
            let Ok(mut st) = lock.lock() else { return; };
            if !st.shutdown && !st.all_idle() {
                cond.notify_one();
                while !st.shutdown && !st.all_idle() {
                    let Ok(next) = cond.wait(st) else { return; };
                    st = next;
                }
            }
        }
    }

    pub(crate) fn io_flush_all_on_drop(&self) {
        self.io_flush_all();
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

/// Only text names an entry, a number is its position.
pub(crate) fn savefile_key<'a>(key: &'a Value) -> Option<std::borrow::Cow<'a, str>> {
    let Value::Text(path) = key else { return None };
    Some(std::borrow::Cow::Borrowed(path.as_str()))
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
        SVal::Matrix(m) => write!(out, "matrix({})", component_text(m, indent)).unwrap(),
        SVal::Pixloc(x, y, z) => write!(out, "pixloc({},{z})", component_text(&[*x, *y], indent)).unwrap(),
        SVal::Vector(v, n) => write!(out, "vector({})", component_text(&v[..*n], indent)).unwrap(),
        SVal::Located(_, v) => value_text(out, v, indent),
    }
}

// ExportText rounds components like embedded numbers, unlike plain values.
fn component_text(numbers: &[f32], indent: Option<usize>) -> String {
    let text = if indent.is_some() { crate::text::fmt_num } else { exact_decimal };
    numbers.iter().map(|n| text(*n)).collect::<Vec<_>>().join(",")
}

// A leading '=' is deliberately invalid to earlier readers. They must fail
// instead of reopening the file with quotes or escapes as parts of its keys.
const QUOTED_KEYS: &[u8] = b"\n=dmrun-quoted-keys-v1\n";

#[derive(Clone, Copy, PartialEq)]
enum TextFormat {
    ByondFile,
    ByondString,
    Legacy,
    Quoted,
}

// Check the same budgets as read_text while choosing the key grammar.
// A directory may be implicit (e.g. a hidden object payload), and a valid
// imported subtree may become too deep when attached below the root.
fn disk_format(node: &Node, mut entries: usize, mut values: usize) -> Result<TextFormat, &'static str> {
    fn value(v: &SVal, remaining: &mut usize, depth: usize) -> Result<(), &'static str> {
        if depth > MAX_NESTING { return Err("savefile value nesting limit exceeded"); }
        *remaining = remaining.checked_sub(1).ok_or("savefile value count limit exceeded")?;
        if let SVal::List(items) | SVal::Alist(items) = v {
            for (k, v) in items {
                value(k, remaining, depth + 1)?;
                if let Some(v) = v { value(v, remaining, depth + 1)?; }
            }
        }
        Ok(())
    }
    fn visit(
        node: &Node, depth: usize, entries: &mut usize, values: &mut usize, format: &mut TextFormat,
    ) -> Result<bool, &'static str> {
        if depth > MAX_NESTING { return Err("directory depth limit exceeded"); }
        let mut stored = node.keep || !node.buf.is_empty();
        for v in &node.buf { value(v, values, 0)?; }
        for (name, child) in &node.kids {
            if !visit(child, depth + 1, entries, values, format)? { continue; }
            stored = true;
            if matches!(name.as_str(), "" | "." | "..")
                || name.bytes().any(|c| c <= b' ' || b"(),=/\\\"".contains(&c))
            {
                *format = TextFormat::Quoted;
            }
        }
        if (depth > 0 && stored) || (depth == 0 && !node.buf.is_empty()) {
            *entries = entries.checked_sub(1).ok_or("directory count limit exceeded")?;
        }
        Ok(stored)
    }
    let mut format = TextFormat::Legacy;
    visit(node, 0, &mut entries, &mut values, &mut format)?;
    Ok(format)
}

fn write_text(node: &Node, format: TextFormat) -> Vec<u8> {
    fn walk(node: &Node, depth: usize, format: TextFormat, out: &mut Vec<u8>) {
        let persist = matches!(format, TextFormat::Legacy | TextFormat::Quoted);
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
            match format {
                TextFormat::Quoted => serde_json::to_writer(&mut *out, name).unwrap(),
                TextFormat::Legacy => out.extend_from_slice(name.as_bytes()),
                _ => {
                    // Stock ExportText(file) quotes each octet, even inside
                    // UTF-8. A DM string must keep each UTF-8 run together.
                    for c in name.bytes() {
                        if !c.is_ascii_alphanumeric() && !matches!(c, b'.' | b'_')
                            && (c.is_ascii() || format == TextFormat::ByondFile) {
                            out.push(b'\\');
                        }
                        out.push(c);
                    }
                }
            }
            walk(kid, depth + 1, format, out);
        }
    }
    let mut out = Vec::new();
    if format == TextFormat::Quoted {
        out.extend_from_slice(QUOTED_KEYS);
    }
    if !node.buf.is_empty() {
        out.push(b'.');
    }
    walk(node, 0, format, &mut out);
    out
}

#[cfg(test)]
fn export_bytes(node: &Node, persist: bool) -> Vec<u8> {
    let format = if persist {
        disk_format(node, MAX_NODES, MAX_VALUES).unwrap()
    } else {
        TextFormat::ByondFile
    };
    write_text(node, format)
}

fn filedata(header: &str, mut body: String) -> Option<SVal> {
    // Old DMRun files had no CRC, and their filenames were not URL-encoded.
    // Stock 516 and the current writer use BYOND's MSB-first CRC, not zlib.
    let mut fields = HashMap::default();
    for field in header.split(';').filter(|part| !part.is_empty()) {
        let (key, value) = field.split_once('=')?;
        if fields.insert(key, value).is_some() { return None; }
    }
    if fields.get("encoding").is_some_and(|&v| v != "base64") { return None; }
    body.retain(|c| !c.is_ascii_whitespace());
    let data = crate::natives::decode_base64(&body)?;
    if let Some(length) = fields.get("length") {
        if length.parse::<usize>().ok()? != data.len() { return None; }
    }
    let name = fields.get("name").copied().unwrap_or("");
    let name = if let Some(crc) = fields.get("crc32") {
        let hex = crc.strip_prefix("0x").or_else(|| crc.strip_prefix("0X"))?;
        if hex.len() != 8 || !hex.bytes().all(|b| b.is_ascii_hexdigit())
            || u32::from_str_radix(hex, 16).ok()? != crate::byond_auth::byond_crc32(&data) {
            return None;
        }
        let mut bytes = Vec::new();
        let mut it = name.bytes();
        while let Some(c) = it.next() {
            bytes.push(match c {
                b'+' => b' ',
                b'%' => {
                    let a = (it.next()? as char).to_digit(16)?;
                    let b = (it.next()? as char).to_digit(16)?;
                    (a * 16 + b) as u8
                }
                c => c,
            });
        }
        String::from_utf8(bytes).ok()?
    } else {
        name.to_string()
    };
    let kind = if fields.get("ext") == Some(&".dmi") { 3 } else { 0 };
    Some(SVal::File { name, data, kind })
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

    // Directory names and value words have different grammars. The older
    // disk writer emitted raw names with exactly " = " before a buffer.
    fn key(&mut self, format: TextFormat) -> Result<Option<String>, String> {
        let rest = &self.s[self.i..];
        if format == TextFormat::Quoted && rest.first() == Some(&b'"') {
            let mut decoder = serde_json::Deserializer::from_slice(rest).into_iter::<String>();
            let name = decoder.next().ok_or("missing quoted key")?.map_err(|e| e.to_string())?;
            self.i += decoder.byte_offset();
            return Ok(Some(name));
        }
        let name = if format == TextFormat::Legacy {
            let line = rest.split(|&c| c == b'\n').next().unwrap_or_default();
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            let first = line.iter().position(|&c| c == b'=').unwrap_or(line.len());
            let end = match line.windows(3).position(|s| s == b" = ") {
                Some(at) if at < first => at,
                // An old raw key may contain '='. A compact assignment may
                // instead contain " = " in its string or list value.
                Some(at) if !line[first..at].iter().any(|c| matches!(c, b'"' | b'(')) => at,
                _ => first,
            };
            self.i += end;
            if line[..end].iter().any(|&c| c < b' ') {
                return Err("invalid control in legacy savefile key".into());
            }
            std::str::from_utf8(&line[..end]).map_err(|e| e.to_string())?.to_owned()
        } else {
            let mut bytes = Vec::new();
            while let Some(&c) = self.s.get(self.i) {
                if c.is_ascii_whitespace() || c == b'=' { break; }
                self.i += 1;
                if c == b'\\' {
                    let &escaped = self.s.get(self.i).ok_or("dangling savefile key escape")?;
                    if escaped.is_ascii_alphanumeric() {
                        return Err("ambiguous savefile key escape".into());
                    }
                    self.i += 1;
                    bytes.push(escaped);
                } else {
                    bytes.push(c);
                }
            }
            String::from_utf8(bytes).map_err(|e| e.to_string())?
        };
        if name == "." { return Ok(None); }
        if format == TextFormat::Quoted || matches!(name.as_str(), "" | "..") || name.contains('/') {
            return Err("invalid savefile entry name".into());
        }
        Ok(Some(name))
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
                    return String::from_utf8(out).ok();
                }
                c => out.push(c),
            }
        }
        None
    }

    fn word(&mut self) -> Option<&str> {
        self.ws();
        let start = self.i;
        while self.i < self.s.len() && !matches!(self.s[self.i], b',' | b')' | b'(' | b'=' | b'\n' | b' ' | b'\t' | b'\r') {
            self.i += 1;
        }
        std::str::from_utf8(&self.s[start..self.i]).ok()
    }

    fn value(&mut self, depth: usize) -> Option<SVal> {
        if depth > MAX_NESTING { return None; }
        self.remaining = self.remaining.checked_sub(1)?;
        self.ws();
        match self.s.get(self.i)? {
            b'"' | b'{' => self.string().map(SVal::Text),
            _ => {
                match self.word()? {
                    "null" => Some(SVal::Null),
                    w @ ("list" | "alist") => {
                        let list = if w == "alist" { SVal::Alist } else { SVal::List };
                        if !self.eat(b'(') { return None; }
                        let mut items = Vec::new();
                        if self.eat(b')') {
                            return Some(list(items));
                        }
                        loop {
                            // ExportText wraps long lists at item boundaries.
                            while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) { self.i += 1; }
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
                        if !self.eat(b'(') { return None; }
                        let p = self.string()?;
                        if !self.eat(b')') { return None; }
                        Some(SVal::Obj(p))
                    }
                    "filedata" => {
                        if !self.eat(b'(') { return None; }
                        let header = self.string()?;
                        if !self.eat(b',') { return None; }
                        let body = self.string()?;
                        if !self.eat(b')') { return None; }
                        filedata(&header, body)
                    }
                    "matrix" => self.numbers()?.try_into().ok().map(SVal::Matrix),
                    "vector" => {
                        let n = self.numbers()?;
                        if !(2..=3).contains(&n.len()) { return None; }
                        let mut v = [0.; 3];
                        v[..n.len()].copy_from_slice(&n);
                        Some(SVal::Vector(v, n.len()))
                    }
                    "pixloc" => {
                        let [x, y, z] = self.numbers()?.try_into().ok()?;
                        Some(SVal::Pixloc(x, y, z as i32))
                    }
                    w if w.starts_with('/') => Some(SVal::Path(w.to_string())),
                    w => number(w).map(SVal::Num),
                }
            }
        }
    }

    fn numbers(&mut self) -> Option<Vec<f32>> {
        if !self.eat(b'(') { return None; }
        let mut out = Vec::new();
        loop {
            out.push(number(self.word()?)?);
            if self.eat(b')') { return Some(out); }
            if out.len() == 6 || !self.eat(b',') { return None; }
        }
    }
}

fn number(word: &str) -> Option<f32> {
    match word.strip_prefix("0x").or_else(|| word.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok().map(|n| n as f32),
        None => word.parse().ok(),
    }
}

/// ImportText: lines of `name = value[,value...]` or `name`, nested by tabs.
fn read_text(bytes: &[u8], into: &mut Node, format: TextFormat) -> Result<(), String> {
    read_text_at(bytes, into, format, 0)
}

fn read_text_at(bytes: &[u8], into: &mut Node, format: TextFormat, base: usize) -> Result<(), String> {
    if base > MAX_NESTING { return Err("directory depth limit exceeded".into()); }
    if bytes.len() > MAX_SAVE_BYTES { return Err("savefile exceeds size limit".into()); }
    if format != TextFormat::ByondFile {
        std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    }
    let mut p = Parser { s: bytes, i: 0, remaining: MAX_VALUES };
    let mut entries = 0;
    let mut path = Vec::new();
    let mut siblings = vec![HashSet::default()];
    while p.i < bytes.len() {
        let mut depth = 0;
        while p.i < bytes.len() && bytes[p.i] == b'\t' {
            depth += 1;
            p.i += 1;
        }
        if format == TextFormat::ByondString || format == TextFormat::ByondFile { p.ws(); }
        if p.i >= bytes.len() {
            break;
        }
        if bytes[p.i] == b'\n' || bytes[p.i..].starts_with(b"\r\n") {
            p.i += if bytes[p.i] == b'\r' { 2 } else { 1 };
            continue;
        }
        if format != TextFormat::Quoted && bytes[p.i..].starts_with(b"//") {
            while p.i < bytes.len() && bytes[p.i] != b'\n' {
                p.i += 1;
            }
            continue;
        }
        entries += 1;
        if entries > MAX_NODES { return Err("directory count limit exceeded".into()); }
        if depth > path.len() { return Err("invalid savefile indentation".into()); }
        path.truncate(depth);
        siblings.truncate(depth + 1);
        if let Some(name) = p.key(format)? {
            if base + depth >= MAX_NESTING { return Err("directory depth limit exceeded".into()); }
            if !siblings[depth].insert(name.clone()) { return Err("duplicate savefile key".into()); }
            path.push(name);
            siblings.push(HashSet::default());
        } else if entries != 1 {
            return Err("unexpected savefile root".into());
        }
        let node = into.at_mut(&path);
        if p.eat(b'=') {
            let mut buf = vec![p.value(0).ok_or("bad savefile value")?];
            while p.eat(b',') {
                buf.push(p.value(0).ok_or("bad savefile value")?);
            }
            node.clear_buffer();
            node.buf = buf;
        } else {
            if path.is_empty() { return Err("missing root value".into()); }
            node.keep = true;
        }
        p.ws();
        if p.i < bytes.len() {
            if bytes[p.i] != b'\n' { return Err("trailing data on savefile line".into()); }
            p.i += 1;
        }
    }
    Ok(())
}

// Each allocation starts with a little-endian payload capacity and a live byte.
// A growing directory can move without moving its children. Its ID stays fixed.
mod binary {
    use super::*;

    pub(super) struct Cursor<'a> {
        bytes: &'a [u8],
        pos: usize,
    }

    impl<'a> Cursor<'a> {
        pub(super) fn new(bytes: &'a [u8]) -> Self {
            Self { bytes, pos: 0 }
        }

        pub(super) fn take(&mut self, size: usize) -> Result<&'a [u8], String> {
            let end = self.pos.checked_add(size).ok_or("size overflow")?;
            let slice = self
                .bytes
                .get(self.pos..end)
                .ok_or_else(|| format!("truncated at byte {} (need {size})", self.pos))?;
            self.pos = end;
            Ok(slice)
        }

        pub(super) fn byte(&mut self) -> Result<u8, String> {
            Ok(self.take(1)?[0])
        }
        pub(super) fn done(&self) -> bool { self.pos == self.bytes.len() }
        fn short(&mut self) -> Result<u16, String> {
            Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
        }
        pub(super) fn word(&mut self) -> Result<u32, String> {
            Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
        }
        pub(super) fn number(&mut self) -> Result<f32, String> {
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
        let header_size = input.word()?;
        let format = input.byte()?;
        let writer = input.word()?;
        if header_size != 16 || format != 1 || !(295..=516).contains(&writer) {
            return Err(format!("unrecognized savefile header (format={format}, writer={writer})"));
        }
        let required = input.word()?;
        let _minimum_build = input.word()?;
        if required > 516 || required > writer {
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
            node.stock_prefix = node.buf.len();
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
    "maptext_height", "maptext_x", "maptext_y", "transform", "alpha", "color", "plane", "key", "see_invisible", "see_in_dark", "sight",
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
        if self.standby_mode && !matches!(args.first(), None | Some(Value::Null)) {
            if !crate::standby::overlay_active() {
                crate::standby::abort_standby("savefile_open");
            }
            // In RoundEnd standby, load the savefile into an in-memory copy (`disk: None`) so
            // boot reads work cleanly without ever mutating the live round's savefiles on disk.
            let name = self.flat(&args[0]).to_string();
            let norm = name.replace('\\', "/");
            let path = PathBuf::from(&norm);
            crate::standby::opened(&path);
            let mut data = Data::default();
            let read_target = match crate::standby::overlay_read_path(&path) {
                crate::standby::OverlayRead::Deleted => None,
                crate::standby::OverlayRead::Overlay(p) => Some(p),
                crate::standby::OverlayRead::Real => Some(path),
            };
            if let Some(target) = read_target {
                if let Ok((bytes, _)) = generation::read(&target) {
                    if !bytes.is_empty() {
                        let _ = data.load(&bytes);
                    }
                }
            }
            let d = Rc::new(RefCell::new(data));
            let pending_version = Cell::new(d.borrow().binary_version);
            self.ext.sf.handles.insert(
                id,
                Handle {
                    data: d,
                    name,
                    version: Cell::default(),
                    pending_version,
                    cursor: Stream { cd: Vec::new(), pos: 0, fresh: true },
                    callbacks: HashMap::default(),
                },
            );
            return Ok(());
        }
        // Reopening the same path may return the very same Rc.
        if let Some(h) = self.ext.sf.handles.get(&id) {
            if self.ext.sf.graphs.keys().any(|&(_, handle)| handle == id) {
                return h.reject(self.graph_id(id), "savefile closed or reopened during Write or Read");
            }
        }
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
                let key = match resolve_io_key(&path) {
                    Ok(key) => key,
                    Err(e) => return err(format!("open savefile {name}: {e}")),
                };
                let shared = self.ext.sf.files.get(&key).and_then(|w| w.upgrade());
                let data = match shared {
                    Some(d) => d,
                    None => {
                        let mut data = Data { disk: Some(key.clone()), ..Default::default() };
                        let mut queued = self.ext.sf.io.get().and_then(|io| io.latest_write(&key));
                        // A new handle needs the hash of the committed generation.
                        // Never treat a failed guarded write as an on-disk snapshot.
                        if queued.as_ref().is_some_and(|(bytes, _)| snapshot::is_snapshot(bytes)) {
                            self.ext.sf.io_flush_path(&key);
                            if self.ext.sf.io.get().and_then(|io| io.latest_savefile_bytes(&key)).is_some() {
                                return err(format!("uncommitted snapshot for {name}; check previous save failure"));
                            }
                            queued = None;
                        }
                        if let Some((bytes, guard)) = queued {
                            if let Some(SaveGuard::Text(g)) = guard { data.text_guard = Some(g); }
                            if let Err(e) = data.load(&bytes) { return err(format!("invalid savefile {name}: {e}")); }
                        } else {
                            self.ext.sf.io_flush_path(&key);
                            let (bytes, stamp) = match generation::read(&path) {
                                Ok(read) => read,
                                Err(e) => return err(format!("open savefile {name}: {e}")),
                            };
                            let enabled = std::env::var_os("DMRUN_BINARY_SAVEFILE_SIDECARS").as_deref()
                                == Some(std::ffi::OsStr::new("1"));
                            if let Err(e) = snapshot::load_disk(&mut data, &bytes, &key, enabled) {
                                eprintln!("[savefile] invalid savefile {name}: {e}");
                                return err(format!("invalid savefile {name}: {e}"));
                            }
                            if data.binary_version.is_none() {
                                data.text_guard = Some(generation::Guard::opened(&bytes, stamp));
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
        self.ext.sf.handles.insert(id, Handle {
            data, name, version: Cell::default(), pending_version,
            cursor: Stream { cd: Vec::new(), pos: 0, fresh: true }, callbacks: HashMap::default(),
        });
        Ok(())
    }

    /// An explicit DM Flush may postpone an in-progress object. A checkpoint,
    /// handoff or final flush must never report that postponement as success.
    pub(crate) fn flush_savefiles_at_exit(&mut self) -> RtResult<()> {
        self.flush_savefiles(true)?;
        if self.ext.sf.graphs.values().any(|g| g.writing.is_some()) || self.ext.sf.deferred_exit.is_some() {
            return err("savefile Write or deferred shutdown still active");
        }
        Ok(())
    }

    /// True while at least one currently open `/savefile` handle points to a
    /// read-only stock binary tree that has received in-memory mutations.
    /// Once all handles to that tree close, its volatile data is already gone.
    pub(crate) fn has_live_volatile_binary_savefiles(&self) -> bool {
        self.ext.sf.handles.values().any(|h| {
            let d = h.data.borrow();
            d.read_only_binary && d.binary_mutation_warned.get()
        })
    }

    pub(crate) fn defer_savefile_exit(&mut self, reboot: bool) -> bool {
        let Some(task) = self.gc_task() else { return false };
        if let Some((owner, _)) = self.ext.sf.deferred_exit { return owner == task; }
        if !self.ext.sf.graphs.iter().any(|(&(owner, _), g)| owner == task && g.writing.is_some()) {
            return false;
        }
        self.ext.sf.deferred_exit.get_or_insert((task, reboot));
        true
    }

    pub(crate) fn finish_savefile_exit(&mut self, task: u64) -> RtResult<()> {
        if self.ext.sf.deferred_exit.is_none_or(|(owner, _)| owner != task) { return Ok(()); }
        let Some((_, reboot)) = self.ext.sf.deferred_exit.take() else { return Ok(()) };
        if reboot {
            if !self.standby_mode {
                self.flush_extension_audit();
                self.flush_savefiles_at_exit()?;
            }
            crate::standby::request_reboot()
        }
        self.flush_extension_audit();
        self.flush_savefiles_at_exit()?;
        self.finalize_recordings()?;
        crate::exit_world(0, None)
    }

    /// Explicit flushes (`force = true`) drain all queued background I/O and
    /// fsync savefiles synchronously. Tick-loop / close flushes (`force = false`)
    /// snapshot modified savefiles in memory and dispatch disk writes to the
    /// background writer thread so the tick thread never blocks on fsync.
    pub fn flush_savefiles(&mut self, force: bool) -> RtResult<()> {
        let now = Instant::now();
        if force && self.ext.sf.graphs.values().any(|g| g.writing.is_some()) {
            for handle in self.ext.sf.handles.values() {
                let mut data = handle.data.borrow_mut();
                if !data.writes.is_empty() { data.object_flush = true; }
            }
        }
        if !force {
            if let Some(io) = self.ext.sf.io.get() {
                io.poll_background_failures(now);
            }
            if self.ext.sf.pending.is_empty() { return Ok(()); }
            self.ext.sf.io_worker();
        }
        let mut first_error = None;
        let pending = std::mem::take(&mut self.ext.sf.pending);
        let mut keep = HashMap::default();
        let io = self.ext.sf.io.get();
        for (path, data) in pending {
            let mut d = data.borrow_mut();
            // A Write() callback can sleep or Flush. Never publish a partial
            // object graph: honour an explicit barrier when its outer write
            // returns. Other files can still flush independently.
            if !d.writes.is_empty() {
                d.object_flush |= force;
                drop(d);
                keep.insert(path, data);
                continue;
            }
            if !force && d.retry_after.is_some_and(|deadline| now < deadline) {
                drop(d);
                keep.insert(path, data);
                continue;
            }
            match d.persist(&path, io, force) {
                Ok(()) => d.retry_after = None,
                Err(message) => {
                    if d.retry_after.is_none() { eprintln!("[savefile] {message}"); }
                    if force { first_error.get_or_insert(message); }
                    d.retry_after = Some(now + Duration::from_secs(1));
                    drop(d);
                    keep.insert(path, data);
                }
            }
        }
        if let Some(io) = io.filter(|_| force) {
            if let Err(message) = io.flush_all_durable() { first_error.get_or_insert(message); }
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
        let cursor = h.stream(self.graph_id(id).0);
        Some(match name {
            "cd" => Value::str(&format!("/{}", cursor.cd.join("/"))),
            "name" => Value::str(&h.name),
            "eof" => {
                let d = h.data.borrow();
                let len = d.root.at(&cursor.cd).map_or(0, |n| n.buf.len());
                Value::bool(cursor.pos >= len)
            }
            "dir" => {
                let d = h.data.borrow();
                let names: Vec<Value> = d.root.at(&cursor.cd).map(|n| n.kids.iter().filter(|(k, _)| !k.starts_with('.')).map(|(k, _)| Value::str(k)).collect()).unwrap_or_default();
                let l = Value::list(names);
                if let Value::List(r) = &l {
                    r.borrow_mut().set_savedir_of(id);
                    r.mark_atom_view();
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
        let owner = self.graph_id(id);
        let Some(h) = self.ext.sf.handles.get_mut(&id) else { return false };
        if matches!(name, "cd" | "eof") { h.touch(); }
        match name {
            "byond_version" => h.version.set((v.as_num().unwrap_or(0.0), h.version.get().1)),
            "byond_build" => h.version.set((h.version.get().0, v.as_num().unwrap_or(0.0))),
            "cd" => {
                // BYOND ignores non-text writes to savefile.cd, keeping the current dir.
                let Value::Text(t) = v else { return true };
                let text = t.flat();
                let cursor = h.stream_mut(owner.0);
                cursor.cd = resolve(&cursor.cd, &text);
                cursor.pos = 0;
                cursor.fresh = true;
            }
            "eof" => {
                let cursor = h.callbacks.get_mut(&owner.0).unwrap_or(&mut h.cursor);
                let n = v.as_num().unwrap_or(0.0);
                // An out-of-range cd has no buffer. Do not materialize it on eof.
                if cursor.cd.len() > MAX_NESTING { return true; }
                let mut d = h.data.borrow_mut();
                if n < 0.0 && self.ext.sf.graphs.get(&owner).is_some_and(|g| g.is_object_type(&cursor.cd)) {
                    d.fail(owner);
                    eprintln!("[savefile] cannot clear an active object type");
                    return true;
                }
                if n < 0.0 && d.conflicts(owner, &cursor.cd) {
                    d.fail(owner);
                    eprintln!("[savefile] refused eof mutation during another Write");
                    return true;
                }
                let node = d.root.at_mut(&cursor.cd);
                if n < 0.0 {
                    cursor.pos = 0;
                    let changed = !node.buf.is_empty();
                    node.clear_buffer();
                    if changed || !d.read_only_binary {
                        h.queue_write(&d, &h.stream(owner.0).cd, &mut self.ext.sf.pending);
                    }
                } else if n > 0.0 {
                    cursor.pos = node.buf.len();
                    cursor.fresh = false;
                } else {
                    cursor.pos = 0;
                }
            }
            _ => return false,
        }
        true
    }

    /// `F.dir += names` and `F.dir.Add(names)`, likewise for `-=`, `|=`, `&=` and
    /// `^=`. Returns whether a directory was made or removed.
    pub fn savefile_dir_edit(&mut self, list: &ListRef, id: ObjId, op: AssignOp, operands: &[Value]) -> RtResult<bool> {
        let names: Vec<Value> = operands.iter().flat_map(|v| match v {
            Value::List(l) => self.list_items_vec(l),
            v => vec![v.clone()],
        }).collect();
        let Some(h) = self.ext.sf.handles.get(&id) else { return Ok(false) };
        h.touch();
        let owner = self.graph_id(id);
        let cd = h.stream(owner.0).cd.clone();
        // BYOND empties the current directory when asked to remove null, a number or "".
        let texts: Vec<_> = names.iter().filter(|n| matches!(n, Value::Text(_)))
            .map(|n| self.flat(n).to_string()).filter(|n| !n.is_empty()).collect();
        let paths = texts.iter().map(|n| resolve(&cd, n));
        let mut d = h.data.borrow_mut();
        let (made, gone): (Vec<_>, Vec<_>) = match op {
            AssignOp::AddAssign | AssignOp::BitOrAssign => (paths.collect(), Vec::new()),
            AssignOp::SubAssign => (Vec::new(), paths.collect()),
            AssignOp::BitAndAssign => {
                let listed = d.root.at(&cd).into_iter().flat_map(|n| &n.kids).filter(|(k, _)| !k.starts_with('.'));
                let dropped = listed.filter(|(k, _)| !texts.contains(k));
                (Vec::new(), dropped.map(|(k, _)| [cd.as_slice(), std::slice::from_ref(k)].concat()).collect())
            }
            AssignOp::BitXorAssign => paths.partition(|p| d.root.at(p).is_none()),
            _ => return err("unsupported list assignment operator"),
        };
        if made.iter().any(|p| p.len() > MAX_NESTING) {
            drop(d);
            return h.reject(owner, "directory depth limit exceeded").map(|()| false);
        }
        if !d.writes.is_empty() && (made.iter().chain(&gone).any(|path| d.conflicts(owner, path))
            || gone.iter().any(|path| self.ext.sf.graphs.get(&owner).is_some_and(|g| g.protects(&d.root, path, true))))
        {
            d.fail(owner);
            return err("savefile directory in use by an active Write");
        }
        let mut changed = false;
        for path in made.iter().filter(|p| !p.is_empty()) {
            let node = d.root.at_mut(path);
            changed |= !node.keep;
            node.keep = true;
        }
        for path in &gone {
            changed |= d.root.remove(path);
            if !cd.is_empty() && cd.starts_with(path) && cd.len() <= MAX_NESTING {
                d.root.at_mut(&cd).keep = true;
            }
        }
        // The operator uses read-only binary mutation warnings to veto a
        // restart. Idempotent directory cleanup must not trigger that veto.
        if !(made.is_empty() && gone.is_empty()) && (changed || !d.read_only_binary) {
            h.queue_write(&d, &cd, &mut self.ext.sf.pending);
        }
        drop(d);
        if let Some(Value::List(now)) = self.savefile_var(id, "dir") {
            self.set_list_len(list, Value::Num(0.0))?;
            list.borrow_mut().items = std::mem::take(&mut now.borrow_mut().items);
        }
        Ok(changed)
    }

    fn graph_id(&self, sf: ObjId) -> GraphId {
        (self.gc_task().unwrap_or(0), sf)
    }

    fn graph(&mut self, sf: ObjId) -> &mut Graph {
        let key = self.graph_id(sf);
        self.ext.sf.graphs.get_mut(&key).expect("active savefile operation")
    }

    fn sf_begin(&mut self, key: GraphId) -> usize {
        let g = self.ext.sf.graphs.entry(key).or_default();
        g.depth += 1;
        g.depth - 1
    }

    fn sf_end(&mut self, key: GraphId) {
        let g = self.ext.sf.graphs.get_mut(&key).unwrap();
        g.depth -= 1;
        if g.depth == 0 {
            let g = self.ext.sf.graphs.remove(&key).unwrap();
            self.release_savefile_roots(g);
        }
    }

    fn release_savefile_roots(&mut self, g: Graph) {
        for id in g.written.into_keys() { self.gc_release_id(id); }
        for value in g.read.into_values() { self.gc_release(&value); }
    }

    fn start_object_write(&mut self, owner: GraphId, path: &[String], replace: bool) {
        let data = &self.ext.sf.handles[&owner.1].data;
        let g = self.ext.sf.graphs.get_mut(&owner).unwrap();
        g.writing.get_or_insert_with(|| data.clone());
        ObjectUndo::begin(&mut data.borrow_mut(), owner, path, replace);
    }

    /// A Rust panic destroys the local WritePlan before the scheduler sees
    /// it. Roll back this task's active directories in reverse order. A
    /// sleeping sibling can own a disjoint subtree in the very same file.
    pub(crate) fn abort_savefile_task(&mut self, task: u64) {
        self.ext.sf.cancel_exit(task);
        let owners: Vec<_> = self.ext.sf.graphs.keys().copied().filter(|k| k.0 == task).collect();
        let mut flush = false;
        for owner in owners {
            if let Some(h) = self.ext.sf.handles.get_mut(&owner.1) {
                h.callbacks.remove(&task);
            }
            let Some(g) = self.ext.sf.graphs.remove(&owner) else { continue };
            if let Some(data) = &g.writing {
                let mut d = data.borrow_mut();
                while let Some(slot) = d.writes.iter().rposition(|w| w.owner == owner) {
                    let w = d.writes.remove(slot);
                    w.undo.restore(&mut d.root, &w.path);
                }
                if d.writes.is_empty() { flush |= std::mem::take(&mut d.object_flush); }
            }
            self.release_savefile_roots(g);
        }
        if flush {
            if let Err(e) = self.flush_savefiles(true) {
                eprintln!("[savefile] post-rollback flush failed: {}", e.msg);
            }
        }
    }

    /// `F << v` (path None) or `F["path"] << v`.
    pub fn savefile_write(&mut self, id: ObjId, path: Option<&str>, v: &Value) -> RtResult<()> {
        let Some(h) = self.ext.sf.handles.get(&id) else { return err("not a savefile") };
        h.touch();
        let owner = self.graph_id(id);
        let cursor = h.stream(owner.0);
        let target = match path {
            Some(p) => resolve(&cursor.cd, p),
            None => cursor.cd.clone(),
        };
        let replace = path.is_some() || cursor.fresh;
        if replace && self.ext.sf.graphs.get(&owner).is_some_and(|g| g.protects(&h.data.borrow().root, &target, false)) {
            return h.reject(owner, "cannot replace an active savefile object reference");
        }
        if h.data.borrow().conflicts(owner, &target) {
            return h.reject(owner, "savefile target in use by another Write");
        }
        if target.len() > MAX_NESTING { return h.reject(owner, "directory depth limit exceeded"); }
        // Write can delete or reopen the handle. Always unwind the original
        // transaction, never a newly installed handle's data or cursor.
        let data = h.data.clone();
        let mut plan = WritePlan { owner, replace, remaining: MAX_VALUES, started: false };
        let depth = self.sf_begin(owner);
        let result = self.to_sval(id, &target, v, depth, &mut plan);
        let applied = self.finish_savefile_write(data, &target, path.is_none(), plan, result);
        self.sf_end(owner);
        applied
    }

    fn finish_savefile_write(
        &mut self, data: Rc<RefCell<Data>>, target: &[String], stream: bool,
        plan: WritePlan, result: RtResult<SVal>,
    ) -> RtResult<()> {
        let owner = plan.owner;
        let id = owner.1;
        let mut d = data.borrow_mut();
        let mut flush = false;
        if plan.started {
            let slot = d.writes.iter().rposition(|w| w.owner == owner).unwrap();
            let record = d.writes.remove(slot);
            if !d.writes.iter().any(|w| w.owner == owner) {
                self.ext.sf.graphs.get_mut(&owner).unwrap().writing = None;
            }
            let failed = record.failed || result.is_err();
            if d.writes.is_empty() {
                flush = std::mem::take(&mut d.object_flush);
            }
            if failed {
                self.ext.sf.cancel_exit(owner.0);
                record.undo.restore(&mut d.root, target);
                d.fail(owner);
                drop(d);
                if flush { self.flush_savefiles(true)?; }
                result?;
                return err("savefile object Write failed; previous buffer retained");
            }
        } else if result.is_err() {
            d.fail(owner);
        } else if plan.replace {
            let node = d.root.at_mut(target);
            node.clear_buffer();
            node.kids.retain(|(k, _)| !k.starts_with('.'));
        }
        let value = result?;
        let Some(h) = self.ext.sf.handles.get_mut(&id).filter(|h| Rc::ptr_eq(&h.data, &data)) else {
            return err("savefile closed or reopened during Write");
        };
        let node = d.root.at_mut(target);
        node.buf.push(value);
        if stream {
            let cursor = h.stream_mut(owner.0);
            cursor.fresh = false;
            cursor.pos = node.buf.len();
        }
        h.queue_write(&d, target, &mut self.ext.sf.pending);
        drop(d);
        if flush { self.flush_savefiles(true)?; }
        Ok(())
    }

    fn to_sval(&mut self, sf: ObjId, at: &[String], v: &Value, depth: usize, plan: &mut WritePlan) -> RtResult<SVal> {
        if depth > MAX_NESTING { return err("savefile value nesting limit exceeded"); }
        if let Value::Icon(id) = v {
            let file = self.icon_resource(*id);
            return self.to_sval(sf, at, &file, depth, plan);
        }
        if plan.remaining == 0 { return err("savefile value count limit exceeded"); }
        plan.remaining -= 1;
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
                    let k = self.to_sval(sf, at, k, depth + 1, plan)?;
                    let a = match a {
                        Some(a) => Some(self.to_sval(sf, at, &a, depth + 1, plan)?),
                        None => None,
                    };
                    out.push((k, a));
                }
                if l.borrow().alist { SVal::Alist(out) } else { SVal::List(out) }
            }
            v if self.is_matrix(v) => SVal::Matrix(self.mat_of(v.as_ref().unwrap())),
            v if self.is_vector(v) => {
                // A vector restored from an old object record has no length.
                let (parts, len) = self.vector_parts(v.as_ref().unwrap());
                SVal::Vector(parts, len.clamp(2, 3))
            }
            v if self.is_pixloc(v) => {
                let (x, y, z) = self.pixloc_parts(v.as_ref().unwrap());
                SVal::Pixloc(x, y, z)
            }
            Value::Ref(oid) if self.obj(*oid).is_some() => {
                let oid = *oid;
                if let Some(dir) = self.graph(sf).written.get(&oid) {
                    return Ok(SVal::Obj(relative(at, dir)));
                }
                // The object needs both .N and .N/type. A backreference
                // above does not allocate any directories.
                if at.len() + 2 > MAX_NESTING { return err("directory depth limit exceeded"); }
                if !plan.started {
                    self.start_object_write(plan.owner, at, plan.replace);
                    plan.started = true;
                }
                // A new hidden directory ".N" beside the value.
                let name = {
                    let h = &self.ext.sf.handles[&sf];
                    let d = h.data.borrow();
                    // A stock file or directory edit can leave a gap in
                    // .N. The count alone could replace an unrelated object.
                    let node = d.root.at(at);
                    let mut n = node.map_or(0, |n| n.kids.iter().filter(|(k, _)| k.starts_with('.')).count());
                    loop {
                        let candidate = format!(".{n}");
                        if node.and_then(|v| v.child(&candidate)).is_none() { break candidate; }
                        n += 1;
                    }
                };
                let dir: Vec<String> = at.iter().cloned().chain([name.clone()]).collect();
                self.gc_retain_id(oid);
                self.graph(sf).written.insert(oid, dir.clone());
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
        let task = self.graph_id(sf).0;
        let Some(h) = self.ext.sf.handles.get_mut(&sf) else { return err("savefile closed before callback") };
        let data = h.data.clone();
        let previous = h.callbacks.insert(task, Stream { cd, pos: 0, fresh: true });
        let result = self.outside_try(|vm| vm.call_proc(obj, method, vec![(None, Value::Ref(sf))], Value::Null));
        let Some(h) = self.ext.sf.handles.get_mut(&sf).filter(|h| Rc::ptr_eq(&h.data, &data)) else {
            result?;
            return err(format!("savefile closed or reopened during {method}"));
        };
        if let Some(stream) = previous {
            h.callbacks.insert(task, stream);
        } else {
            h.callbacks.remove(&task);
        }
        result.map(|_| ())
    }

    /// `savefile[key]` as a value: a number gives the name of that entry in the current directory.
    pub(crate) fn savefile_entry(&mut self, id: ObjId, key: &Value) -> RtResult<Value> {
        if let Some(path) = savefile_key(key) {
            return self.savefile_read(id, Some(&path));
        }
        let Value::Num(n) = key else { return err("bad index") };
        let Some(h) = self.ext.sf.handles.get(&id) else { return Ok(Value::Null) };
        h.touch();
        let Some(idx) = (*n as usize).checked_sub(1) else { return Ok(Value::Null) };
        let cursor = h.stream(self.graph_id(id).0);
        let data = h.data.borrow();
        let Some(node) = data.root.at(&cursor.cd) else { return Ok(Value::Null) };
        if idx >= node.kids.len() {
            return Ok(Value::Null);
        }
        Ok(node
            .kids
            .iter()
            .filter(|(k, _)| !k.starts_with('.'))
            .nth(idx)
            .map(|(k, _)| Value::str(k))
            .unwrap_or(Value::Null))
    }

    pub(crate) fn set_savefile_entry(&mut self, id: ObjId, key: &Value, v: &Value) -> RtResult<()> {
        match savefile_key(key) {
            Some(path) => self.savefile_write(id, Some(&path), v),
            None if matches!(key, Value::Num(_)) => err("index out of bounds"),
            None => err("bad index"),
        }
    }

    /// `F >> v` (path None: the next value in the current buffer) or `F["path"] >> v`.
    pub fn savefile_read(&mut self, id: ObjId, path: Option<&str>) -> RtResult<Value> {
        let owner = self.graph_id(id);
        let Some(h) = self.ext.sf.handles.get_mut(&id) else { return err("not a savefile") };
        h.touch();
        let cursor = h.stream_mut(owner.0);
        let (target, index) = match path {
            Some(p) => (resolve(&cursor.cd, p), 0),
            None => {
                cursor.pos += 1;
                cursor.fresh = false;
                (cursor.cd.clone(), cursor.pos - 1)
            }
        };
        if target.len() > MAX_NESTING { return err("directory depth limit exceeded"); }
        let sval = {
            let mut d = h.data.borrow_mut();
            if d.conflicts(owner, &target) {
                d.fail(owner);
                return err("savefile target in use by another Write");
            }
            // Reading a missing directory creates it (it is not saved while empty).
            d.root.at_mut(&target).buf.get(index).cloned()
        };
        let Some(sval) = sval else { return Ok(Value::Null) };
        let depth = self.sf_begin(owner);
        let r = self.from_sval(id, &target, &sval, depth);
        self.sf_end(owner);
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
                        .map(|ty| self.declared_proc_ref((!owner.is_empty()).then_some(ty), name))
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
                if let Some(v) = self.graph(sf).read.get(&(dir.clone(), None)) {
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
                let obj = self.outside_try(|vm| vm.new_value(t, crate::interp::CallArgs::Pos(&[]), Value::Null, None))?;
                self.gc_retain(&obj);
                self.graph(sf).read.insert((dir.clone(), None), obj.clone());
                self.object_io(sf, dir, obj.clone(), "Read")?;
                obj
            }
        })
    }

    fn read_inline(&mut self, sf: ObjId, dir: &[String], offset: u32, value: &SVal, depth: usize) -> RtResult<Value> {
        let key = (dir.to_vec(), Some(offset));
        if let Some(v) = self.graph(sf).read.get(&key) { return Ok(v.clone()); }
        if matches!(value, SVal::List(_) | SVal::Alist(_)) {
            return self.read_list(sf, dir, value, Some(offset), depth);
        }
        self.graph(sf).read.insert(key.clone(), Value::Null);
        let result = self.from_sval(sf, dir, value, depth)?;
        self.gc_retain(&result);
        self.graph(sf).read.insert(key, result.clone());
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
            self.graph(sf).read.insert((at.to_vec(), Some(offset)), list.clone());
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
            // BYOND saves an identity matrix held in a var as null.
            let v = if self.is_matrix(&v) && self.mat_of(v.as_ref().unwrap()) == crate::natives::matrix::IDENTITY {
                Value::Null
            } else {
                v
            };
            let initial = self.initial_var(obj, &name);
            let changed = match (&v, &initial) {
                (Value::List(l), _) => self.list_len(l) > 0 || !matches!(initial, Value::Null),
                _ if self.is_matrix(&v) || self.is_matrix(&initial) => !self.equiv(&v, &initial),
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
            d.root.at(&h.stream(self.graph_id(sf).0).cd).map(|n| n.kids.iter().filter(|(_, k)| !k.buf.is_empty()).map(|(k, _)| k.clone()).collect()).unwrap_or_default()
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
            // icon geometry, but BYOND rebuilds the rest.
            if snapshot && matches!(*b, "alpha" | "transform" | "overlays" | "underlays") {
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
        let ty = o.ty;
        let kind = o.kind;
        let sym = self.intern(name);
        let Some(val) = self.type_var_default_opt(ty, sym).ok().flatten() else {
            return Value::Null;
        };
        if kind.is_atom() || self.has_type_flag(ty, crate::interp::tflags::IMAGE) {
            if sym == crate::interp::sym::DIR {
                return crate::interp::compile_time_dir(&val);
            }
            if sym == crate::interp::sym::TRANSFORM {
                return self.stored_transform(val).unwrap_or(Value::Null);
            }
        }
        val
    }

    // Topic and client resources are reopened through Data::load, not
    // ImportText. Use the private key grammar and never include raw source
    // blocks (a binary file may still contain deleted records).
    pub(crate) fn savefile_resource_bytes(&self, id: ObjId) -> RtResult<Vec<u8>> {
        let Some(h) = self.ext.sf.handles.get(&id) else { return err("not a savefile") };
        h.touch();
        let data = h.data.borrow();
        if !data.writes.is_empty() { return err("savefile Write still active"); }
        let bytes = match data.text_bytes() {
            Ok(bytes) => bytes,
            Err(e) => return err(e),
        };
        if data.binary_version.is_some() {
            let mut copy = Data::default();
            if copy.load(&bytes).is_err() || write_text(&copy.root, TextFormat::ByondFile) != write_text(&data.root, TextFormat::ByondFile) {
                return err("binary savefile cannot be represented as a text resource");
            }
        }
        Ok(bytes)
    }

    /// ExportText(path = cd, file)
    pub fn savefile_export(&mut self, id: ObjId, args: &[Value]) -> RtResult<Value> {
        let Some(h) = self.ext.sf.handles.get(&id) else { return Ok(Value::Null) };
        h.touch();
        let owner = self.graph_id(id);
        let cursor = h.stream(owner.0);
        let path = match args.first() {
            Some(v @ Value::Text(_)) => resolve(&cursor.cd, &self.flat(v)),
            _ => cursor.cd.clone(),
        };
        let text = {
            let d = h.data.borrow();
            if d.conflicts(owner, &path) { return err("savefile export overlaps another Write"); }
            let file = matches!(args.get(1), Some(Value::Resource(_) | Value::Text(_)));
            let format = if file { TextFormat::ByondFile } else { TextFormat::ByondString };
            d.root.at(&path).map(|n| write_text(n, format)).unwrap_or_else(|| vec![b'\n'])
        };
        match args.get(1) {
            Some(f @ (Value::Resource(_) | Value::Text(_))) => {
                let file = self.flat(f).to_string().replace('\\', "/");
                self.ext.sf.io_before_overwrite(Path::new(&file));
                if let Err(e) = std::fs::write(&file, &text) {
                    return err(format!("export savefile to {file}: {e}"));
                }
                self.ext.sf.io_overwrite_completed(Path::new(&file), false);
                Ok(Value::Num(1.0))
            }
            _ => Ok(Value::str(&dm_text(&text))),
        }
    }

    /// ImportText(path = cd, source): text, or a file() to read.
    pub fn savefile_import(&mut self, id: ObjId, args: &[Value]) -> RtResult<Value> {
        let Some(h) = self.ext.sf.handles.get(&id) else { return Ok(Value::Null) };
        h.touch();
        let owner = self.graph_id(id);
        let cursor = h.stream(owner.0);
        let (path, source) = match args {
            [p, s, ..] => (resolve(&cursor.cd, &self.flat(p)), s.clone()),
            [s] => (cursor.cd.clone(), s.clone()),
            [] => return Ok(Value::Null),
        };
        let text = match &source {
            Value::Resource(r) => match self.read_resource_limited(r, MAX_SAVE_BYTES) {
                Ok(text) => text,
                Err(_) => return Ok(Value::Num(0.0)),
            },
            v => self.flat(v).as_bytes().to_vec(),
        };
        let mut d = h.data.borrow_mut();
        if d.conflicts(owner, &path) {
            d.fail(owner);
            return err("savefile import overlaps another Write");
        }
        let mut imported = d.root.at(&path).cloned().unwrap_or_default();
        if let Err(e) = read_text_at(&text, &mut imported, TextFormat::ByondFile, path.len()) {
            d.fail(owner);
            return err(e);
        }
        // ImportText merges fields without deleting children. Only refuse
        // changes to a type record currently used by an object reference.
        if self.ext.sf.graphs.get(&owner).is_some_and(|g| {
            g.is_object_type(&path) || g.written.values().any(|dir| {
                let Some(rel) = dir.strip_prefix(path.as_slice()) else { return false };
                imported.at(rel).and_then(|n| n.child("type")).map(|n| &n.buf)
                    != d.root.at(dir).and_then(|n| n.child("type")).map(|n| &n.buf)
            })
        }) {
            d.fail(owner);
            return err("cannot import over an active savefile object type");
        }
        *d.root.at_mut(&path) = imported;
        h.queue_write(&d, &path, &mut self.ext.sf.pending);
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
    fn dir_edits_resolve_paths_and_refresh_the_list() {
        let tmp = tempfile::tempdir().unwrap();
        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            tmp.path().into(),
            Default::default(),
        );
        let handle = ObjId(100);
        vm.savefile_open(handle, &[]).unwrap();
        vm.savefile_write(handle, Some("a/x"), &Value::Num(1.)).unwrap();
        vm.savefile_write(handle, Some("b"), &Value::Num(2.)).unwrap();
        let Some(Value::List(dir)) = vm.savefile_var(handle, "dir") else { panic!("no dir list") };
        let mut edit = |op, value: Value| {
            let changed = vm.savefile_dir_edit(&dir, handle, op, &[value]).unwrap();
            let names: Vec<_> = dir.borrow().items.iter().map(|v| vm.flat(v).to_string()).collect();
            (changed, names.join(","))
        };
        assert_eq!(edit(AssignOp::AddAssign, Value::str("p/q")), (true, "a,b,p".into()));
        assert_eq!(edit(AssignOp::AddAssign, Value::Num(5.)), (false, "a,b,p".into()));
        assert_eq!(edit(AssignOp::SubAssign, Value::str("a/x")), (true, "a,b,p".into()));
        assert_eq!(edit(AssignOp::SubAssign, Value::list(vec![Value::str("zz")])), (false, "a,b,p".into()));
        assert_eq!(edit(AssignOp::BitAndAssign, Value::list(vec![Value::str("a"), Value::str("b")])), (true, "a,b".into()));
        assert_eq!(edit(AssignOp::BitXorAssign, Value::str("a")), (true, "b".into()));
        for value in [Value::Null, Value::Num(7.), Value::str("")] {
            assert_eq!(edit(AssignOp::SubAssign, value.clone()), (false, "b".into()));
            assert_eq!(edit(AssignOp::BitXorAssign, value), (false, "b".into()));
        }
        let deep = Value::str(&"d/".repeat(MAX_NESTING + 1));
        assert!(vm.savefile_dir_edit(&dir, handle, AssignOp::AddAssign, &[deep]).is_err());
        vm.savefile_write(handle, Some("a"), &Value::Num(3.)).unwrap();
    }

    #[test]
    fn panic_unwinds_only_dropped_tasks_savefile_graphs() {
        let tmp = tempfile::tempdir().unwrap();
        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            tmp.path().into(),
            Default::default(),
        );
        let path = tmp.path().join("panic.sav");
        let a = ObjId(100);
        let b = ObjId(101);
        for handle in [a, b] {
            vm.savefile_open(handle, &[Value::str(path.to_str().unwrap())]).unwrap();
        }
        vm.savefile_write(a, Some("a"), &Value::Num(71.)).unwrap();
        vm.savefile_write(b, Some("b"), &Value::Num(72.)).unwrap();
        vm.savefile_write(b, Some("b/visible"), &Value::Num(73.)).unwrap();
        let stage = Rc::new(Cell::new(0));
        let observed = stage.clone();
        // Exercise the real scheduler catch boundary. Build the hidden stream
        // with the same helpers as Write, without adding a product panic hook.
        let _ = vm.run_task(move |vm| {
            let parent = vm.graph_id(a);
            vm.sf_begin(parent);
            vm.start_object_write(parent, &["a".into()], true);
            let stream = Stream { cd: vec!["a".into(), ".0".into()], pos: 0, fresh: true };
            vm.ext.sf.handles.get_mut(&a).unwrap().callbacks.insert(parent.0, stream);
            vm.savefile_write(a, Some("partial"), &Value::Num(81.))?;
            let child_stage = observed.clone();
            let _ = vm.run_task(move |vm| {
                let child = vm.graph_id(b);
                vm.sf_begin(child);
                vm.start_object_write(child, &["b".into()], true);
                let stream = Stream { cd: vec!["b".into(), ".0".into()], pos: 0, fresh: true };
                vm.ext.sf.handles.get_mut(&b).unwrap().callbacks.insert(child.0, stream);
                vm.savefile_write(b, Some("partial"), &Value::Num(82.))?;
                vm.sf_begin(child);
                vm.start_object_write(child, &["b".into(), ".0".into(), "nested".into()], true);
                vm.savefile_write(b, Some("nested/.0/partial"), &Value::Num(83.))?;
                vm.graph(b).read.insert((vec![], None), Value::Num(1.));
                let world = vm.world;
                vm.gc_retain_id(world);
                vm.graph(b).written.insert(world, vec![]);
                assert!(vm.defer_savefile_exit(true));
                vm.flush_savefiles(true)?;
                vm.savefile_closed(b);
                child_stage.set(1);
                panic!("simulated nested Write panic after closing handle");
            });
            assert_eq!(observed.get(), 1);
            assert_eq!(vm.ext.sf.graphs.len(), 1);
            assert!(vm.ext.sf.graphs.contains_key(&parent));
            assert!(vm.ext.sf.deferred_exit.is_none());
            assert!(vm.ext.sf.read_values().next().is_none());
            assert!(vm.ext.sf.written_ids().next().is_none());
            assert!(vm.flush_savefiles_at_exit().is_err());
            vm.savefile_write(a, Some("still_private"), &Value::Num(84.))?;
            observed.set(2);
            panic!("simulated outer Write panic");
        });
        assert_eq!(stage.get(), 2);
        assert!(!vm.ext.sf.busy());
        let h = &vm.ext.sf.handles[&a];
        assert!(h.callbacks.is_empty());
        assert!(h.data.borrow().writes.is_empty());
        assert!(!h.data.borrow().object_flush);
        // The deferred barrier ran only after both partial graphs rolled back.
        let restored = std::fs::read_to_string(&path).unwrap();
        assert!(restored.contains("a = 71") && restored.contains("b = 72"));
        assert!(restored.contains("visible = 73"));
        assert!(!restored.contains("partial") && !restored.contains("still_private"));
        vm.savefile_write(a, Some("after"), &Value::Num(99.)).unwrap();
        vm.flush_savefiles_at_exit().unwrap();
        assert!(std::fs::read_to_string(path).unwrap().contains("after = 99"));
    }


    #[test]
    fn math_values_round_trip_through_save_text() {
        let text = "m = matrix(1.5,2,-3,4,5,16)\nl = list(vector(1,2) = vector(1,2,3))\np = pixloc(33.5,64,2)\n";
        for format in [TextFormat::ByondString, TextFormat::ByondFile, TextFormat::Legacy] {
            let mut root = Node::default();
            read_text(text.replace("16", "0x10").as_bytes(), &mut root, format).unwrap();
            assert_eq!(root.child("m").unwrap().buf, [SVal::Matrix([1.5, 2., -3., 4., 5., 16.])]);
            assert_eq!(root.child("l").unwrap().buf,
                [SVal::List(vec![(SVal::Vector([1., 2., 0.], 2), Some(SVal::Vector([1., 2., 3.], 3)))])]);
            assert_eq!(root.child("p").unwrap().buf, [SVal::Pixloc(33.5, 64., 2)]);
            let written = String::from_utf8(write_text(&root, format)).unwrap();
            assert!(text.lines().all(|line| written.contains(line)), "{written}");
        }
        // Only the exported text is rounded, the file on disk is exact.
        let mut root = Node::default();
        root.child_mut("m").buf = vec![SVal::Matrix([0.1, 1e10, 1.0 / 3.0, 1234567., -1e-20, 0.])];
        assert_eq!(write_text(&root, TextFormat::ByondFile), b"\nm = matrix(0.1,1e+10,0.333333,1234567,-1e-20,0)\n");
        let mut back = Node::default();
        read_text(&write_text(&root, TextFormat::Legacy), &mut back, TextFormat::Legacy).unwrap();
        assert_eq!(back.child("m").unwrap().buf, root.child("m").unwrap().buf);
        for bad in ["matrix()", "matrix(1,2,3)", "matrix(1,2,3,4,5,6,7)", "matrix(1,,3,4,5,6)", "vector(1)",
            "vector(1,2,3,4)", "vector(null,2)", "pixloc(1,2)"] {
            let line = format!("x = {bad}\n");
            assert!(read_text(line.as_bytes(), &mut Node::default(), TextFormat::ByondString).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_vector_without_length_is_saved_readable() {
        let tmp = tempfile::tempdir().unwrap();
        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            tmp.path().into(),
            Default::default(),
        );
        let handle = ObjId(100);
        vm.savefile_open(handle, &[]).unwrap();
        let ty = vm.find_type("/vector").unwrap();
        let bare = Value::Ref(vm.instantiate(ty).unwrap());
        vm.savefile_write(handle, Some("v"), &bare).unwrap();
        let data = vm.ext.sf.handles[&handle].data.clone();
        assert_eq!(data.borrow().root.child("v").unwrap().buf, [SVal::Vector([0.; 3], 2)]);
    }

    #[test]
    fn savefile_resource_reopens_mixed_unicode_keys() {
        let tmp = tempfile::tempdir().unwrap();
        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            tmp.path().into(),
            Default::default(),
        );
        let handle = ObjId(100);
        vm.savefile_open(handle, &[]).unwrap();
        let key = "舰桥 α/值=7, \\🛰️ (e\u{301})";
        vm.savefile_write(handle, Some(key), &Value::Num(41.)).unwrap();
        let payload = vm.topic_export_file(&Value::Ref(handle)).unwrap().unwrap();
        let mut copied = Data::default();
        copied.load(&payload.bytes).unwrap();
        assert_eq!(copied.root.at(&resolve(&[], key)).unwrap().buf, [SVal::Num(41.)]);
        assert_eq!(copied.text_bytes().unwrap(), payload.bytes);
    }

    #[test]
    fn text_persistence_respects_reopen_limits_before_replacement() {
        let mut data = Data::default();
        let path = vec!["branch".to_string(); MAX_NESTING];
        let nested = SVal::List(vec![(SVal::Num(3.), Some(SVal::Null))]);
        data.root.at_mut(&path).buf.push(nested);
        assert!(disk_format(&data.root, MAX_NESTING, 3).is_ok());
        assert!(disk_format(&data.root, MAX_NESTING - 1, 3).is_err());
        assert!(disk_format(&data.root, MAX_NESTING, 2).is_err());
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("edge.sav");
        data.persist(&file, None, true).unwrap();
        let good = std::fs::read(&file).unwrap();
        Data::default().load(&good).unwrap();
        data.root.at_mut(&path).child_mut("too_deep").keep = true;
        assert!(data.persist(&file, None, true).unwrap_err().contains("depth"));
        assert_eq!(std::fs::read(&file).unwrap(), good);
    }

    #[test]
    fn text_keys_round_trip_legacy_disk_and_both_export_text_variants() {
        let mut data = Data::default();
        let old = format!("{MARKER}. = 1\r\nplayer name\r\n\t中文 (A,B) = \"test\"\r\npath\\folder = 3\r\nid=5 = 4\r\n");
        data.load(old.as_bytes()).unwrap();
        assert_eq!(data.root.buf, [SVal::Num(1.)]);
        assert_eq!(data.root.child("player name").unwrap().child("中文 (A,B)").unwrap().buf,
            [SVal::Text("test".into())]);
        assert_eq!(data.root.child("path\\folder").unwrap().buf, [SVal::Num(3.)]);
        assert_eq!(data.root.child("id=5").unwrap().buf, [SVal::Num(4.)]);
        let mut stored = MARKER.as_bytes().to_vec();
        stored.extend_from_slice(&export_bytes(&data.root, true));
        assert!(stored[MARKER.len()..].starts_with(QUOTED_KEYS));
        let mut restored = Data::default();
        restored.load(&stored).unwrap();
        for format in [TextFormat::ByondFile, TextFormat::ByondString] {
            let bytes = write_text(&data.root, format);
            if format == TextFormat::ByondString {
                assert!(std::str::from_utf8(&bytes).unwrap().contains("中文"));
            }
            let mut imported = Node::default();
            read_text(&bytes, &mut imported, format).unwrap();
            assert_eq!(export_bytes(&imported, true), export_bytes(&restored.root, true));
        }
    }

    #[test]
    fn text_rejects_ambiguous_rows_without_changing_their_meaning() {
        for bad in [
            "a = 1\n\t\tskipped = 2", "\tbogus = 1", "a = 1 next = 2",
            "a = 1\na = 2", "a\n\tb = 1\n\tb = 2", "a = 1\n. = 2",
            ". = 1\n\toops = 2", "a = object(\".0\"", "a = list 1)",
            "a = \"lost\" garbage", "a = 1 = 2",
        ] {
            for mode in [TextFormat::Legacy, TextFormat::ByondFile] {
                assert!(read_text(bad.as_bytes(), &mut Node::default(), mode).is_err(), "{bad:?}");
            }
        }
        for bad in [&b"a\\\xff = 2"[..], b"a = \"\xff\"", b"a = /\xff", b"a\\"] {
            assert!(read_text(bad, &mut Node::default(), TextFormat::ByondFile).is_err());
        }
        for bad in ["a = 1", "\"a\" = 1\n\"\\u0061\" = 2", "\"a = 1", "\"a\" = 1\n\t\t\"b\" = 2"] {
            assert!(read_text(bad.as_bytes(), &mut Node::default(), TextFormat::Quoted).is_err());
        }
    }

    #[test]
    fn text_filedata_verifies_stock_crc_and_keeps_legacy_raw_names() {
        let at = EXPECTED.windows(9).position(|w| w == b"filedata(").unwrap();
        let mut p = Parser { s: EXPECTED, i: at, remaining: 1 };
        let Some(SVal::File { data, .. }) = p.value(0) else { panic!("stock filedata rejected") };
        assert_eq!(data.len(), 334);
        assert_eq!(crate::byond_auth::byond_crc32(&data), 0x735d5c40);
        let raw = filedata("name=a%20+b;length=0", "".into()).unwrap();
        assert!(matches!(raw, SVal::File { name, data, .. } if name == "a%20+b" && data.is_empty()));
        let empty = filedata("name=a%20+b;length=0;crc32=0xffffffff;encoding=base64", "\n".into()).unwrap();
        assert!(matches!(empty, SVal::File { name, data, .. } if name == "a  b" && data.is_empty()));
        for header in [
            "crc32=0x00000000", "crc32=0xgggggggg", "crc32=", "crc32=0xffffffff;crc32=0xffffffff",
            "name=%ff;crc32=0xffffffff", "length=1;length=0", "length=0;encoding=bad",
        ] {
            assert!(filedata(header, "".into()).is_none(), "{header}");
        }
        assert!(filedata("length=1", "eA=!=".into()).is_none());
    }

    #[test]
    fn savefile_text_limits_nesting_and_rejects_truncated_filedata() {
        let import = |s: &str, node: &mut Node| read_text(s.as_bytes(), node, TextFormat::ByondString);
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
    fn savefile_binary_accepts_legacy_byond_513_to_515_headers() {
        for writer in [513u32, 514, 515] {
            let mut legacy = STOCK.to_vec();
            legacy[5..9].copy_from_slice(&writer.to_le_bytes());
            legacy[9..13].copy_from_slice(&295u32.to_le_bytes());
            let (root, _) = binary::decode(&legacy).expect("legacy BYOND 513-515 savefile should decode");
            assert_eq!(root.buf, [SVal::Text("root".into()), SVal::Num(23.)]);
            assert_eq!(
                root.child("moved").unwrap().buf,
                [SVal::Text("the replacement outgrows the original allocation".into())]
            );
        }
        // Reject out-of-range writer versions or required > writer.
        for (writer, required) in [(294u32, 294u32), (517, 295), (515, 516)] {
            let mut bad = STOCK.to_vec();
            bad[5..9].copy_from_slice(&writer.to_le_bytes());
            bad[9..13].copy_from_slice(&required.to_le_bytes());
            assert!(binary::decode(&bad).is_err(), "accepted writer={writer} required={required}");
        }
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

    // Keep the worker paused so tests can exercise a specific queue interleaving.
    fn paused_io() -> AsyncIo {
        AsyncIo {
            shared: Arc::new((Mutex::new(IoState::default()), Condvar::new())),
            worker: Some(std::thread::spawn(|| {})),
        }
    }

    #[test]
    fn failed_snapshot_cannot_retry_behind_newer_in_flight_save() {
        let io = paused_io();
        let key = PathBuf::from("player.sav");
        let now = Instant::now();
        let (lock, _) = &*io.shared;
        lock.lock().unwrap().failed_saves.insert(key.clone(), FailedSave {
            guard: None, seq: 0, bytes: Arc::from(&b"old"[..]), error: "blocked".into(),
            logged: true, retry_after: now,
        });
        io.enqueue_save(key.clone(), Arc::from(&b"new"[..]), false, None).unwrap();
        {
            let mut st = lock.lock().unwrap();
            let path = st.save_order.pop_front().unwrap();
            let save = st.save_pending.remove(&path).unwrap();
            st.save_in_flight.insert(path, (save.seq, save.bytes, save.guard));
        }
        io.poll_background_failures(now);
        assert_eq!(&*io.latest_savefile_bytes(&key).unwrap(), b"new");
        let st = lock.lock().unwrap();
        assert!(st.failed_saves.is_empty() && st.save_pending.is_empty());
    }

    #[test]
    fn forced_flush_retains_failed_sync_without_recreating_the_missing_file() {
        let tmp = tempfile::tempdir().unwrap();
        let save = tmp.path().join("player.sav");
        let aside = tmp.path().join("aside");
        std::fs::write(&save, b"original").unwrap();
        let io = paused_io();
        io.overwrite_completed(save.clone(), true);
        std::fs::rename(&save, &aside).unwrap();
        assert!(io.flush_all_durable().is_err());
        assert!(io.flush_all_durable().is_err(), "the failed sync was forgotten");
        assert!(!save.exists());
        std::fs::rename(&aside, &save).unwrap();
        io.flush_all_durable().unwrap();
        assert_eq!(std::fs::read(&save).unwrap(), b"original");
        assert!(io.shared.0.lock().unwrap().undurable_saves.is_empty());
    }

    #[test]
    fn partial_tree_delete_forgets_only_syncs_for_files_it_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let tree = canonical_io_key(tmp.path());
        let deleted = tree.join("deleted.sav");
        let kept = tree.join("kept.sav");
        let missing = tree.join("missing.sav");
        let io = paused_io();
        for path in [&deleted, &kept, &missing] {
            std::fs::write(path, b"original").unwrap();
            io.overwrite_completed(path.clone(), true);
        }
        std::fs::remove_file(&missing).unwrap();
        let result = io.delete(&tree, |p| p.starts_with(&tree), || {
            std::fs::remove_file(&deleted)?;
            Err(std::io::ErrorKind::ResourceBusy.into())
        });
        assert!(result.is_err());
        let pending: Vec<_> = io.shared.0.lock().unwrap().undurable_saves.keys().cloned().collect();
        assert!(!pending.contains(&deleted));
        assert!(pending.contains(&kept));
        assert!(pending.contains(&missing));
        assert!(io.flush_all_durable().unwrap_err().contains("missing.sav"));
        std::fs::write(&missing, b"original").unwrap();
        io.flush_all_durable().unwrap();
        assert!(!deleted.exists());
    }

    #[cfg(unix)]
    #[test]
    fn fdel_inside_read_only_parent_allows_exit_but_external_removal_blocks_reboot() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path().join("game");
        let tree = parent.join("scratch");
        std::fs::create_dir_all(&tree).unwrap();
        let path = tree.join("slot.sav");
        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            tmp.path().into(),
            Default::default(),
        );
        let id = ObjId(301);
        let arg = Value::str(path.to_str().unwrap());
        let dir = Value::str(&format!("{}/", tree.display()));
        for n in 1..=3 {
            vm.savefile_open(id, std::slice::from_ref(&arg)).unwrap();
            vm.savefile_write(id, Some("n"), &Value::Num(n as f32)).unwrap();
            vm.savefile_closed(id);
            vm.ext.sf.io_flush_path(&path);
            let written = std::fs::read(&path).unwrap();
            match n {
                1 => assert!(vm.ext_io("fdel", std::slice::from_ref(&arg)).unwrap().unwrap().truthy()),
                2 => {
                    // Like a mounted directory, its contents are writable but rmdir fails.
                    let permissions = std::fs::metadata(&parent).unwrap().permissions();
                    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o555)).unwrap();
                    let removed = vm.ext_io("fdel", std::slice::from_ref(&dir)).unwrap().unwrap().truthy();
                    std::fs::set_permissions(&parent, permissions).unwrap();
                    // Privileged test runners can remove the directory too.
                    assert_eq!(removed, !tree.exists());
                }
                _ => {
                    std::fs::remove_file(&path).unwrap();
                    assert!(vm.prepare_reboot().unwrap_err().msg.contains("slot.sav"));
                    assert!(!vm.ext_io("fdel", std::slice::from_ref(&arg)).unwrap().unwrap().truthy());
                    assert!(vm.flush_savefiles_at_exit().is_err());
                    assert!(!path.exists());
                    std::fs::write(&path, written).unwrap();
                }
            }
            vm.flush_savefiles_at_exit().unwrap();
            assert_eq!(path.exists(), n == 3);
        }
    }

    #[test]
    fn failed_delete_keeps_queued_writes_and_empty_path_cancels_nothing() {
        let mut sf = Savefiles::default();
        let key = canonical_io_key(Path::new("player.sav"));
        sf.pending.insert(key.clone(), Rc::default());
        assert!(!sf.io_delete(Path::new("")));
        assert!(sf.pending.contains_key(&key));

        let io = paused_io();
        let log = PathBuf::from("log.txt");
        io.enqueue_save(key.clone(), Arc::from(&b"new"[..]), false, None).unwrap();
        let (lock, _) = &*io.shared;
        {
            let mut st = lock.lock().unwrap();
            st.append_pending.insert(log.clone(), b"log".to_vec());
            st.append_order.push_back(log.clone());
        }
        let result = io.delete(&key, |_| true, || Err(std::io::ErrorKind::PermissionDenied.into()));
        assert!(result.is_err());
        let st = lock.lock().unwrap();
        assert_eq!(st.save_order.front(), Some(&key));
        assert_eq!(&*st.save_pending[&key].bytes, b"new");
        assert_eq!(st.append_order.front(), Some(&log));
        assert_eq!(st.append_pending[&log], b"log");
    }

    #[cfg(unix)]
    #[test]
    fn new_save_after_symlink_parent_does_not_share_an_unrelated_binary_pair() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("pool/characters")).unwrap();
        std::os::unix::fs::symlink("pool/characters", root.join("link")).unwrap();
        let other = root.join("player.sav");
        let side = root.join("player.sav.dmrun-sidecar");
        std::fs::write(&other, STOCK).unwrap();
        let mut data = Data { disk: Some(other.clone()), ..Data::default() };
        snapshot::load_disk(&mut data, STOCK, &other, true).unwrap();
        data.root.child_mut("other_progress").buf.push(SVal::Num(73.));
        data.persist(&other, None, true).unwrap();
        let previous = std::fs::read(&side).unwrap();
        let alias = root.join("link/../player.sav");
        let actual = root.join("pool/player.sav");
        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            root.into(),
            Default::default(),
        );
        let arg = |path: &Path| Value::str(path.to_str().unwrap());
        let (first, second, third) = (ObjId(301), ObjId(302), ObjId(303));
        vm.savefile_open(first, &[arg(&other)]).unwrap();
        vm.savefile_open(second, &[arg(&alias)]).unwrap();
        assert!(matches!(vm.savefile_read(second, Some("other_progress")).unwrap(), Value::Null));
        vm.savefile_write(second, Some("score"), &Value::Num(41.)).unwrap();
        assert!(matches!(vm.savefile_read(first, Some("score")).unwrap(), Value::Null));
        vm.savefile_open(third, &[arg(&actual)]).unwrap();
        assert_eq!(vm.savefile_read(third, Some("score")).unwrap().as_num(), Some(41.));
        vm.flush_savefiles(true).unwrap();
        vm.savefile_closed(second);
        vm.savefile_closed(third);
        assert_eq!(std::fs::read(&alias).unwrap(), std::fs::read(&actual).unwrap());
        vm.savefile_open(second, &[arg(&alias)]).unwrap();
        assert_eq!(vm.savefile_read(second, Some("score")).unwrap().as_num(), Some(41.));
        assert_eq!(std::fs::read(other).unwrap(), STOCK);
        assert_eq!(std::fs::read(side).unwrap(), previous);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_parent_delete_cancels_only_the_resolved_pending_tree() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("pool/characters")).unwrap();
        std::os::unix::fs::symlink("pool/characters", root.join("link")).unwrap();
        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            root.into(),
            Default::default(),
        );
        for (id, rel) in [(ObjId(311), "slots/a.sav"), (ObjId(312), "pool/slots/a.sav")] {
            vm.savefile_open(id, &[Value::str(root.join(rel).to_str().unwrap())]).unwrap();
            vm.savefile_write(id, Some("score"), &Value::Num(23.)).unwrap();
        }
        // Neither directory exists yet. fdel on the parent still cancels its pending children.
        vm.ext.sf.io_delete(&root.join("link/../slots"));
        vm.flush_savefiles(true).unwrap();
        assert!(std::fs::read_to_string(root.join("slots/a.sav")).unwrap().contains("score = 23"));
        assert!(!root.join("pool/slots/a.sav").exists());
        assert!(vm.ext.sf.io_append_text(&root.join("link/../nested/log"), b"hello".to_vec()));
        vm.flush_savefiles(true).unwrap();
        assert_eq!(std::fs::read(root.join("pool/nested/log")).unwrap(), b"hello");
        assert!(!root.join("nested/log").exists());
    }

    #[cfg(unix)]
    #[test]
    fn unresolved_parent_never_aliases_a_live_save() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            root.into(),
            Default::default(),
        );
        let save = root.join("player.sav");
        vm.savefile_open(ObjId(321), &[Value::str(save.to_str().unwrap())]).unwrap();
        vm.savefile_write(ObjId(321), Some("score"), &Value::Num(37.)).unwrap();
        std::os::unix::fs::symlink("missing", root.join("dangling")).unwrap();
        for rel in ["missing/../player.sav", "dangling/../player.sav"] {
            let alias = root.join(rel);
            assert!(vm.savefile_open(ObjId(322), &[Value::str(alias.to_str().unwrap())]).is_err());
            assert!(!vm.ext.sf.io_delete(&alias));
            assert!(!vm.ext.sf.io_append_text(&alias, b"wrong".to_vec()));
        }
        vm.flush_savefiles(true).unwrap();
        assert!(std::fs::read_to_string(save).unwrap().contains("score = 37"));
    }

    #[cfg(unix)]
    #[test]
    fn deleting_a_directory_symlink_preserves_target_writes() {
        let tmp = tempfile::tempdir().unwrap();
        let tree = tmp.path().join("saves");
        let link = tmp.path().join("alias");
        std::fs::create_dir(&tree).unwrap();
        std::os::unix::fs::symlink(&tree, &link).unwrap();
        let save = tree.join("player.sav");
        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            tmp.path().into(),
            Default::default(),
        );
        let id = ObjId(200);
        vm.savefile_open(id, &[Value::str(save.to_str().unwrap())]).unwrap();
        vm.savefile_write(id, Some("role"), &Value::str("Janitor")).unwrap();
        let arg = Value::str(&format!("{}/", link.display()));
        assert!(vm.ext_io("fdel", &[arg]).unwrap().unwrap().truthy());
        assert!(!link.is_symlink() && tree.is_dir());
        vm.flush_savefiles(true).unwrap();
        assert!(std::fs::read_to_string(save).unwrap().contains("Janitor"));
    }

    #[test]
    fn deleting_a_blocking_file_preserves_child_retries_but_deleting_a_directory_cancels_them() {
        for (background, delete_tree) in [(false, false), (true, false), (false, true), (true, true)] {
            let tmp = tempfile::tempdir().unwrap();
            let tree = tmp.path().join("saves");
            std::fs::create_dir(&tree).unwrap();
            let blocker = tree.join("slot");
            let save = blocker.join("player.sav");
            let mut vm = Vm::new(
                Box::leak(Box::default()),
                Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
                tmp.path().into(),
                Default::default(),
            );
            let id = ObjId(200);
            vm.savefile_open(id, &[Value::str(save.to_str().unwrap())]).unwrap();
            vm.savefile_write(id, Some("role"), &Value::str("Janitor")).unwrap();
            std::fs::write(&blocker, "not a directory").unwrap();
            if background {
                vm.ext.sf.io_worker();
            }
            assert!(vm.flush_savefiles(true).is_err());
            vm.savefile_closed(id);
            let target = if delete_tree { &tree } else { &blocker };
            let arg = Value::str(target.to_str().unwrap());
            assert!(vm.ext_io("fdel", &[arg]).unwrap().unwrap().truthy());
            vm.flush_savefiles(true).unwrap();
            if delete_tree {
                assert!(!tree.exists(), "fdel(directory) must not resurrect deleted saves");
            } else {
                assert!(std::fs::read_to_string(&save).unwrap().contains("Janitor"));
            }
        }
    }

    #[test]
    fn failed_overwrite_keeps_retries_and_successful_overwrite_supersedes_them() {
        for background in [false, true] {
            for replace in [false, true] {
                let tmp = tempfile::tempdir().unwrap();
                let mut vm = Vm::new(
                    Box::leak(Box::default()),
                    Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
                    tmp.path().into(),
                    Default::default(),
                );
                let blocker = tmp.path().join("slot");
                let save = blocker.join("player.sav");
                let donor = tmp.path().join("other.sav");
                let newer = format!("{MARKER}\npoints = 812\n");
                std::fs::write(&donor, &newer).unwrap();
                let args = [Value::str(donor.to_str().unwrap()), Value::str(save.to_str().unwrap())];
                let id = ObjId(200);
                vm.savefile_open(id, &args[1..]).unwrap();
                vm.savefile_write(id, Some("points"), &Value::Num(731.)).unwrap();
                std::fs::write(&blocker, "not a directory").unwrap();
                if background {
                    vm.savefile_closed(id);
                    vm.ext.sf.io_flush_path(&save);
                }
                assert!(vm.flush_savefiles(true).is_err());
                assert!(!vm.ext_io("fcopy", &args).unwrap().unwrap().truthy());
                assert!(vm.flush_savefiles(true).is_err(), "failed fcopy must not clear the failure");
                std::fs::remove_file(&blocker).unwrap();
                if replace {
                    assert!(vm.ext_io("fcopy", &args).unwrap().unwrap().truthy());
                    let io = vm.ext.sf.io.get().unwrap();
                    assert!(io.shared.0.lock().unwrap().undurable_saves.contains_key(&canonical_io_key(&save)));
                }
                vm.flush_savefiles(true).unwrap();
                if !background { vm.savefile_closed(id); }
                vm.flush_savefiles(true).unwrap();
                if replace { assert_eq!(std::fs::read_to_string(&save).unwrap(), newer); }
                vm.savefile_open(id, &args[1..]).unwrap();
                let expected = if replace { 812. } else { 731. };
                assert_eq!(vm.savefile_read(id, Some("points")).unwrap().as_num(), Some(expected));
            }
        }
    }

    #[test]
    fn failed_fcopy_truncation_does_not_hide_a_sync_conflict() {
        let tmp = tempfile::tempdir().unwrap();
        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            tmp.path().into(),
            Default::default(),
        );
        let path = tmp.path().join("player.sav");
        let missing = tmp.path().join("missing");
        let args = [Value::str(missing.to_str().unwrap()), Value::str(path.to_str().unwrap())];
        let id = ObjId(201);
        vm.savefile_open(id, &args[1..]).unwrap();
        vm.savefile_write(id, Some("points"), &Value::Num(731.)).unwrap();
        vm.savefile_closed(id);
        vm.ext.sf.io_flush_path(&path);
        let bytes = std::fs::read(&path).unwrap();
        assert!(!vm.ext_io("fcopy", &args).unwrap().unwrap().truthy());
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0, "stock missing-source behavior");
        assert!(vm.flush_savefiles(true).is_err());
        assert!(vm.flush_savefiles(true).is_err());
        std::fs::write(&path, bytes).unwrap();
        vm.flush_savefiles(true).unwrap();
    }

    #[test]
    fn replacing_the_binary_does_not_discard_a_sidecar_retry() {
        let tmp = tempfile::tempdir().unwrap();
        let path = canonical_io_key(&tmp.path().join("player.sav"));
        let mut sf = Savefiles::default();
        let mut data = Data { disk: Some(path.clone()), ..Data::default() };
        snapshot::load_disk(&mut data, STOCK, &path, true).unwrap();
        // The original is missing, so this commit must fail.
        data.persist(&path, Some(sf.io_worker()), false).unwrap();
        sf.io_flush_path(&path);
        assert!(sf.io_worker().shared.0.lock().unwrap().failed_saves.contains_key(&path));
        std::fs::write(&path, b"different").unwrap();
        sf.io_overwrite_completed(&path, false);
        assert!(sf.io_worker().flush_all_durable().is_err());
        std::fs::write(&path, STOCK).unwrap();
        sf.io_overwrite_completed(&path, false);
        sf.io_worker().flush_all_durable().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), STOCK);
        let companion = path.with_extension("sav.dmrun-sidecar");
        assert!(snapshot::is_sidecar(&std::fs::read(companion).unwrap()));
    }

    #[cfg(unix)]
    #[test]
    fn atomic_overwrite_of_symlink_does_not_cancel_the_original_target() {
        let tmp = tempfile::tempdir().unwrap();
        let path = canonical_io_key(&tmp.path().join("original.sav"));
        let link = tmp.path().join("alias");
        let replacement = tmp.path().join("replacement");
        std::fs::write(&path, b"original").unwrap();
        std::os::unix::fs::symlink(&path, &link).unwrap();
        std::fs::write(&replacement, b"replacement").unwrap();
        let mut sf = Savefiles::default();
        sf.pending.insert(path.clone(), Rc::default());
        sf.io_before_overwrite(&link);
        std::fs::rename(&replacement, &link).unwrap();
        sf.io_overwrite_completed(&link, true);
        assert!(sf.pending.contains_key(&path));
        sf.io_worker().flush_all_durable().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        assert_eq!(std::fs::read(&link).unwrap(), b"replacement");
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

    #[test]
    fn live_volatile_binary_savefile_tracks_open_dirty_handles_only() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("legacy.sav");
        std::fs::write(&path, STOCK).unwrap();
        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            tmp.path().into(),
            Default::default(),
        );
        let arg = Value::str(path.to_str().unwrap());

        assert!(!vm.has_live_volatile_binary_savefiles());

        // Opening and reading a stock binary savefile without mutating is not volatile.
        let h1 = ObjId(401);
        let h2 = ObjId(402);
        vm.savefile_open(h1, std::slice::from_ref(&arg)).unwrap();
        vm.savefile_open(h2, std::slice::from_ref(&arg)).unwrap();
        let _ = vm.savefile_read(h1, Some("probe")).unwrap();
        assert!(!vm.has_live_volatile_binary_savefiles());

        // Mutating h1 marks the shared in-memory tree dirty.
        vm.savefile_write(h1, Some("alpha"), &Value::Num(1.0)).unwrap();
        assert!(vm.has_live_volatile_binary_savefiles());

        // Closing h1 while h2 still shares the same dirty tree keeps it live.
        vm.savefile_closed(h1);
        assert!(vm.has_live_volatile_binary_savefiles());

        // Closing the final handle drops the volatile tree so it is no longer live.
        vm.savefile_closed(h2);
        assert!(!vm.has_live_volatile_binary_savefiles());
    }

    #[test]
    fn savefile_entry_numeric_lookup_and_borrowed_key() {
        let tmp = tempfile::tempdir().unwrap();
        let mut vm = Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            tmp.path().into(),
            Default::default(),
        );
        let id = ObjId(501);
        vm.savefile_open(id, &[]).unwrap();
        vm.savefile_write(id, Some(".hidden"), &Value::Num(1.0)).unwrap();
        vm.savefile_write(id, Some("first"), &Value::Num(2.0)).unwrap();
        vm.savefile_write(id, Some("second"), &Value::Num(3.0)).unwrap();

        assert!(matches!(savefile_key(&Value::str("first")), Some(std::borrow::Cow::Borrowed("first"))));
        assert!(savefile_key(&Value::Num(1.0)).is_none());

        assert!(matches!(vm.savefile_entry(id, &Value::Num(1.0)).unwrap(), Value::Text(t) if t.as_str() == "first"));
        assert!(matches!(vm.savefile_entry(id, &Value::Num(2.5)).unwrap(), Value::Text(t) if t.as_str() == "second"));
        for oob in [0.0, 0.5, -1.0, 3.0, f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
            assert!(matches!(vm.savefile_entry(id, &Value::Num(oob)).unwrap(), Value::Null), "oob={oob}");
        }
        assert!(vm.savefile_entry(id, &Value::Null).is_err());
        vm.savefile_closed(id);
    }
}
