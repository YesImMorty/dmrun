//! BYOND 516 cache announcements and the deferred bulk DMI transfer.
//! Client requests contain table slots; resource hashes are solely cache keys.
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use flate2::{write::GzEncoder, Compression};
use sha2::{Digest, Sha256};

// Bound the immutable on-disk snapshot separately from each icon. A Nova
// archive can contain over 64 MiB of static icons alone.
const SNAPSHOT_LIMIT: usize = 1024 << 20;
const ICON_LIMIT: usize = 32 << 20;
const CHUNK: usize = 523_776;
const NO_TRANSLATION: u32 = u32::MAX;
pub const RESOURCE_SOUND: u8 = 2;
pub const RESOURCE_ICON: u8 = 3;
pub const RESOURCE_FONT: u8 = 14;

pub fn resource_kind_for_path(path: &str) -> Option<u8> {
    match Path::new(path).extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "dmi" => Some(RESOURCE_ICON),
        "wav" | "ogg" | "mp3" | "mid" | "midi" | "mod" | "xm" | "s3m" | "it" | "raw" => Some(RESOURCE_SOUND),
        "ttf" | "otf" => Some(RESOURCE_FONT),
        _ => None,
    }
}

// Non-reflected BYOND content CRC lookup table, polynomial 0xaf.
static CRC_TABLES: [[u32; 256]; 8] = {
    let mut table = [[0; 256]; 8];
    let mut i = 0;
    while i < 256 {
        let mut x = (i as u32) << 24;
        let mut j = 0;
        while j < 8 {
            x = (x << 1) ^ if x >> 31 != 0 { 0xaf } else { 0 };
            j += 1;
        }
        table[0][i] = x;
        i += 1;
    }
    // Each later slice includes the effect of one more trailing zero byte.
    let mut slice = 1;
    while slice < 8 {
        let mut i = 0;
        while i < 256 {
            let prev = table[slice - 1][i];
            table[slice][i] = (prev << 8) ^ table[0][(prev >> 24) as usize];
            i += 1;
        }
        slice += 1;
    }
    table
};

/// DreamMaker's content ID uses an all-ones initial state and no final XOR.
pub fn update_content_id(mut state: u32, bytes: &[u8]) -> u32 {
    let (blocks, tail) = bytes.as_chunks::<8>();
    for block in blocks {
        let [a, b, c, d] = (state ^ u32::from_be_bytes([block[0], block[1], block[2], block[3]])).to_be_bytes();
        state = CRC_TABLES[7][a as usize] ^ CRC_TABLES[6][b as usize]
            ^ CRC_TABLES[5][c as usize] ^ CRC_TABLES[4][d as usize]
            ^ CRC_TABLES[3][block[4] as usize] ^ CRC_TABLES[2][block[5] as usize]
            ^ CRC_TABLES[1][block[6] as usize] ^ CRC_TABLES[0][block[7] as usize];
    }
    tail.iter().fold(state, |crc, byte| {
        (crc << 8) ^ CRC_TABLES[0][((crc >> 24) as u8 ^ byte) as usize]
    })
}

struct Icon {
    path: String,
    kind: u8,
    hash: u32,
    offset: u64,
    len: u32,
    modified: u32,
}

#[derive(Default)]
pub struct Resources {
    icons: Vec<Option<Icon>>,
    slots: HashMap<String, u32>,
    // Keep the snapshot open without a pathname that would survive exec.
    snapshot: Option<Mutex<File>>,
    // The last requested bundle covers cold installs as well as clients with
    // identical warm caches. Other slot sets can compress independently.
    latest: Mutex<Option<Arc<RequestedBundle>>>,
}

