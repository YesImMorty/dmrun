//! Static BYOND 516 DMI preload for one reverse-gateway session.
//! Feed all 0x000e table fragments to `announce`, then call `request` once at
//! the entry boundary. Send its optional body as 0x003c. Feed each 0x009f
//! body to `receive` and send each returned ACK as 0x009f. After Complete,
//! appearance icon slots resolve to relative paths under the gateway HTTP root.
//! A protocol or I/O error aborts this preload. Dropping the session removes
//! its files. The caller owns READY, transport timeouts and socket writes.
//! Per session, compressed input and the expanded RSC each have a 1 GiB
//! disk budget. Validation holds one DMI (32 MiB max; sounds 64 MiB max), its
//! compressed PNG pixels and a bounded batch of scanlines.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn trace_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| crate::settings::env_var_os("DMRUN_BRIDGE_TRACE").is_some())
}

use anyhow::{ensure, Context, Result};
use flate2::bufread::GzDecoder;
use tempfile::{Builder, NamedTempFile, TempDir};

use super::static_cache::StaticCache;

pub(super) const SOUND: u8 = 2;
pub(super) const ICON: u8 = 3;
pub(super) const PNG: u8 = 6;
pub(super) const DYNAMIC_ICON: u8 = 12;
pub(super) const FLAGGED_ID_STATE: u32 = 0x45dd0ba6;
pub(super) type IconKey = (u8, u32);
const MAX_GENERATED_BYTES: usize = 128 << 20;
const MAX_SLOTS: usize = 262_144;
pub(super) use dm::dmi::{MAX_PNG_BYTES as MAX_ICON, MAX_PNG_DIMENSION as MAX_DIMENSION};
pub(super) const MAX_SOUND: usize = 64 << 20;
pub(super) const MAX_BROWSER_MEDIA: usize = 64 << 20;
const MAX_ARCHIVE: usize = 1024 << 20;
const MAX_PARTS: u32 = 1_048_576;
const ACTION: &[u8] = b"\x0aresources\0##action=load_rsc\0\x01";

#[derive(Debug, PartialEq, Eq)]
pub enum TransferStep {
    Ack([u8; 13]),
    Complete,
}

pub(super) struct Transfer {
    id: u32,
    parts: u32,
    next: u32,
    pub(super) raw_len: usize,
    packed_len: usize,
    received: usize,
    pub(super) file: fs::File,
}

impl Transfer {
    pub(super) fn id(&self) -> u32 {
        self.id
    }

    /// Common 516 deferred-transfer envelope for preloads and browser files.
    pub(super) fn start(body: &[u8], packed_len: usize, limit: usize, dir: &Path) -> Result<Self> {
        let parts = word(body, 12)?;
        let raw_len = word(body, 17)? as usize;
        ensure!(
            word(body, 4)? == u32::MAX && word(body, 8)? == 0 && body[16] == 1,
            "invalid resource offer header"
        );
        ensure!(
            (1..=limit).contains(&raw_len) && (1..=limit).contains(&packed_len),
            "resource exceeds size limit (raw={raw_len}, packed={packed_len}, limit={limit})"
        );
        ensure!(
            (2..=MAX_PARTS).contains(&parts) && (parts - 1) as usize <= packed_len,
            "invalid resource part count (parts={parts}, packed={packed_len})"
        );
        if trace_enabled() {
            eprintln!(
                "[bridge-trace] 0x009f offer: id={:#x} raw_len={raw_len} packed_len={packed_len} parts={parts} limit={limit}",
                word(body, 0)?
            );
        }
        Ok(Self {
            id: word(body, 0)?,
            parts,
            next: 1,
            raw_len,
            packed_len,
            received: 0,
            file: tempfile::tempfile_in(dir)?,
        })
    }

    pub(super) fn push(&mut self, body: &[u8]) -> Result<TransferStep> {
        let index = word(body, 8)?;
        ensure!(
            word(body, 0)? == self.id
                && word(body, 4)? == u32::MAX
                && word(body, 12)? == self.parts
                && index == self.next,
            "unexpected resource chunk"
        );
        ensure!(
            word(body, 16)? as usize == self.received,
            "invalid resource chunk offset"
        );
        let chunk = &body[20..];
        let remaining = self.packed_len - self.received;
        let later = (self.parts - index - 1) as usize;
        ensure!(
            !chunk.is_empty()
                && chunk.len() <= remaining
                && later <= remaining - chunk.len()
                && (later != 0 || chunk.len() == remaining),
            "invalid resource chunk length"
        );
        self.file.write_all(chunk)?;
        self.received += chunk.len();
        if trace_enabled() && (index % 50 == 0 || index + 5 >= self.parts) {
            eprintln!(
                "[bridge-trace] 0x009f chunk: id={:#x} index={index}/{} chunk_len={} received={}/{}",
                self.id, self.parts, chunk.len(), self.received, self.packed_len
            );
        }
        if later == 0 {
            self.file.rewind()?;
            return Ok(TransferStep::Complete);
        }
        self.next += 1;
        Ok(TransferStep::Ack(self.ack()))
    }

    pub(super) fn ack(&self) -> [u8; 13] {
        let mut bytes = [0; 13];
        bytes[..4].copy_from_slice(&self.id.to_le_bytes());
        bytes[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        bytes[9..].copy_from_slice(&self.next.to_le_bytes());
        bytes
    }
}

// Live recipes can precede both the table entry and the payload of an operand.
// Each pending recipe subscribes to just its next unavailable dependency.
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Dependency {
    Slot(u32),
    Resource(IconKey),
}

struct PendingRecipe {
    bytes: Vec<u8>,
    sources: Vec<u32>,
    next: usize,
    depth: usize,
    waiting: Option<Dependency>,
}

impl PendingRecipe {
    fn cost(&self) -> usize {
        self.bytes.capacity() + self.sources.capacity() * size_of::<u32>() + size_of::<Self>()
    }
}

const MAX_PENDING_BYTES: usize = 8 << 20;
const MAX_RECIPE_DEPTH: usize = 32;

pub struct ResourceSession {
    dir: TempDir,
    prefix: String,
    icon_size: (u32, u32),
    slots: Vec<Option<IconKey>>,
    requested: Option<HashSet<IconKey>>,
    transfer: Option<Transfer>,
    direct: Option<(IconKey, bool, &'static str)>,
    paths: HashMap<IconKey, String>,
    preload_installed: bool,
    generated_bytes: usize,
    cache: Option<StaticCache>,
    recipes: HashMap<u32, Option<PathBuf>>,
    pending: HashMap<u32, PendingRecipe>,
    completed_previews: Vec<u32>,
    pending_bytes: usize,
    waiting: HashMap<Dependency, HashSet<u32>>,
    depths: HashMap<u32, usize>,
    // Stock keeps these in a live slot but omits them from the exported DMI.
    single_frame_delays: HashMap<u32, Box<[(usize, f32)]>>,
    omitted: HashSet<u32>,
    png_sources: HashMap<u32, PathBuf>,
    png_sprites: HashMap<u32, Option<String>>,
    waiting_png: HashSet<u32>,
}

pub(super) fn is_browser_media(kind: u8) -> bool {
    matches!(kind, PNG | 11 | 13 | 14)
}

pub(super) fn is_preloaded_kind(kind: u8) -> bool {
    matches!(kind, SOUND | ICON) || is_browser_media(kind)
}

impl ResourceSession {
    /// `root` is the existing, gateway-owned HTTP resource directory. Supply
    /// a fresh random UUID as `prefix` (one URL-safe component). This method
    /// exclusively creates that exact directory, including when two tabs race.
    pub fn new(root: &Path, prefix: &str) -> Result<Self> {
        ensure!(
            !prefix.is_empty()
                && prefix.len() <= 128
                && prefix
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
            "invalid resource session prefix"
        );
        let mut builder = Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let dir = builder.prefix(prefix).rand_bytes(0).tempdir_in(root)?;
        Ok(Self {
            dir,
            prefix: prefix.into(),
            icon_size: (32, 32),
            slots: Vec::new(),
            requested: None,
            transfer: None,
            direct: None,
            paths: HashMap::new(),
            preload_installed: false,
            generated_bytes: 0,
            cache: None,
            recipes: HashMap::new(),
            pending: HashMap::new(),
            completed_previews: Vec::new(),
            pending_bytes: 0,
            waiting: HashMap::new(),
            depths: HashMap::new(),
            single_frame_delays: HashMap::new(),
            omitted: HashSet::new(),
            png_sources: HashMap::new(),
            png_sprites: HashMap::new(),
            waiting_png: HashSet::new(),
        })
    }

    pub(super) fn set_static_cache(&mut self, cache: Option<StaticCache>) {
        self.cache = cache;
    }

    pub(super) fn begin_on_demand(&mut self) -> Result<()> {
        self.request()?;
        self.requested.as_mut().unwrap().clear();
        Ok(())
    }

    pub(super) fn http_plan(&self) -> (PathBuf, HashSet<IconKey>, Option<StaticCache>) {
        let wanted = self.slots.iter().flatten().copied().filter(|key| {
            is_preloaded_kind(key.0) && !self.paths.contains_key(key)
        }).collect();
        (self.dir.path().to_owned(), wanted, self.cache.clone())
    }

    pub(super) fn install_http(&mut self, imported: super::http_preload::Imported) -> Result<()> {
        if imported.paths.is_empty() { return Ok(()); }
        let dir = imported.dir.keep();
        let folder = dir.file_name().and_then(|name| name.to_str()).context("invalid HTTP preload directory")?;
        let mut ready = Vec::new();
        for (key, name) in imported.paths {
            if self.paths.contains_key(&key) {
                fs::remove_file(dir.join(name))?;
                continue;
            }
            self.paths.insert(key, format!("{}/{folder}/{name}", self.prefix));
            self.wake(Dependency::Resource(key), &mut ready);
        }
        self.resume_recipes(ready)
    }

    pub(super) fn recipe_source_slots(&self) -> impl Iterator<Item = u32> + '_ {
        self.waiting.keys().filter_map(|dependency| {
            let Dependency::Resource(key) = dependency else { return None; };
            self.slots.iter().position(|slot| slot.as_ref() == Some(key)).map(|slot| slot as u32)
        })
    }

    pub(super) fn set_icon_size(&mut self, width: u16, height: u16) {
        if width != 0 && height != 0 {
            self.icon_size = (u32::from(width), u32::from(height));
        }
    }

