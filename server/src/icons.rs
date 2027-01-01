//! VM-integrated `/icon` object management and file caches.
//! Pure DMI/pixel primitives live in `dmrun-dmi` and are re-exported here.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::{Rc, Weak};

use dm::dmi::Metadata;

use crate::fast::HashMap;

pub use dmrun_dmi::icons::*;

const RENDER_CACHE_SIZE: usize = 4096;

const DISK_STAT_TTL: std::time::Duration = std::time::Duration::from_secs(2);

static NEXT_LOADED_FILE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[inline]
fn next_loaded_file_id() -> u64 {
    NEXT_LOADED_FILE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

// A file's metadata survives pixel eviction. Disk files and each VM's immutable
// resources have separate metadata identities but share the same pixel budget.
pub(crate) struct LoadedFile {
    id: u64,
    meta: Metadata,
    stamp: Option<(std::time::SystemTime, u64)>,
    checked_at: Cell<Option<std::time::Instant>>,
    slot: Cell<Option<u64>>,
    generated: Option<GeneratedSource>,
    state_index: std::cell::OnceCell<HashMap<String, smallvec::SmallVec<[usize; 2]>>>,
}

// Export omits latent delays and the empty icon's dimensions. Retain the
// encoded resource and those fields when the live resource needs them.
struct GeneratedSource {
    png: Vec<u8>,
    size: (u32, u32),
    delays: Vec<Vec<f32>>,
}

const MAX_DECODED_SELECTIONS: usize = 512;
const MAX_UNFILTERED_SELECTIONS: usize = 32;

type SelectionEntry = (Option<usize>, Option<usize>, Rc<Icon>);

struct DecodedFile {
    icon: Rc<Icon>,
    cost_bytes: usize,
    named_selections: RefCell<HashMap<String, smallvec::SmallVec<[SelectionEntry; 2]>>>,
    unfiltered_selections: RefCell<smallvec::SmallVec<[SelectionEntry; 4]>>,
    selection_count: Cell<usize>,
    state_index: std::cell::OnceCell<HashMap<String, smallvec::SmallVec<[usize; 2]>>>,
}

impl DecodedFile {
    fn state_map(&self) -> &HashMap<String, smallvec::SmallVec<[usize; 2]>> {
        self.state_index.get_or_init(|| {
            let mut map: HashMap<String, smallvec::SmallVec<[usize; 2]>> =
                HashMap::with_capacity_and_hasher(self.icon.states.len(), Default::default());
            for (i, (state_name, _)) in self.icon.states.iter().enumerate() {
                map.entry(state_name.clone()).or_default().push(i);
            }
            map
        })
    }

    fn state(&self, name: &str) -> Option<&Sprite> {
        if self.icon.states.len() <= 8 {
            return self.icon.state(name);
        }
        self.state_map()
            .get(name)
            .and_then(|indices| indices.first())
            .map(|&i| &self.icon.states[i].1)
    }

    /// O(1) indexed + bounded-cached selection of `(state, dir, frame)` without
    /// scanning all DMI states or pre-cloning unselected frames.
    fn select(&self, name: Option<&str>, dir: Option<usize>, frame: Option<usize>) -> Rc<Icon> {
        let Some(name) = name else {
            if dir.is_none() && frame.is_none() {
                return self.icon.clone();
            }
            {
                let cache = self.unfiltered_selections.borrow();
                if let Some((_, _, hit)) = cache.iter().find(|(d, f, _)| *d == dir && *f == frame) {
                    return hit.clone();
                }
            }
            let selection = Rc::new(self.icon.select(None, dir, frame, None));
            let mut cache = self.unfiltered_selections.borrow_mut();
            if cache.len() < MAX_UNFILTERED_SELECTIONS {
                cache.push((dir, frame, selection.clone()));
            }
            return selection;
        };

        {
            let cache = self.named_selections.borrow();
            if let Some(entries) = cache.get(name) {
                if let Some((_, _, hit)) = entries.iter().find(|(d, f, _)| *d == dir && *f == frame) {
                    return hit.clone();
                }
            }
        }

        let mut states = Vec::new();
        let mut seen_move = [false; 2];
        let found = if self.icon.states.len() <= 8 {
            let mut matched = false;
            for (state_name, sprite) in &self.icon.states {
                if state_name != name {
                    continue;
                }
                matched = true;
                let mv = usize::from(sprite.movement);
                if seen_move[mv] {
                    continue;
                }
                seen_move[mv] = true;
                if dir.is_some_and(|d| d >= sprite.dirs)
                    || frame.is_some_and(|f| f >= sprite.frames)
                {
                    continue;
                }
                states.push((String::new(), Icon::select_sprite(sprite, dir, frame, None)));
            }
            matched
        } else if let Some(indices) = self.state_map().get(name) {
            for &i in indices {
                let sprite = &self.icon.states[i].1;
                let mv = usize::from(sprite.movement);
                if seen_move[mv] {
                    continue;
                }
                seen_move[mv] = true;
                if dir.is_some_and(|d| d >= sprite.dirs)
                    || frame.is_some_and(|f| f >= sprite.frames)
                {
                    continue;
                }
                states.push((String::new(), Icon::select_sprite(sprite, dir, frame, None)));
            }
            true
        } else {
            false
        };

        if !found {
            return self.icon.clone();
        }

        let selection = Rc::new(Icon {
            w: self.icon.w,
            h: self.icon.h,
            states,
        });
        let count = self.selection_count.get();
        if count < MAX_DECODED_SELECTIONS {
            self.named_selections
                .borrow_mut()
                .entry(name.to_owned())
                .or_default()
                .push((dir, frame, selection.clone()));
            self.selection_count.set(count + 1);
        }
        selection
    }
}

const MAX_STRONG_DECODED_ENTRIES: usize = 4096;
const MAX_WEAK_DECODED_ENTRIES: usize = 4096;
const WEAK_PRUNE_INTERVAL: u64 = 256;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct DecodedIconCacheStats {
    pub strong_bytes: usize,
    pub strong_entries: usize,
    pub weak_entries: usize,
    pub weak_live: usize,
    pub strong_hits: u64,
    pub weak_hits: u64,
    pub misses: u64,
    pub evictions: u64,
    pub limit_bytes: usize,
}

struct StrongDecodedEntry {
    file_id: u64,
    decoded: Rc<DecodedFile>,
}

struct FilePixels {
    entries: BTreeMap<u64, StrongDecodedEntry>,
    weak_entries: HashMap<u64, Weak<DecodedFile>>,
    clock: u64,
    bytes: usize,
    limit: usize,
    strong_hits: u64,
    weak_hits: u64,
    misses: u64,
    evictions: u64,
    weak_inserts: u64,
}

impl FilePixels {
    fn new(limit: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            weak_entries: HashMap::default(),
            clock: 0,
            bytes: 0,
            limit,
            strong_hits: 0,
            weak_hits: 0,
            misses: 0,
            evictions: 0,
            weak_inserts: 0,
        }
    }

    fn stats(&self) -> DecodedIconCacheStats {
        let weak_live = self
            .weak_entries
            .values()
            .filter(|weak| weak.strong_count() > 0)
            .count();
        DecodedIconCacheStats {
            strong_bytes: self.bytes,
            strong_entries: self.entries.len(),
            weak_entries: self.weak_entries.len(),
            weak_live,
            strong_hits: self.strong_hits,
            weak_hits: self.weak_hits,
            misses: self.misses,
            evictions: self.evictions,
            limit_bytes: self.limit,
        }
    }

    fn prune_dead_weak(&mut self) {
        if self.weak_entries.is_empty() {
            return;
        }
        self.weak_entries.retain(|_, weak| weak.strong_count() > 0);
        if self.weak_entries.capacity() > MAX_WEAK_DECODED_ENTRIES * 2
            && self.weak_entries.len() * 4 < self.weak_entries.capacity()
        {
            self.weak_entries.shrink_to(MAX_WEAK_DECODED_ENTRIES);
        }
    }

    fn insert_weak(&mut self, file_id: u64, decoded: &Rc<DecodedFile>) {
        self.weak_inserts += 1;
        if self.weak_inserts % WEAK_PRUNE_INTERVAL == 0 {
            self.prune_dead_weak();
        }
        if !self.weak_entries.contains_key(&file_id)
            && self.weak_entries.len() >= MAX_WEAK_DECODED_ENTRIES
        {
            self.prune_dead_weak();
            if self.weak_entries.len() >= MAX_WEAK_DECODED_ENTRIES {
                return;
            }
        }
        self.weak_entries.insert(file_id, Rc::downgrade(decoded));
    }

    fn insert_strong(&mut self, file_id: u64, slot: &Cell<Option<u64>>, file: Rc<DecodedFile>) {
        if let Some(old_slot) = slot.take() {
            if self.entries.get(&old_slot).is_some_and(|e| e.file_id == file_id) {
                if let Some(old) = self.entries.remove(&old_slot) {
                    self.bytes -= old.decoded.cost_bytes;
                }
            }
        }
        self.weak_entries.remove(&file_id);
        let cost = file.cost_bytes;
        if self.limit == 0 {
            return;
        }
        if cost > self.limit {
            self.insert_weak(file_id, &file);
            return;
        }
        while self.bytes > self.limit - cost || self.entries.len() >= MAX_STRONG_DECODED_ENTRIES {
            let Some((_, evicted)) = self.entries.pop_first() else {
                break;
            };
            self.bytes -= evicted.decoded.cost_bytes;
            self.evictions += 1;
            let demoted = Rc::strong_count(&evicted.decoded) > 1;
            if demoted {
                self.insert_weak(evicted.file_id, &evicted.decoded);
            }
            if self.evictions % WEAK_PRUNE_INTERVAL == 0
                && (!demoted || self.weak_inserts % WEAK_PRUNE_INTERVAL != 0)
            {
                self.prune_dead_weak();
            }
        }
        self.clock += 1;
        self.bytes += cost;
        slot.set(Some(self.clock));
        self.entries.insert(
            self.clock,
            StrongDecodedEntry {
                file_id,
                decoded: file,
            },
        );
    }

    fn touch(&mut self, file_id: u64, slot: &Cell<Option<u64>>) -> Option<Rc<DecodedFile>> {
        if slot.get() == Some(self.clock) {
            if let Some(entry) = self.entries.get(&self.clock) {
                if entry.file_id == file_id {
                    self.strong_hits += 1;
                    return Some(entry.decoded.clone());
                }
            }
        }
        if let Some(old_slot) = slot.take() {
            if self.entries.get(&old_slot).is_some_and(|e| e.file_id == file_id) {
                let entry = self.entries.remove(&old_slot).unwrap();
                let hit = entry.decoded.clone();
                self.clock += 1;
                slot.set(Some(self.clock));
                self.entries.insert(self.clock, entry);
                self.strong_hits += 1;
                return Some(hit);
            }
        }
        if let Some(weak) = self.weak_entries.remove(&file_id) {
            if let Some(decoded) = weak.upgrade() {
                self.weak_hits += 1;
                self.insert_strong(file_id, slot, decoded.clone());
                return Some(decoded);
            }
        }
        self.misses += 1;
        None
    }

    fn remember(&mut self, file_id: u64, slot: &Cell<Option<u64>>, file: Rc<DecodedFile>) {
        self.insert_strong(file_id, slot, file);
    }

    fn remove(&mut self, file_id: u64, slot: Option<u64>) {
        if let Some(slot) = slot {
            if self.entries.get(&slot).is_some_and(|e| e.file_id == file_id) {
                if let Some(entry) = self.entries.remove(&slot) {
                    self.bytes -= entry.decoded.cost_bytes;
                }
            }
        }
        self.weak_entries.remove(&file_id);
    }
}