impl Resources {
    /// DreamSeeker checks DreamMaker's resource ID before installing an icon.
    /// Match existing archive records to their sources. When the default
    /// archive is absent, derive the same IDs from declared source bytes.
    pub fn load(
        root: &Path,
        names: Vec<String>,
        archive: &Path,
        required: bool,
    ) -> anyhow::Result<Self> {
        let mut result = Self::default();
        if names.is_empty() && !required {
            return Ok(result);
        }
        let file = match std::fs::File::open(archive) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound && !required => {
                return Self::from_sources(root, names);
            }
            Err(e) => return Err(e.into()),
        };
        let names: HashSet<String> = names.into_iter().collect();
        // The preprocessor resolves resource literals to their on-disk spelling.
        // DreamMaker retains the spelling used in the DM source in its archive.
        let mut folded = HashMap::new();
        for name in &names {
            folded
                .entry(name.to_ascii_lowercase())
                .and_modify(|unique| *unique = None)
                .or_insert(Some(name));
        }
        let file_len = file.metadata()?.len();
        let mut stream = BufReader::new(file);
        let mut offset = 0;
        let mut size = 0;
        let mut snapshot = tempfile::tempfile()?;
        let mut archived = [0u8; 32 * 1024];
        let mut on_disk = [0u8; 32 * 1024];
        while offset < file_len {
            let mut header = [0; 22];
            stream.read_exact(&mut header)?;
            let word = |i: usize| u32::from_le_bytes(header[i..i + 4].try_into().unwrap());
            let next = offset + u64::from(word(0)) + 5;
            anyhow::ensure!(
                next <= file_len && next >= offset + 22,
                "invalid RSC record size"
            );
            let len = word(18) as usize;
            let rtype = header[5];
            let is_icon = rtype == RESOURCE_ICON;
            let min_len = if is_icon { 8 } else { 1 };
            if header[4] == 1
                && matches!(rtype, RESOURCE_SOUND | RESOURCE_ICON | RESOURCE_FONT)
                && len <= ICON_LIMIT
                && len <= SNAPSHOT_LIMIT - size
                && result.icons.len() < 65535
            {
                // Incremental DreamMaker builds can leave padding after the
                // PNG in an RSC record. The C string, not the record span,
                // determines where the logical payload starts.
                let available = (next - offset - 22)
                    .checked_sub(len as u64)
                    .ok_or_else(|| anyhow::anyhow!("invalid RSC payload length"))?;
                let mut name = Vec::new();
                (&mut stream)
                    .take(available.min(4096))
                    .read_until(0, &mut name)?;
                let name = name
                    .strip_suffix(&[0])
                    .ok_or_else(|| anyhow::anyhow!("invalid RSC name length"))?;
                let name = std::str::from_utf8(name).unwrap_or("");
                let declared = names.get(name).or_else(|| {
                    let candidate = folded.get(&name.to_ascii_lowercase()).copied().flatten()?;
                    // A separate file with the archive's exact spelling takes
                    // precedence. Never bind it to a different declared icon.
                    let exact = dmrun_core::media_path::safe_join(root, name, true);
                    (exact.is_none() || exact == dmrun_core::media_path::safe_join(root, candidate, true))
                        .then_some(candidate)
                });
                if let Some(declared) =
                    declared.filter(|path| !result.slots.contains_key(path.as_str()))
                {
                    if let Some(path) = dmrun_core::media_path::safe_join(root, declared, true) {
                        let mut disk = std::fs::File::open(path)?;
                        if disk.metadata()?.is_file()
                            && disk.metadata()?.len() == len as u64
                            && len >= min_len
                        {
                            let mut copied = 0;
                            while copied < len {
                                let n = archived.len().min(len - copied);
                                stream.read_exact(&mut archived[..n])?;
                                disk.read_exact(&mut on_disk[..n])?;
                                if archived[..n] != on_disk[..n]
                                    || (is_icon && copied == 0 && !archived.starts_with(b"\x89PNG\r\n\x1a\n"))
                                {
                                    break;
                                }
                                snapshot.write_all(&archived[..n])?;
                                copied += n;
                            }
                            if copied == len {
                                result
                                    .slots
                                    .insert(declared.clone(), result.icons.len() as u32);
                                result.icons.push(Some(Icon {
                                    path: name.to_string(),
                                    kind: rtype,
                                    offset: size as u64,
                                    len: len as u32,
                                    hash: word(6),
                                    modified: word(14),
                                }));
                                size += len;
                            } else if copied > 0 {
                                snapshot.set_len(size as u64)?;
                                snapshot.seek(SeekFrom::Start(size as u64))?;
                            }
                        }
                    }
                }
            }
            stream.seek(SeekFrom::Start(next))?;
            offset = next;
        }
        result.snapshot = Some(Mutex::new(snapshot));
        eprintln!(
            "[byond] native preload: {} DMI resources, {size} bytes, {} omitted",
            result.icons.len(),
            names.len() - result.icons.len()
        );
        Ok(result)
    }

    fn from_sources(root: &Path, mut names: Vec<String>) -> anyhow::Result<Self> {
        use std::sync::atomic::{AtomicUsize, Ordering};

        names.sort_unstable();
        names.dedup();
        let declared = names.len();
        let mut candidates = Vec::new();
        for name in names {
            // Bound the NUL-terminated archive name as well as its payload.
            if name.len() >= 4096 {
                continue;
            }
            let Some(kind) = resource_kind_for_path(&name) else {
                continue;
            };
            let Some(path) = dmrun_core::media_path::safe_join(root, &name, true) else {
                continue;
            };
            if !path.is_file() {
                continue;
            }
            let len = std::fs::metadata(&path)?.len();
            let min_len = if kind == RESOURCE_ICON { 8 } else { 1 };
            if !(min_len..=ICON_LIMIT as u64).contains(&len) {
                continue;
            }
            candidates.push((name, kind, path, len as usize));
        }

        type Preloaded = io::Result<Option<(String, u8, Vec<u8>, u32)>>;
        let mut loaded: Vec<Option<Preloaded>> = (0..candidates.len()).map(|_| None).collect();
        let workers = std::thread::available_parallelism()
            .map_or(4, |n| n.get().min(8))
            .max(1)
            .min(candidates.len().max(1));
        if !candidates.is_empty() {
            let next = AtomicUsize::new(0);
            let slots: Vec<Mutex<Option<Preloaded>>> =
                (0..candidates.len()).map(|_| Mutex::new(None)).collect();
            std::thread::scope(|scope| {
                for _ in 0..workers {
                    scope.spawn(|| loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= candidates.len() {
                            break;
                        }
                        let (ref name, kind, ref path, expected_len) = candidates[i];
                        let item = (|| -> io::Result<Option<(String, u8, Vec<u8>, u32)>> {
                            let bytes = std::fs::read(path)?;
                            if bytes.len() != expected_len {
                                return Err(io::Error::other(format!(
                                    "resource size changed during snapshot: {name}"
                                )));
                            }
                            if kind == RESOURCE_ICON && !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                                return Ok(None);
                            }
                            let hash = update_content_id(u32::MAX, &bytes);
                            Ok(Some((name.clone(), kind, bytes, hash)))
                        })();
                        *slots[i].lock().unwrap() = Some(item);
                    });
                }
            });
            for (dst, slot) in loaded.iter_mut().zip(slots) {
                *dst = slot.into_inner().unwrap();
            }
        }

        let mut result = Self::default();
        let mut snapshot = tempfile::tempfile()?;
        let mut writer = io::BufWriter::with_capacity(256 * 1024, &mut snapshot);
        let mut size = 0;
        for entry in loaded {
            if result.icons.len() == u16::MAX as usize || size == SNAPSHOT_LIMIT {
                break;
            }
            let Some((name, kind, bytes, hash)) = entry.unwrap()? else {
                continue;
            };
            if bytes.len() > SNAPSHOT_LIMIT - size {
                continue;
            }
            writer.write_all(&bytes)?;
            let len = bytes.len();
            result.slots.insert(name.clone(), result.icons.len() as u32);
            result.icons.push(Some(Icon {
                path: name,
                kind,
                hash,
                offset: size as u64,
                len: len as u32,
                modified: 0,
            }));
            size += len;
        }
        writer.flush()?;
        drop(writer);
        result.snapshot = Some(Mutex::new(snapshot));
        eprintln!(
            "[byond] source preload: {} DMI resources, {size} bytes, {} omitted",
            result.icons.len(),
            declared - result.icons.len()
        );
        Ok(result)
    }

    /// DreamSeeker interprets the low bits of a file ref as the announcement
    /// slot. Keep non-icon and unavailable references in place without
    /// publishing any names, content IDs, or bytes for them.
    pub fn bind_vm_slots<'a>(mut self, names_by_id: impl Iterator<Item = &'a str>) -> Self {
        let mut loaded = std::mem::take(&mut self.icons);
        let mut slots = std::mem::take(&mut self.slots);
        for name in names_by_id.take(u16::MAX as usize) {
            let icon = slots.remove_entry(name).and_then(|(name, old_slot)| {
                self.slots.insert(name, self.icons.len() as u32);
                loaded[old_slot as usize].take()
            });
            self.icons.push(icon);
        }
        self
    }

    pub fn len(&self) -> u32 {
        self.icons.len() as u32
    }

    pub fn slot(&self, name: &str) -> Option<u32> {
        self.slots.get(name).copied()
    }

    pub fn slot_len(&self, slot: u32) -> Option<u32> {
        self.icons.get(slot as usize)?.as_ref().map(|icon| icon.len)
    }

    pub fn announcement(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.icons.len() * 5);
        for icon in &self.icons {
            if let Some(icon) = icon {
                out.extend(icon.hash.to_le_bytes());
                out.push(icon.kind);
            } else {
                out.extend([0; 5]);
            }
        }
        out
    }

    pub fn transfer(&self, request: &[u8]) -> io::Result<Transfer> {
        self.transfer_with_cache(request, true)
    }

    pub fn transfer_with_cache(&self, request: &[u8], cache_as_latest: bool) -> io::Result<Transfer> {
        // A repeated single slot is the stock bulk form for one resource.
        let request = match request.split_at_checked(4) {
            Some((slot, repeated)) if slot == repeated => slot,
            _ => request,
        };
        if request.is_empty() || request.len() % 4 != 0 || request.len() / 4 > self.icons.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid DMI slot list",
            ));
        }
        let mut slots = Vec::with_capacity(request.len() / 4);
        let mut seen = HashSet::new();
        for word in request.chunks_exact(4) {
            let slot = u32::from_le_bytes(word.try_into().unwrap()) as usize;
            if self.icons.get(slot).and_then(Option::as_ref).is_none() || !seen.insert(slot) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid DMI slot",
                ));
            }
            slots.push(slot);
        }
        if !cache_as_latest {
            let cached = {
                let latest = self.latest.lock().unwrap();
                latest.as_ref().filter(|last| last.slots == slots).cloned()
            };
            if let Some(slot_set) = cached {
                let mut packed = slot_set.packed.lock().unwrap();
                let bundle = match packed.as_ref() {
                    Some(bundle) => Arc::clone(bundle),
                    None => {
                        let bundle = self.pack(&slot_set.slots)?;
                        *packed = Some(Arc::clone(&bundle));
                        bundle
                    }
                };
                return Ok(Transfer { bundle, next: 1 });
            }
            let bundle = self.pack(&slots)?;
            return Ok(Transfer { bundle, next: 1 });
        }
        let slot_set = {
            let mut latest = self.latest.lock().unwrap();
            match latest.as_ref().filter(|last| last.slots == slots) {
                Some(last) => Arc::clone(last),
                None => {
                    let entry = Arc::new(RequestedBundle {
                        slots,
                        packed: Mutex::new(None),
                    });
                    *latest = Some(Arc::clone(&entry));
                    entry
                }
            }
        };
        let mut packed = slot_set.packed.lock().unwrap();
        let bundle = match packed.as_ref() {
            Some(bundle) => Arc::clone(bundle),
            None => {
                let bundle = self.pack(&slot_set.slots)?;
                *packed = Some(Arc::clone(&bundle));
                bundle
            }
        };
        Ok(Transfer { bundle, next: 1 })
    }

    fn pack(&self, slots: &[usize]) -> io::Result<Arc<Bundle>> {
        let source = self.snapshot.as_ref()
            .ok_or_else(|| io::Error::other("missing DMI snapshot"))?;
        let output = HashedFile {
            file: tempfile::tempfile()?,
            digest: Sha256::new(),
        };
        let mut encoder = GzEncoder::new(io::BufWriter::new(output), Compression::fast());
        let mut pixels = Vec::new();
        let mut size = 0u32;
        for &slot in slots {
            let icon = self.icons[slot].as_ref().expect("validated DMI slot");
            let len = icon.len;
            let record_len = len + icon.path.len() as u32 + 18;
            encoder.write_all(&record_len.to_le_bytes())?;
            encoder.write_all(&[1, icon.kind])?;
            encoder.write_all(&icon.hash.to_le_bytes())?;
            encoder.write_all(&icon.modified.to_le_bytes())?;
            encoder.write_all(&icon.modified.to_le_bytes())?;
            encoder.write_all(&len.to_le_bytes())?;
            encoder.write_all(icon.path.as_bytes())?;
            encoder.write_all(&[0])?;
            pixels.resize(len as usize, 0);
            read_resource(source, icon.offset, &mut pixels)?;
            encoder.write_all(&pixels)?;
            size += record_len + 5;
        }
        let output = encoder.finish()?.into_inner().map_err(|e| e.into_error())?;
        let packed_len =
            u32::try_from(output.file.metadata()?.len()).map_err(io::Error::other)?;
        let hash = u32::from_le_bytes(output.digest.finalize()[..4].try_into().unwrap());
        Ok(Arc::new(Bundle {
            file: Mutex::new(output.file),
            hash,
            size,
            packed_len,
        }))
    }
}