    pub(super) fn take_completed_previews(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.completed_previews)
    }

    pub(super) fn dynamic_icon_omitted(&self, id: u32) -> bool {
        self.omitted.contains(&id)
    }

    /// Append a whole table fragment. Non-icon records still occupy slots.
    pub fn announce(&mut self, body: &[u8]) -> Result<()> {
        ensure!(self.requested.is_none(), "resource table already sealed");
        if trace_enabled() && self.slots.is_empty() && !body.is_empty() {
            let preview: Vec<_> = body.chunks_exact(5).take(5).map(|r| format!("{r:02x?}")).collect();
            eprintln!("[bridge-trace] 0x000e first 5 rows: {preview:?}");
        }
        self.append_table(body)
    }

    fn append_table(&mut self, body: &[u8]) -> Result<()> {
        ensure!(
            body.len() % 5 == 0 && body.len() / 5 <= MAX_SLOTS - self.slots.len(),
            "invalid resource table size"
        );
        let first = self.slots.len();
        self.slots.extend(
            body.chunks_exact(5).map(|row| {
                (is_preloaded_kind(row[4]) || row[4] == DYNAMIC_ICON)
                    .then(|| (row[4], u32::from_le_bytes(row[..4].try_into().unwrap())))
            }),
        );
        let mut ready = Vec::new();
        for slot in first..self.slots.len() {
            self.wake(Dependency::Slot(slot as u32), &mut ready);
        }
        self.resume_recipes(ready)?;
        Ok(())
    }

    /// Keep late slots in wire order, including non-icons. Initial icons are
    /// already covered by the preload, even if the batch is still in flight.
    pub fn announce_late(&mut self, body: &[u8]) -> Result<(Vec<u32>, bool)> {
        ensure!(self.requested.is_some(), "preload has not started");
        let start = self.slots.len();
        self.append_table(body)?;
        let initial = self.requested.as_ref().unwrap();
        let mut downloads = Vec::new();
        let mut reused = false;
        for (offset, slot) in self.slots[start..].iter().enumerate() {
            let Some(key) = slot else { continue };
            if is_browser_media(key.0) && key.0 != PNG { continue; }
            if self.paths.contains_key(key) {
                reused = true;
            } else if !matches!(key.0, ICON | SOUND) || !initial.contains(key) {
                downloads.push((start + offset) as u32);
            }
        }
        Ok((downloads, reused))
    }

    /// Publish a validated DMI or queue a dynamic recipe. New sources also
    /// resume dependents whose own payload arrived first.
    pub fn install_live_icon(&mut self, kind: u8, id: u32, mut file: NamedTempFile) -> Result<bool> {
        ensure!(matches!(kind, ICON | DYNAMIC_ICON), "unexpected live icon type");
        file.rewind()?;
        let mut bytes = Vec::new();
        file.take(MAX_ICON as u64 + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= MAX_ICON, "live DMI exceeds limit");
        let installed = self.install_icon_bytes(kind, id, bytes)?;
        if installed && kind == ICON {
            self.store_live((kind, id));
        }
        Ok(installed)
    }

    fn install_icon_bytes(&mut self, kind: u8, id: u32, bytes: Vec<u8>) -> Result<bool> {
        let key = (kind, id);
        let mut ready = Vec::new();
        if kind == DYNAMIC_ICON {
            if self.paths.contains_key(&key) {
                return Ok(false);
            }
            self.queue_recipe(id, bytes)?;
            ready.push(id);
        } else {
            validate_dmi(&bytes)?;
            if self.paths.contains_key(&key) { return Ok(false); }
            self.publish_icon(key, &bytes)?;
            self.wake(Dependency::Resource(key), &mut ready);
        }
        self.resume_recipes(ready)?;
        Ok(self.paths.contains_key(&key))
    }

    fn publish_icon(&mut self, key @ (kind, id): IconKey, bytes: &[u8]) -> Result<()> {
        let folder = if kind == ICON { "icons" } else { "dynamic" };
        let dir = self.dir.path().join(folder);
        fs::create_dir_all(&dir)?;
        let filename = format!("{id:08x}.dmi");
        let mut tmp = NamedTempFile::new_in(&dir)?;
        tmp.write_all(bytes)?;
        tmp.persist(dir.join(&filename))?;
        self.paths.insert(key, format!("{}/{folder}/{filename}", self.prefix));
        if kind == DYNAMIC_ICON { self.generated_bytes += bytes.len(); }
        Ok(())
    }

    fn wake(&mut self, dependency: Dependency, ready: &mut Vec<u32>) {
        if let Some(ids) = self.waiting.remove(&dependency) {
            ready.extend(ids);
        }
    }

    fn queue_recipe(&mut self, id: u32, bytes: Vec<u8>) -> Result<()> {
        let parsed = super::ddmi::IconRecipe::parse(&bytes)?;
        if let Some(old) = self.pending.remove(&id) {
            self.pending_bytes -= old.cost();
            if let Some(waiting) = old.waiting {
                if let Some(ids) = self.waiting.get_mut(&waiting) {
                    ids.remove(&id);
                    if ids.is_empty() {
                        self.waiting.remove(&waiting);
                    }
                }
            }
        }
        if let Some(recipe) = parsed {
            let sources = recipe.sources().collect();
            let pending = PendingRecipe {
                bytes,
                sources,
                next: 0,
                depth: 1,
                waiting: None,
            };
            if pending.cost() <= MAX_PENDING_BYTES - self.pending_bytes {
                self.pending_bytes += pending.cost();
                self.omitted.remove(&id);
                self.pending.insert(id, pending);
                return Ok(());
            }
        }
        self.omitted.insert(id);
        Ok(())
    }

    fn queue_archived(&mut self, id: u32) -> Result<bool> {
        let Some(path) = self.recipes.get_mut(&id).and_then(Option::take) else {
            return Ok(false);
        };
        // The archive already caps individual resources. Avoid loading an
        // oversized recipe into the pending queue just to reject it.
        if fs::metadata(&path)?.len() > super::ddmi::MAX_RECIPE_BYTES as u64 + 8 {
            self.omitted.insert(id);
        } else {
            self.queue_recipe(id, fs::read(path)?)?;
        }
        Ok(true)
    }

    fn cyclic_wait(&self, id: u32, mut next: u32) -> bool {
        for _ in 0..MAX_RECIPE_DEPTH {
            if next == id {
                return true;
            }
            match self.pending.get(&next).and_then(|p| p.waiting) {
                Some(Dependency::Resource((DYNAMIC_ICON, parent))) => next = parent,
                _ => return false,
            }
        }
        true
    }

    /// Advance the cursor until the recipe can render or encounters an operand
    /// whose table entry or payload has not arrived.
    fn advance_recipe(
        &mut self,
        id: u32,
        pending: &mut PendingRecipe,
        ready: &mut Vec<u32>,
    ) -> Result<()> {
        let key = (DYNAMIC_ICON, id);
        pending.waiting = None;
        while let Some(&slot) = pending.sources.get(pending.next) {
            match self.slots.get(slot as usize).copied() {
                None if (slot as usize) < MAX_SLOTS => {
                    pending.waiting = Some(Dependency::Slot(slot))
                }
                Some(Some(source @ (PNG, _))) => {
                    match self.prepare_sprite(slot) {
                        Ok(Some(true)) => {
                            pending.next += 1;
                            continue;
                        }
                        Ok(None) => pending.waiting = Some(Dependency::Resource(source)),
                        // A browser file which is unsuitable as an icon only
                        // rules out recipes that depend on its pixels.
                        Ok(Some(false)) | Err(_) => (),
                    }
                }
                Some(Some(source @ (ICON | DYNAMIC_ICON, src_id))) => {
                    if self.paths.contains_key(&source) {
                        if source.0 == DYNAMIC_ICON {
                            pending.depth = pending.depth.max(self.depths[&src_id] + 1);
                        }
                        if pending.depth > MAX_RECIPE_DEPTH {
                            break;
                        }
                        pending.next += 1;
                        continue;
                    }
                    if source.0 == DYNAMIC_ICON {
                        if self.omitted.contains(&src_id) || self.cyclic_wait(id, src_id) {
                            break;
                        }
                        if !self.pending.contains_key(&src_id) && self.queue_archived(src_id)? {
                            ready.push(src_id);
                        }
                    }
                    pending.waiting = Some(Dependency::Resource(source));
                }
                _ => (),
            }
            break;
        }
        if pending.next == pending.sources.len() && self.generated_bytes < MAX_GENERATED_BYTES {
            let recipe =
                super::ddmi::IconRecipe::parse(&pending.bytes)?.context("invalid queued recipe")?;
            let icon = recipe.replay_with(self.icon_size, |slot| {
                let (kind, id) = self.slots[slot as usize].context("missing DDMI slot")?;
                let delays = (kind == DYNAMIC_ICON).then(|| {
                    self.single_frame_delays
                        .get(&id)
                        .map_or(&[][..], |d| d.as_ref())
                });
                Ok((
                    fs::read(self.local_path(slot).context("missing DDMI source")?)?,
                    delays,
                ))
            })?;
            if let Some(icon) = icon {
                let bytes = crate::icons::encode_dmi(&icon).map_err(anyhow::Error::msg)?;
                let delays: Box<[_]> = icon.single_frame_delays().collect();
                let private_bytes = std::mem::size_of_val(delays.as_ref());
                if bytes.len() + private_bytes <= MAX_GENERATED_BYTES - self.generated_bytes
                    && validate_dmi(&bytes).is_ok()
                {
                    self.publish_icon(key, &bytes)?;
                    self.completed_previews.push(id);
                    self.depths.insert(id, pending.depth);
                    if !delays.is_empty() {
                        self.generated_bytes += private_bytes;
                        self.single_frame_delays.insert(id, delays);
                    }
                }
            }
        }
        Ok(())
    }