thread_local! {
    static RENDERS: RefCell<Vec<Option<([u8; 32], String)>>> = RefCell::new(vec![None; RENDER_CACHE_SIZE]);
    static FILES: RefCell<HashMap<String, LoadedFile>> = RefCell::default();
    static DECODED: RefCell<FilePixels> = RefCell::new(FilePixels::new(
        crate::settings::env_var("DMRUN_DMI_CACHE_MB").ok().and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(128).saturating_mul(1024 * 1024)
    ));
}

pub(crate) fn decoded_cache_stats() -> DecodedIconCacheStats {
    DECODED.with_borrow(FilePixels::stats)
}

impl Drop for LoadedFile {
    fn drop(&mut self) {
        let id = self.id;
        let slot = self.slot.take();
        let _ = DECODED.try_with(|cache| {
            cache.borrow_mut().remove(id, slot);
        });
    }
}

static ICON_CACHE_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[inline]
pub(crate) fn icon_cache_epoch() -> u64 {
    ICON_CACHE_EPOCH.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn invalidate(path: &str) {
    ICON_CACHE_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let target = Path::new(path);
    FILES.with_borrow_mut(|files| {
        files.remove(path);
        if path.contains('\\') {
            files.remove(&path.replace('\\', "/"));
        }
        files.retain(|name, _| Path::new(name) != target);
    });
}

/// Evict both the layout and its decoded pixel slot. DM resource literals may
/// retain interior dots and repeated separators in their original spelling.
pub(crate) fn invalidate_media(changed: &std::collections::BTreeSet<String>) {
    ICON_CACHE_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let paths: std::collections::HashSet<&Path> = changed.iter().map(Path::new).collect();
    FILES.with_borrow_mut(|files| files.retain(|name,_| !paths.contains(Path::new(name))));
}

fn read_layout(bytes: &[u8]) -> std::io::Result<Metadata> {
    let mut meta = Metadata::inspect_layout(bytes)?;
    meta.state_names.clear();
    Ok(meta)
}

fn resolve_icon_disk_path(name: &str) -> std::io::Result<std::path::PathBuf> {
    if crate::standby::overlay_active() {
        match crate::standby::overlay_read_path(Path::new(name)) {
            crate::standby::OverlayRead::Deleted => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "deleted in standby overlay",
                ));
            }
            crate::standby::OverlayRead::Overlay(staged) => return Ok(staged),
            crate::standby::OverlayRead::Real => {}
        }
    }
    Ok(dm::fix_case(Path::new(name)).into_owned())
}

fn with_file<T>(
    files: &RefCell<HashMap<String, LoadedFile>>, name: &str, disk: bool,
    read: impl Fn() -> std::io::Result<Vec<u8>>,
    use_file: impl FnOnce(&LoadedFile, &dyn Fn() -> std::io::Result<Vec<u8>>, Option<&[u8]>) -> std::io::Result<T>,
) -> std::io::Result<T> {
    with_file_inner(files, name, disk, false, read, use_file)
}

fn with_file_fast<T>(
    files: &RefCell<HashMap<String, LoadedFile>>, name: &str, disk: bool,
    read: impl Fn() -> std::io::Result<Vec<u8>>,
    use_file: impl FnOnce(&LoadedFile, &dyn Fn() -> std::io::Result<Vec<u8>>, Option<&[u8]>) -> std::io::Result<T>,
) -> std::io::Result<T> {
    with_file_inner(files, name, disk, true, read, use_file)
}

fn with_file_inner<T>(
    files: &RefCell<HashMap<String, LoadedFile>>, name: &str, disk: bool, fast_ttl: bool,
    read: impl Fn() -> std::io::Result<Vec<u8>>,
    use_file: impl FnOnce(&LoadedFile, &dyn Fn() -> std::io::Result<Vec<u8>>, Option<&[u8]>) -> std::io::Result<T>,
) -> std::io::Result<T> {
    if fast_ttl {
        if !disk {
            let files_ref = files.borrow();
            if let Some(file) = files_ref.get(name) {
                return use_file(file, &read, None);
            }
        } else if !crate::standby::overlay_active() {
            let files_ref = files.borrow();
            if let Some(file) = files_ref.get(name) {
                if file.checked_at.get().is_some_and(|t| t.elapsed() < DISK_STAT_TTL) {
                    return use_file(file, &read, None);
                }
            }
        }
    }
    let stamp = if disk {
        let resolved = resolve_icon_disk_path(name)?;
        let stat = std::fs::metadata(resolved)?;
        Some((stat.modified()?, stat.len()))
    } else { None };
    let now = disk.then(std::time::Instant::now);
    let files_ref = files.borrow();
    if let Some(file) = files_ref.get(name).filter(|f| f.stamp == stamp) {
        if now.is_some() {
            file.checked_at.set(now);
        }
        return use_file(file, &read, None);
    }
    drop(files_ref);
    let bytes = read()?;
    let meta = read_layout(&bytes)?;
    let file = LoadedFile {
        id: next_loaded_file_id(),
        meta,
        stamp,
        checked_at: Cell::new(now),
        slot: Cell::default(),
        generated: None,
        state_index: std::cell::OnceCell::new(),
    };
    let mut files = files.borrow_mut();
    let file = files.entry(name.to_owned()).insert_entry(file);
    use_file(file.get(), &read, Some(&bytes))
}

impl LoadedFile {
    fn decoded(&self, read: &dyn Fn() -> std::io::Result<Vec<u8>>, bytes: Option<&[u8]>) -> std::io::Result<Rc<DecodedFile>> {
        if let Some(hit) = DECODED.with_borrow_mut(|cache| cache.touch(self.id, &self.slot)) { return Ok(hit); }
        let owned;
        let bytes = if let Some(g) = &self.generated { &g.png } else if let Some(bytes) = bytes { bytes } else {
            owned = read()?;
            &owned
        };
        let (bitmap, meta) = Metadata::from_bytes(bytes)?;
        let mut icon = decode_layout(bitmap, &meta);
        if let Some(g) = &self.generated {
            (icon.w, icon.h) = g.size;
            icon.states.truncate(g.delays.len());
            for ((_, sprite), delays) in icon.states.iter_mut().zip(&g.delays) { sprite.delays.clone_from(delays); }
        }
        let mut seen = crate::fast::HashSet::default();
        let cost = icon.states.iter().flat_map(|(_, s)| &s.images)
            .filter(|p| seen.insert(Rc::as_ptr(p)))
            .map(|p| p.capacity() * size_of::<RGBA>()).sum();
        let decoded = Rc::new(DecodedFile {
            icon: Rc::new(icon),
            cost_bytes: cost,
            named_selections: RefCell::default(),
            unfiltered_selections: RefCell::default(),
            selection_count: Cell::new(0),
            state_index: std::cell::OnceCell::new(),
        });
        DECODED.with_borrow_mut(|cache| cache.remember(self.id, &self.slot, decoded.clone()));
        Ok(decoded)
    }

    fn size(&self) -> (u32, u32) {
        self.generated.as_ref().map_or((self.meta.width, self.meta.height), |g| g.size)
    }

    fn state_map(&self) -> &HashMap<String, smallvec::SmallVec<[usize; 2]>> {
        self.state_index.get_or_init(|| {
            let mut map: HashMap<String, smallvec::SmallVec<[usize; 2]>> =
                HashMap::with_capacity_and_hasher(self.meta.states.len(), Default::default());
            for (i, state) in self.meta.states.iter().enumerate() {
                map.entry(state.name.clone()).or_default().push(i);
            }
            map
        })
    }

    fn has_state_name(&self, name: &str) -> bool {
        if self.meta.states.len() <= 8 {
            self.meta.states.iter().any(|s| s.name == name)
        } else {
            self.state_map().contains_key(name)
        }
    }

    fn names(&self, name: Option<&str>, dir: Option<usize>, frame: Option<usize>) -> Vec<String> {
        if self.generated.as_ref().is_some_and(|g| g.delays.is_empty()) { return Vec::new(); }
        if self.meta.states.is_empty() {
            return if name.is_some_and(|n| !n.is_empty()) || (dir.unwrap_or(0) == 0 && frame.unwrap_or(0) == 0) {
                vec![String::new()]
            } else { Vec::new() };
        }
        if let Some(wanted) = name {
            if self.meta.states.len() <= 8 {
                let mut found = false;
                let mut seen_move = [false; 2];
                for state in &self.meta.states {
                    if state.name != wanted {
                        continue;
                    }
                    found = true;
                    let mv = usize::from(state.movement);
                    if seen_move[mv] {
                        continue;
                    }
                    seen_move[mv] = true;
                    if dir.is_some_and(|d| d >= state.dirs.count())
                        || frame.is_some_and(|f| f >= state.frames.count())
                    {
                        continue;
                    }
                    return vec![String::new()];
                }
                if found {
                    return Vec::new();
                }
            } else if let Some(indices) = self.state_map().get(wanted) {
                let mut seen_move = [false; 2];
                for &idx in indices {
                    let state = &self.meta.states[idx];
                    let mv = usize::from(state.movement);
                    if seen_move[mv] {
                        continue;
                    }
                    seen_move[mv] = true;
                    if dir.is_some_and(|d| d >= state.dirs.count())
                        || frame.is_some_and(|f| f >= state.frames.count())
                    {
                        continue;
                    }
                    return vec![String::new()];
                }
                return Vec::new();
            }
            // Missing `name` selector leaves the source intact: list all unique state names.
            let mut seen: crate::fast::HashSet<&str> = crate::fast::HashSet::default();
            let mut names = Vec::new();
            for state in &self.meta.states {
                let n = state.name.as_str();
                if seen.insert(n) {
                    names.push(n.to_owned());
                }
            }
            return names;
        }
        let mut seen: crate::fast::HashSet<&str> = crate::fast::HashSet::default();
        let mut variants: crate::fast::HashSet<(&str, bool)> = crate::fast::HashSet::default();
        let mut names = Vec::new();
        for state in &self.meta.states {
            let n = state.name.as_str();
            if !variants.insert((n, state.movement))
                || dir.is_some_and(|d| d >= state.dirs.count())
                || frame.is_some_and(|f| f >= state.frames.count())
            {
                continue;
            }
            if seen.insert(n) {
                names.push(n.to_owned());
            }
        }
        names
    }
}

#[cfg(test)]
pub fn load(path: &str) -> Result<Rc<Icon>, String> {
    let key = path.replace('\\', "/");
    FILES.with(|files| with_file(files, &key, true, || dm::dmi::read_png(dm::fix_case(Path::new(&key)).as_ref()),
        |file, read, bytes| Ok(file.decoded(read, bytes)?.icon.clone()))).map_err(|e| e.to_string())
}

/// Names as written in the file, which is what rust_g returns.
pub(crate) fn disk_state_names(path: &str) -> Vec<String> {
    FILES.with(|files| with_file(files, path, true, || dm::dmi::read_png(resolve_icon_disk_path(path)?.as_ref()),
        |file, _, _| Ok(file.meta.states.iter().map(|s| dm::dmi::escape_name(&s.name)).collect()))).unwrap_or_default()
}


#[cfg(test)]
pub fn write_dmi(path: &Path, icon: &Icon) -> Result<(), String> {
    let png = encode_dmi(icon)?;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(path, png).map_err(|e| format!("{}: {e}", path.display()))?;
    invalidate(&path.to_string_lossy());
    Ok(())
}


// ---------------------------------------------------------------------------
// `/icon` objects

use crate::interp::{err, stack_frame, RtResult, Vm};
use crate::value::{ObjId, ResourceFile, Value};

fn render_slot(key: &FrameDigest) -> usize {
    usize::from(u16::from_le_bytes([key[0], key[1]])) % RENDER_CACHE_SIZE
}

fn cached_render(slot: usize, key: &FrameDigest, root: &Path) -> Option<String> {
    RENDERS.with_borrow(|renders| {
        renders[slot].as_ref().and_then(|(k, path)| {
            (k == key && root.join(path).is_file()).then(|| path.clone())
        })
    })
}

