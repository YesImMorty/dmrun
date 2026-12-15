//! Serve precomputed DMI dictionaries. The source path has already passed the
//! normal resource authorization; the private lookup only uses its SHA-256.
use super::http_asset::{self, ByteCache};
use crc32fast::Hasher;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

pub(super) const MIME: &str = "application/vnd.dmrun.tile-atlas-batch";
const MAX_BATCH: usize = 8 * 1024 * 1024;
pub(super) const MAX_SOURCE: usize = 4 * 1024 * 1024;
const MAX_EXPANDED: usize = MAX_BATCH;
static PARTS: LazyLock<Mutex<ByteCache>> =
    LazyLock::new(|| Mutex::new(ByteCache::new(4096, 32 * 1024 * 1024)));

pub(super) fn requested(req: &tiny_http::Request) -> bool {
    let explicitly_requested = req.headers().iter().any(|h| {
        h.field.equiv("Accept")
            && h.value
                .as_str()
                .split(',')
                .any(|value| value.trim() == MIME)
    });
    explicitly_requested && http_asset::accepts_gzip(req)
}

pub(super) fn invalidate() {
    PARTS.lock().unwrap().clear();
}

struct Part {
    file: Arc<[u8]>,
    size: usize,
    crc: u32,
}
fn part(directory: &Path, png: &[u8]) -> Option<Part> {
    if png.len() < 33 || png.len() > MAX_SOURCE || !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let width = u32::from_be_bytes(png[16..20].try_into().ok()?) as u64;
    let height = u32::from_be_bytes(png[20..24].try_into().ok()?) as u64;
    if width * height <= 512 * 512 {
        return None;
    }
    let sha = http_asset::digest(png);
    let key = format!("{}:{sha}", directory.display());
    let hit = PARTS.lock().unwrap().get(&key);
    // One bounded local read per source revision, including negative results.
    let file = hit.unwrap_or_else(|| http_asset::singleflight(&format!("tile:{key}"), || {
        if let Some(hit) = PARTS.lock().unwrap().get(&key) { return hit; }
        let file = super::open_regular(&directory.join(format!("{sha}.tile")))
            .ok()
            .flatten();
        let bytes = file
            .and_then(|(mut f, len)| {
                use std::io::Read;
                if len < 17
                    || len as usize > png.len() + png.len() / 20 + 12
                    || len as usize > MAX_SOURCE + MAX_SOURCE / 20 + 12
                {
                    return None;
                }
                let mut bytes = vec![0; len as usize];
                f.read_exact(&mut bytes).ok()?;
                Some(bytes)
            })
            .unwrap_or_default();
        let value: Arc<[u8]> = bytes.into();
        PARTS.lock().unwrap().insert(key, value.clone());
        value
    }));
    if !file.starts_with(b"DTP1") || !file.ends_with(&[0, 0, 255, 255]) {
        return None;
    }
    let size = u32::from_le_bytes(file.get(4..8)?.try_into().ok()?) as usize;
    let crc = u32::from_le_bytes(file.get(8..12)?.try_into().ok()?);
    if !(36..=MAX_EXPANDED).contains(&size) {
        return None;
    }
    Some(Part { file, size, crc })
}

// Each precomputed span ends with Z_SYNC_FLUSH, at a byte-aligned block
// boundary. A single gzip stream is required: some browser HTTP decoders
// silently stop after the first concatenated gzip member.
struct Stream {
    wire: Vec<u8>,
    crc: Hasher,
    size: usize,
}
impl Stream {
    fn new() -> Self {
        Self {
            wire: vec![31, 139, 8, 0, 0, 0, 0, 0, 0, 255],
            crc: Hasher::new(),
            size: 0,
        }
    }
    fn append(&mut self, part: &Part) {
        self.wire.extend_from_slice(&part.file[12..]);
        self.crc
            .combine(&Hasher::new_with_initial_len(part.crc, part.size as u64));
        self.size += part.size;
    }
    fn store(&mut self, bytes: &[u8]) {
        for block in bytes.chunks(u16::MAX as usize) {
            let len = block.len() as u16;
            self.wire.push(0); // Non-final, uncompressed DEFLATE block.
            self.wire.extend(len.to_le_bytes());
            self.wire.extend((!len).to_le_bytes());
            self.wire.extend_from_slice(block);
        }
        self.crc.update(bytes);
        self.size += bytes.len();
    }
    fn finish(mut self) -> Vec<u8> {
        self.wire.extend([3, 0]); // Empty final block.
        self.wire.extend(self.crc.finalize().to_le_bytes());
        self.wire.extend((self.size as u32).to_le_bytes());
        self.wire
    }
}

pub(super) fn single(directory: &Path, png: &[u8]) -> Option<Vec<u8>> {
    let part = part(directory, png)?;
    let mut stream = Stream::new();
    stream.append(&part);
    let wire = stream.finish();
    (wire.len() < png.len()).then_some(wire)
}