    fn resume_recipes(&mut self, mut ready: Vec<u32>) -> Result<()> {
        let mut first_error = None;
        while let Some(id) = ready.pop() {
            let key = (DYNAMIC_ICON, id);
            if let Some(mut pending) = self.pending.remove(&id) {
                match self.advance_recipe(id, &mut pending, &mut ready) {
                    Ok(()) => {
                        if let Some(waiting) = pending.waiting {
                            self.waiting.entry(waiting).or_default().insert(id);
                            self.pending.insert(id, pending);
                            continue;
                        }
                    }
                    Err(error) => {
                        first_error.get_or_insert(error);
                    }
                }
                self.pending_bytes -= pending.cost();
                if !self.paths.contains_key(&key) {
                    self.omitted.insert(id);
                }
            }
            if self.paths.contains_key(&key) || self.omitted.contains(&id) {
                self.wake(Dependency::Resource(key), &mut ready);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    pub(super) fn prepare_dynamic(&mut self, slot: u32) -> Result<Option<bool>> {
        let Some(Some((DYNAMIC_ICON, id))) = self.slots.get(slot as usize).copied() else {
            return Ok(None);
        };
        if self.paths.contains_key(&(DYNAMIC_ICON, id)) {
            return Ok(Some(true));
        }
        if !self.pending.contains_key(&id) && self.queue_archived(id)? {
            self.resume_recipes(vec![id])?;
        }
        Ok(if self.paths.contains_key(&(DYNAMIC_ICON, id)) {
            Some(true)
        } else if self.omitted.contains(&id) || self.pending.contains_key(&id) {
            Some(false)
        } else {
            None
        })
    }

    /// Browser aliases retain their original payloads. Publish a PNG as a
    /// sprite only when the map references it and the image passes validation.
    pub(super) fn prepare_sprite(&mut self, slot: u32) -> Result<Option<bool>> {
        let Some(Some((PNG, id))) = self.slots.get(slot as usize).copied() else {
            return self.prepare_dynamic(slot);
        };
        if let Some(path) = self.png_sprites.get(&id) {
            return Ok(Some(path.is_some()));
        }
        let source = self.paths.get(&(PNG, id))
            .and_then(|path| self.dir.path().parent().map(|root| root.join(path)))
            .or_else(|| self.png_sources.get(&id).cloned());
        let Some(source) = source else {
            self.waiting_png.insert(id);
            return Ok(None);
        };
        self.png_sprites.insert(id, None);
        let mut bytes = Vec::new();
        fs::File::open(source)?.take(MAX_ICON as u64 + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= MAX_ICON, "PNG sprite exceeds size limit");
        validate_dmi(&bytes)?;
        let dir = self.dir.path().join("png");
        fs::create_dir_all(&dir)?;
        let name = format!("{id:08x}.png");
        let mut image = NamedTempFile::new_in(&dir)?;
        image.write_all(&bytes)?;
        image.persist(dir.join(&name))?;
        self.png_sprites.insert(id, Some(format!("{}/png/{name}", self.prefix)));
        Ok(Some(true))
    }

    pub(super) fn register_png(&mut self, id: u32, source: PathBuf) -> bool {
        self.png_sources.insert(id, source);
        let requested = self.waiting_png.remove(&id);
        let mut ready = Vec::new();
        self.wake(Dependency::Resource((PNG, id)), &mut ready);
        if !ready.is_empty() {
            if let Err(error) = self.resume_recipes(ready) {
                eprintln!("[bridge] cannot publish dynamic icon using PNG {id:08x}: {error}");
            }
        }
        requested
    }

    /// Resolved file produced by this session's validated DDMI installer.
    pub(super) fn rendered_preview(&self, id: u32) -> Option<PathBuf> {
        Some(self.dir.path().parent()?.join(self.paths.get(&(DYNAMIC_ICON, id))?))
    }

    /// Cold-cache request. A repeated resource ID needs only its first slot.
    /// None means that READY may proceed without a resource request.
    pub fn request(&mut self) -> Result<Option<Vec<u8>>> {
        ensure!(self.requested.is_none(), "duplicate resource request");
        let mut requested = HashSet::new();
        let mut body = Vec::new();
        let mut restored = HashMap::new();
        let dir = self.dir.path().join("icons");
        let mut bytes = Vec::new();
        for (slot, key) in self.slots.iter().enumerate() {
            if let Some(key) = key.filter(|key| is_preloaded_kind(key.0) || key.0 == DYNAMIC_ICON) {
                if requested.contains(&key) || restored.contains_key(&key) {
                    continue;
                }
                if let Some(cache) = self.cache.as_ref().filter(|_| key.0 != DYNAMIC_ICON) {
                    if let Ok(Some(name)) = cache.restore(key, &dir, &mut bytes) {
                        restored.insert(key, format!("{}/icons/{name}", self.prefix));
                        continue;
                    }
                }
                requested.insert(key);
                body.extend_from_slice(&(slot as u32).to_le_bytes());
            }
        }
        if trace_enabled() && self.cache.is_some() {
            eprintln!("[bridge-trace] static cache: {} reused, {} requested", restored.len(), requested.len());
        }
        let mut ready = Vec::new();
        for key in restored.keys() {
            self.wake(Dependency::Resource(*key), &mut ready);
        }
        self.paths.extend(restored);
        self.resume_recipes(ready)?;
        self.requested = Some(requested);
        Ok((!body.is_empty()).then_some(body))
    }

    pub fn is_icon_slot(&self, slot: u32) -> bool {
        matches!(self.slots.get(slot as usize), Some(Some((ICON | DYNAMIC_ICON | PNG, _))))
    }

    /// Return a browser appearance's `icon` string, without a leading /rsc/.
    pub fn icon_path(&self, slot: u32) -> Option<&str> {
        let (kind, id) = self.slots.get(slot as usize).copied().flatten()?;
        match kind {
            ICON | DYNAMIC_ICON => self.paths.get(&(kind, id)).map(String::as_str),
            PNG => self.png_sprites.get(&id).and_then(Option::as_deref),
            _ => None,
        }
    }

    pub fn sound_path(&self, slot: u32) -> Option<&str> {
        let key @ (SOUND, _) = self.slots.get(slot as usize).copied().flatten()? else {
            return None;
        };
        self.paths.get(&key).map(String::as_str)
    }

    pub(super) fn is_sound_slot(&self, slot: u32) -> bool {
        matches!(self.slots.get(slot as usize), Some(Some((SOUND, _))))
    }

    pub(super) fn install_live_sound(&mut self, id: u32, ext: &'static str, file: NamedTempFile) -> Result<PathBuf> {
        let key = (SOUND, id);
        if !self.paths.contains_key(&key) {
            let dir = self.dir.path().join("sounds");
            fs::create_dir_all(&dir)?;
            let name = format!("{id:08x}.{ext}");
            // The browser transfer's temp directory may be on another filesystem.
            let mut staged = NamedTempFile::new_in(&dir)?;
            io::copy(&mut file.reopen()?, &mut staged)?;
            staged.persist(dir.join(&name))?;
            self.paths.insert(key, format!("{}/sounds/{name}", self.prefix));
        }
        let path = self.paths.get(&key).context("missing installed sound")?;
        self.store_live(key);
        Ok(self.dir.path().parent().context("missing session root")?.join(path))
    }

    fn store_live(&self, key: IconKey) {
        if let (Some(cache), Some(path)) = (&self.cache, self.path_for_key(key)) {
            if cache.store(key, &path, &mut Vec::new()).unwrap_or(false) {
                cache.prune_live();
            }
        }
    }

    pub(super) fn path_for_key(&self, key: IconKey) -> Option<PathBuf> {
        Some(self.dir.path().parent()?.join(self.paths.get(&key)?))
    }

    pub(super) fn local_path(&self, slot: u32) -> Option<PathBuf> {
        Some(self.dir.path().parent()?.join(self.icon_path(slot)?))
    }

    pub(super) fn browser_media_path(&self, slot: u32) -> Option<PathBuf> {
        let key = self.slots.get(slot as usize).copied().flatten()?;
        if key.0 != SOUND && !is_browser_media(key.0) {
            return None;
        }
        Some(self.dir.path().parent()?.join(self.paths.get(&key)?))
    }

    pub fn receive(&mut self, body: &[u8]) -> Result<TransferStep> {
        let requested = self
            .requested
            .as_ref()
            .filter(|ids| !ids.is_empty())
            .context("unsolicited resource transfer")?;
        ensure!(!self.preload_installed, "resource transfer already published");
        let index = word(body, 8)?;
        if index == 0 {
            ensure!(self.transfer.is_none(), "duplicate resource offer");
            let (packed_len, limit, direct) = if body.get(21..21 + ACTION.len()) == Some(ACTION)
                && body.len() == 25 + ACTION.len()
            {
                (word(body, 21 + ACTION.len())? as usize, MAX_ARCHIVE, None)
            } else {
                ensure!(requested.len() == 1, "individual offer for a batch of native resources");
                let &(kind, id) = requested.iter().next().unwrap();
                let (len, flagged, extension) = super::browser_resources::direct_file_offer(body, kind, id)?;
                let limit = match kind { ICON | DYNAMIC_ICON => MAX_ICON, SOUND => MAX_SOUND, _ => MAX_BROWSER_MEDIA };
                (len, limit, Some(((kind, id), flagged, extension)))
            };
            let transfer = Transfer::start(body, packed_len, limit, self.dir.path())?;
            let ack = transfer.ack();
            self.direct = direct;
            self.transfer = Some(transfer);
            return Ok(TransferStep::Ack(ack));
        }

        let transfer = self
            .transfer
            .as_mut()
            .context("resource chunk without offer")?;
        let step = transfer.push(body)?;
        if step != TransferStep::Complete {
            return Ok(step);
        }
        let transfer = self.transfer.take().unwrap();
        let t_install = std::time::Instant::now();
        let mut paths = if let Some((key, flagged, extension)) = self.direct.take() {
            self.install_direct(transfer, key, flagged, extension)?
        } else {
            self.install(transfer, requested)?
        };
        let installed = paths.len();
        let root = self.dir.path().parent().context("missing session root")?;
        paths.retain(|&(kind, id), path| {
            if kind != DYNAMIC_ICON { return true; }
            self.recipes.insert(id, Some(root.join(path)));
            false
        });
        if let Some(cache) = &self.cache {
            let mut stored = 0;
            let mut bytes = Vec::new();
            for (&key, path) in &paths {
                if cache.store(key, &root.join(path), &mut bytes).unwrap_or(false) {
                    stored += 1;
                }
            }
            if let Err(error) = cache.prune() {
                eprintln!("[bridge] cannot prune static resource cache: {error}");
            }
            if trace_enabled() {
                eprintln!("[bridge-trace] static cache: stored {stored}/{} resources", paths.len());
            }
        }
        if trace_enabled() {
            eprintln!(
                "[bridge-trace] 0x009f install complete: {} files in {:.3}s",
                installed,
                t_install.elapsed().as_secs_f64()
            );
        }
        let mut ready = Vec::new();
        for key in paths.keys() {
            self.wake(Dependency::Resource(*key), &mut ready);
        }
        self.paths.extend(paths);
        // Recipes are normally demand-loaded. An earlier live recipe may
        // already be waiting for one of the newly available archive members.
        let needed: Vec<_> = self
            .waiting
            .keys()
            .filter_map(|key| match *key {
                Dependency::Resource((DYNAMIC_ICON, id)) if self.recipes.contains_key(&id) => {
                    Some(id)
                }
                _ => None,
            })
            .collect();
        for id in needed {
            if self.queue_archived(id)? {
                ready.push(id);
            }
        }
        self.resume_recipes(ready)?;
        self.preload_installed = true;
        Ok(TransferStep::Complete)
    }

    fn install_direct(
        &self, transfer: Transfer, (kind, id): IconKey, flagged: bool, extension: &str,
    ) -> Result<HashMap<IconKey, String>> {
        let dir = self.dir.path().join("direct");
        fs::create_dir_all(&dir)?;
        let mut file = NamedTempFile::new_in(&dir)?;
        super::browser_resources::copy_payload(transfer.file, transfer.raw_len, id, flagged, &mut file)?;
        let name = match kind {
            ICON => {
                validate_dmi(&fs::read(file.path())?)?;
                format!("{id:08x}.dmi")
            }
            SOUND => format!("{id:08x}.{extension}"),
            _ => format!("{kind:02x}-{id:08x}.bin"),
        };
        file.persist(dir.join(&name))?;
        Ok(HashMap::from([((kind, id), format!("{}/direct/{name}", self.prefix))]))
    }

    fn install(
        &self,
        transfer: Transfer,
        requested: &HashSet<IconKey>,
    ) -> Result<HashMap<IconKey, String>> {
        let mut remaining = transfer.raw_len;
        let mut stream = BufReader::new(GzDecoder::new(BufReader::new(transfer.file)));
        let stage = Builder::new().rand_bytes(16).tempdir_in(self.dir.path())?;
        // Preserve previously restored or published static files.
        let icons_prefix = format!("{}/icons/", self.prefix);
        let folder = if self.paths.values().any(|path| path.starts_with(&icons_prefix)) {
            "preload"
        } else {
            "icons"
        };
        let mut paths = HashMap::new();
        let mut bytes = Vec::new();
        let mut free_count = 0usize;
        let mut wrong_rtype_counts: HashMap<u8, usize> = HashMap::new();
        let mut not_requested_count = 0usize;
        let mut dup_count = 0usize;
        let mut samples: Vec<(u8, u8, u32, usize, usize)> = Vec::new();
        while remaining != 0 {
            let mut prefix = [0u8; 5];
            ensure!(remaining >= prefix.len(), "truncated RSC header");
            stream.read_exact(&mut prefix)?;
            let size = (word(&prefix, 0)? as usize)
                .checked_add(5)
                .context("invalid RSC record length")?;
            ensure!(
                size >= prefix.len() && size <= remaining,
                "invalid RSC record length (size={size}, remaining={remaining})"
            );
            remaining -= size;
            let active = prefix[4];
            if active == 0 {
                free_count += 1;
                if samples.len() < 8 {
                    samples.push((0, 0, 0, 0, size));
                }
                let skip = (size - prefix.len()) as u64;
                ensure!(
                    io::copy(&mut (&mut stream).take(skip), &mut io::sink())? == skip,
                    "truncated free RSC record"
                );
                continue;
            }
            ensure!(active == 1, "invalid RSC record status {active}");
            ensure!(size >= 22, "truncated active RSC header (size={size})");
            let mut rest = [0u8; 17];
            stream.read_exact(&mut rest)?;
            let flagged = rest[0] & 0x80 != 0;
            let rtype = rest[0] & 0x7f;
            if flagged {
                let mut state = FLAGGED_ID_STATE;
                decode_record_bytes(&mut rest[1..5], &mut state);
            }
            let id = word(&rest, 1)?;
            let len = word(&rest, 13)? as usize;
            let key = (rtype, id);
            if samples.len() < 8 {
                samples.push((active, rtype, id, len, size));
            }
            if !is_preloaded_kind(rtype) && rtype != DYNAMIC_ICON {
                *wrong_rtype_counts.entry(rtype).or_insert(0) += 1;
                let skip = (size - 22) as u64;
                ensure!(
                    io::copy(&mut (&mut stream).take(skip), &mut io::sink())? == skip,
                    "truncated skipped RSC record"
                );
                continue;
            }
            if !requested.contains(&key) {
                not_requested_count += 1;
                let skip = (size - 22) as u64;
                ensure!(
                    io::copy(&mut (&mut stream).take(skip), &mut io::sink())? == skip,
                    "truncated skipped RSC record"
                );
                continue;
            }
            if paths.contains_key(&key) {
                dup_count += 1;
                let skip = (size - 22) as u64;
                ensure!(
                    io::copy(&mut (&mut stream).take(skip), &mut io::sink())? == skip,
                    "truncated skipped RSC record"
                );
                continue;
            }
            let record_limit = match rtype {
                SOUND => MAX_SOUND,
                ICON | DYNAMIC_ICON => MAX_ICON,
                _ => MAX_BROWSER_MEDIA,
            };
            ensure!(
                (1..=record_limit).contains(&len),
                "invalid resource size (id={id:08x}, rtype={rtype}, len={len}, limit={record_limit})"
            );
            let mut record = (&mut stream).take((size - 22) as u64);
            let mut name = Vec::new();
            (&mut record).take(4097).read_until(0, &mut name)?;
            ensure!(
                name.last() == Some(&0) && record.limit() >= len as u64,
                "invalid RSC name"
            );
            bytes.resize(len, 0);
            record.read_exact(&mut bytes)?;
            if flagged {
                let mut state = id;
                decode_record_bytes(&mut bytes, &mut state);
            }
            // DreamMaker archives can retain padding after a shortened entry.
            let padding = record.limit();
            ensure!(
                io::copy(&mut record, &mut io::sink())? == padding,
                "truncated RSC padding"
            );
            let file = if rtype == ICON {
                validate_dmi(&bytes).with_context(|| format!("invalid DMI for resource {id:08x}"))?;
                format!("{id:08x}.dmi")
            } else if rtype == SOUND {
                let ext = sound_extension(&name[..name.len() - 1]);
                format!("{id:08x}.{ext}")
            } else {
                format!("{rtype:02x}-{id:08x}.bin")
            };
            // RSC names are descriptive, may be absent or contain separators,
            // and must never select a local filename or a browser URL.
            let mut tmp = NamedTempFile::new_in(stage.path())?;
            tmp.write_all(&bytes)?;
            tmp.persist(stage.path().join(&file))?;
            paths.insert(key, format!("{}/{folder}/{file}", self.prefix));
        }
        // Reading through EOF verifies the gzip trailer. Both trailing inflated
        // bytes and trailing compressed bytes (including other members) fail.
        ensure!(
            stream.fill_buf()?.is_empty()
                && stream.into_inner().into_inner().fill_buf()?.is_empty(),
            "invalid gzip archive length"
        );
        if trace_enabled() {
            let fmt_samples: Vec<_> = samples
                .iter()
                .map(|&(a, r, id, l, s)| format!("(active={a}, rtype={r}, id={id:#010x}, len={l}, size={s})"))
                .collect();
            let req_samples: Vec<_> = requested
                .iter()
                .take(8)
                .map(|&(r, id)| format!("(rtype={r}, id={id:#010x})"))
                .collect();
            eprintln!(
                "[bridge-trace] install summary: free={free_count} wrong_rtype={wrong_rtype_counts:?} not_requested={not_requested_count} dup={dup_count} installed={} requested={} samples={fmt_samples:?} req_samples={req_samples:?}",
                paths.len(),
                requested.len()
            );
        }
        ensure!(
            paths.len() == requested.len(),
            "incomplete RSC archive (installed={}, requested={})",
            paths.len(),
            requested.len()
        );
        let dest = self.dir.path().join(folder);
        ensure!(!dest.exists(), "resource destination already exists: {}", dest.display());
        fs::rename(stage.path(), &dest)?;
        Ok(paths)
    }
}

pub(super) fn word(bytes: &[u8], offset: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        bytes
            .get(offset..offset + 4)
            .context("truncated resource field")?
            .try_into()
            .unwrap(),
    ))
}

pub(super) const SOUND_EXTENSIONS: &[&str] = &["wav", "ogg", "mp3", "mid", "midi", "mod", "xm", "s3m", "it", "oxm"];

pub(super) fn sound_extension(name: &[u8]) -> &'static str {
    let ext = name.rsplit(|&b| b == b'.').next().unwrap_or_default();
    SOUND_EXTENSIONS.iter().copied()
        .find(|suffix| ext.eq_ignore_ascii_case(suffix.as_bytes()))
        .unwrap_or("wav")
}