/// Where generated icons go (relative to the game directory), named by content.
pub const GENERATED_DIR: &str = "data/dmrun-rsc";
pub(crate) const INLINE_ICON_HEAD: &str = r#"<img class="icon dmrun-inline-icon" src="/rsc/"#;
pub(crate) const INLINE_ICON_TAIL: &str = r#"" alt="">"#;

pub(crate) fn generated_resource_name(path: &str) -> Option<&str> {
    path.strip_prefix(GENERATED_DIR)?.strip_prefix('/')
}

/// The digest always covers the file. Icons that only differ in a delay the export omits also need the render key.
pub(crate) fn rendered_path(png: &[u8], private_delay_key: Option<&[u8; 32]>) -> String {
    let digest = crate::natives::hash("md5", png).unwrap_or_default();
    match private_delay_key {
        Some(key) => {
            let delays = crate::natives::hash("md5", key).unwrap_or_default();
            format!("{GENERATED_DIR}/{digest}-delay-{delays}.dmi")
        }
        None => format!("{GENERATED_DIR}/icon-{digest}.dmi"),
    }
}

/// An `/icon` datum's pixels: still just "that file (state, dir, frame)"
/// until an operation needs pixels.
#[derive(Clone)]
pub enum IconSrc {
    Lazy { file: ResourceFile, state: Option<String>, dir: Option<usize>, frame: Option<usize> },
    Data(Rc<Icon>),
}

#[derive(Clone)]
pub struct IconObj {
    pub src: IconSrc,
    /// The resource this was last rendered to (cleared by any change).
    pub rendered: Option<Value>,
    // A blank-origin datum reports zero size until its contents are serialized.
    unresolved_size: bool,
}

impl IconObj {
    /// The same resource render_icon_resource can return without rendering.
    /// A mutation clears rendered before the edited pixels can be observed.
    pub(crate) fn ready_resource(&self) -> Option<&ResourceFile> {
        match (&self.rendered, &self.src) {
            (Some(Value::Resource(file)), _) | (None, IconSrc::Lazy { file, state: None, dir: None, frame: None }) => Some(file),
            _ => None,
        }
    }
}

fn a(args: &[Value], i: usize) -> Value {
    args.get(i).cloned().unwrap_or(Value::Null)
}

#[inline]
fn has_icon_ext(path: &str) -> bool {
    let Some((_, ext)) = path.rsplit_once('.') else {
        return false;
    };
    ext.eq_ignore_ascii_case("dmi")
        || ext.eq_ignore_ascii_case("png")
        || ext.eq_ignore_ascii_case("gif")
}

fn n(args: &[Value], i: usize, d: f32) -> f32 {
    match args.get(i) {
        Some(Value::Num(x)) => *x,
        _ => d,
    }
}

