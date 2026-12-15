//! The simulation owns the revision cursor. A failed try_send never advances
//! that cursor, so the next sample includes all unsent changes.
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
    collections::{HashMap, HashSet, VecDeque},
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::*},
        mpsc::{self, SyncSender},
        Arc, Mutex, OnceLock,
    },
    thread,
};

#[derive(Clone, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub enabled: bool,
    pub mode: String,
    pub dir: PathBuf,
    pub record_hz: u32,
    pub keyframe_secs: u32,
    pub max_disk_mib: u64,
    pub publish_after_round_end: bool,
    pub include_admin_track: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: "visual".into(),
            dir: "data/replays".into(),
            record_hz: 5,
            keyframe_secs: 10,
            max_disk_mib: 1024,
            publish_after_round_end: false,
            include_admin_track: false,
        }
    }
}
static SOURCE: OnceLock<(String, String)> = OnceLock::new();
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
pub static CONFIG: OnceLock<Config> = OnceLock::new();
static ACTIVE: AtomicBool = AtomicBool::new(false);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static COMMANDS: Mutex<VecDeque<Command>> = Mutex::new(VecDeque::new());
pub enum Command {
    Start,
    Stop,
    Bookmark(String),
}
pub fn enqueue(cmd: Command) -> bool {
    let mut q = COMMANDS.lock().unwrap();
    if q.len() >= 64 {
        return false;
    }
    q.push_back(cmd);
    true
}
pub fn status() -> Json {
    json!({"recovered":recovered(),"recording":ACTIVE.load(Acquire),"dropped":DROPPED.load(Relaxed),"deterministic":DETERMINISTIC.load(Acquire),"boot":crate::BOOT_TIME.load(Acquire)})
}
pub static DETERMINISTIC: AtomicBool = AtomicBool::new(false);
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
    if let Some(dir) = crate::parse_cli_flag_str(args, "--replay-dir")? {
        anyhow::ensure!(!dir.trim().is_empty(), "empty --replay-dir");
        cfg.dir = std::path::absolute(dir)?;
        if !cfg.enabled {
            cfg.enabled = true;
            cfg.mode = "both".into();
        }
    }
    anyhow::ensure!(
        matches!(cfg.mode.as_str(), "both" | "visual" | "deterministic")
            && (1..=100).contains(&cfg.record_hz)
            && cfg.keyframe_secs > 0,
        "invalid replay settings"
    );
    cfg.dir = root.join(cfg.dir);
    let _ = CONFIG.set(cfg.clone());
    Ok(cfg)
}

struct Chunk {
    i: (i32, i32, i32),
    rows: Vec<String>,
}
struct Sample {
    key: bool,
    tick: u64,
    wt: f32,
    chunks: Vec<Chunk>,
    mobs: Vec<Json>,
    events: Vec<(&'static str, Json)>,
}
struct Capture {
    name: String,
    sealed: Arc<AtomicU64>,
    queued: Arc<AtomicU64>,
    tx: SyncSender<Sample>,
    terminal: SyncSender<Sample>,
    io: Worker,
    revisions: HashMap<(i32, i32, i32), u64>,
    dead: HashSet<u32>,
    next: f32,
    key: f32,
}
thread_local! {
 static CAP:RefCell<Option<Capture>>=const{RefCell::new(None)};
 static EVENTS:RefCell<Vec<(&'static str,Json)>>=const{RefCell::new(Vec::new())};
 static FINISHING:RefCell<Vec<Worker>> =const{RefCell::new(Vec::new())};
}
// An unmodified spatial recipient list carries its origin into output().
// Private targets and edited lists are never inferred to be public.
type Origin = ((i32, i32, i32), std::rc::Rc<std::cell::Cell<bool>>);
thread_local! {
 static ORIGINS:RefCell<HashMap<usize,Origin>>=Default::default();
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

fn track(dir: &Path, name: &str, header: Json, admin: bool) -> Result<(Pending, ReplayArchiveWriter<File>)> {
    let pending = dir.join(".pending");
    fs::create_dir_all(&pending)?;
    anyhow::ensure!(pending.symlink_metadata()?.is_dir(), "invalid pending directory");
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
    let Some(cfg) = CONFIG.get() else { return list };
    let dir = cfg.dir.join(".recovered");
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return list;
    }
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".recovered.dmrec") || !e.file_type().is_ok_and(|m| m.is_file()) {
            continue;
        }
        if let Some(r) = File::open(e.path()).ok().and_then(|f| ReplayArchiveReader::new(f).ok()) {
            list.push(json!({"name":name,"flags":r.flags,"byte_len":r.size,"header":r.header,
                "duration_ms":r.index["duration_ms"],"total_ticks":r.index["total_ticks"]}));
        }
    }
    list
}