/// Decode flagged bytes in a 516 RSC record. The four ID bytes start from
/// `FLAGGED_ID_STATE`. The payload starts afresh with the decoded ID and
/// carries its state across all buffer and wire-part boundaries.
pub(super) fn decode_record_bytes(bytes: &mut [u8], state: &mut u32) {
    for byte in bytes {
        let stored = *byte;
        *byte ^= *state as u8;
        let mut x = state.wrapping_add(u32::from(stored));
        // Jenkins' six-step 32-bit integer hash, using modulo-2^32 arithmetic.
        x = x.wrapping_add(0x7ed55d16).wrapping_add(x << 12);
        x = (x ^ 0xc761c23c) ^ (x >> 19);
        x = x.wrapping_add(0x165667b1).wrapping_add(x << 5);
        x = x.wrapping_add(0xd3a2646c) ^ (x << 9);
        x = x.wrapping_add(0xfd7046c5).wrapping_add(x << 3);
        *state = (x ^ 0xb55a4f09) ^ (x >> 16);
    }
}

pub(crate) fn validate_dmi(bytes: &[u8]) -> Result<()> {
    dm::dmi::Metadata::inspect(bytes).map(|_| ()).map_err(Into::into)
}

#[cfg(test)]
fn split_nul(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
    let end = bytes
        .iter()
        .position(|&b| b == 0)
        .context("unterminated PNG field")?;
    Ok((&bytes[..end], &bytes[end + 1..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::GzEncoder, Compression};
    use std::io::Write;

    // IDs from DreamMaker 516.1689's hello.rsc. The stock cold-cache room
    // report records four installed icons, 630941 archive bytes and two ACKs.
    const ROOM: &[(&str, u32, &[u8])] = &[
        (
            "floors.dmi",
            0x639a797e,
            include_bytes!("../../../crates/dmrun-protocol/tests/fixtures/stock-floor.dmi"),
        ),
        (
            "walls.dmi",
            0x045d028a,
            include_bytes!("../../../examples/hello/icons/walls.dmi"),
        ),
        (
            "pets.dmi",
            0x2744b2d7,
            include_bytes!("../../../examples/hello/icons/pets.dmi"),
        ),
        (
            "toy.dmi",
            0x58e8e372,
            include_bytes!("../../../examples/hello/icons/toy.dmi"),
        ),
    ];

    fn record(id: u32, name: &[u8], bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(((18 + name.len() + bytes.len()) as u32).to_le_bytes());
        out.extend([1, ICON]);
        out.extend(id.to_le_bytes());
        out.extend([0; 8]);
        out.extend((bytes.len() as u32).to_le_bytes());
        out.extend(name);
        out.push(0);
        out.extend(bytes);
        out
    }

    fn offer(raw: usize, packed: usize, parts: u32) -> Vec<u8> {
        let mut out: Vec<u8> = [0x01234567, u32::MAX, 0, parts]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        out.push(1);
        out.extend((raw as u32).to_le_bytes());
        out.extend(ACTION);
        out.extend((packed as u32).to_le_bytes());
        out
    }

    fn chunk(index: u32, parts: u32, offset: u32, data: &[u8]) -> Vec<u8> {
        let mut out: Vec<_> = [0x01234567, u32::MAX, index, parts, offset]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        out.extend(data);
        out
    }

    fn pack(raw: &[u8]) -> Vec<u8> {
        let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(raw).unwrap();
        enc.finish().unwrap()
    }

    fn preload(root: &Path, prefix: &str, ids: &[u8]) -> ResourceSession {
        let mut session = ResourceSession::new(root, prefix).unwrap();
        for id in ids {
            session.announce(&[*id, 0, 0, 0, ICON]).unwrap();
        }
        session.request().unwrap();
        session
    }

    fn deliver(session: &mut ResourceSession, raw: &[u8]) -> Result<TransferStep> {
        let gzip = pack(raw);
        session.receive(&offer(raw.len(), gzip.len(), 2))?;
        session.receive(&chunk(1, 2, 0, &gzip))
    }

    #[test]
    fn plain_png_sprite_uses_preload_and_late_browser_payloads() -> Result<()> {
        let root = tempfile::tempdir()?;
        let pixels = [lodepng::RGBA::new(98, 51, 32, 255); 2];
        let image = lodepng::encode32(&pixels, 2, 1)?;
        let id = crate::byond_resources::update_content_id(u32::MAX, &image);
        let table = [&id.to_le_bytes()[..], &[PNG]].concat();
        let mut session = ResourceSession::new(root.path(), "preloaded")?;
        session.announce(&table)?;
        session.request()?;
        let mut archive = record(id, b"sprite.png", &image);
        archive[5] = PNG;
        deliver(&mut session, &archive)?;
        assert!(session.is_icon_slot(0));
        assert!(session.icon_path(0).is_none());
        assert_eq!(session.prepare_sprite(0)?, Some(true));
        let sprite = session.icon_path(0).unwrap();
        assert!(sprite.starts_with("preloaded/png/") && sprite.ends_with(".png"));
        assert_eq!(fs::read(root.path().join(sprite))?, image);
        assert_ne!(session.browser_media_path(0).unwrap(), root.path().join(sprite));

        let mut late = ResourceSession::new(root.path(), "late")?;
        late.request()?;
        assert_eq!(late.announce_late(&table)?, (vec![0], false));
        assert_eq!(late.prepare_sprite(0)?, None);
        let mut files = super::super::browser_resources::BrowserResources::new()?;
        files.handle(14, &table)?;
        files.queue_media(0);
        assert_eq!(files.next_request(), Some(0u32.to_le_bytes()));
        assert!(!files.waiting_for_ui_files());
        files.handle(254, b"\0\0\0\0panel.png\0")?;
        assert!(files.waiting_for_ui_files());
        let mut offer: Vec<_> = [id, u32::MAX, 0, 2].into_iter().flat_map(u32::to_le_bytes).collect();
        offer.push(1);
        offer.extend((image.len() as u32).to_le_bytes());
        offer.extend(b"\x06sprite.png\0##action=load_rsc\0\0");
        files.handle(159, &offer)?;
        let mut chunk: Vec<_> = [id, u32::MAX, 1, 2, 0].into_iter().flat_map(u32::to_le_bytes).collect();
        chunk.extend_from_slice(&image);
        files.handle(159, &chunk)?;
        let (downloaded, source) = files.take_png().unwrap();
        assert_eq!(downloaded, id);
        assert!(late.register_png(downloaded, source));
        assert_eq!(late.prepare_sprite(0)?, Some(true));
        assert_eq!(fs::read(root.path().join(late.icon_path(0).unwrap()))?, image);
        let mut alias = Vec::new();
        files.open("panel.png")?.unwrap().read_to_end(&mut alias)?;
        assert_eq!(alias, image);
        assert!(files.ready());
        Ok(())
    }

    #[test]
    fn static_cache_reuses_announced_media_and_rerequests_corrupt_or_new_entries() -> Result<()> {
        let cache_dir = tempfile::tempdir()?;
        let session_dir = tempfile::tempdir()?;
        let (icon_name, icon_id, icon) = ROOM[0];
        let audio = b"OggS test";
        let audio_id = crate::byond_resources::update_content_id(u32::MAX, audio);
        let mut audio_record = record(audio_id, b"test.ogg", audio);
        audio_record[5] = SOUND;
        let png = b"\x89PNG\r\n\x1a\nfixture";
        let png_id = crate::byond_resources::update_content_id(u32::MAX, png);
        let mut png_record = record(png_id, b"image.png", png);
        png_record[5] = 6;
        let table = [
            &icon_id.to_le_bytes()[..], &[ICON], &audio_id.to_le_bytes(), &[SOUND],
            &png_id.to_le_bytes(), &[6],
        ].concat();
        {
            let mut session = ResourceSession::new(session_dir.path(), "cold")?;
            session.set_static_cache(Some(StaticCache::open(cache_dir.path().into())?));
            session.announce(&table)?;
            assert_eq!(session.request()?.unwrap(), [0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0]);
            let archive = [record(icon_id, icon_name.as_bytes(), icon), audio_record, png_record].concat();
            assert_eq!(deliver(&mut session, &archive)?, TransferStep::Complete);
        }
        {
            let mut session = ResourceSession::new(session_dir.path(), "warm")?;
            session.set_static_cache(Some(StaticCache::open(cache_dir.path().into())?));
            session.announce(&table)?;
            assert!(session.request()?.is_none());
            assert_eq!(fs::read(session_dir.path().join(session.icon_path(0).unwrap()))?, icon);
            let sound = session.sound_path(1).unwrap();
            assert!(sound.ends_with(".ogg"));
            assert_eq!(fs::read(session_dir.path().join(sound))?, audio);
            let mut browser = super::super::browser_resources::BrowserResources::new()?;
            browser.handle(14, &table)?;
            browser.reuse_preloaded(2, session.browser_media_path(2));
            assert!(browser.open("lobby.png")?.is_none());
            browser.handle(254, b"\x02\0\0\0lobby.png\0")?;
            assert!(browser.next_request().is_none());
            let mut bytes = Vec::new();
            browser.open("lobby.png")?.unwrap().read_to_end(&mut bytes)?;
            assert_eq!(bytes, png);
            assert!(session.icon_path(3).is_none());
        }
        fs::write(cache_dir.path().join(format!("03-{icon_id:08x}")), b"broken")?;
        let (new_name, new_id, new_icon) = ROOM[1];
        let mut session = ResourceSession::new(session_dir.path(), "partial")?;
        session.set_static_cache(Some(StaticCache::open(cache_dir.path().into())?));
        session.announce(&[table.as_slice(), &new_id.to_le_bytes(), &[ICON]].concat())?;
        assert_eq!(session.request()?.unwrap(), [0, 0, 0, 0, 3, 0, 0, 0]);
        assert!(session.sound_path(1).is_some());
        assert!(session.icon_path(0).is_none());
        let archive = [record(icon_id, icon_name.as_bytes(), icon), record(new_id, new_name.as_bytes(), new_icon)].concat();
        assert_eq!(deliver(&mut session, &archive)?, TransferStep::Complete);
        assert!(session.icon_path(0).is_some() && session.icon_path(3).is_some());
        Ok(())
    }

    fn live_file(bytes: &[u8]) -> NamedTempFile {
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(bytes).unwrap();
        file
    }

    fn ddmi_recipe(name: &str, source_slot: u32) -> Vec<u8> {
        let cases: serde_json::Value = serde_json::from_str(include_str!(
            "../../../tests/native/dynamic-icon/ddmi/stock/cases.json"
        )).unwrap();
        let hex = cases[name]["ddmi"].as_str().unwrap();
        let mut bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i+2], 16).unwrap()).collect();
        bytes[9..13].copy_from_slice(&source_slot.to_le_bytes());
        bytes
    }

    #[test]
    fn dynamic_slots_use_published_static_slots_and_separate_typed_paths() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut session = ResourceSession::new(root.path(), "test")?;
        let dynamic = [7, 0, 0, 0, DYNAMIC_ICON];
        session.announce(&[0, 0, 0, 0, 0, 7, 0, 0, 0, ICON])?;
        session.announce(&dynamic)?;
        assert_eq!(session.request()?.unwrap(), [1, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(session.announce_late(&dynamic)?, (vec![3], false));
        let recipe = ddmi_recipe("padded", 1);
        assert!(!session.install_live_icon(DYNAMIC_ICON, 7, live_file(&recipe))?);
        assert!(session.icon_path(2).is_none());

        let source = include_bytes!("../../../tests/native/equipment.dmi");
        let mut recipe_record = record(7, b"recipe.dmi", &recipe);
        recipe_record[5] = DYNAMIC_ICON;
        deliver(&mut session, &[record(7, b"../../foreign.dmi", source), recipe_record].concat())?;
        assert!(session.icon_path(2).is_some());
        assert_eq!(session.prepare_dynamic(2)?, Some(true));
        assert!(!session.install_live_icon(DYNAMIC_ICON, 7, live_file(&recipe))?);
        let static_path = session.icon_path(1).unwrap();
        let generated = session.icon_path(2).unwrap();
        assert_ne!(static_path, generated);
        assert_eq!(Some(generated), session.icon_path(3));
        assert_eq!(fs::read(root.path().join(static_path))?, source);
        let path = crate::net::safe_join(root.path(), generated, true).unwrap();
        assert_eq!(path.extension().unwrap(), "dmi");
        validate_dmi(&fs::read(&path)?)?;
        let (_, meta) = dm::dmi::Metadata::from_file(&path)?;
        assert_eq!((meta.width, meta.height, meta.states.len()), (32, 32, 1));
        assert_eq!(meta.states[0].name, "");
        let expected = include_bytes!("../../../tests/native/dynamic-icon/ddmi/stock/result-partial.dmi");
        assert_eq!(lodepng::decode32_file(&path)?.buffer, lodepng::decode32(expected)?.buffer);
        assert_eq!(session.announce_late(&dynamic)?, (vec![], true));

        let (slots, _) = session.announce_late(&[8, 0, 0, 0, DYNAMIC_ICON])?;
        assert_eq!(slots, [5]);
        assert!(session.install_live_icon(DYNAMIC_ICON, 8, live_file(&ddmi_recipe("combo", 1)))?);
        let new_path = session.local_path(slots[0]).unwrap();
        assert_eq!(session.rendered_preview(8).as_ref(), Some(&new_path));
        let generated = fs::read(new_path)?;
        validate_dmi(&generated)?;
        let expected = include_bytes!("../../../tests/native/dynamic-icon/ddmi/stock/result-combo.dmi");
        let generated = lodepng::decode32(&generated)?;
        let expected = lodepng::decode32(expected)?;
        assert_eq!((generated.width, generated.height), (34, 22));
        assert_eq!(generated.buffer, expected.buffer);
        Ok(())
    }

    #[test]
    fn chained_stock_recipes_resolve_out_of_order_in_archive_and_live_stream() -> Result<()> {
        let root = tempfile::tempdir()?;
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/native/dynamic-icon/ddmi/extended");
        let cases: serde_json::Value =
            serde_json::from_slice(&fs::read(fixture.join("cases.json"))?)?;
        for case_name in ["chain", "chain_single_delay", "chain_empty"] {
            let case = &cases[case_name];
            let mut rows = Vec::new();
            let mut blobs = Vec::new();
            for (i, name) in case["archive"].as_array().unwrap().iter().enumerate() {
                rows.extend([i as u8, 0, 0, 0, ICON]);
                blobs.push(fs::read(fixture.join(name.as_str().unwrap()))?);
            }
            for program in case["programs"].as_array().unwrap() {
                rows.extend([blobs.len() as u8, 0, 0, 0, DYNAMIC_ICON]);
                let hex = program.as_str().unwrap();
                blobs.push(
                    (0..hex.len())
                        .step_by(2)
                        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                        .collect(),
                );
            }
            for archived in [true, false] {
                let mut session =
                    ResourceSession::new(root.path(), if archived { "archive" } else { "live" })?;
                session.announce(&rows)?;
                session.request()?;
                let mut archive = Vec::new();
                for (i, bytes) in blobs.iter().enumerate().rev() {
                    let kind = rows[i * 5 + 4];
                    if archived {
                        let mut entry = record(i as u32, b"", bytes);
                        entry[5] = kind;
                        archive.extend(entry);
                    } else {
                        assert_eq!(
                            session.install_live_icon(kind, i as u32, live_file(bytes))?,
                            kind == ICON
                        );
                    }
                }
                if archived {
                    deliver(&mut session, &archive)?;
                }
                let slot = blobs.len() as u32 - 1;
                assert_eq!(session.prepare_dynamic(slot)?, Some(true));
                let result = fs::read(session.local_path(slot).unwrap())?;
                validate_dmi(&result)?;
                let (actual, meta) = dm::dmi::Metadata::from_bytes(&result)?;
                let (expected, reference) = dm::dmi::Metadata::from_file(
                    &fixture.join(case["reference"].as_str().unwrap()),
                )?;
                assert_eq!(meta, reference);
                assert_eq!(actual.buffer, expected.buffer);
                assert_eq!(session.pending_bytes, 0);
                assert!(session.waiting.is_empty());
                assert_eq!(session.depths[&slot], 2);
                let bytes: u64 = session
                    .depths
                    .keys()
                    .map(|id| {
                        fs::metadata(session.rendered_preview(*id).unwrap())
                            .unwrap()
                            .len()
                    })
                    .sum();
                let hidden_bytes = session
                    .single_frame_delays
                    .values()
                    .map(|delays| std::mem::size_of_val(delays.as_ref()))
                    .sum::<usize>();
                assert_eq!(hidden_bytes != 0, case_name == "chain_single_delay");
                assert_eq!(session.generated_bytes as u64, bytes + hidden_bytes as u64);
            }
        }
        Ok(())
    }

    #[test]
    fn a_validated_late_png_wakes_a_recipe() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut session = ResourceSession::new(root.path(), "png-dependency")?;
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/native/dynamic-icon/ddmi/extended");
        let cases: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("cases.json"))?)?;
        let hex = cases["png_source"]["programs"][0].as_str().unwrap();
        let program: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        session.request()?;
        session.announce_late(&[7, 0, 0, 0, PNG, 8, 0, 0, 0, DYNAMIC_ICON])?;
        assert!(!session.install_live_icon(DYNAMIC_ICON, 8, live_file(&program))?);
        assert!(session.register_png(7, dir.join("plain.png")));
        let actual = lodepng::decode32_file(session.local_path(1).unwrap())?;
        let expected = lodepng::decode32_file(dir.join("expected/png_source.dmi"))?;
        assert_eq!(actual.buffer, expected.buffer);
        assert_eq!(session.pending_bytes, 0);
        Ok(())
    }

    #[test]
    fn forward_slots_cycles_and_chain_depth_are_bounded() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut session = ResourceSession::new(root.path(), "forward")?;
        session.request()?;
        session.announce_late(&[0, 0, 0, 0, DYNAMIC_ICON])?;
        let recipe = |slot: u32| {
            let mut bytes = b"DDMI\x08\0\0\0\x01".to_vec();
            bytes.extend(slot.to_le_bytes());
            bytes.extend([8, 0x44, 0]);
            bytes
        };
        assert!(!session.install_live_icon(DYNAMIC_ICON, 0, live_file(&recipe(1)))?);
        session.announce_late(&[1, 0, 0, 0, DYNAMIC_ICON])?;
        assert!(!session.install_live_icon(DYNAMIC_ICON, 1, live_file(&recipe(0)))?);
        assert_eq!(session.pending_bytes, 0);
        assert!(session.waiting.is_empty());
        assert!(session.icon_path(0).is_none());
        session.announce_late(&[2, 0, 0, 0, DYNAMIC_ICON])?;
        assert!(!session.install_live_icon(DYNAMIC_ICON, 2, live_file(&recipe(3)))?);
        session.announce_late(&[3, 0, 0, 0, ICON])?;
        session.install_live_icon(
            ICON,
            3,
            live_file(include_bytes!("../../../tests/native/equipment.dmi")),
        )?;
        assert!(session.icon_path(2).is_some());
        let mut source = 2;
        for depth in 2..=MAX_RECIPE_DEPTH + 1 {
            let id = depth as u32 + 2;
            session.announce_late(&[id as u8, 0, 0, 0, DYNAMIC_ICON])?;
            assert_eq!(
                session.install_live_icon(DYNAMIC_ICON, id, live_file(&recipe(source)))?,
                depth <= MAX_RECIPE_DEPTH
            );
            source = id;
        }
        assert_eq!(session.pending_bytes, 0);
        Ok(())
    }

    #[test]
    fn unsupported_sources_and_budgets_omit_only_the_recipe() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut session = ResourceSession::new(root.path(), "test")?;
        assert!(session.request()?.is_none());
        assert_eq!(session.announce_late(&[9, 0, 0, 0, DYNAMIC_ICON])?, (vec![0], false));
        assert_eq!(session.announce_late(&[7, 0, 0, 0, ICON])?, (vec![1], false));
        let source = include_bytes!("../../../tests/native/equipment.dmi");
        assert!(session.install_live_icon(ICON, 7, live_file(source))?);
        let recipe = ddmi_recipe("padded", 1);
        for slot in [0u32, 7, u32::MAX] { // self-reference, resource ID, missing slot
            let mut bad = recipe.clone();
            bad[9..13].copy_from_slice(&slot.to_le_bytes());
            assert!(!session.install_live_icon(DYNAMIC_ICON, 9, live_file(&bad))?);
        }
        let mut unknown = recipe.clone();
        unknown[recipe.len() - 14] = 0xff;
        assert!(!session.install_live_icon(DYNAMIC_ICON, 9, live_file(&unknown))?);
        assert!(session.install_live_icon(DYNAMIC_ICON, 9, live_file(&recipe[..9])).is_err());
        assert!(session.install_live_icon(ICON, 7, live_file(b"invalid")).is_err());
        let mut oversized = recipe.clone();
        oversized.resize(8 + (64 << 10) + 1, 0);
        let program_size = (oversized.len() - 8) as u32;
        oversized[4..8].copy_from_slice(&program_size.to_le_bytes());
        assert!(!session.install_live_icon(DYNAMIC_ICON, 9, live_file(&oversized))?);
        assert_eq!(session.generated_bytes, 0);
        let (slots, _) = session.announce_late(&[10, 0, 0, 0, DYNAMIC_ICON])?;
        assert_eq!(slots, [2]);
        assert!(session.install_live_icon(DYNAMIC_ICON, 10, live_file(&recipe))?);
        let path = session.icon_path(2).unwrap().to_owned();
        assert_eq!(session.generated_bytes as u64, fs::metadata(root.path().join(&path))?.len());
        session.generated_bytes = MAX_GENERATED_BYTES - 1;
        assert!(!session.install_live_icon(DYNAMIC_ICON, 9, live_file(&recipe))?);
        assert_eq!(session.generated_bytes, MAX_GENERATED_BYTES - 1);
        assert!(session.icon_path(0).is_none());
        assert!(session.icon_path(1).is_some());
        assert_eq!(session.icon_path(2), Some(path.as_str()));
        assert_eq!(fs::read_dir(root.path().join("test/dynamic"))?.count(), 1);
        Ok(())
    }

    #[test]
    fn hello_cold_preload_matches_sender_and_room_files() {
        let game = tempfile::tempdir().unwrap();
        fs::create_dir(game.path().join("icons")).unwrap();
        let mut names = Vec::new();
        let mut rsc = Vec::new();
        for &(base, id, icon) in ROOM {
            let name = format!("icons/{base}");
            fs::write(game.path().join(&name), icon).unwrap();
            rsc.extend(record(id, name.as_bytes(), icon));
            names.push(name);
        }
        assert_eq!(rsc.len(), 630941);
        let archive = game.path().join("hello.rsc");
        fs::write(&archive, rsc).unwrap();
        let sender =
            crate::byond_resources::Resources::load(game.path(), names, &archive, true).unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut receiver = ResourceSession::new(root.path(), "browser-a").unwrap();
        for table in sender.announcement().chunks_exact(10) {
            receiver.announce(table).unwrap();
        }
        let request = receiver.request().unwrap().unwrap();
        assert_eq!(
            request,
            (0..4u32).flat_map(u32::to_le_bytes).collect::<Vec<_>>()
        );
        let mut sender = sender.transfer(&request).unwrap();
        let mut body = sender.offer();
        let mut acks = 0;
        while let TransferStep::Ack(ack) = receiver.receive(&body).unwrap() {
            assert_eq!(receiver.icon_path(0), None);
            assert!(!root.path().join("browser-a/icons").exists());
            acks += 1;
            body = sender.chunk(&ack).unwrap();
        }
        assert_eq!(acks, 2);
        for (slot, &(_, _, icon)) in ROOM.iter().enumerate() {
            let path = receiver.icon_path(slot as u32).unwrap();
            assert!(path.starts_with("browser-a/icons/"));
            assert_eq!(fs::read(root.path().join(path)).unwrap(), icon);
        }
        assert!(receiver.icon_path(4).is_none());
        drop(receiver);
        assert!(!root.path().join("browser-a").exists());
    }

    #[test]
    fn slot_numbers_survive_filtering_and_aliases() {
        let root = tempfile::tempdir().unwrap();
        let mut session = ResourceSession::new(root.path(), "test").unwrap();
        assert!(session.announce(&[0; 6]).is_err());
        session.announce(&[2, 0, 0, 0, 4, 7, 0, 0, 0, 3]).unwrap();
        session.announce(&[7, 0, 0, 0, 3, 8, 0, 0, 0, 3]).unwrap();
        assert_eq!(
            session.request().unwrap().unwrap(),
            [1, 0, 0, 0, 3, 0, 0, 0]
        );
        assert!(session.request().is_err());
        assert!(session.announce(&[]).is_err());
        // RSC order is independent of table order. Names never form paths.
        let mut archive = record(8, b"../../outside.dmi", ROOM[0].2);
        archive.extend(record(7, b"C:\\elsewhere.dmi", ROOM[1].2));
        assert_eq!(
            deliver(&mut session, &archive).unwrap(),
            TransferStep::Complete
        );
        assert_eq!(session.icon_path(0), None);
        assert_eq!(session.icon_path(1), session.icon_path(2));
        assert_eq!(
            fs::read(root.path().join(session.icon_path(3).unwrap())).unwrap(),
            ROOM[0].2
        );
        assert_eq!(
            fs::read(root.path().join(session.icon_path(1).unwrap())).unwrap(),
            ROOM[1].2
        );
    }

    #[test]
    fn sessions_own_disjoint_directories_even_for_the_same_id() {
        let root = tempfile::tempdir().unwrap();
        for bad in ["", ".", "..", "a/../../x", "x\\y", "/x"] {
            assert!(ResourceSession::new(root.path(), bad).is_err());
        }
        let mut a = preload(root.path(), "browser1", &[1]);
        assert!(ResourceSession::new(root.path(), "browser1").is_err());
        let mut b = preload(root.path(), "browser2", &[1]);
        for (session, icon) in [(&mut a, ROOM[3].2), (&mut b, ROOM[1].2)] {
            deliver(session, &record(1, b"same.dmi", icon)).unwrap();
        }
        let ap = root.path().join(a.icon_path(0).unwrap());
        let bp = root.path().join(b.icon_path(0).unwrap());
        assert_ne!(ap, bp);
        drop(a);
        assert!(!ap.exists());
        assert_eq!(fs::read(bp).unwrap(), ROOM[1].2);
    }

    #[test]
    fn empty_or_non_icon_table_needs_no_transfer() {
        let root = tempfile::tempdir().unwrap();
        let mut session = ResourceSession::new(root.path(), "test").unwrap();
        session.announce(&[]).unwrap();
        session.announce(&[1, 0, 0, 0, 4]).unwrap();
        assert_eq!(session.request().unwrap(), None);
        assert!(session.receive(&offer(1, 1, 2)).is_err());
    }

    #[test]
    fn bad_offers_and_out_of_order_chunks_never_publish() {
        let root = tempfile::tempdir().unwrap();
        let mut session = preload(root.path(), "test", &[1]);
        for body in [
            vec![0; 15],
            offer(0, 4, 2),
            offer(64, MAX_ARCHIVE + 1, 2),
            offer(MAX_ARCHIVE + 1, 64, 2),
            offer(1024 << 10, 1024 << 10, MAX_PARTS + 1),
            offer(8, 1, 3),
            chunk(1, 2, 0, b"x"),
        ] {
            assert!(session.receive(&body).is_err());
        }
        // Large SS13 preload archives (>256 MiB raw, >65536 parts) must be accepted.
        let mut large_session = preload(root.path(), "large-offer", &[1]);
        assert!(matches!(
            large_session.receive(&offer(350 << 20, 200 << 20, 70_000)),
            Ok(TransferStep::Ack(_))
        ));
        let valid = offer(32, 10, 3);
        for i in [4, 16, 21, 37] {
            let mut bad = valid.clone();
            bad[i] ^= 3;
            assert!(session.receive(&bad).is_err());
        }
        assert_eq!(
            session.receive(&valid).unwrap(),
            TransferStep::Ack([0x67, 0x45, 0x23, 1, 255, 255, 255, 255, 0, 1, 0, 0, 0])
        );
        let first = chunk(1, 3, 0, b"hello");
        let mut wrong_id = first.clone();
        wrong_id[0] ^= 1;
        for bad in [
            valid.clone(),
            wrong_id,
            chunk(2, 3, 0, b"h"),
            chunk(1, 2, 0, b"h"),
            chunk(1, 3, 1, b"h"),
            chunk(1, 3, 0, b""),
            chunk(1, 3, 0, &[0; 10]),
        ] {
            assert!(session.receive(&bad).is_err());
        }
        assert!(matches!(session.receive(&first), Ok(TransferStep::Ack(_))));
        assert!(session.receive(&first).is_err());
        assert!(session.receive(&chunk(2, 3, 5, b"x")).is_err());
        assert!(session.receive(&chunk(2, 3, 5, b"12345")).is_err());
        assert!(session.icon_path(0).is_none());
    }

    #[test]
    fn incomplete_corrupt_or_unrequested_archives_are_atomic() {
        let root = tempfile::tempdir().unwrap();
        let good = record(1, b"valid.dmi", ROOM[3].2);
        let second = record(2, b"valid.dmi", ROOM[3].2);
        let mut too_big = second.clone();
        too_big[18..22].copy_from_slice(&((MAX_ICON + 1) as u32).to_le_bytes());
        let mut truncated = second.clone();
        truncated.pop();
        let mut wrong_kind = second.clone();
        wrong_kind[5] = 4;
        let mut no_nul = second;
        no_nul[31] = 42;
        for second in [
            vec![],
            good.clone(),
            record(7, b"unexpected.dmi", ROOM[3].2),
            record(2, b"fake.dmi", b"\x89PNG\r\n\x1a\n"),
            truncated,
            too_big,
            wrong_kind,
            no_nul,
        ] {
            let mut session = preload(root.path(), "test", &[1, 2]);
            let mut raw = good.clone();
            raw.extend(second);
            assert!(deliver(&mut session, &raw).is_err());
            assert!(session.icon_path(0).is_none());
            assert_eq!(fs::read_dir(root.path().join("test")).unwrap().count(), 0);
        }
    }

    #[test]
    fn install_skips_free_blocks_other_types_and_duplicate_ids() {
        let root = tempfile::tempdir().unwrap();
        let mut session = preload(root.path(), "real-rsc", &[1, 2]);
        // 1) Short free block (active == 0, total 8 bytes < 22-byte active header).
        let mut raw = Vec::new();
        raw.extend_from_slice(&3u32.to_le_bytes());
        raw.push(0);
        raw.extend_from_slice(&[0xaa, 0xbb, 0xcc]);
        // 2) Active non-icon/sound records (PNG rtype=6, TTF rtype=14).
        let mut png_rec = record(99, b"ui.png", b"\x89PNG\r\n\x1a\n");
        png_rec[5] = 6;
        raw.extend_from_slice(&png_rec);
        let mut ttf_rec = record(100, b"font.ttf", b"\x00\x01\x00\x00");
        ttf_rec[5] = 14;
        raw.extend_from_slice(&ttf_rec);
        // 3) Valid requested icon #1, followed by a duplicate #1, then #2.
        let rec1 = record(1, b"a.dmi", ROOM[1].2);
        raw.extend_from_slice(&rec1);
        raw.extend_from_slice(&rec1);
        raw.extend_from_slice(&record(2, b"b.dmi", ROOM[3].2));

        deliver(&mut session, &raw).unwrap();
        assert_eq!(
            fs::read(root.path().join(session.icon_path(0).unwrap())).unwrap(),
            ROOM[1].2
        );
        assert_eq!(
            fs::read(root.path().join(session.icon_path(1).unwrap())).unwrap(),
            ROOM[3].2
        );
    }

    fn encode_record_bytes(bytes: &mut [u8], state: &mut u32) {
        for byte in bytes {
            *byte ^= *state as u8;
            let stored = *byte;
            let mut x = state.wrapping_add(u32::from(stored));
            x = x.wrapping_add(0x7ed55d16).wrapping_add(x << 12);
            x = (x ^ 0xc761c23c) ^ (x >> 19);
            x = x.wrapping_add(0x165667b1).wrapping_add(x << 5);
            x = x.wrapping_add(0xd3a2646c) ^ (x << 9);
            x = x.wrapping_add(0xfd7046c5).wrapping_add(x << 3);
            *state = (x ^ 0xb55a4f09) ^ (x >> 16);
        }
    }

    #[test]
    fn single_cold_slot_accepts_the_stock_individual_offer() {
        let root = tempfile::tempdir().unwrap();
        let bytes = ROOM[1].2;
        let id = crate::byond_resources::update_content_id(u32::MAX, bytes);
        let mut session = ResourceSession::new(root.path(), "single").unwrap();
        let mut row = id.to_le_bytes().to_vec();
        row.push(ICON);
        session.announce(&row).unwrap();
        assert_eq!(session.request().unwrap().unwrap(), [0; 4]);
        let mut offer = Vec::new();
        for field in [id, u32::MAX, 0, 2] {
            offer.extend(field.to_le_bytes());
        }
        offer.push(1);
        offer.extend((bytes.len() as u32).to_le_bytes());
        offer.extend(b"\x83equipment.dmi\0##action=load_rsc\0\0");
        assert!(matches!(session.receive(&offer), Ok(TransferStep::Ack(_))));
        let mut encoded = bytes.to_vec();
        let mut state = id;
        encode_record_bytes(&mut encoded, &mut state);
        let mut chunk = Vec::new();
        for field in [id, u32::MAX, 1, 2, 0] {
            chunk.extend(field.to_le_bytes());
        }
        chunk.extend(encoded);
        assert_eq!(session.receive(&chunk).unwrap(), TransferStep::Complete);
        assert_eq!(fs::read(root.path().join(session.icon_path(0).unwrap())).unwrap(), bytes);
    }

    #[test]
    fn install_decodes_flagged_bulk_rsc_records() {
        let root = tempfile::tempdir().unwrap();
        let mut session = ResourceSession::new(root.path(), "flagged").unwrap();
        let icon_id = 0x1122_3344u32;
        let sound_id = 0x5566_7788u32;
        let mut table = Vec::new();
        table.extend_from_slice(&icon_id.to_le_bytes());
        table.push(ICON);
        table.extend_from_slice(&sound_id.to_le_bytes());
        table.push(SOUND);
        session.announce(&table).unwrap();
        assert!(session.request().unwrap().is_some());

        let flag_record = |rtype: u8, id: u32, name: &[u8], payload: &[u8]| {
            let mut encoded_payload = payload.to_vec();
            let mut state = id;
            encode_record_bytes(&mut encoded_payload, &mut state);
            let mut rec = record(id, name, &encoded_payload);
            rec[5] = rtype | 0x80;
            let mut id_state = FLAGGED_ID_STATE;
            encode_record_bytes(&mut rec[6..10], &mut id_state);
            rec
        };

        let sound_payload = b"RIFF\x00\x00\x00\x00WAVE";
        let mut raw = flag_record(ICON, icon_id, b"sprite.dmi", ROOM[1].2);
        raw.extend_from_slice(&flag_record(SOUND, sound_id, b"fx/beep.wav", sound_payload));

        deliver(&mut session, &raw).unwrap();
        assert_eq!(
            fs::read(root.path().join(session.icon_path(0).unwrap())).unwrap(),
            ROOM[1].2
        );
        assert_eq!(
            fs::read(root.path().join(session.sound_path(1).unwrap())).unwrap(),
            sound_payload
        );
    }

    #[test]
    fn gzip_length_and_checksum_are_checked_before_install() {
        let root = tempfile::tempdir().unwrap();
        let raw = record(1, b"toy.dmi", ROOM[3].2);
        let valid = pack(&raw);
        let mut corrupt = valid.clone();
        let crc = corrupt.len() - 8;
        corrupt[crc] ^= 1;
        for (size, packed) in [
            (raw.len() - 1, valid.clone()),
            (raw.len() + 1, valid.clone()),
            (raw.len(), [&valid[..], b"extra"].concat()),
            (raw.len(), valid[..crc].to_vec()),
            (raw.len(), corrupt),
        ] {
            let mut session = preload(root.path(), "test", &[1]);
            session.receive(&offer(size, packed.len(), 2)).unwrap();
            assert!(session.receive(&chunk(1, 2, 0, &packed)).is_err());
            assert!(session.icon_path(0).is_none());
        }
    }

    #[test]
    fn invalid_pixels_metadata_and_frame_expansion_are_rejected() {
        let png = |desc: &str| {
            let mut encoder = lodepng::Encoder::new();
            encoder.set_text_compression(true);
            encoder
                .info_png_mut()
                .add_text("Description", desc)
                .unwrap();
            encoder
                .encode(&[lodepng::RGBA::new(0, 0, 0, 255)], 1, 1)
                .unwrap()
        };
        let desc = "# BEGIN DMI\nversion = 4.0\nwidth = 1\nheight = 1\nstate = \"\"\n";
        let valid = png(&format!("{desc}frames = 1\n# END DMI\n"));
        validate_dmi(&valid).unwrap();
        for bad in [
            png("invalid"),
            png(&format!("{desc}frames = 2\n# END DMI\n")),
            png(&format!(
                "{desc}frames = 999999999999\ndelay = 1\n# END DMI\n"
            )),
            png(&"x".repeat(dm::dmi::MAX_PNG_METADATA + 1)),
            valid[..valid.len() - 12].to_vec(),
            [&valid[..], b"extra"].concat(),
        ] {
            assert!(validate_dmi(&bad).is_err());
        }
        let mut bad_crc = valid;
        bad_crc[29] ^= 1;
        assert!(validate_dmi(&bad_crc).is_err());
    }

    #[test]
    fn failed_publish_does_not_install_paths_or_leave_a_staging_directory() {
        let root = tempfile::tempdir().unwrap();
        let mut session = preload(root.path(), "test", &[1]);
        let target = root.path().join("test/icons");
        fs::write(&target, b"existing").unwrap();
        assert!(deliver(&mut session, &record(1, b"toy.dmi", ROOM[3].2)).is_err());
        assert_eq!(session.icon_path(0), None);
        assert_eq!(fs::read(&target).unwrap(), b"existing");
        assert_eq!(fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn padded_rsc_record_uses_its_name_terminator_and_declared_icon_length() {
        let root = tempfile::tempdir().unwrap();
        let mut session = preload(root.path(), "test", &[1, 2]);
        let mut first = record(2, b"x", ROOM[2].2);
        first.extend([17; 8192]);
        let len = (first.len() - 5) as u32;
        first[..4].copy_from_slice(&len.to_le_bytes());
        first.extend(record(1, b"", ROOM[3].2));
        deliver(&mut session, &first).unwrap();
        assert_eq!(
            fs::read(root.path().join(session.icon_path(1).unwrap())).unwrap(),
            ROOM[2].2
        );
        assert_eq!(
            fs::read(root.path().join(session.icon_path(0).unwrap())).unwrap(),
            ROOM[3].2
        );
    }

    #[test]
    #[ignore = "exercises over 200 MiB of temporary disk"]
    fn large_preload_streams_packed_and_expanded_archives_above_64_mib() {
        let root = tempfile::tempdir().unwrap();
        let mut session = ResourceSession::new(root.path(), "large").unwrap();
        let mut gzip = GzEncoder::new(tempfile::tempfile().unwrap(), Compression::none());
        let mut raw_len = 0;
        for id in 0..168u32 {
            let mut row = id.to_le_bytes().to_vec();
            row.push(ICON);
            session.announce(&row).unwrap();
            let record = record(id, b"atlas.dmi", ROOM[0].2);
            raw_len += record.len();
            gzip.write_all(&record).unwrap();
        }
        let mut source = gzip.finish().unwrap();
        let size = source.metadata().unwrap().len() as usize;
        assert!(size > 64 << 20 && raw_len > 64 << 20);
        assert_eq!(session.request().unwrap().unwrap().len(), 168 * 4);
        source.rewind().unwrap();
        let parts = size.div_ceil(523_776) as u32 + 1;
        let mut packet = offer(raw_len, size, parts);
        let mut offset = 0;
        while let TransferStep::Ack(ack) = session.receive(&packet).unwrap() {
            let next = word(&ack, 9).unwrap();
            let len = (size - offset).min(523_776);
            packet = chunk(next, parts, offset as u32, &[]);
            packet.resize(20 + len, 0);
            source.read_exact(&mut packet[20..]).unwrap();
            offset += len;
        }
        assert_eq!(offset, size);
        for slot in 0..168 {
            let path = root.path().join(session.icon_path(slot).unwrap());
            assert_eq!(fs::read(path).unwrap(), ROOM[0].2);
        }
    }

    /// Offline corpus check against a trusted local DreamMaker archive.
    #[test]
    #[ignore = "requires a large project archive in DMRUN_STOCK_RSC"]
    fn validate_stock_icon_archive() -> Result<()> {
        let path = crate::settings::env_var_os("DMRUN_STOCK_RSC").context("set DMRUN_STOCK_RSC")?;
        let data = fs::read(path)?;
        let mut records = data.as_slice();
        let mut checked = 0;
        while !records.is_empty() {
            let size = word(records, 0)? as usize + 5;
            let (record, tail) = records.split_at_checked(size).context("truncated RSC record")?;
            records = tail;
            if record.get(4..6) != Some(&[1, ICON]) {
                continue;
            }
            let len = word(record, 18)? as usize;
            let (name, payload) = split_nul(&record[22..])?;
            validate_dmi(payload.get(..len).context("truncated DMI")?)
                .with_context(|| String::from_utf8_lossy(name).into_owned())?;
            checked += 1;
        }
        ensure!(checked != 0, "archive contains no DMI records");
        println!("Validated {checked} stock DMI records");
        Ok(())
    }
}