impl Vm {
    pub fn type_path_of(&self, v: &Value) -> Option<&'static str> {
        let o = self.obj(v.as_ref()?)?;
        Some(self.type_path(o.ty))
    }

    pub fn is_icon_obj(&self, v: &Value) -> Option<ObjId> {
        let id = v.as_ref()?;
        let o = self.obj(id)?;
        (self.type_path(o.ty) == "/icon").then_some(id)
    }

    /// The pixel source a value denotes: an /icon, a file, or an atom/image's icon.
    fn icon_src_of(&mut self, v: &Value) -> Option<IconSrc> {
        match v {
            Value::Icon(id) => self.ext.icons.get(id).map(|i| i.src.clone()),
            Value::Resource(r) => Some(IconSrc::Lazy { file: r.normalized(), state: None, dir: None, frame: None }),
            Value::Text(t) => {
                let f = t.flat().replace('\\', "/");
                has_icon_ext(&f).then_some(IconSrc::Lazy { file: f.into(), state: None, dir: None, frame: None })
            }
            Value::Ref(id) => {
                if self.is_icon_obj(v).is_some() {
                    return self.ext.icons.get(id).map(|i| i.src.clone());
                }
                let icon = self.obj(*id)?.vars.get_sym(crate::interp::sym::ICON).cloned()?;
                if matches!(icon, Value::Ref(_)) && self.is_icon_obj(&icon).is_none() {
                    return None;
                }
                self.icon_src_of(&icon)
            }
            _ => None,
        }
    }

    /// Resolve the appearance and freeze one frame at interpolation time.
    pub(crate) fn inline_icon_frame(&mut self, value: &Value) -> Option<String> {
        let (state, dir) = self.inline_icon_appearance(value)?;
        let src = self.icon_src_of(value)?;
        let icon = self.materialize(&src);
        let sprite = icon.state(&state).or_else(|| icon.state(""))
            .or_else(|| icon.states.first().map(|(_, sprite)| sprite))?;
        let frame = sprite.at(dir_index(dir), 0);
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(b"inline PNG");
        hash.update(sprite.w.to_le_bytes());
        hash.update(sprite.h.to_le_bytes());
        hash.update(frame_digest(frame));
        let key: FrameDigest = hash.finalize().into();
        let slot = render_slot(&key);
        if let Some(path) = cached_render(slot, &key, &self.rsc_root) {
            return Some(path);
        }
        let png = lodepng::encode32(frame.as_slice(), sprite.w as usize, sprite.h as usize).ok()?;
        let digest = crate::natives::hash("md5", &png)?;
        let path = format!("{GENERATED_DIR}/icon-{digest}.png");
        let destination = self.rsc_root.join(&path);
        if !destination.is_file() {
            use std::io::Write;
            let dir = destination.parent()?;
            std::fs::create_dir_all(dir).ok()?;
            let mut file = tempfile::NamedTempFile::new_in(dir).ok()?;
            file.write_all(&png).ok()?;
            if let Err(error) = file.persist_noclobber(&destination) {
                if error.error.kind() != std::io::ErrorKind::AlreadyExists { return None; }
            }
        }
        RENDERS.with_borrow_mut(|renders| renders[slot] = Some((key, path.clone())));
        Some(path)
    }

    pub(crate) fn inline_icon_appearance(&self, value: &Value) -> Option<(String, i32)> {
        use crate::interp::{sym, tflags};
        match value {
            Value::Icon(_) | Value::Resource(_) => Some((String::new(), 2)),
            Value::Ref(_) if self.is_icon_obj(value).is_some() => Some((String::new(), 2)),
            Value::Ref(id) => {
                let object = self.obj(*id)?;
                if !object.kind.is_atom() && !self.has_type_flag(object.ty, tflags::IMAGE) {
                    return None;
                }
                let state = match object.vars.get_sym(sym::ICON_STATE) {
                    Some(Value::Text(text)) => text.as_str().to_owned(),
                    _ => String::new(),
                };
                let dir = object.vars.get_sym(sym::DIR).and_then(Value::as_num).unwrap_or(2.0) as i32;
                Some((state, dir))
            }
            _ => None,
        }
    }

    /// `icon(file_or_icon, icon_state, dir, frame, moving)` into the new /icon `id`.
    pub fn icon_init(&mut self, id: ObjId, args: &[Value]) -> RtResult<()> {
        // A blank `new /icon` is 0x0, and stays so in Width()/Height() (BYOND).
        let input = args.first().and_then(|v| self.icon_src_of(v));
        let unresolved_size = input.is_none()
            || args
                .first()
                .and_then(|v| match v {
                    Value::Icon(id) | Value::Ref(id) => self.ext.icons.get(id),
                    _ => None,
                })
                .is_some_and(|i| i.unresolved_size);
        let mut src = input.unwrap_or_else(|| {
            let (w, h) = self.world_icon_size();
            IconSrc::Data(Rc::new(Icon {
                w: w.into(),
                h: h.into(),
                states: Vec::new(),
            }))
        });
        let state = match a(args, 1) {
            Value::Text(t) => Some(t.flat().to_string()),
            _ => None,
        };
        let dir = match a(args, 2) {
            Value::Num(d) if d > 0.0 => Some(dir_index(d as i32)),
            _ => None,
        };
        let frame = match a(args, 3) {
            Value::Num(f) => icon_frame(f),
            _ => None,
        };
        let moving = args
            .get(4)
            .filter(|v| !matches!(v, Value::Null))
            .map(Value::truthy);
        if state.is_some() || dir.is_some() || frame.is_some() || moving.is_some() {
            src = match src {
                IconSrc::Lazy {
                    file,
                    state: None,
                    dir: None,
                    frame: None,
                } if moving.is_none() => IconSrc::Lazy {
                    file,
                    state,
                    dir,
                    frame,
                },
                other => {
                    let icon = self.materialize(&other);
                    IconSrc::Data(Rc::new(icon.select(state.as_deref(), dir, frame, moving)))
                }
            };
        }
        // Keep the plain vars too: older code reads the file and state from them.
        let (file, st) = match &src {
            IconSrc::Lazy { file, state, .. } => (Value::Resource(file.clone()), state.clone()),
            IconSrc::Data(_) => (Value::Null, None),
        };
        if let Some(o) = self.obj_mut(id) {
            o.vars.insert_sym(crate::interp::sym::ICON, file);
            o.vars.insert_sym(crate::interp::sym::ICON_STATE, st.map(|s| Value::str(&s)).unwrap_or(Value::Null));
        }
        self.remove_icon_obj(id);
        if let IconSrc::Lazy { file: ResourceFile::Filesystem(file), .. } = &src {
            self.ext.icon_file_refs.entry(file.to_string()).or_default().insert(id);
        }
        self.ext.icons.insert(
            id,
            IconObj {
                src,
                rendered: None,
                unresolved_size,
            },
        );
        Ok(())
    }

    fn materialize(&self, src: &IconSrc) -> Rc<Icon> {
        match src {
            IconSrc::Data(i) => i.clone(),
            IconSrc::Lazy { file, state, dir, frame } => self.with_icon_file(file, |entry, read, bytes| {
                let decoded = entry.decoded(read, bytes)?;
                Ok(decoded.select(state.as_deref(), *dir, *frame))
            }).unwrap_or_else(|_| Rc::new(Icon { w: 32, h: 32, states: Vec::new() })),
        }
    }

    /// Return cached `(width, height)` for an `icon` var value without decoding pixel data.
    pub(crate) fn icon_val_size_fast(&self, icon_val: &Value) -> Option<(u32, u32)> {
        match icon_val {
            Value::Null => None,
            Value::Resource(file) => self.icon_file_size_fast(file),
            Value::Icon(id) => self.icon_obj_size_fast(*id),
            Value::Ref(id) => {
                if self.ext.icons.contains_key(id) {
                    return self.icon_obj_size_fast(*id);
                }
                let inner = self.obj(*id)?.vars.get_sym(crate::interp::sym::ICON)?;
                match inner {
                    Value::Resource(file) => self.icon_file_size_fast(file),
                    Value::Icon(inner_id) => self.icon_obj_size_fast(*inner_id),
                    _ => None,
                }
            }
            Value::Text(t) => {
                let s = t.as_str();
                if !has_icon_ext(s) {
                    return None;
                }
                let rf = if s.contains('\\') {
                    ResourceFile::Filesystem(s.replace('\\', "/").into())
                } else {
                    ResourceFile::Filesystem(s.into())
                };
                self.icon_file_size_fast(&rf)
            }
            _ => None,
        }
    }

    fn icon_obj_size_fast(&self, id: ObjId) -> Option<(u32, u32)> {
        let icon = self.ext.icons.get(&id)?;
        if icon.unresolved_size {
            return None;
        }
        match &icon.src {
            IconSrc::Data(data) => Some((data.w, data.h)),
            IconSrc::Lazy { file, .. } => self.icon_file_size_fast(file),
        }
    }

    pub(crate) fn icon_file_size_fast(&self, file: &ResourceFile) -> Option<(u32, u32)> {
        let overlay = crate::standby::overlay_active();
        if !overlay {
            let epoch = icon_cache_epoch();
            if self.ext.icon_size_cache_epoch.get() != epoch {
                self.ext.icon_size_cache.borrow_mut().clear();
                self.ext.icon_size_cache_epoch.set(epoch);
            }
            if let Some(&cached) = self.ext.icon_size_cache.borrow().get(file) {
                return cached;
            }
        }
        let size = self.probe_icon_file_size(file);
        if !overlay {
            self.ext.icon_size_cache.borrow_mut().insert(file.clone(), size);
        }
        size
    }

    fn probe_icon_file_size(&self, file: &ResourceFile) -> Option<(u32, u32)> {
        let normalized_owned;
        let normalized = if file.contains('\\') {
            normalized_owned = file.normalized();
            &normalized_owned
        } else {
            file
        };
        let load_size = |rf: &ResourceFile| -> std::io::Result<(u32, u32)> {
            match rf {
                ResourceFile::Cached(_) => with_file_fast(
                    &self.ext.cached_icon_files,
                    rf,
                    false,
                    || self.read_resource_limited(rf, dm::dmi::MAX_PNG_BYTES),
                    |entry, _, _| Ok(entry.size()),
                ),
                ResourceFile::Filesystem(_) => FILES.with(|files| {
                    with_file_fast(
                        files,
                        rf,
                        true,
                        || dm::dmi::read_png(resolve_icon_disk_path(rf.as_ref())?.as_ref()),
                        |entry, _, _| Ok(entry.size()),
                    )
                }),
            }
        };
        if let Ok(size) = load_size(normalized) {
            return Some(size);
        }
        let skip_disk = matches!(normalized, ResourceFile::Cached(_)) && self.compiled_resources.is_some();
        if !skip_disk && !self.rsc_root.as_os_str().is_empty() {
            let rel = Path::new(normalized.as_ref());
            if !rel.is_absolute() {
                let rooted = ResourceFile::Filesystem(
                    self.rsc_root.join(rel).to_string_lossy().into_owned().into(),
                );
                if let Ok(size) = load_size(&rooted) {
                    return Some(size);
                }
            }
        }
        None
    }

    pub(crate) fn can_decode_icon_file(&self, file: &ResourceFile) -> bool {
        self.decoded_icon_file_fast(file).is_some()
    }

    fn decoded_icon_file_fast(&self, file: &ResourceFile) -> Option<Rc<DecodedFile>> {
        let normalized_owned;
        let normalized = if file.contains('\\') {
            normalized_owned = file.normalized();
            &normalized_owned
        } else {
            file
        };
        let load = |rf: &ResourceFile| -> std::io::Result<Rc<DecodedFile>> {
            match rf {
                ResourceFile::Cached(_) => with_file_fast(
                    &self.ext.cached_icon_files,
                    rf,
                    false,
                    || self.read_resource_limited(rf, dm::dmi::MAX_PNG_BYTES),
                    |entry, read, bytes| entry.decoded(read, bytes),
                ),
                ResourceFile::Filesystem(_) => FILES.with(|files| {
                    with_file_fast(
                        files,
                        rf,
                        true,
                        || dm::dmi::read_png(resolve_icon_disk_path(rf.as_ref())?.as_ref()),
                        |entry, read, bytes| entry.decoded(read, bytes),
                    )
                }),
            }
        };
        if let Ok(decoded) = load(normalized) {
            return Some(decoded);
        }
        let skip_disk = matches!(normalized, ResourceFile::Cached(_)) && self.compiled_resources.is_some();
        if !skip_disk && !self.rsc_root.as_os_str().is_empty() {
            let rel = Path::new(normalized.as_ref());
            if !rel.is_absolute() {
                let rooted = ResourceFile::Filesystem(
                    self.rsc_root.join(rel).to_string_lossy().into_owned().into(),
                );
                if let Ok(decoded) = load(&rooted) {
                    return Some(decoded);
                }
            }
        }
        None
    }

    fn sprite_alpha_mask(sp: &Sprite, dir: i32, frame: usize) -> Option<Rc<AlphaMask>> {
        if sp.dirs == 0 || sp.frames == 0 || sp.images.is_empty() {
            return None;
        }
        let d_idx = dir_index(dir);
        let d = if d_idx < sp.dirs { d_idx } else { 0 };
        let f = frame.saturating_sub(1);
        if f >= sp.frames {
            return None;
        }
        frame_alpha_mask(&sp.images[f * sp.dirs + d], sp.w, sp.h)
    }

    fn lazy_alpha_mask(
        &self,
        file: &ResourceFile,
        lazy: (Option<&str>, Option<usize>, Option<usize>),
        state: &str,
        dir: i32,
        frame: usize,
    ) -> Option<Rc<AlphaMask>> {
        let (lazy_state, lazy_dir, lazy_frame) = lazy;
        let decoded = self.decoded_icon_file_fast(file)?;
        if lazy_state.is_none() && lazy_dir.is_none() && lazy_frame.is_none() {
            let sp = decoded.state(state)?;
            return Self::sprite_alpha_mask(sp, dir, frame);
        }
        // Preserve exact `Icon::select` semantics for lazy `/icon` selections.
        let sp = match lazy_state {
            Some(ls) => match decoded.state(ls) {
                Some(sp) => {
                    if !state.is_empty() {
                        return None;
                    }
                    sp
                }
                None => {
                    // Missing state selector leaves the source icon intact.
                    return Self::sprite_alpha_mask(decoded.state(state)?, dir, frame);
                }
            },
            None => decoded.state(state)?,
        };
        if sp.dirs == 0 || sp.frames == 0 || sp.images.is_empty() {
            return None;
        }
        let d = match lazy_dir {
            Some(ld) => {
                if ld >= sp.dirs { return None; }
                ld
            }
            None => {
                let d_idx = dir_index(dir);
                if d_idx < sp.dirs { d_idx } else { 0 }
            }
        };
        let f = match lazy_frame {
            Some(lf) => {
                if lf >= sp.frames || frame.saturating_sub(1) > 0 {
                    return None;
                }
                lf
            }
            None => {
                let f = frame.saturating_sub(1);
                if f >= sp.frames { return None; }
                f
            }
        };
        frame_alpha_mask(&sp.images[f * sp.dirs + d], sp.w, sp.h)
    }

    /// Resolve a cached 1-bit `AlphaMask` for `(icon_val, state, dir, frame)` (1-based `frame`),
    /// falling back to `dir = 0` (SOUTH) when `dir_index(dir) >= sp.dirs`, with zero disk
    /// syscalls on repeated queries of cached files.
    pub(crate) fn alpha_mask_for(
        &self,
        icon_val: &Value,
        state: &str,
        dir: i32,
        frame: usize,
    ) -> Option<Rc<AlphaMask>> {
        match icon_val {
            Value::Resource(file) => self.lazy_alpha_mask(file, (None, None, None), state, dir, frame),
            Value::Icon(id) => match &self.ext.icons.get(id)?.src {
                IconSrc::Data(icon) => Self::sprite_alpha_mask(icon.state(state)?, dir, frame),
                IconSrc::Lazy { file, state: ls, dir: ld, frame: lf } => {
                    self.lazy_alpha_mask(file, (ls.as_deref(), *ld, *lf), state, dir, frame)
                }
            },
            Value::Text(t) => {
                let s = t.as_str();
                if !has_icon_ext(s) {
                    return None;
                }
                let normalized = if s.contains('\\') {
                    ResourceFile::Filesystem(s.replace('\\', "/").into())
                } else {
                    ResourceFile::Filesystem(s.into())
                };
                self.lazy_alpha_mask(&normalized, (None, None, None), state, dir, frame)
            }
            Value::Ref(id) => {
                if self.is_icon_obj(icon_val).is_some() {
                    return match &self.ext.icons.get(id)?.src {
                        IconSrc::Data(icon) => Self::sprite_alpha_mask(icon.state(state)?, dir, frame),
                        IconSrc::Lazy { file, state: ls, dir: ld, frame: lf } => {
                            self.lazy_alpha_mask(file, (ls.as_deref(), *ld, *lf), state, dir, frame)
                        }
                    };
                }
                let icon = self.obj(*id)?.vars.get_sym(crate::interp::sym::ICON)?;
                if matches!(icon, Value::Ref(_)) && self.is_icon_obj(icon).is_none() {
                    return None;
                }
                self.alpha_mask_for(icon, state, dir, frame)
            }
            _ => None,
        }
    }

    fn with_icon_file<T>(&self, file: &ResourceFile, run: impl FnOnce(
        &LoadedFile, &dyn Fn() -> std::io::Result<Vec<u8>>, Option<&[u8]>
    ) -> std::io::Result<T>) -> std::io::Result<T> {
        match file {
            ResourceFile::Cached(_) => with_file_fast(&self.ext.cached_icon_files, file, false, || self.read_resource_limited(file, dm::dmi::MAX_PNG_BYTES), run),
            ResourceFile::Filesystem(rel) => {
                let disk_path = self.resolve_prompt_fs_path(rel.as_ref());
                let disk_key = disk_path.to_string_lossy();
                FILES.with(|files| with_file_fast(files, disk_key.as_ref(), true,
                    || dm::dmi::read_png(resolve_icon_disk_path(disk_key.as_ref())?.as_ref()), run))
            }
        }
    }

    fn source_names(&self, src: &IconSrc) -> Vec<String> {
        match src {
            IconSrc::Data(i) => i.names().cloned().collect(),
            IconSrc::Lazy { file, state, dir, frame } => self.with_icon_file(file,
                |entry, _, _| Ok(entry.names(state.as_deref(), *dir, *frame))).unwrap_or_default(),
        }
    }

    /// Whether `file` is a readable DMI whose state table contains `state`.
    /// Returns `None` when the file is unavailable or has no DMI state metadata
    /// (such as a plain PNG or a synthetic test resource path).
    pub(crate) fn dmi_has_state(&self, file: &ResourceFile, state: &str) -> Option<bool> {
        let check = |entry: &LoadedFile| -> std::io::Result<Option<bool>> {
            if entry.generated.as_ref().is_some_and(|g| g.delays.is_empty()) {
                return Ok(Some(false));
            }
            if entry.meta.states.is_empty() {
                return Ok(None);
            }
            Ok(Some(entry.has_state_name(state)))
        };
        let normalized = file.normalized();
        if let Ok(result) = self.with_icon_file(&normalized, |entry, _, _| check(entry)) {
            return result;
        }
        let rel = Path::new(normalized.as_ref());
        if !rel.is_absolute() && !self.rsc_root.as_os_str().is_empty() {
            let rooted = ResourceFile::Filesystem(self.rsc_root.join(rel).to_string_lossy().into_owned().into());
            if let Ok(result) = self.with_icon_file(&rooted, |entry, _, _| check(entry)) {
                return result;
            }
        }
        None
    }

    /// Snapshot lazy icon objects before their backing file is overwritten or deleted.
    pub fn snapshot_file_icons(&mut self, file: &str) {
        let ids = self.ext.icon_file_refs.remove(file).unwrap_or_default();
        for id in ids {
            let src = match self.ext.icons.get(&id) {
                Some(IconObj { src: src @ IconSrc::Lazy { file: path, .. }, .. }) if path.as_ref() == file => src.clone(),
                _ => continue,
            };
            let icon = self.materialize(&src);
            if let Some(object) = self.ext.icons.get_mut(&id) {
                object.src = IconSrc::Data(icon);
                object.rendered = None;
            }
        }
    }

    /// Remove an icon object and prune its reverse file-ref entry so deleted
    /// lazy icons cannot leak ObjIds into `vm.ext.icon_file_refs`.
    pub(crate) fn remove_icon_obj(&mut self, id: ObjId) {
        if let Some(icon_obj) = self.ext.icons.remove(&id) {
            if let IconSrc::Lazy { file: ResourceFile::Filesystem(file), .. } = icon_obj.src {
                self.prune_icon_file_ref(file.as_ref(), id);
            }
        }
    }

    fn prune_icon_file_ref(&mut self, file: &str, id: ObjId) {
        if let Some(ids) = self.ext.icon_file_refs.get_mut(file) {
            ids.remove(&id);
            if ids.is_empty() {
                self.ext.icon_file_refs.remove(file);
            }
        }
    }

    /// The icon's pixels, loaded if needed; marks it changed.
    fn icon_mut(&mut self, id: ObjId) -> &mut Icon {
        if !self.ext.icons.contains_key(&id) {
            self.ext.icons.insert(
                id,
                IconObj {
                    src: IconSrc::Data(Rc::new(Icon {
                        w: 32,
                        h: 32,
                        states: Vec::new(),
                    })),
                    rendered: None,
                    unresolved_size: false,
                },
            );
        }
        if let Some(IconObj { src: src @ IconSrc::Lazy { .. }, .. }) = self.ext.icons.get(&id) {
            let lazy_file = match src {
                IconSrc::Lazy { file: ResourceFile::Filesystem(file), .. } => Some(file.clone()),
                _ => None,
            };
            let icon = self.materialize(src);
            self.ext.icons.get_mut(&id).unwrap().src = IconSrc::Data(icon);
            if let Some(file) = lazy_file {
                self.prune_icon_file_ref(file.as_ref(), id);
            }
        }
        let o = self.ext.icons.get_mut(&id).unwrap();
        o.rendered = None;
        match &mut o.src {
            IconSrc::Data(i) => Rc::make_mut(i),
            IconSrc::Lazy { .. } => unreachable!(),
        }
    }

    fn icon_ref(&self, id: ObjId) -> Rc<Icon> {
        match self.ext.icons.get(&id) {
            Some(o) => self.materialize(&o.src),
            None => Rc::new(Icon { w: 32, h: 32, states: Vec::new() }),
        }
    }

    /// A file resource showing this /icon: the original file when untouched,
    /// otherwise a generated DMI named by its content.
    pub fn icon_resource(&mut self, id: ObjId) -> Value {
        let file = self.render_icon_resource(id);
        if let Some(icon) = self.ext.icons.get_mut(&id) {
            icon.unresolved_size = false;
        }
        file
    }

    fn render_icon_resource(&mut self, id: ObjId) -> Value {
        let Some(o) = self.ext.icons.get(&id) else {
            return self.obj(id).and_then(|o| o.vars.get_sym(crate::interp::sym::ICON)).cloned().unwrap_or(Value::Null);
        };
        if let Some(r) = &o.rendered {
            return r.clone();
        }
        if let Some(file) = o.ready_resource() { return Value::Resource(file.clone()); }
        let icon = self.materialize(&o.src);
        let key = icon.render_key();
        let has_private_delay = icon.single_frame_delays().next().is_some();
        let slot = render_slot(&key);
        let cached = cached_render(slot, &key, Path::new(""));
        let (path, encoded) = if let Some(path) = cached {
            (path, None)
        } else {
            let Ok(png) = encode_dmi(&icon) else {
                self.ext.icons.get_mut(&id).unwrap().rendered = Some(Value::Null);
                return Value::Null;
            };
            let path = rendered_path(&png, has_private_delay.then_some(&key));
            if !Path::new(&path).exists() {
                if self.standby_mode && crate::standby::overlay_active() {
                    if let Some(staged) = crate::standby::overlay_write_path(Path::new(&path)) {
                        let _ = std::fs::write(&staged, &png);
                    }
                } else {
                    let _ = std::fs::create_dir_all(GENERATED_DIR);
                    let _ = std::fs::write(&path, &png);
                }
            }
            RENDERS.with_borrow_mut(|renders| renders[slot] = Some((key, path.clone())));
            (path, Some(png))
        };
        if has_private_delay || icon.states.is_empty() {
            // An object icon is a live generated resource. Loading an explicitly
            // exported copy from the filesystem still reads just its DMI fields.
            let mut files = self.ext.cached_icon_files.borrow_mut();
            if let std::collections::hash_map::Entry::Vacant(slot) = files.entry(path.clone()) {
                if let Some(png) = encoded.or_else(|| encode_dmi(&icon).ok()) {
                    if let Ok(meta) = read_layout(&png) {
                        slot.insert(LoadedFile {
                            id: next_loaded_file_id(),
                            meta,
                            stamp: None,
                            checked_at: Cell::new(None),
                            slot: Cell::default(),
                            generated: Some(GeneratedSource {
                                png, size: (icon.w, icon.h), delays: icon.states.iter().map(|(_, s)| s.delays.clone()).collect(),
                            }),
                            state_index: std::cell::OnceCell::new(),
                        });
                    }
                }
            }
        }
        let r = Value::cached_resource(path);
        let object = self.ext.icons.get_mut(&id).unwrap();
        object.rendered = Some(r.clone());
        r
    }

    /// What an `icon` var stores for this value: /icon objects become files,
    /// as BYOND turns them into cache resources on assignment.
    pub fn icon_var_value(&mut self, v: Value) -> Value {
        if let Value::Resource(path) = &v {
            return Value::Resource(path.normalized());
        }
        if let Value::Icon(id) = v {
            return self.render_icon_resource(id);
        }
        match self.is_icon_obj(&v) {
            Some(id) => self.render_icon_resource(id),
            None => v,
        }
    }

    /// Icon arithmetic creates a new image; a resource operand yields a
    /// primitive icon value, while an /icon operand yields an /icon datum.
    pub fn icon_arithmetic(&mut self, left: &Value, right: &Value, op: dm::ast::BinaryOp) -> Option<RtResult<Value>> {
        if !matches!(left, Value::Resource(_) | Value::Icon(_)) && self.is_icon_obj(left).is_none() {
            return None;
        }
        Some((|| {
            let ty = self.find_type("/icon").ok_or_else(|| crate::interp::RtError { msg: "no builtin type /icon".into(), ..Default::default() })?;
            let id = self.instantiate(ty)?;
            self.icon_init(id, &[left.clone()])?;
            self.icon_arithmetic_in_place(id, right, op)?;
            if matches!(left, Value::Ref(_)) {
                Ok(Value::Ref(id))
            } else {
                // Primitive Value::Icon values from resource arithmetic are not `/icon` datums.
                self.objs.unmark_datum(id);
                Ok(Value::Icon(id))
            }
        })())
    }

    pub fn icon_arithmetic_in_place(&mut self, id: ObjId, right: &Value, op: dm::ast::BinaryOp) -> RtResult<()> {
        let multiply = op == dm::ast::BinaryOp::Mul;
        if let Value::Num(factor) = right {
            if multiply {
                self.icon_mut(id)
                    .for_each(|s| s.set_intensity([*factor; 3]));
                return Ok(());
            }
        }
        let valid = match right {
            Value::Text(t) => parse_color(&t.flat()).is_some(),
            Value::Resource(_) | Value::Icon(_) => true,
            _ => self.is_icon_obj(right).is_some(),
        };
        if !valid { return crate::interp::err("invalid icon arithmetic operand"); }
        self.icon_method(id, "Blend", &[right.clone(), Value::Num(if multiply { 2.0 } else { 0.0 })])?;
        Ok(())
    }

    pub fn icon_state_names(&mut self, v: &Value) -> Option<Vec<String>> {
        let src = self.icon_src_of(v)?;
        Some(self.source_names(&src))
    }

    /// Methods of /icon.
    pub fn icon_method(&mut self, id: ObjId, name: &str, args: &[Value]) -> RtResult<Value> {
        Ok(match name {
            "New" => {
                self.icon_init(id, args)?;
                Value::Null
            }
            "IconStates" => {
                let names = self.ext.icons.get(&id).map(|i| self.source_names(&i.src)).unwrap_or_default();
                Value::list(names.iter().map(|n| Value::str(n)).collect())
            }
            "Width" | "Height" if self.ext.icons.get(&id).is_some_and(|i| i.unresolved_size) => {
                Value::Num(0.0)
            }
            "Size" if self.ext.icons.get(&id).is_some_and(|i| i.unresolved_size) => {
                self.new_vector([0.0, 0.0, 0.0], 2)?
            }
            "Width" | "Height" | "Size" => {
                let size = match self.ext.icons.get(&id).map(|obj| &obj.src) {
                    Some(IconSrc::Data(icon)) => (icon.w, icon.h),
                    Some(IconSrc::Lazy { file, .. }) => self.with_icon_file(file, |entry, _, _| Ok(entry.size())).unwrap_or((32, 32)),
                    None => (32, 32),
                };
                if name == "Size" {
                    self.new_vector([size.0 as f32, size.1 as f32, 0.0], 2)?
                } else {
                    Value::Num(if name == "Width" { size.0 } else { size.1 } as f32)
                }
            }
            "Blend" => {
                let other = a(args, 0);
                let mode = Blend::from_num(n(args, 1, 0.0));
                let (x, y) = (n(args, 2, 1.0) as i32, n(args, 3, 1.0) as i32);
                if let Value::Text(t) = &other {
                    if let Some(c) = parse_color(&t.flat()) {
                        let op = PixelOp::Tint(mode, [c.r, c.g, c.b, c.a]);
                        self.icon_mut(id).for_each(|s| {
                            for frame in &mut s.images {
                                transform_frame(frame, s.w, op, None, |frame| {
                                    for pixel in writable_pixels(frame) {
                                        *pixel = blend_color(*pixel, c, mode);
                                    }
                                });
                            }
                        });
                        return Ok(Value::Null);
                    }
                }
                let Some(src) = self.icon_src_of(&other) else { return Ok(Value::Null) };
                let o = self.materialize(&src);
                let me = self.icon_mut(id);
                me.blend_icon(&o, mode, x, y);
                Value::Null
            }
            "Scale" => {
                let raw_w = n(args, 0, 0.0) as i32;
                let raw_h = n(args, 1, 0.0) as i32;
                if !(1..=MAX_SIDE).contains(&raw_w) || !(1..=MAX_SIDE).contains(&raw_h) {
                    return self.bad_icon_operation(id, name);
                }
                let (w, h) = (raw_w as u32, raw_h as u32);
                let me = self.icon_mut(id);
                me.for_each(|s| s.scale(w, h));
                me.w = w;
                me.h = h;
                Value::Null
            }
            "Crop" => {
                let ((x, w), (y, h)) = (crop_side(n(args, 0, 0.0), n(args, 2, 0.0)), crop_side(n(args, 1, 0.0), n(args, 3, 0.0)));
                if w > MAX_SIDE || h > MAX_SIDE {
                    return self.bad_icon_operation(id, name);
                }
                let me = self.icon_mut(id);
                me.for_each(|s| s.crop(x, y, x + w - 1, y + h - 1));
                (me.w, me.h) = (w as u32, h as u32);
                Value::Null
            }
            "Shift" => {
                let (dir, off, wrap) = (n(args, 0, 2.0) as i32, n(args, 1, 0.0) as i32, a(args, 2).truthy());
                self.icon_mut(id).for_each(|s| s.shift(dir, off, wrap));
                Value::Null
            }
            "Turn" => {
                let angle = n(args, 0, 0.0);
                self.icon_mut(id).for_each(|s| s.turn(angle));
                Value::Null
            }
            "Flip" => {
                let dir = n(args, 0, 4.0) as i32;
                self.icon_mut(id).for_each(|s| s.flip(dir));
                Value::Null
            }
            "ChangeOpacity" => {
                let f = n(args, 0, 1.0);
                self.icon_mut(id).for_each(|s| {
                    s.map_pixels(|p| {
                        RGBA::new(p.r, p.g, p.b, (f64::from(p.a) * f64::from(f)).round() as u8)
                    })
                });
                Value::Null
            }
            "SetIntensity" => {
                let r = n(args, 0, 0.0);
                let (g, b) = (n(args, 1, r), n(args, 2, r));
                self.icon_mut(id).for_each(|s| s.set_intensity([r, g, b]));
                Value::Null
            }
            "SwapColor" => {
                let from = if matches!(a(args, 0), Value::Null) {
                    Some(CLEAR)
                } else {
                    parse_color(&self.flat(&a(args, 0)))
                };
                let to = match a(args, 1) {
                    Value::Null => Some(CLEAR),
                    v => parse_color(&self.flat(&v)),
                };
                let from_alpha = matches!(a(args, 0), Value::Null)
                    || matches!(&a(args, 0), Value::Text(t) if matches!(t.flat().len(), 5 | 9));
                if let (Some(f), Some(t)) = (from, to) {
                    self.icon_mut(id)
                        .for_each(|s| s.map_pixels(|p| swap_color(p, f, t, from_alpha)));
                }
                Value::Null
            }
            "MapColors" => {
                let m = self.color_matrix_args(args);
                self.icon_mut(id).for_each(|s| s.map_pixels(|p| apply_matrix(p, &m)));
                Value::Null
            }
            "DrawBox" => {
                let c = match a(args, 0) {
                    Value::Null => CLEAR,
                    v => parse_color(&self.flat(&v)).unwrap_or(CLEAR),
                };
                let (x1, y1) = (n(args, 1, 0.0) as i32, n(args, 2, 0.0) as i32);
                let (x2, y2) = (n(args, 3, x1 as f32) as i32, n(args, 4, y1 as f32) as i32);
                let (lx, hx, ly, hy) = (x1.min(x2), x1.max(x2), y1.min(y2), y1.max(y2));
                self.icon_mut(id).for_each(|s| {
                    let (w, h) = (s.w as i32, s.h as i32);
                    for img in &mut s.images {
                        let img = writable_pixels(img);
                        for by in ly.max(1)..=hy.min(h) {
                            for bx in lx.max(1)..=hx.min(w) {
                                img[((h - by) * w + bx - 1) as usize] = c;
                            }
                        }
                    }
                });
                Value::Null
            }
            "GetPixel" => {
                let (x, y) = (n(args, 0, 1.0) as i32, n(args, 1, 1.0) as i32);
                let state = match a(args, 2) {
                    Value::Text(t) => Some(t.flat().to_string()),
                    _ => None,
                };
                let facing = n(args, 3, 2.0) as i32;
                if facing > 0 && !matches!(facing, 1 | 2 | 4 | 5 | 6 | 8 | 9 | 10) {
                    return Ok(Value::Null);
                }
                let dir = dir_index(facing);
                let frame = (n(args, 4, 1.0).max(1.0) as usize) - 1;
                let icon = self.icon_ref(id);
                let sp = match &state {
                    Some(s) => icon.state(s),
                    None => icon.state("").or(icon.states.first().map(|(_, s)| s)),
                };
                match sp {
                    Some(sp) if dir < sp.dirs && frame < sp.frames && x >= 1 && y >= 1 && x <= sp.w as i32 && y <= sp.h as i32 => {
                        let p = sp.images[frame * sp.dirs + dir][((sp.h as i32 - y) * sp.w as i32 + x - 1) as usize];
                        if p.a == 0 {
                            Value::Null
                        } else {
                            Value::str(&color_text(p))
                        }
                    }
                    _ => Value::Null,
                }
            }
            "Insert" => {
                let Some(src) = self.icon_src_of(&a(args, 0)) else { return Ok(Value::Null) };
                let new = self.materialize(&src);
                let name = match a(args, 1) {
                    Value::Text(t) => t.flat().to_string(),
                    _ => String::new(),
                };
                let dir = n(args, 2, 0.0) as i32;
                let frame = icon_frame(n(args, 3, 0.0));
                let has_states = {
                    let me = self.icon_mut(id);
                    me.insert(
                        &new,
                        &name,
                        (dir > 0).then(|| dir_index(dir)),
                        frame,
                        a(args, 4).truthy(),
                        n(args, 5, 0.0),
                    );
                    !me.states.is_empty()
                };
                if has_states {
                    if let Some(icon) = self.ext.icons.get_mut(&id) {
                        icon.unresolved_size = false;
                    }
                }
                Value::Null
            }
            other => return err(format!("undefined proc or verb /icon/{other}().\n")),
        })
    }

    /// BYOND reports this inside the icon proc, so its caller goes on.
    fn bad_icon_operation(&mut self, id: ObjId, name: &str) -> RtResult<Value> {
        let Some(ty) = self.obj(id).map(|o| o.ty) else { return Ok(Value::Null) };
        let src = Value::Ref(id);
        let mut e = err::<Value>("bad icon operation").unwrap_err();
        let callers = self
            .call_stack
            .iter()
            .rev()
            .take(39)
            .map(|(t, n)| stack_frame(self.type_path(*t), &self.proc_shown_name(*t, n)));
        e.trace = std::iter::once(stack_frame(self.type_path(ty), name)).chain(callers).collect();
        e.origin = self.error_origin(ty, name, &src, &Value::Null);
        e.origin[0] = format!("proc name: {name} (/icon/proc/{name})");
        if self.in_try() {
            return Err(e);
        }
        self.runtime_error(&e, ty, name, &src, &Value::Null);
        Ok(Value::Null)
    }

    /// MapColors() arguments as a 5x4 matrix (rows: r, g, b, a inputs, constant).
    fn color_matrix_args(&self, args: &[Value]) -> ColorMatrix {
        let mut m: ColorMatrix = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0], [0.0; 4]];
        let nums: Vec<f32> = args.iter().filter_map(|v| if let Value::Num(x) = v { Some(*x) } else { None }).collect();
        if nums.len() == args.len() && !args.is_empty() {
            match nums.len() {
                9 | 12 => {
                    for r in 0..3 {
                        for c in 0..3 {
                            m[r][c] = nums[r * 3 + c];
                        }
                    }
                    if nums.len() == 12 {
                        m[4] = [nums[9], nums[10], nums[11], 0.0];
                    }
                }
                16 | 20 => {
                    for r in 0..4 {
                        for c in 0..4 {
                            m[r][c] = nums[r * 4 + c];
                        }
                    }
                    if nums.len() == 20 {
                        m[4] = [nums[16], nums[17], nums[18], nums[19]];
                    }
                }
                _ => {}
            }
            return m;
        }
        // Color strings: rows r, g, b (+ a) (+ constant).
        let cols: Vec<(RGBA, bool)> = args
            .iter()
            .map(|v| {
                let t = self.flat(v).to_string();
                (parse_color(&t).unwrap_or(CLEAR), t.len() == 9 || t.len() == 5)
            })
            .collect();
        let row = |c: RGBA, alpha: bool| [c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0, if alpha { c.a as f32 / 255.0 } else { 0.0 }];
        let has_alpha = cols.iter().any(|(_, a)| *a);
        if has_alpha && cols.len() >= 4 {
            for r in 0..4 {
                m[r] = row(cols[r].0, true);
            }
            if let Some((c, _)) = cols.get(4) {
                m[4] = row(*c, true);
            }
        } else if cols.len() >= 3 {
            for r in 0..3 {
                m[r] = row(cols[r].0, false);
            }
            if let Some((c, _)) = cols.get(3) {
                m[4] = row(*c, false);
            }
        }
        m
    }
}