// Readers share an anonymous file but keep their logical offsets separately.
fn read_resource(file: &Mutex<File>, offset: u64, bytes: &mut [u8]) -> io::Result<()> {
    let mut file = file.lock().unwrap();
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(bytes)
}

/// Hash the exact compressed bytes while writing the native transfer offer.
struct HashedFile {
    file: File,
    digest: Sha256,
}

impl Write for HashedFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = self.file.write(bytes)?;
        self.digest.update(&bytes[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

struct RequestedBundle {
    slots: Vec<usize>,
    packed: Mutex<Option<Arc<Bundle>>>,
}

struct Bundle {
    file: Mutex<File>,
    hash: u32,
    size: u32,
    packed_len: u32,
}

pub struct Transfer {
    bundle: Arc<Bundle>,
    next: u32,
}

impl Transfer {
    fn prefix(&self, index: u32) -> Vec<u8> {
        let count = self.bundle.packed_len.div_ceil(CHUNK as u32) + 1;
        [self.bundle.hash, NO_TRANSLATION, index, count]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect()
    }

    pub fn offer(&self) -> Vec<u8> {
        let mut body = self.prefix(0);
        body.push(1);
        body.extend(self.bundle.size.to_le_bytes());
        body.extend(b"\x0aresources\0##action=load_rsc\0\x01");
        body.extend(self.bundle.packed_len.to_le_bytes());
        body
    }

    pub fn chunk(&mut self, ack: &[u8]) -> Option<Vec<u8>> {
        let offset = (self.next as usize - 1) * CHUNK;
        if ack.len() != 13
            || ack[..4] != self.bundle.hash.to_le_bytes()
            || ack[4..8] != NO_TRANSLATION.to_le_bytes()
            || ack[8] != 0
            || ack[9..] != self.next.to_le_bytes()
            || offset >= self.bundle.packed_len as usize
        {
            return None;
        }
        let mut body = self.prefix(self.next);
        body.extend((offset as u32).to_le_bytes());
        let start = body.len();
        body.resize(
            start + CHUNK.min(self.bundle.packed_len as usize - offset),
            0,
        );
        read_resource(&self.bundle.file, offset as u64, &mut body[start..]).ok()?;
        self.next += 1;
        Some(body)
    }

    pub fn is_finished(&self) -> bool {
        (self.next as usize - 1).saturating_mul(CHUNK) >= self.bundle.packed_len as usize
    }

    pub fn same_bundle(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.bundle, &other.bundle)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn resource_crc_matches_polynomial_across_unaligned_reads() {
        let data: Vec<u8> = (0..257).map(|i| (i * 173 + 97) as u8).collect();
        for start in 0..8 {
            let bytes = &data[start..];
            let mut expected = 0x3407c25a;
            for len in 0..=bytes.len() {
                assert_eq!(super::update_content_id(0x3407c25a, &bytes[..len]), expected);
                if let Some(&byte) = bytes.get(len) {
                    expected ^= u32::from(byte) << 24;
                    for _ in 0..8 {
                        expected = (expected << 1) ^ if expected >> 31 != 0 { 0xaf } else { 0 };
                    }
                }
            }
            for split in 0..=bytes.len() {
                let prefix = super::update_content_id(0x3407c25a, &bytes[..split]);
                assert_eq!(super::update_content_id(prefix, &bytes[split..]), expected);
            }
        }
    }

    use super::*;

    fn packed_bytes(bundle: &Bundle) -> Vec<u8> {
        let mut bytes = vec![0; bundle.packed_len as usize];
        read_resource(&bundle.file, 0, &mut bytes).unwrap();
        bytes
    }

    // The stock archive IDs are byte-specific. The hello project is editable
    // in Studio, so keep its frequently edited floor sheet as a golden fixture.
    fn stock_icon(name: &str) -> std::path::PathBuf {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        if name == "floors.dmi" {
            root.join("tests/fixtures/stock-floor.dmi")
        } else {
            root.join("../../examples/hello/icons").join(name)
        }
    }

    #[test]
    fn source_snapshot_matches_stock_ids_and_survives_source_removal() {
        let dir = tempfile::tempdir().unwrap();
        let names = ["floors", "pets", "toy", "walls"];
        let ids: [u32; 4] = [0x639a797e, 0x2744b2d7, 0x58e8e372, 0x045d028a];
        let paths: Vec<_> = names.iter().map(|name| format!("{name}.dmi")).collect();
        for path in &paths {
            std::fs::copy(stock_icon(path), dir.path().join(path)).unwrap();
        }
        let mut input = paths.clone();
        input.reverse();
        input.push(paths[0].clone());
        let archive = dir.path().join("hello.rsc");
        assert!(Resources::load(dir.path(), input.clone(), &archive, true).is_err());
        let cache = Resources::load(dir.path(), input, &archive, false).unwrap();
        let other = Resources::load(dir.path(), paths.clone(), &archive, false).unwrap();
        assert_eq!(cache.announcement(), other.announcement());
        for (idx, path) in paths.iter().enumerate() {
            assert_eq!(cache.slot(path), Some(idx as u32));
            assert_eq!(cache.icons[idx].as_ref().unwrap().hash, ids[idx]);
            std::fs::remove_file(dir.path().join(path)).unwrap();
        }
        let slots = [0, 1, 2, 3];
        let bundle = cache.pack(&slots).unwrap();
        let second = other.pack(&slots).unwrap();
        let packed = packed_bytes(&bundle);
        assert_eq!(packed, packed_bytes(&second));
        let mut decoded = flate2::read::GzDecoder::new(packed.as_slice());
        for (i, path) in paths.iter().enumerate() {
            let bytes = std::fs::read(stock_icon(path)).unwrap();
            let mut header = [0; 22];
            decoded.read_exact(&mut header).unwrap();
            assert_eq!(&header[4..6], &[1, 3]);
            assert_eq!(&header[6..10], &ids[i].to_le_bytes());
            let mut name = vec![0; path.len() + 1];
            decoded.read_exact(&mut name).unwrap();
            assert_eq!(&name[..path.len()], path.as_bytes());
            assert_eq!(name[path.len()], 0);
            let mut payload = vec![0; bytes.len()];
            decoded.read_exact(&mut payload).unwrap();
            assert_eq!(payload, bytes);
        }
        assert_eq!(decoded.read(&mut [0]).unwrap(), 0);
    }

    #[test]
    fn native_file_refs_keep_vm_slots_without_publishing_unavailable_files() {
        let dir = tempfile::tempdir().unwrap();
        for (name, fixture) in [("zebra.dmi", "walls.dmi"), ("ant.dmi", "floors.dmi")] {
            std::fs::copy(stock_icon(fixture), dir.path().join(name)).unwrap();
        }
        std::fs::write(dir.path().join("spacer.txt"), b"not a public icon").unwrap();
        let names = ["zebra.dmi", "spacer.txt", "ant.dmi", "missing.dmi"];
        let icons = vec!["ant.dmi".into(), "zebra.dmi".into(), "missing.dmi".into()];
        let resources = Resources::load(dir.path(), icons, &dir.path().join("room.rsc"), false)
            .unwrap().bind_vm_slots(names.into_iter());
        assert_eq!(resources.len(), 4);
        assert_eq!(resources.slot("zebra.dmi"), Some(0));
        assert_eq!(resources.slot("ant.dmi"), Some(2));
        assert_eq!(resources.slot("spacer.txt"), None);
        assert_eq!(resources.slot("missing.dmi"), None);
        let rows = resources.announcement();
        assert_eq!(rows[0..5], [0x8a, 0x02, 0x5d, 0x04, 3]);
        assert_eq!(rows[5..10], [0; 5]);
        assert_eq!(rows[10..15], [0x7e, 0x79, 0x9a, 0x63, 3]);
        assert_eq!(rows[15..20], [0; 5]);
        for slot in [1u32, 3, 4] {
            assert!(resources.transfer(&slot.to_le_bytes()).is_err());
        }
        let batch = resources.transfer(&2u32.to_le_bytes()).unwrap();
        let mut raw = Vec::new();
        flate2::read::GzDecoder::new(packed_bytes(&batch.bundle).as_slice())
            .read_to_end(&mut raw).unwrap();
        assert_eq!(&raw[22..30], b"ant.dmi\0");
        assert_eq!(raw[30..], std::fs::read(stock_icon("floors.dmi")).unwrap());
    }

    #[test]
    fn source_preload_resolves_same_basename_by_full_path() {
        let dir = tempfile::tempdir().unwrap();
        let icons = [
            ("cargo/door.dmi", "floors.dmi", 0x639a797e_u32),
            ("shuttle/door.dmi", "walls.dmi", 0x045d028a_u32),
        ];
        for (name, fixture, _) in icons {
            let path = dir.path().join(name);
            std::fs::create_dir(path.parent().unwrap()).unwrap();
            std::fs::copy(stock_icon(fixture), path).unwrap();
        }
        std::fs::create_dir(dir.path().join("medbay")).unwrap();
        let missing = "medbay/door.dmi";
        let names = [icons[1].0, missing, icons[0].0].map(str::to_owned);
        let cache =
            Resources::load(dir.path(), names.into(), &dir.path().join("room.rsc"), false).unwrap();

        assert_eq!(cache.len(), 2);
        assert_eq!(cache.slot(missing), None);
        assert_eq!(cache.slot("door.dmi"), None);
        let announcement = cache.announcement();
        for (expected_slot, (name, fixture, id)) in icons.into_iter().enumerate() {
            let slot = cache.slot(name).unwrap();
            assert_eq!(slot, expected_slot as u32);
            let start = expected_slot * 5;
            assert_eq!(&announcement[start..start + 4], &id.to_le_bytes());
            assert_eq!(announcement[start + 4], 3);
            let transfer = cache.transfer(&slot.to_le_bytes()).unwrap();
            let mut raw = Vec::new();
            flate2::read::GzDecoder::new(packed_bytes(&transfer.bundle).as_slice())
                .read_to_end(&mut raw)
                .unwrap();
            let expected = std::fs::read(stock_icon(fixture)).unwrap();
            assert_eq!(&raw[6..10], &id.to_le_bytes());
            let record = raw[22..].strip_prefix(name.as_bytes()).unwrap();
            assert_eq!(record.first(), Some(&0));
            assert!(&record[1..] == expected.as_slice(), "wrong icon for {name}");
        }
    }

    #[test]
    fn source_preload_skips_unsafe_missing_invalid_and_oversize_files() {
        let dir = tempfile::tempdir().unwrap();
        let names = [
            "../outside.dmi",
            "directory.dmi",
            "missing.dmi",
            "bad.dmi",
            "huge.dmi",
            "script.js",
        ];
        std::fs::create_dir(dir.path().join("directory.dmi")).unwrap();
        std::fs::write(dir.path().join("bad.dmi"), b"malformed").unwrap();
        let large = std::fs::File::create(dir.path().join("huge.dmi")).unwrap();
        large.set_len(ICON_LIMIT as u64 + 1).unwrap();
        std::fs::write(dir.path().join("script.js"), b"\x89PNG\r\n\x1a\n").unwrap();
        let load = || {
            Resources::load(
                dir.path(),
                names.iter().map(|s| (*s).to_owned()).collect(),
                &dir.path().join("test.rsc"),
                false,
            )
        };
        assert_eq!(load().unwrap().len(), 0);
        std::fs::write(dir.path().join("test.rsc"), b"corrupt").unwrap();
        assert!(load().is_err());
    }

    #[test]
    #[ignore = "requires a local station fixture, DME and a new output path"]
    fn export_source_dmi_catalog() {
        let dme = std::path::PathBuf::from(dmrun_core::settings::env_var_os("DMRUN_SOURCE_DME").unwrap())
            .canonicalize()
            .unwrap();
        let root = dme.parent().unwrap();
        let ctx = dm::Context::default();
        let mut pp = dm::preprocessor::Preprocessor::new(&ctx, dme.clone()).unwrap();
        pp.define("CBT", "");
        let names: std::collections::BTreeSet<_> = pp
            .filter_map(|t| match t.token {
                dm::lexer::Token::Resource(p)
                    if Path::new(&p)
                        .extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("dmi")) =>
                {
                    Some(p)
                }
                _ => None,
            })
            .collect();
        let absent = tempfile::tempdir().unwrap();
        let cache = Resources::load(
            root,
            names.iter().cloned().collect(),
            &absent.path().join("missing.rsc"),
            false,
        )
        .unwrap();
        let snapshot = cache.snapshot.as_ref().unwrap();
        let mut out = io::BufWriter::new(
            std::fs::File::create_new(dmrun_core::settings::env_var_os("DMRUN_SOURCE_CATALOG").unwrap()).unwrap(),
        );
        for name in names {
            let Some(slot) = cache.slot(&name) else {
                assert!(
                    dmrun_core::media_path::safe_join(root, &name, true).is_none(),
                    "omitted existing declared source: {name}"
                );
                writeln!(
                    out,
                    "{}",
                    serde_json::json!({"path": name, "missing": true})
                )
                .unwrap();
                continue;
            };
            let icon = cache.icons[slot as usize].as_ref().unwrap();
            let bytes = std::fs::read(root.join(&name)).unwrap();
            let mut staged = vec![0; icon.len as usize];
            read_resource(snapshot, icon.offset, &mut staged).unwrap();
            assert_eq!(
                bytes.as_slice(),
                staged.as_slice(),
                "snapshot differs: {name}"
            );
            writeln!(out, "{}", serde_json::json!({"path": name, "slot": slot, "bytes": icon.len,
                "id": format!("{:08x}", icon.hash), "sha256": format!("{:x}", Sha256::digest(&bytes))})).unwrap();
        }
        out.flush().unwrap();
    }

    #[test]
    fn publishes_only_current_declared_resource_records() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = b"\x89PNG\r\n\x1a\nicon";
        let mut rsc = Vec::new();
        for (id, name) in [(19u32, "used.dmi"), (20, "stale.dmi"), (21, "unused.dmi")] {
            let padding = if name == "used.dmi" { 8192 } else { 0 };
            let size = 18 + name.len() + bytes.len() + padding;
            rsc.extend((size as u32).to_le_bytes());
            rsc.extend([1, 3]);
            rsc.extend(id.to_le_bytes());
            rsc.extend([0; 8]);
            rsc.extend((bytes.len() as u32).to_le_bytes());
            rsc.extend(name.as_bytes());
            rsc.push(0);
            rsc.extend(bytes);
            rsc.resize(rsc.len() + padding, 0);
            std::fs::write(dir.path().join(name), bytes).unwrap();
        }
        std::fs::write(dir.path().join("stale.dmi"), b"\x89PNG\r\n\x1a\nedit").unwrap();
        let path = dir.path().join("test.rsc");
        std::fs::write(&path, &rsc).unwrap();
        let names = vec!["used.dmi".to_string(), "stale.dmi".to_string()];
        let icons = Resources::load(dir.path(), names.clone(), &path, true).unwrap();
        assert_eq!(icons.announcement(), [19, 0, 0, 0, 3]);
        assert_eq!(icons.slot("used.dmi"), Some(0));
        assert_eq!(icons.slot("stale.dmi"), None);
        assert_eq!(icons.slot("unused.dmi"), None);
        std::fs::write(&path, &rsc[..rsc.len() - 1]).unwrap();
        assert!(Resources::load(dir.path(), names, &path, true).is_err());
    }

    #[test]
    fn maps_unambiguous_archive_case_to_the_declared_source() {
        let dir = tempfile::tempdir().unwrap();
        let archive_name = "nightmare_items.dmi";
        let declared = "Nightmare_items.dmi";
        let bytes = b"\x89PNG\r\n\x1a\nicon";
        let mut rsc = Vec::from(((18 + archive_name.len() + bytes.len()) as u32).to_le_bytes());
        rsc.extend([1, 3]);
        rsc.extend(17u32.to_le_bytes());
        rsc.extend([0; 8]);
        rsc.extend((bytes.len() as u32).to_le_bytes());
        rsc.extend(archive_name.as_bytes());
        rsc.push(0);
        rsc.extend(bytes);
        let archive = dir.path().join("test.rsc");
        std::fs::write(&archive, rsc).unwrap();
        std::fs::write(dir.path().join(declared), bytes).unwrap();
        let load = |names| Resources::load(dir.path(), names, &archive, true).unwrap();
        let resources = load(vec![declared.into()]);
        assert_eq!(resources.slot(declared), Some(0));
        assert_eq!(resources.icons[0].as_ref().unwrap().path, archive_name);
        assert_eq!(
            load(vec![declared.into(), "NIGHTMARE_items.dmi".into()]).len(),
            0
        );
        if !dir.path().join(archive_name).exists() {
            std::fs::write(dir.path().join(archive_name), b"different icon").unwrap();
            assert_eq!(load(vec![declared.into()]).len(), 0);
        }
    }

    #[test]
    fn transfer_checks_slots_and_acknowledgements() {
        let icon = Icon {
            path: "test.dmi".into(),
            kind: RESOURCE_ICON,
            hash: 42,
            offset: 0,
            len: 100,
            modified: 1,
        };
        let mut snapshot = tempfile::tempfile().unwrap();
        snapshot.write_all(&[1; 100]).unwrap();
        let resources = Resources {
            icons: vec![Some(icon)],
            snapshot: Some(Mutex::new(snapshot)),
            ..Resources::default()
        };
        assert_eq!(resources.announcement(), [42, 0, 0, 0, 3]);
        for invalid in [&[][..], &[0][..], &[1, 0, 0, 0][..], &[0; 12][..]] {
            assert!(resources.transfer(invalid).is_err());
        }
        let mut transfer = resources.transfer(&0u32.to_le_bytes()).unwrap();
        let mut second = resources.transfer(&[0; 8]).unwrap();
        assert!(Arc::ptr_eq(&transfer.bundle, &second.bundle));
        let mut ack = transfer.offer()[..8].to_vec();
        ack.extend([0; 5]);
        assert!(transfer.chunk(&ack).is_none());
        ack[9] = 1;
        let data = transfer.chunk(&ack).unwrap();
        assert!(transfer.chunk(&ack).is_none());
        assert_eq!(second.chunk(&ack).unwrap(), data);
        let mut raw = Vec::new();
        flate2::read::GzDecoder::new(&data[20..])
            .read_to_end(&mut raw)
            .unwrap();
        assert_eq!(raw.len(), transfer.bundle.size as usize);
        assert_eq!(&raw[4..10], &[1, 3, 42, 0, 0, 0]);
        assert_eq!(&raw[22..31], b"test.dmi\0");
        assert_eq!(&raw[31..], &[1; 100]);
    }

    #[test]
    fn shared_bundle_reads_interleaved_chunks() {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&vec![1; CHUNK]).unwrap();
        file.write_all(&[2; 16]).unwrap();
        let bundle = Arc::new(Bundle {
            file: Mutex::new(file),
            hash: 42,
            size: 0,
            packed_len: CHUNK as u32 + 16,
        });
        let mut a = Transfer { bundle: bundle.clone(), next: 1 };
        let mut b = Transfer { bundle, next: 1 };
        let mut ack = a.offer()[..8].to_vec();
        ack.push(0);
        ack.extend(1u32.to_le_bytes());
        assert!(!a.is_finished());
        assert!(!b.is_finished());
        assert!(a.chunk(&ack).unwrap()[20..].iter().all(|&byte| byte == 1));
        assert!(b.chunk(&ack).unwrap()[20..].iter().all(|&byte| byte == 1));
        assert!(!a.is_finished());
        assert!(!b.is_finished());
        ack[9] = 2;
        assert_eq!(&a.chunk(&ack).unwrap()[20..], &[2; 16]);
        assert_eq!(&b.chunk(&ack).unwrap()[20..], &[2; 16]);
        assert!(a.is_finished());
        assert!(b.is_finished());
    }

    // Announced by DreamDaemon 516.1689, which goes by the extension alone.
    #[test]
    fn fonts_are_announced_for_text_on_the_map() {
        let dir = tempfile::tempdir().unwrap();
        let files: [(&str, &[u8], &str); 6] = [
            ("CAPS.TTF", b"\0\x01\0\0caps", "d60af6ab0e"),
            ("junk.ttf", b"junk", "c9a7fb300e"),
            ("one.ttf", b"\0\x01\0\0font", "c56260be0e"),
            ("three.ttf", b"OTTOfont2", "2a3c07290e"),
            ("two.otf", b"OTTOfont", "4c0729ec0e"),
            ("web.woff", b"wOFFfont", ""),
        ];
        for (name, bytes, _) in files {
            std::fs::write(dir.path().join(name), bytes).unwrap();
        }
        let resources = Resources::from_sources(dir.path(), files.map(|(name, ..)| name.into()).to_vec()).unwrap();
        let announced: String = resources.announcement().iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(announced, files.map(|(.., record)| record).concat());
    }

    #[test]
    fn loads_and_packs_sound_resources_alongside_icons() {
        let dir = tempfile::tempdir().unwrap();
        let dmi = include_bytes!("../../../tests/native/equipment.dmi");
        let wav = include_bytes!("../../../tests/native/protocol-probe/beep.wav");
        std::fs::write(dir.path().join("equipment.dmi"), dmi).unwrap();
        std::fs::write(dir.path().join("beep.wav"), wav).unwrap();
        let resources = Resources::from_sources(
            dir.path(),
            vec!["equipment.dmi".into(), "beep.wav".into()],
        )
        .unwrap();
        assert_eq!(resources.len(), 2);
        let ann = resources.announcement();
        assert_eq!(ann.len(), 10);
        // Sorted lexicographically: beep.wav (slot 0, type 2), equipment.dmi (slot 1, type 3)
        assert_eq!(ann[4], RESOURCE_SOUND);
        assert_eq!(ann[9], RESOURCE_ICON);
        assert_eq!(u32::from_le_bytes(ann[0..4].try_into().unwrap()), 0xe8cbe4e0);
        assert_eq!(u32::from_le_bytes(ann[5..9].try_into().unwrap()), 0xbac88c1c);
    }

    #[test]
    fn uncached_transfer_does_not_evict_latest_cache() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::copy(stock_icon("floors.dmi"), dir.path().join("a.dmi")).unwrap();
        std::fs::copy(stock_icon("walls.dmi"), dir.path().join("b.dmi")).unwrap();
        let resources = Resources::from_sources(
            dir.path(),
            vec!["a.dmi".into(), "b.dmi".into()],
        )
        .unwrap();
        let both: Vec<u8> = [0u32, 1].into_iter().flat_map(u32::to_le_bytes).collect();
        let initial = resources.transfer(&both).unwrap();
        let partial = resources.transfer_with_cache(&0u32.to_le_bytes(), false).unwrap();
        assert!(!initial.same_bundle(&partial));
        // The cached full bundle must remain intact after an uncached partial transfer.
        let cached_again = resources.transfer(&both).unwrap();
        assert!(initial.same_bundle(&cached_again));
        // An uncached request that matches `latest` still reuses the cached bundle.
        let uncached_hit = resources.transfer_with_cache(&both, false).unwrap();
        assert!(initial.same_bundle(&uncached_hit));
    }
}