/// Called before the game loop or from an authenticated HTTP worker only.
pub fn recover_pending() -> Result<Json> {
    let cfg = CONFIG.get().context("replay not configured")?;
    let pending = cfg.dir.join(".pending");
    let mut reports = Vec::new();
    let mut errors = Vec::new();
    let mut skipped = 0;
    if pending.try_exists()? {
        anyhow::ensure!(pending.symlink_metadata()?.is_dir(), "invalid pending directory");
        for entry in fs::read_dir(&pending)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let filename = entry.file_name();
            let Some(name) = filename.to_str().and_then(|s| s.strip_suffix(".dmrec.partial")) else {
                continue;
            };
            let src = entry.path();
            let recover = || -> Result<Option<Json>> {
                let Some(_lease) = Lease::acquire(&src)? else {
                    return Ok(None);
                };
                let dir = cfg.dir.join(".recovered");
                fs::create_dir_all(&dir)?;
                anyhow::ensure!(dir.symlink_metadata()?.is_dir(), "invalid recovery directory");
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
fn start(vm: &mut Vm) -> Result<()> {
    if recording() {
        return Ok(());
    }
    let cfg = CONFIG.get().context("replay not configured")?;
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
    let header = json!({"round_id":name,"world_name":vm.server_status()["name"],"map_name":map,
    "max_x":vm.maxx,"max_y":vm.maxy,"max_z":vm.maxz,"icon_size":vm.icon_size.0,"tick_lag":vm.tick_lag(),
    "record_hz":cfg.record_hz,"started_unix_ms":now(),"ended_unix_ms":0,"asset_base_url":cdn,"asset_hash":hash});
    let (tx, rx) = mpsc::sync_channel::<Sample>(4);
    // A reserved single terminal slot lets an admin stop even when the sample
    // queue is full. The worker drains accepted samples before the terminal one.
    let (terminal, tail) = mpsc::sync_channel(1);
    let queued = Arc::new(AtomicU64::new(0));
    let pending = queued.clone();
    let sealed = Arc::new(AtomicU64::new(0));
    let progress = sealed.clone();
    let round = name.clone();
    let io = thread::Builder::new().name("dmrun-replay-io".into()).spawn(move || {
        fs::create_dir_all(&cfg.dir)?;
        let mut tracks = vec![track(&cfg.dir, &name, header.clone(), false)?];
        if cfg.include_admin_track {
            tracks.push(track(&cfg.dir, &name, header, true)?);
        }
        // Retain wire rows, not a second JSON object tree. Periodic keyframes
        // can be built entirely here without revisiting clean tiles in the VM.
        let mut latest = std::collections::BTreeMap::new();
        for sample in rx.into_iter().chain(tail) {
            pending.fetch_sub(1, Relaxed);
            let mut changed = Vec::with_capacity(sample.chunks.len());
            for Chunk { i, rows } in sample.chunks {
                latest.insert(i, rows);
                changed.push(i);
            }
            if sample.key {
                changed.clear();
                changed.extend(latest.keys().copied());
            }
            let mut chunks = Vec::with_capacity(changed.len());
            for (z, cx, cy) in changed {
                let rows = latest[&(z, cx, cy)]
                    .iter()
                    .map(|s| serde_json::from_str::<Json>(s))
                    .collect::<serde_json::Result<Vec<_>>>()?;
                let mut chunk = json!({"z":z,"cx":cx,"cy":cy});
                chunk["rows"] = Json::Array(rows);
                chunks.push(chunk);
            }
            let mut frame = json!({"tick":sample.tick,"wt":sample.wt});
            frame["chunks"] = Json::Array(chunks);
            frame["mobs"] = Json::Array(sample.mobs);
            for (n, (_, writer)) in tracks.iter_mut().enumerate() {
                for (k, v) in &sample.events {
                    if (v["vis"] == "admin") != (n == 1) {
                        continue;
                    }
                    if frame[*k].is_null() {
                        frame[*k] = json!([]);
                    }
                    frame[*k].as_array_mut().unwrap().push(v.clone());
                }
                let mut body = json!({"keyframe":sample.key,"world_time_start":sample.wt,"ticks":[]});
                body["ticks"] = Json::Array(vec![frame]);
                writer.write_segment(&body)?;
                writer.output().sync_data()?;
                frame = body["ticks"][0].take();
            }
            progress.fetch_add(1, Release);
        }
        tracks
            .into_iter()
            .map(|(pending, writer)| {
                writer.finish(now())?.sync_all()?;
                Ok(pending)
            })
            .collect()
    })?;
    CAP.set(Some(Capture {
        name: round,
        sealed,
        queued,
        tx,
        terminal,
        io,
        revisions: HashMap::new(),
        dead: HashSet::new(),
        next: f32::NEG_INFINITY,
        key: f32::NEG_INFINITY,
    }));
    ACTIVE.store(true, Release);
    marker("round_start", "Round start");
    Ok(())
}
pub fn begin(vm: &mut Vm) -> Result<()> {
    DROPPED.store(0, Relaxed);
    DETERMINISTIC.store(crate::replay::is_recording(), Release);
    if CONFIG.get().is_some_and(|c| c.enabled && c.mode != "deterministic") {
        start(vm)?;
        sample(vm, false);
    }
    Ok(())
}
pub fn tick(vm: &mut Vm) {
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
fn sample(vm: &mut Vm, finishing: bool) {
    CAP.with_borrow_mut(|slot| {
        let Some(c) = slot else { return };
        if vm.time < c.next && !finishing {
            return;
        }
        let cfg = CONFIG.get().unwrap();
        c.next = vm.time + 10. / cfg.record_hz as f32;
        // Avoid constructing any rows while disk/DEFLATE is behind.
        if !finishing && c.queued.load(Relaxed) >= 4 {
            DROPPED.fetch_add(1, Relaxed);
            return;
        }
        let key = vm.time >= c.key;
        let mut updates = Vec::new();
        let mut chunks = Vec::new();
        for z in 1..=vm.maxz {
            for cy in 0..(vm.maxy + 15) / 16 {
                for cx in 0..(vm.maxx + 15) / 16 {
                    let i = (z, cx, cy);
                    let rev = vm.grid.chunk_rev(z, cx, cy);
                    if c.revisions.get(&i) == Some(&rev) {
                        continue;
                    }
                    chunks.push(Chunk {
                        i,
                        rows: world::view::replay_rows(vm, z, cx, cy),
                    });
                    updates.push((i, rev));
                }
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
        let mut mobs = Vec::new();
        for id in vm.world_by_kind[Kind::Mob as usize].iter() {
            let (Some(o), Some((x, y, z))) = (vm.obj(id), vm.coords(id)) else {
                continue;
            };
            let name = o
                .vars
                .get_sym(sym::NAME)
                .map(|v| vm.flat(v).to_string())
                .unwrap_or_default();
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
            mobs.push(json!({"id":id.0,"name":name,"x":x,"y":y,"z":z}));
        }
        let frame = Sample {
            key,
            tick: vm.tick_count,
            wt: vm.time,
            chunks,
            mobs,
            events: EVENTS.take(),
        };
        c.queued.fetch_add(1, Relaxed);
        let dest = if finishing { &c.terminal } else { &c.tx };
        let failed = dest.try_send(frame).err().map(|e| match e {
            mpsc::TrySendError::Full(f) | mpsc::TrySendError::Disconnected(f) => f,
        });
        if let Some(f) = failed {
            c.queued.fetch_sub(1, Relaxed);
            DROPPED.fetch_add(1, Relaxed);
            EVENTS.set(f.events);
            return;
        }
        c.revisions.extend(updates);
        for i in removed {
            c.revisions.remove(&i);
        }
        if key {
            c.key = vm.time + 10. * cfg.keyframe_secs as f32;
        }
    })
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
    }
    DETERMINISTIC.store(false, Release);
    if let Some(cfg) = CONFIG.get().filter(|_| recorded) {
        prune(cfg);
    }
    Ok(())
}
fn prune(cfg: &Config) {
    if cfg.max_disk_mib == 0 {
        return;
    }
    let mut files = vec![];
    let mut total = 0u64;
    for e in fs::read_dir(&cfg.dir).into_iter().flatten().flatten() {
        let p = e.path();
        if !matches!(p.extension().and_then(|s| s.to_str()), Some("dmrec" | "dmreplay")) {
            continue;
        }
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some((id, utc)) = stem.strip_suffix(".admin").unwrap_or(stem).split_once('-') else {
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
                files.push((m.modified().ok(), p, m.len()));
            }
        }
    }
    files.sort();
    for (_, p, size) in files {
        if total <= cfg.max_disk_mib.saturating_mul(1 << 20) {
            break;
        }
        if fs::remove_file(p).is_ok() {
            total = total.saturating_sub(size);
        }
    }
}