pub(super) fn batch(directory: &Path, plain: &[u8]) -> Option<Vec<u8>> {
    let mut stream = Stream::new();
    let mut decoded = plain.len();
    let mut offset = 0;
    let mut replaced = false;
    while offset < plain.len() {
        let size = u32::from_le_bytes(plain.get(offset..offset + 4)?.try_into().ok()?) as usize;
        let end = offset.checked_add(4 + size)?;
        let member = plain.get(offset..end)?;
        if let Some(part) = part(directory, &member[4..]).filter(|p| {
            decoded - member.len() + p.size <= MAX_BATCH
                && stream.wire.len() + p.file.len() - 12 + 10 <= end
        }) {
            decoded = decoded - member.len() + part.size;
            stream.append(&part);
            replaced = true;
        } else if size == 0 && decoded + 4 <= MAX_BATCH {
            // Preserve the normal order and number of fallback GETs. They may
            // negotiate the same dictionary even for assets too large to batch.
            stream.store(b"\x04\0\0\0SING");
            decoded += 4;
        } else {
            stream.store(member);
        }
        offset = end;
    }
    if !replaced {
        return None;
    }
    let wire = stream.finish();
    (wire.len() < plain.len()).then_some(wire)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{read::GzDecoder, write::DeflateEncoder, Compression};
    use std::io::{Read, Write};

    fn framed(bytes: &[u8]) -> Vec<u8> {
        let mut member = (bytes.len() as u32).to_le_bytes().to_vec();
        member.extend(bytes);
        member
    }

    #[test]
    fn one_gzip_stream_preserves_mixed_slots_and_validates_source_versions() {
        let dir = tempfile::tempdir().unwrap();
        let mut source = vec![42; 1024];
        source[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        source[16..20].copy_from_slice(&1024u32.to_be_bytes());
        source[20..24].copy_from_slice(&1024u32.to_be_bytes());
        let mut dictionary = vec![0; 4000];
        dictionary[..4].copy_from_slice(b"DTQ1");
        let member = framed(&dictionary);
        let mut writer = DeflateEncoder::new(Vec::new(), Compression::fast());
        writer.write_all(&member).unwrap();
        writer.flush().unwrap();
        let mut part = b"DTP1".to_vec();
        part.extend((member.len() as u32).to_le_bytes());
        part.extend(crc32fast::hash(&member).to_le_bytes());
        part.extend_from_slice(writer.get_ref());
        std::fs::write(
            dir.path()
                .join(format!("{}.tile", http_asset::digest(&source))),
            part,
        )
        .unwrap();

        let neighbors = vec![3; 100_000]; // more than one stored block
        let source_batch = [
            framed(&source),
            framed(&neighbors),
            framed(&[]),
            framed(&source),
        ]
        .concat();
        let encoded = batch(dir.path(), &source_batch).unwrap();
        let mut decoded = Vec::new();
        GzDecoder::new(&encoded[..])
            .read_to_end(&mut decoded)
            .unwrap();
        assert_eq!(
            decoded,
            [
                member.clone(),
                framed(&neighbors),
                framed(b"SING"),
                member.clone()
            ]
            .concat()
        );
        decoded.clear();
        GzDecoder::new(&single(dir.path(), &source).unwrap()[..])
            .read_to_end(&mut decoded)
            .unwrap();
        assert_eq!(decoded, member);
        source[55] ^= 1;
        assert!(single(dir.path(), &source).is_none());
        assert!(batch(dir.path(), &framed(&source)).is_none());
    }

    #[test]
    fn accepts_large_dmi_sheet_up_to_4_mib_and_rejects_oversized_source() {
        let dir = tempfile::tempdir().unwrap();
        // Mirrors icons/effects/96x96.dmi (~2.04 MiB, 2784x2688).
        let mut large_source = vec![7; 2_100_000];
        large_source[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        large_source[16..20].copy_from_slice(&2784u32.to_be_bytes());
        large_source[20..24].copy_from_slice(&2688u32.to_be_bytes());

        let mut dictionary = vec![0; 4_500_000];
        dictionary[..4].copy_from_slice(b"DPN1");
        let member = framed(&dictionary);
        let mut writer = DeflateEncoder::new(Vec::new(), Compression::fast());
        writer.write_all(&member).unwrap();
        writer.flush().unwrap();
        let mut part = b"DTP1".to_vec();
        part.extend((member.len() as u32).to_le_bytes());
        part.extend(crc32fast::hash(&member).to_le_bytes());
        part.extend_from_slice(writer.get_ref());
        std::fs::write(
            dir.path()
                .join(format!("{}.tile", http_asset::digest(&large_source))),
            part,
        )
        .unwrap();

        let encoded_single = single(dir.path(), &large_source).expect("2.1 MiB source should tile-atlas");
        let mut decoded = Vec::new();
        GzDecoder::new(&encoded_single[..]).read_to_end(&mut decoded).unwrap();
        assert_eq!(decoded, member);

        let encoded_batch = batch(dir.path(), &framed(&large_source)).expect("2.1 MiB batch member should tile-atlas");
        decoded.clear();
        GzDecoder::new(&encoded_batch[..]).read_to_end(&mut decoded).unwrap();
        assert_eq!(decoded, member);

        // Sources above MAX_SOURCE (4 MiB) are still rejected.
        let mut oversized = vec![9; MAX_SOURCE + 1];
        oversized[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        oversized[16..20].copy_from_slice(&2784u32.to_be_bytes());
        oversized[20..24].copy_from_slice(&2688u32.to_be_bytes());
        assert!(single(dir.path(), &oversized).is_none());
    }
}