/// The longest side `Scale` and `Crop` can make.
const MAX_SIDE: i32 = 4096;

/// Where a cropped side starts and how long it is. BYOND keeps 16 bits of a start that is out of range.
fn crop_side(from: f32, to: f32) -> (i32, i32) {
    let whole = |n: f32| if (-2147483648.0..2147483648.0).contains(&n) { n as i32 } else { i32::MIN };
    let (from, to) = (whole(from), whole(to));
    let (low, high) = (from.min(to), from.max(to));
    let len = high.wrapping_sub(low).wrapping_add(1);
    if len > 0 { (low, len) } else { (i32::from(low as i16), (len & 0xFFFF).max(1)) }
}

#[cfg(test)]
mod pixel_tests {
    use super::*;


    #[test]
    fn inline_icons_snapshot_selected_frames_in_both_vm_modes() {
        for bytecode in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let dme = root.path().join("icons.dme");
            std::fs::write(root.path().join("facings.dmi"),
                include_bytes!("../../tests/diff/icons/facings_square.dmi")).unwrap();
            std::fs::write(&dme, r#"
/var/global/datum_html
/var/global/atom_html
/var/global/image_html
/var/global/file_html
/var/global/scaled_html
/obj/test_icon
    icon = 'facings.dmi'
    icon_state = "facings"
    dir = NORTH
/proc/scale_icon(icon/source)
    source.Scale(1, 1)
    return "Say"
/world/New()
    var/icon/I = icon('facings.dmi', "facings", NORTH, 1)
    var/obj/test_icon/O = new
    var/image/P = image('facings.dmi', icon_state = "facings", dir = NORTH)
    datum_html = "\icon[I][scale_icon(I)]"
    atom_html = "\icon[O]Say"
    image_html = "\icon[P]Say"
    file_html = "\icon['facings.dmi']Say"
    scaled_html = "\icon[I]Say"
"#).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
            vm.vm_enabled = bytecode;
            vm.resource_ref_string(&"facings.dmi".into());
            vm.boot(&[]).unwrap();
            let mut read = |name: &str| {
                let sym = vm.syms.get(name).unwrap();
                let value = vm.get_global_sym(sym).unwrap().unwrap();
                vm.flat(&value)
            };
            let html = read("datum_html");
            let path = |html: &str| {
                let path = html.split_once("src=\"/rsc/").unwrap().1.split_once('"').unwrap().0;
                let hash = path.strip_prefix("data/dmrun-rsc/icon-").unwrap().strip_suffix(".png").unwrap();
                assert_eq!(hash.len(), 32);
                assert!(hash.bytes().all(|byte| byte.is_ascii_hexdigit()));
                root.path().join(path)
            };
            assert!(html.starts_with(r#"<img class="icon dmrun-inline-icon" "#), "{html}");
            assert!(html.ends_with(r#" alt="">Say"#));
            assert_eq!(html, read("atom_html"));
            assert_eq!(html, read("image_html"));
            let north = lodepng::decode32_file(path(&html)).unwrap();
            let south = lodepng::decode32_file(path(&read("file_html"))).unwrap();
            let scaled = lodepng::decode32_file(path(&read("scaled_html"))).unwrap();
            assert_eq!((north.width, north.height), (south.width, south.height));
            assert_ne!(north.buffer, south.buffer);
            assert_eq!((scaled.width, scaled.height), (1, 1));
            assert_eq!(std::fs::read_dir(root.path().join(GENERATED_DIR)).unwrap().count(), 3);
        }
    }

    #[test]
    fn icon_loader_rejects_bad_atlas_dimensions_and_truncated_chunks() {
        let pixel = RGBA::new(0, 0, 0, 255);
        let png = lodepng::encode32(&[pixel], 1, 1).unwrap();
        for bytes in [&png[..8], &png[..32], &png[..png.len() - 1]] {
            assert!(read_layout(bytes).is_err());
        }
        let mut encoder = lodepng::Encoder::new();
        encoder.info_png_mut().add_text("Description",
            "# BEGIN DMI\nversion = 4.0\nwidth = 1\nheight = 1\nstate = \"\"\nframes = 2\n# END DMI\n").unwrap();
        let wrong = encoder.encode(&[pixel], 1, 1).unwrap();
        assert!(read_layout(&wrong).is_err());
    }

    #[test]
    fn file_pixels_evict_by_bytes_and_refresh_on_hits() {
        let root = tempfile::tempdir().unwrap();
        let files = RefCell::default();
        let limits = DECODED.with_borrow_mut(|cache| std::mem::replace(cache, FilePixels::new(32)));
        for name in ["a", "b", "c"] {
            crate::gags::write_test_icon(&root.path().join(name));
        }
        let fetch = |name: &str| {
            let path = root.path().join(name);
            with_file(&files, name, false, || std::fs::read(&path),
                |entry, read, bytes| entry.decoded(read, bytes)).unwrap()
        };
        let a = fetch("a");
        let b = Rc::downgrade(&fetch("b"));
        assert!(Rc::ptr_eq(&a, &fetch("a")));
        let _ = fetch("c");
        assert!(b.upgrade().is_none());
        assert_eq!(DECODED.with_borrow(|cache| cache.bytes), 32);
        let names = with_file(&files, "b", false, || panic!("metadata hit read the file"),
            |entry, _, _| Ok(entry.names(None, None, None))).unwrap();
        assert_eq!(names, ["white"]);
        DECODED.with_borrow_mut(|cache| cache.limit = 0);
        let oversized = Rc::downgrade(&fetch("b"));
        assert!(oversized.upgrade().is_none());
        drop(files);
        DECODED.with_borrow_mut(|cache| *cache = limits);
    }

    #[test]
    fn frame_digest_follows_a_write_to_a_unique_frame() {
        let mut frame = Rc::new(vec![CLEAR]);
        let before = frame_digest(&frame);
        assert_eq!(Rc::weak_count(&frame), 0);
        let shared = frame.clone();
        assert_eq!(frame_digest(&shared), before);
        assert!(!white_mask(&shared));
        drop(shared);
        let ptr = Rc::as_ptr(&frame);
        writable_pixels(&mut frame)[0].a = 255;
        assert_eq!(ptr, Rc::as_ptr(&frame));
        assert_eq!(Rc::weak_count(&frame), 0);
        assert_ne!(frame_digest(&frame), before);
    }

    #[test]
    fn frame_alpha_mask_caches_and_evicts_on_writable_pixels() {
        let mut frame = Rc::new(vec![CLEAR; 4]);
        let m1 = frame_alpha_mask(&frame, 2, 2).unwrap();
        assert_eq!(m1.bbox, None);
        let m2 = frame_alpha_mask(&frame, 2, 2).unwrap();
        assert!(Rc::ptr_eq(&m1, &m2));
        let ptr = Rc::as_ptr(&frame);
        // Set top-right pixel (top_y=0, x0=1 => BYOND (2, 2)) opaque.
        writable_pixels(&mut frame)[1] = RGBA::new(255, 0, 0, 255);
        assert_eq!(ptr, Rc::as_ptr(&frame));
        assert_eq!(Rc::weak_count(&frame), 0);
        let m3 = frame_alpha_mask(&frame, 2, 2).unwrap();
        assert!(!Rc::ptr_eq(&m1, &m3));
        assert_eq!(m3.bbox, Some([2, 2, 2, 2]));
        assert!(m3.get(2, 2));
        assert!(!m3.get(1, 1));
    }

    #[test]
    fn white_multiply_mask_preserves_the_frame_only_when_it_covers_it() {
        let white = RGBA::new(255, 255, 255, 255);
        let mut mask = Rc::new(vec![white; 2]);
        let input = Rc::new(vec![RGBA::new(99, 77, 55, 255); 2]);
        let mut result = input.clone();
        blend_image(&mut result, 2, &mask, 2, Blend::Multiply, 1, 1);
        assert!(Rc::ptr_eq(&result, &input));
        blend_image(&mut result, 2, &mask, 2, Blend::Multiply, 2, 1);
        assert_eq!(&result[..], &input[..]);
        Rc::make_mut(&mut mask)[0] = CLEAR;
        result = input.clone();
        blend_image(&mut result, 2, &mask, 2, Blend::Multiply, 1, 1);
        assert_eq!(&result[..], &[CLEAR, input[1]]);
    }

    #[test]
    fn generated_sheet_advertises_its_states_before_the_image() {
        let icon = Icon { w: 2, h: 2, states: vec![("walk".into(), Sprite::empty(2, 2))] };
        let png = encode_dmi(&icon).unwrap();
        let mut chunks = &png[8..];
        let mut found_description = false;
        loop {
            let size = u32::from_be_bytes(chunks[..4].try_into().unwrap()) as usize;
            match &chunks[4..8] {
                b"zTXt" if chunks[8..8 + size].starts_with(b"Description\0\0") => found_description = true,
                b"IDAT" => break,
                _ => (),
            }
            chunks = &chunks[12 + size..];
        }
        assert!(found_description);
    }

    #[test]
    fn render_keys_include_state_metadata_and_pixels() {
        let mut sprite = Sprite::empty(2, 2);
        sprite.frames = 2;
        sprite.images.push(sprite.images[0].clone());
        sprite.delays = vec![1.0, 2.0];
        let icon = Icon { w: 2, h: 2, states: vec![("walk".into(), sprite)] };
        let key = icon.render_key();
        let mut changed = icon.clone();
        assert_eq!(changed.render_key(), key);
        changed.states[0].1.delays.swap(0, 1);
        assert_ne!(changed.render_key(), key);
        let mut changed = icon.clone();
        changed.states[0].0 = "run".into();
        assert_ne!(changed.render_key(), key);
        let mut changed = icon.clone();
        Rc::make_mut(&mut changed.states[0].1.images[1])[0].r = 1;
        assert_ne!(changed.render_key(), key);
    }

    #[test]
    fn transformed_frames_share_results_until_edited() {
        let mut source = Sprite::empty(2, 2);
        let pixels = Rc::make_mut(&mut source.images[0]);
        pixels[0] = RGBA::new(255, 0, 0, 255);
        let mut first = source.clone();
        let mut second = source.clone();
        first.flip(4);
        second.flip(4);
        assert!(Rc::ptr_eq(&first.images[0], &second.images[0]));
        first.map_pixels(|_| CLEAR);
        assert_eq!(second.images[0][1].r, 255);
        assert_eq!(source.images[0][0].r, 255);
        source.map_pixels(|_| CLEAR);
        source.flip(4);
        assert_eq!(source.images[0][1], CLEAR);
    }

    #[test]
    fn clipped_frames_only_blend_the_overlap() {
        let original: Vec<_> = (0..15).map(|i| RGBA::new(19, i * 12, 34, [0, 127, 255][i as usize % 3])).collect();
        let src: Vec<_> = (0..6).map(|i| RGBA::new(i * 30, 50, 200, [255, 0, 192][i as usize % 3])).collect();
        for mode in [Blend::Add, Blend::Subtract, Blend::Multiply, Blend::Underlay, Blend::Overlay, Blend::Or] {
            for x in -3..=7 {
                for y in -2..=5 {
                    let mut actual = original.clone();
                    blend_frame(&mut actual, 5, &src, 3, mode, x, y);
                    for row in 0..3 {
                        for col in 0..5 {
                            let sx = col + 1 - x;
                            let sy = y - 2 + row;
                            let i = (row * 5 + col) as usize;
                            let expected = if (0..3).contains(&sx) && (0..2).contains(&sy) {
                                blend_px(original[i], src[(sy * 3 + sx) as usize], mode)
                            } else {
                                original[i]
                            };
                            assert_eq!(actual[i], expected, "{mode:?} at {x},{y} pixel {col},{row}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn lighting_color_matrix_alpha_and_icon_insert_width_for_camera_photos() {
        for bytecode in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let dme = root.path().join("camera_matrix.dme");
            std::fs::write(
                root.path().join("facings.dmi"),
                include_bytes!("../../tests/diff/icons/facings_square.dmi"),
            )
            .unwrap();
            std::fs::write(
                &dme,
                r##"
/var/global/lo_alpha
/var/global/written_alpha
/var/global/empty_w
/var/global/inserted_w
/var/global/inserted_h
/obj/lo
/world/New()
    var/obj/lo/L = new()
    // TG lighting_object 5x4 color matrix: aa = 0, ca = 1 -> opaque alpha 255
    L.color = list(1, 0.95, 0.92, 0,  1, 0.95, 0.92, 0,  1, 0.95, 0.92, 0,  1, 0.95, 0.92, 0,  0, 0, 0, 1)
    lo_alpha = L.alpha
    L.alpha = 128
    written_alpha = L.alpha
    var/icon/src_icon = icon('facings.dmi', "facings", SOUTH, 1)
    var/icon/cleaned = new /icon()
    empty_w = cleaned.Width()
    cleaned.Insert(src_icon, "", SOUTH, 1, 0)
    inserted_w = cleaned.Width()
    inserted_h = cleaned.Height()
"##,
            )
            .unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
            vm.vm_enabled = bytecode;
            vm.resource_ref_string(&"facings.dmi".into());
            vm.boot(&[]).unwrap();
            let mut num = |name: &str| {
                let sym = vm.syms.get(name).unwrap();
                vm.get_global_sym(sym).unwrap().unwrap().as_num().unwrap()
            };
            assert_eq!(num("lo_alpha"), 255.0, "bytecode={bytecode}");
            assert_eq!(num("written_alpha"), 128.0, "bytecode={bytecode}");
            assert_eq!(num("empty_w"), 0.0, "bytecode={bytecode}");
            assert_eq!(num("inserted_w"), 3.0, "bytecode={bytecode}");
            assert_eq!(num("inserted_h"), 3.0, "bytecode={bytecode}");
        }
    }

    #[test]
    fn icon_delete_prunes_file_refs_and_reset_round_clears_caches() {
        let root = tempfile::tempdir().unwrap();
        let dmi = root.path().join("facings.dmi");
        std::fs::write(&dmi, include_bytes!("../../tests/diff/icons/facings_square.dmi")).unwrap();
        let dme = root.path().join("icon_refs.dme");
        std::fs::write(
            &dme,
            format!(
                "/var/global/icon/held\n/world/New()\n    held = new /icon(file(\"{}\"))\n    held.Width()\n",
                dmi.to_string_lossy().replace('\\', "/")
            ),
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let sym = vm.syms.get("held").unwrap();
        let id = match vm.get_global_sym(sym).unwrap().unwrap() {
            Value::Icon(id) | Value::Ref(id) => id,
            other => panic!("expected /icon ref, got {other:?}"),
        };
        assert!(
            vm.ext.icon_file_refs.values().any(|ids| ids.contains(&id)),
            "lazy /icon should be indexed in icon_file_refs"
        );
        // Exercise render/digest caches too.
        let _ = vm.icon_resource(id);
        let _ = frame_digest(&Rc::new(vec![RGBA::new(1, 2, 3, 255); 4]));
        vm.delete(id).unwrap();
        assert!(
            vm.ext.icon_file_refs.values().all(|ids| !ids.contains(&id)),
            "deleting lazy icon must prune its ObjId from icon_file_refs"
        );
        reset_round();
        assert!(FILES.with_borrow(|f| f.is_empty()));
        assert_eq!(DECODED.with_borrow(|d| d.entries.len()), 0);
        assert_eq!(DECODED.with_borrow(|d| d.weak_entries.len()), 0);
        assert_eq!(DECODED.with_borrow(|d| d.bytes), 0);
        assert!(RENDERS.with_borrow(|r| r.iter().all(Option::is_none)));
        assert!(dmrun_dmi::icons::pixel_caches_empty());
    }

    #[test]
    fn icon_color_setintensity_shift_and_swapcolor_parity() {
        assert_eq!(parse_color("green"), Some(RGBA::new(0, 192, 0, 255)));
        assert_eq!(parse_color("lime"), Some(RGBA::new(0, 255, 0, 255)));
        assert_eq!(parse_color("transparent"), Some(CLEAR));
        assert_eq!(swap_color(RGBA::new(10, 20, 30, 255), RGBA::new(10, 20, 30, 255), RGBA::new(99, 88, 77, 0), false), CLEAR);
        assert_eq!(swap_color(CLEAR, CLEAR, RGBA::new(255, 0, 0, 255), false), RGBA::new(255, 0, 0, 255));

        let mut sp = Sprite {
            w: 4,
            h: 4,
            dirs: 1,
            frames: 1,
            delays: vec![],
            loop_count: 0,
            rewind: false,
            movement: false,
            images: vec![Rc::new(vec![CLEAR; 16])],
        };
        Rc::make_mut(&mut sp.images[0])[5] = RGBA::new(255, 0, 0, 255);
        // Invalid composite dir UP|NORTH (17) must be a no-op.
        sp.shift(17, 1, false);
        assert_eq!(sp.images[0][5], RGBA::new(255, 0, 0, 255));
        // Valid NORTH (1) shifts up.
        sp.shift(1, 1, false);
        assert_eq!(sp.images[0][5], CLEAR);
        // i32::MIN offset (from -1.#INF) must not overflow in debug builds.
        for dir in [1, 2, 4, 8] {
            sp.shift(dir, i32::MIN, false);
            sp.shift(dir, i32::MIN, true);
        }
        assert_eq!((sp.w, sp.h), (4, 4));
    }

    #[test]
    fn icon_bad_operation_uses_shown_proc_name_and_unified_missing_proc_error() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("icon_err.dme");
        std::fs::write(
            &dme,
            r#"
/proc/do_bad_scale()
	var/icon/I = new
	I.Scale(5000, 2)

/world/New()
	..()
	do_bad_scale()
	var/icon/I = new
	try
		call(I, "nosuch")()
	catch(var/exception/e)
		world.log << "MISSING:[e.name]"
	del(world)
"#,
        )
        .unwrap();
        for vm_enabled in [true, false] {
            let res = crate::run_headless_case(
                &dme,
                &crate::HeadlessConfig {
                    vm_enabled,
                    gc_verify: true,
                    max_ticks: 10,
                    trusted: true,
                    lenient: false,
                    ..crate::HeadlessConfig::default()
                },
            )
            .unwrap();
            assert_eq!(res.exit_code, 0);
            assert!(
                res.world_log.iter().any(|l| l == "do bad scale()"),
                "expected shown proc name in bad_icon_operation trace (vm={vm_enabled}): {:?}",
                res.world_log
            );
            assert!(
                res.world_log.windows(2).any(|w| w == ["MISSING:undefined proc or verb /icon/nosuch().", ""]),
                "expected unified /icon missing proc error (vm={vm_enabled}): {:?}",
                res.world_log
            );
        }
    }

    #[test]
    fn loaded_file_names_and_decoded_file_select_match_icon_select_on_large_dmi() {
        // Build a 16-state DMI (above the >8 state_index threshold) including a
        // movement duplicate and multi-dir/multi-frame states.
        let mut states = Vec::new();
        for i in 0..14 {
            let mut sp = Sprite::empty(2, 2);
            sp.dirs = if i % 2 == 0 { 4 } else { 1 };
            sp.frames = if i % 3 == 0 { 3 } else { 1 };
            sp.delays = vec![1.0; sp.frames];
            sp.images = (0..sp.dirs * sp.frames)
                .map(|k| Rc::new(vec![RGBA::new(i as u8 * 10, k as u8 * 15, 42, 255); 4]))
                .collect();
            states.push((format!("state_{i}"), sp));
        }
        // Add a movement variant of state_0 and a duplicate non-movement state_0
        // with different dirs to verify duplicate-(name, movement) parity.
        let mut sp_mv = Sprite::empty(2, 2);
        sp_mv.movement = true;
        sp_mv.dirs = 4;
        sp_mv.frames = 2;
        sp_mv.delays = vec![1.0, 2.0];
        sp_mv.images = (0..8)
            .map(|k| Rc::new(vec![RGBA::new(200, k as u8 * 20, 99, 255); 4]))
            .collect();
        states.push(("state_0".into(), sp_mv));
        let mut sp_dup = Sprite::empty(2, 2);
        sp_dup.dirs = 8;
        sp_dup.frames = 1;
        sp_dup.images = (0..8).map(|_| Rc::new(vec![RGBA::new(1, 2, 3, 255); 4])).collect();
        states.push(("state_0".into(), sp_dup));

        let icon = Icon { w: 2, h: 2, states };
        let png = encode_dmi(&icon).unwrap();
        let meta = read_layout(&png).unwrap();
        let loaded = LoadedFile {
            id: next_loaded_file_id(),
            meta,
            stamp: None,
            checked_at: Cell::new(None),
            slot: Cell::default(),
            generated: None,
            state_index: std::cell::OnceCell::new(),
        };
        let decoded = loaded.decoded(&|| Ok(png.clone()), Some(&png)).unwrap();

        for name in [None, Some("state_0"), Some("state_1"), Some("state_6"), Some("missing")] {
            for dir in [None, Some(0), Some(2), Some(5)] {
                for frame in [None, Some(0), Some(2), Some(4)] {
                    let got = decoded.select(name, dir, frame);
                    let got_again = decoded.select(name, dir, frame);
                    assert!(
                        Rc::ptr_eq(&got, &got_again),
                        "expected cached selection hit for ({name:?}, {dir:?}, {frame:?})"
                    );
                    if name.is_none() && dir.is_none() && frame.is_none() {
                        assert!(Rc::ptr_eq(&got, &decoded.icon));
                    } else {
                        let expected = decoded.icon.select(name, dir, frame, None);
                        assert_eq!(got.render_key(), expected.render_key(), "select mismatch for ({name:?}, {dir:?}, {frame:?})");
                    }

                    let expected_names: Vec<String> = decoded.icon.select(name, dir, frame, None).names().cloned().collect();
                    let got_names = loaded.names(name, dir, frame);
                    assert_eq!(got_names, expected_names, "names mismatch for ({name:?}, {dir:?}, {frame:?})");
                }
            }
        }
    }

    struct DecodedCacheGuard(Option<FilePixels>);

    impl DecodedCacheGuard {
        fn replace(limit: usize) -> Self {
            let prev = DECODED.with_borrow_mut(|cache| std::mem::replace(cache, FilePixels::new(limit)));
            Self(Some(prev))
        }
    }

    impl Drop for DecodedCacheGuard {
        fn drop(&mut self) {
            if let Some(prev) = self.0.take() {
                let _ = DECODED.try_with(|cache| *cache.borrow_mut() = prev);
            }
        }
    }

    #[test]
    fn file_pixels_weak_reuse_promotes_live_evicted_decoded_file_without_redecoding() {
        let root = tempfile::tempdir().unwrap();
        let _guard = DecodedCacheGuard::replace(32);
        let files = RefCell::default();
        for name in ["a", "b", "c"] {
            crate::gags::write_test_icon(&root.path().join(name));
        }
        let reads = Cell::new(0usize);
        let fetch = |name: &str| {
            let path = root.path().join(name);
            with_file(
                &files,
                name,
                false,
                || {
                    reads.set(reads.get() + 1);
                    std::fs::read(&path)
                },
                |entry, read, bytes| entry.decoded(read, bytes),
            )
            .unwrap()
        };

        let a = fetch("a");
        let b = fetch("b");
        let _c = fetch("c");
        assert_eq!(reads.get(), 3);

        // `a` was evicted from the 32-byte strong LRU budget into `weak_entries`
        // because the caller still holds `a: Rc<DecodedFile>`.
        let stats = decoded_cache_stats();
        assert_eq!(stats.limit_bytes, 32);
        assert_eq!(stats.strong_bytes, 32);
        assert_eq!(stats.strong_entries, 2);
        assert_eq!(stats.weak_entries, 1);
        assert_eq!(stats.weak_live, 1);
        assert_eq!(stats.evictions, 1);
        assert_eq!(stats.strong_hits, 0);
        assert_eq!(stats.weak_hits, 0);
        assert_eq!(stats.misses, 3);

        // Lookup of `a` must hit the Weak reuse pool, return the exact same Rc
        // allocation without reading or decoding from disk, and promote it back
        // into the strong LRU.
        let a_reused = with_file(
            &files,
            "a",
            false,
            || panic!("weak cache hit must not re-read or re-decode from disk"),
            |entry, read, bytes| entry.decoded(read, bytes),
        )
        .unwrap();
        assert!(Rc::ptr_eq(&a, &a_reused));
        assert_eq!(reads.get(), 3);

        let stats = decoded_cache_stats();
        assert_eq!(stats.weak_hits, 1);
        assert_eq!(stats.misses, 3);
        assert_eq!(stats.evictions, 2);
        assert_eq!(stats.strong_entries, 2);
        assert_eq!(stats.strong_bytes, 32);
        assert_eq!(stats.weak_entries, 1);
        assert_eq!(stats.weak_live, 1);

        // Subsequent lookup of `a` is now a strong LRU hit.
        let a_strong = with_file(
            &files,
            "a",
            false,
            || panic!("promoted strong cache hit must not re-read from disk"),
            |entry, read, bytes| entry.decoded(read, bytes),
        )
        .unwrap();
        assert!(Rc::ptr_eq(&a, &a_strong));
        assert_eq!(decoded_cache_stats().strong_hits, 1);
        assert_eq!(decoded_cache_stats().weak_hits, 1);

        // Dropping `b` turns its demoted Weak entry dead; dropping `files` cleans all entries.
        drop(b);
        assert_eq!(decoded_cache_stats().weak_live, 0);
        drop(a_strong);
        drop(a_reused);
        drop(a);
        drop(files);
        let stats = decoded_cache_stats();
        assert_eq!(stats.strong_entries, 0);
        assert_eq!(stats.strong_bytes, 0);
        assert_eq!(stats.weak_entries, 0);
        assert_eq!(stats.weak_live, 0);
    }

    #[test]
    fn file_pixels_prunes_dead_weak_entries_across_thousands_of_evictions() {
        let root = tempfile::tempdir().unwrap();
        let icon_path = root.path().join("unit.dmi");
        crate::gags::write_test_icon(&icon_path);
        let png = std::fs::read(&icon_path).unwrap();

        let _guard = DecodedCacheGuard::replace(32);
        let files = RefCell::default();

        // Hold each decoded file across its eviction so every evicted entry enters
        // `weak_entries`, then drop it so it becomes a dead Weak entry. Keep all
        // `LoadedFile` records alive in `files` so cleanup must come from periodic
        // dead-Weak pruning inside `FilePixels` rather than `LoadedFile::drop`.
        let mut held_prev: Option<Rc<DecodedFile>> = None;
        let mut held_curr: Option<Rc<DecodedFile>> = None;
        const ITERATIONS: usize = 3000;
        for i in 0..ITERATIONS {
            let name = format!("icon_{i}");
            let decoded = with_file(
                &files,
                &name,
                false,
                || Ok(png.clone()),
                |entry, read, bytes| entry.decoded(read, bytes),
            )
            .unwrap();
            // Dropping `held_prev` kills the Weak entry that was just demoted on this step.
            held_prev = held_curr;
            held_curr = Some(decoded);
        }
        drop(held_prev);
        drop(held_curr);

        let stats = decoded_cache_stats();
        assert!(stats.evictions >= (ITERATIONS - 2) as u64, "evictions={}", stats.evictions);
        assert_eq!(stats.strong_entries, 2);
        assert_eq!(stats.strong_bytes, 32);
        assert_eq!(stats.weak_live, 0);
        assert!(
            stats.weak_entries <= WEAK_PRUNE_INTERVAL as usize,
            "dead Weak entries should be periodically pruned, got {}",
            stats.weak_entries
        );
        let weak_cap = DECODED.with_borrow(|cache| cache.weak_entries.capacity());
        assert!(
            weak_cap <= MAX_WEAK_DECODED_ENTRIES * 2,
            "weak_entries capacity grew unboundedly: {weak_cap}"
        );

        drop(files);
        let stats = decoded_cache_stats();
        assert_eq!(stats.strong_entries, 0);
        assert_eq!(stats.strong_bytes, 0);
        assert_eq!(stats.weak_entries, 0);
    }

}

pub(crate) fn reset_round() {
    // Clear FILES before DECODED because `LoadedFile::drop` borrows `DECODED`.
    FILES.with_borrow_mut(|files| {
        files.clear();
        files.shrink_to_fit();
    });
    DECODED.with_borrow_mut(|cache| {
        cache.entries.clear();
        cache.weak_entries.clear();
        cache.weak_entries.shrink_to_fit();
        cache.bytes = 0;
        cache.clock = 0;
        cache.strong_hits = 0;
        cache.weak_hits = 0;
        cache.misses = 0;
        cache.evictions = 0;
        cache.weak_inserts = 0;
    });
    RENDERS.with_borrow_mut(|slots| slots.fill(None));
    dmrun_dmi::icons::reset_pixel_caches();
}
