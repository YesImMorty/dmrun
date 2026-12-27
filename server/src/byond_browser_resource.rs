//! Per-connection, post-READY browse_rsc announcements and cold downloads.
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use flate2::{write::GzEncoder, Compression};

const MAX_FILE: usize = 32 << 20;
const MAX_SESSION: usize = 256 << 20;
const MAX_SLOTS: usize = 65_535;
const MAX_LOGIN_REQUESTS: usize = 4096;
const MAX_LOGIN_BYTES: usize = MAX_SESSION;
const CHUNK: usize = 523_776;

fn content_id(bytes: &[u8]) -> u32 {
    crate::byond_resources::update_content_id(u32::MAX, bytes)
}

pub(crate) fn valid_alias(name: &str) -> bool {
    name.len() <= 1024
        && !name
            .chars()
            .any(|c| c.is_control() || "\\:*?\"<>|#%".contains(c))
        && name.split('/').all(|part| {
            if part.is_empty() || part.ends_with(['.', ' ']) || part.len() > 255 {
                return false;
            }
            let base = part
                .split('.')
                .next()
                .unwrap()
                .trim_end()
                .to_ascii_uppercase();
            !matches!(
                base.as_str(),
                "NUL" | "CON" | "AUX" | "PRN" | "CONIN$" | "CONOUT$"
            ) && !(base.len() == 4
                && (base.starts_with("COM") || base.starts_with("LPT"))
                && base.as_bytes()[3].is_ascii_digit())
        })
}

#[derive(Debug)]
pub(crate) struct Asset {
    name: String,
    id: u32,
    kind: u8,
    bytes: Arc<[u8]>,
}

impl Asset {
    pub(crate) fn read(file: &crate::net::CachedFile, name: &str) -> io::Result<Self> {
        let invalid = io::Error::other;
        let ext = Path::new(name)
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let kind = match ext.as_str() {
            "js" | "css" | "html" | "htm" | "txt" | "woff2" | "woff" | "eot" | "json" | "svg" | "ico" | "cur" | "ogg" | "wav" | "mp3" => 0,
            "png" | "apng" => 6,
            "jpg" | "jpeg" => 11,
            "gif" => 13,
            "ttf" | "otf" => 14,
            _ => return Err(invalid("unsupported source extension")),
        };
        if !valid_alias(name) || name.contains('/') {
            return Err(invalid("invalid resource basename"));
        }
        let bytes = file.read_limited(MAX_FILE)?;
        let valid_font = bytes.starts_with(b"\x00\x01\x00\x00")
            || bytes.starts_with(b"OTTO")
            || bytes.starts_with(b"true")
            || bytes.starts_with(b"typ1")
            || bytes.starts_with(b"ttcf");
        let valid_eot = bytes.len() >= 36 && bytes[34..36] == [0x4c, 0x50];
        let valid_mp3 = bytes.starts_with(b"ID3")
            || (bytes.len() >= 2 && bytes[0] == 0xff && (bytes[1] & 0xe0) == 0xe0);
        let valid_magic = match ext.as_str() {
            "png" | "apng" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "jpg" | "jpeg" => bytes.starts_with(b"\xff\xd8\xff"),
            "gif" => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
            "woff2" => bytes.starts_with(b"wOF2"),
            "woff" => bytes.starts_with(b"wOFF"),
            "eot" => valid_eot,
            "ttf" | "otf" => valid_font,
            "ogg" => bytes.starts_with(b"OggS"),
            "wav" => bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WAVE",
            "mp3" => valid_mp3,
            "ico" => bytes.starts_with(b"\x00\x00\x01\x00"),
            "cur" => bytes.starts_with(b"\x00\x00\x02\x00"),
            "svg" => std::str::from_utf8(&bytes).is_ok_and(|s| s.contains("<svg") || s.contains('<')),
            _ => true,
        };
        if bytes.is_empty() || bytes.len() > MAX_FILE || !valid_magic {
            return Err(invalid("empty, oversized or invalid browser resource"));
        }
        Ok(Self {
            id: content_id(&bytes),
            bytes,
            kind,
            name: name.to_owned(),
        })
    }
}

#[derive(Debug)]
pub(crate) enum Event {
    Announced(Vec<(u16, Vec<u8>)>),
    Request(Vec<u8>),
    Ack(Vec<u8>),
}

struct Transfer {
    id: u32,
    bytes: Arc<[u8]>,
    next: u32,
    count: u32,
}

type Frames = Vec<(u16, Vec<u8>)>;

impl Transfer {
    fn new(assets: &[Arc<Asset>]) -> io::Result<(Self, Vec<u8>)> {
        let asset = &assets[0];
        let (id, bytes, raw_size, action) = if assets.len() == 1 && asset.kind != 3 && asset.bytes.len() <= 16 * 1024 {
            let mut action = vec![asset.kind];
            action.extend(asset.name.bytes());
            action.extend(b"\0##action=load_rsc\0\0");
            (asset.id, asset.bytes.clone(), asset.bytes.len(), action)
        } else {
            let mut size = 0;
            let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
            for asset in assets {
                let len = 23 + asset.name.len() + asset.bytes.len();
                gzip.write_all(&((len - 5) as u32).to_le_bytes())?;
                gzip.write_all(&[1, asset.kind])?;
                gzip.write_all(&asset.id.to_le_bytes())?;
                gzip.write_all(&[0; 8])?;
                gzip.write_all(&(asset.bytes.len() as u32).to_le_bytes())?;
                gzip.write_all(asset.name.as_bytes())?;
                gzip.write_all(&[0])?;
                gzip.write_all(&asset.bytes)?;
                size += len;
            }
            let packed = gzip.finish()?;
            let mut action = b"\x0aresources\0##action=load_rsc\0\x01".to_vec();
            action.extend((packed.len() as u32).to_le_bytes());
            (content_id(&packed), Arc::from(packed), size, action)
        };
        let transfer = Self {
            id,
            count: bytes.len().div_ceil(CHUNK) as u32 + 1,
            bytes,
            next: 1,
        };
        let mut offer = transfer.prefix(0);
        offer.push(1);
        offer.extend((raw_size as u32).to_le_bytes());
        offer.extend(action);
        Ok((transfer, offer))
    }

    fn prefix(&self, i: u32) -> Vec<u8> {
        [self.id, u32::MAX, i, self.count]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect()
    }

    fn chunk(&mut self, ack: &[u8]) -> io::Result<Vec<u8>> {
        if ack.len() != 13
            || ack[..4] != self.id.to_le_bytes()
            || ack[4..9] != [255, 255, 255, 255, 0]
            || ack[9..] != self.next.to_le_bytes()
        {
            return Err(io::Error::other(
                "invalid native browser resource acknowledgement",
            ));
        }
        let offset = (self.next as usize - 1) * CHUNK;
        let mut body = self.prefix(self.next);
        body.extend((offset as u32).to_le_bytes());
        body.extend(&self.bytes[offset..self.bytes.len().min(offset + CHUNK)]);
        self.next += 1;
        Ok(body)
    }
}

#[derive(Default)]
pub(crate) struct Catalog {
    first_slot: u32,
    ids: HashMap<(u32, u8), usize>,
    assets: Vec<Arc<Asset>>,
    size: usize,
    generated: HashMap<String, u32>,
}

impl Catalog {
    pub(crate) fn new(first_slot: u32) -> Self {
        Self { first_slot, ..Self::default() }
    }

    pub(crate) fn publish(&mut self, asset: Arc<Asset>, alias: Option<&str>) -> io::Result<(u32, Frames)> {
        let mut frames = Vec::new();
        let key = (asset.id, asset.kind);
        let i = if let Some(&i) = self.ids.get(&key) {
            if self.assets[i].bytes != asset.bytes {
                return Err(io::Error::other("colliding native resource IDs"));
            }
            i
        } else {
            let i = self.assets.len();
            if i + self.first_slot as usize >= MAX_SLOTS || self.size + asset.bytes.len() > MAX_SESSION {
                return Err(io::Error::other("native resource session limit"));
            }
            let mut row = asset.id.to_le_bytes().to_vec();
            row.push(asset.kind);
            frames.push((14, row));
            self.size += asset.bytes.len();
            self.ids.insert(key, i);
            self.assets.push(asset);
            i
        };
        let slot = self.first_slot + i as u32;
        if let Some(alias) = alias {
            let mut binding = slot.to_le_bytes().to_vec();
            binding.extend(alias.bytes());
            binding.push(0);
            frames.push((254, binding));
        }
        Ok((slot, frames))
    }

    // The transport's late-slot operation holds the catalog lock until the
    // type 14 announcement has been enqueued. Audio uses the same ordering.
    pub(crate) fn generated_icon(&mut self, root: &Path, path: &str) -> Option<(u32, Frames)> {
        // A plain PNG used as an appearance or flick is a type 6 resource.
        // DreamMaker keeps its original kind even in an icon slot.
        if is_png(path) {
            let content_addressed = crate::icons::generated_resource_name(path)
                .is_some_and(dmrun_core::media_path::generated_icon);
            if content_addressed {
                if let Some(&slot) = self.generated.get(path) {
                    return Some((slot, Vec::new()));
                }
            }
            let name = Path::new(path).file_name()?.to_str()?;
            let source = crate::net::safe_join(root, path, true)?;
            let asset = Asset::read(&crate::net::CachedFile::Path(source), name).ok()?;
            let (slot, frames) = self.publish(Arc::new(asset), None).ok()?;
            if content_addressed {
                self.generated.insert(path.to_owned(), slot);
            }
            return Some((slot, frames));
        }
        if is_sound(path) {
            let name = Path::new(path).file_name()?.to_str()?;
            if !valid_alias(name) {
                return None;
            }
            let source = crate::net::safe_join(root, path, true)?;
            let bytes = crate::net::CachedFile::Path(source)
                .read_limited(MAX_FILE)
                .ok()?;
            if bytes.is_empty() {
                return None;
            }
            // A runtime file may be replaced between plays. Publish its
            // immutable contents, and deduplicate by (content ID, kind).
            let asset = Asset {
                id: content_id(&bytes),
                name: name.to_owned(),
                kind: crate::byond_resources::RESOURCE_SOUND,
                bytes,
            };
            return self.publish(Arc::new(asset), None).ok();
        }
        if let Some(&slot) = self.generated.get(path) { return Some((slot, Vec::new())); }
        let name = crate::icons::generated_resource_name(path)?;
        // Rendered /icons and fcopy_rsc(file) use different content-addressed
        // names under the same cache. Neither form may name another directory.
        if name.contains(['/', '\\']) { return None; }
        let (base, extension) = name.rsplit_once('.')?;
        if !extension.eq_ignore_ascii_case("dmi") { return None; }
        let digest = if let Some(digest) = base.strip_prefix("icon-") {
            digest
        } else {
            base.split_once('-')?.0
        };
        if digest.len() != 32 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
        let file = File::open(crate::net::safe_join(root, path, true)?).ok()?;
        let limit = (16 << 20).min(MAX_SESSION - self.size);
        let meta = file.metadata().ok()?;
        if !meta.is_file() || meta.len() == 0 || meta.len() > limit as u64 { return None; }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        file.take(limit as u64 + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() > limit || crate::natives::hash("md5", &bytes)?.as_str() != digest { return None; }
        crate::bridge::validate_dmi(&bytes).ok()?;
        let asset = Asset { id: content_id(&bytes), name: format!("icon-{digest}.dmi"), kind: 3, bytes: bytes.into() };
        let (slot, frames) = self.publish(Arc::new(asset), None).ok()?;
        self.generated.insert(path.to_owned(), slot);
        Some((slot, frames))
    }
}

fn is_sound(path: &str) -> bool {
    crate::byond_resources::resource_kind_for_path(path)
        == Some(crate::byond_resources::RESOURCE_SOUND)
}

pub(crate) fn is_png(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("png"))
}

pub(crate) fn late_sound_slot(out: &crate::net::WsOut, root: &Path, path: &str) -> Option<u32> {
    if !is_sound(path) {
        return None;
    }
    out.generated_icon_slot(root, path)
}

enum Active {
    Late(Transfer),
    Icons(crate::byond_resources::Transfer),
}

#[derive(Default)]
pub(super) struct Session {
    catalog: Arc<Mutex<Catalog>>,
    icons: Arc<crate::byond_resources::Resources>,
    announced: usize,
    queue: Vec<Arc<Asset>>,
    queued: HashSet<usize>,
    wanted_icons: BTreeSet<u32>,
    delivered_login_slots: HashSet<u32>,
    login_requests: usize,
    login_bytes: usize,
    active: Option<Active>,
}

impl Session {
    pub(super) fn new(catalog: Arc<Mutex<Catalog>>, icons: Arc<crate::byond_resources::Resources>) -> Self {
        Self { catalog, icons, ..Self::default() }
    }

    pub(super) fn handle(&mut self, event: Event) -> io::Result<Frames> {
        let mut out = Vec::new();
        match event {
            Event::Announced(frames) => {
                self.announced += frames.iter().filter(|(kind, _)| *kind == 14).count();
                out = frames;
            }
            Event::Request(body) => {
                if body.is_empty()
                    || body.len() % 4 != 0
                    || body.len() / 4 + self.queue.len() + self.wanted_icons.len() > MAX_SLOTS
                {
                    return Err(io::Error::other("invalid native browser resource request"));
                }
                let catalog = self.catalog.lock().unwrap();
                let mut counted_login_request = false;
                for word in body.chunks_exact(4) {
                    let slot = u32::from_le_bytes(word.try_into().unwrap());
                    if slot < catalog.first_slot {
                        let Some(slot_len) = self.icons.slot_len(slot) else {
                            return Err(io::Error::other("unannounced native login resource"));
                        };
                        if self.delivered_login_slots.contains(&slot)
                            || self.wanted_icons.contains(&slot)
                        {
                            continue;
                        }
                        if !counted_login_request {
                            self.login_requests = self.login_requests.saturating_add(1);
                            if self.login_requests > MAX_LOGIN_REQUESTS {
                                return Err(io::Error::other("native login resource request limit exceeded"));
                            }
                            counted_login_request = true;
                        }
                        let next_bytes = self.login_bytes.saturating_add(slot_len as usize);
                        if next_bytes > MAX_LOGIN_BYTES {
                            return Err(io::Error::other("native login resource byte limit exceeded"));
                        }
                        self.login_bytes = next_bytes;
                        self.wanted_icons.insert(slot);
                        continue;
                    }
                    let index = slot
                        .checked_sub(catalog.first_slot)
                        .map(|n| n as usize)
                        .filter(|i| *i < self.announced)
                        .ok_or_else(|| io::Error::other("unannounced native browser resource"))?;
                    if self.queued.insert(index) {
                        self.queue.push(catalog.assets[index].clone());
                    }
                }
            }
            Event::Ack(body) => {
                let active = self
                    .active
                    .as_mut()
                    .ok_or_else(|| io::Error::other("unsolicited native resource ack"))?;
                let (chunk, finished) = match active {
                    Active::Late(transfer) => (transfer.chunk(&body)?, transfer.next == transfer.count),
                    Active::Icons(transfer) => {
                        let chunk = transfer.chunk(&body)
                            .ok_or_else(|| io::Error::other("invalid native icon acknowledgement"))?;
                        (chunk, transfer.is_finished())
                    }
                };
                out.push((159, chunk));
                if finished { self.active = None; }
            }
        }
        if self.active.is_none() {
            if !self.wanted_icons.is_empty() {
                let wanted = std::mem::take(&mut self.wanted_icons);
                let slots: Vec<u8> = wanted.iter().copied().flat_map(u32::to_le_bytes).collect();
                let transfer = self.icons.transfer_with_cache(&slots, false)?;
                self.delivered_login_slots.extend(wanted);
                out.push((159, transfer.offer()));
                self.active = Some(Active::Icons(transfer));
            } else if !self.queue.is_empty() {
                let (transfer, offer) = Transfer::new(&self.queue)?;
                self.queue.clear();
                self.queued.clear();
                out.push((159, offer));
                self.active = Some(Active::Late(transfer));
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(first_slot: u32) -> Session {
        Session::new(Arc::new(Mutex::new(Catalog::new(first_slot))), Default::default())
    }

    fn publish(s: &mut Session, alias: &str, asset: Arc<Asset>) -> io::Result<Frames> {
        let (_, frames) = s.catalog.lock().unwrap().publish(asset, Some(alias))?;
        s.handle(Event::Announced(frames))
    }

    #[test]
    fn stock_content_ids_are_independent_of_alias_and_file_time() {
        for (data, expected) in [
            (
                include_bytes!("../../tests/native/browser-resources/script.js").as_slice(),
                0xecfc3ae7,
            ),
            (
                include_bytes!("../../tests/native/browser-resources/style.css").as_slice(),
                0x08784f40,
            ),
            (
                include_bytes!("../../tests/native/browser-resources/page.html").as_slice(),
                0xdb0fd9a2,
            ),
            (
                &b"/* public BYOND fixture bundle */\n".repeat(32768)[..],
                0x2fca5cb9,
            ),
        ] {
            assert_eq!(content_id(data), expected);
        }
    }

    #[test]
    fn only_published_slots_can_be_requested_and_aliases_share_payload() {
        let a = Arc::new(Asset {
            name: "script.js".into(),
            bytes: Arc::from(&b"x"[..]),
            kind: 0,
            id: content_id(b"x"),
        });
        let mut s = session(7);
        for (name, first) in [("a.js", true), ("second.js", false)] {
            let reply = publish(&mut s, name, a.clone()).unwrap();
            assert_eq!(reply.len(), if first { 2 } else { 1 });
            let alias = reply.last().unwrap();
            assert_eq!(alias.0, 254);
            assert_eq!(&alias.1[..4], &7u32.to_le_bytes());
            assert_eq!(&alias.1[4..], format!("{name}\0").as_bytes());
        }
        let request = || Event::Request(7u32.to_le_bytes().to_vec());
        assert!(session(7).handle(request()).is_err());
        let offer = s.handle(request()).unwrap();
        assert_eq!(offer[0].0, 159);
        assert!(s.handle(Event::Ack(vec![0; 13])).is_err());
        let mut ack = offer[0].1[..8].to_vec();
        ack.extend([0, 1, 0, 0, 0]);
        let data = s.handle(Event::Ack(ack.clone())).unwrap();
        assert_eq!(&data[0].1[20..], b"x");
        assert!(s.handle(Event::Ack(ack)).is_err());
        let collision = Asset {
            name: "other.js".into(),
            bytes: Arc::from(&b"y"[..]),
            kind: 0,
            id: a.id,
        };
        assert!(publish(&mut s, "a.js", Arc::new(collision)).is_err());
        let changed_asset = Asset {
            name: "new.js".into(),
            bytes: Arc::from(&b"y"[..]),
            kind: 0,
            id: content_id(b"y"),
        };
        let changed = publish(&mut s, "a.js", Arc::new(changed_asset)).unwrap();
        assert_eq!(&changed[1].1[..4], &8u32.to_le_bytes());
    }

    #[test]
    fn login_icons_can_be_requested_after_login() {
        // DD 516.1689: a late request for login slots gets the same archive form.
        let root = tempfile::tempdir().unwrap();
        let mut icons = Vec::new();
        for (name, pixels) in [
            ("a.dmi", include_bytes!("../../tests/native/garments.dmi").as_slice()),
            ("b.dmi", include_bytes!("../../examples/hello/icons/toy.dmi").as_slice()),
        ] {
            std::fs::write(root.path().join(name), pixels).unwrap();
            icons.push((name, pixels));
        }
        let resources = Arc::new(crate::byond_resources::Resources::load(root.path(), icons.iter().map(|(n, _)| (*n).to_string()).collect(), &root.path().join("room.rsc"), false).unwrap());
        assert_eq!(resources.len(), 2);
        let mut s = Session::new(Arc::new(Mutex::new(Catalog::new(2))), resources);
        publish(&mut s, "x.js", Arc::new(Asset { name: "x.js".into(), id: content_id(b"js"), kind: 0, bytes: b"js"[..].into() })).unwrap();
        let ask = |slots: &[u32]| Event::Request(slots.iter().flat_map(|s| s.to_le_bytes()).collect());
        let ack = |offer: &[u8]| Event::Ack([&offer[..8], &[0, 1, 0, 0, 0]].concat());

        let offers = s.handle(ask(&[1, 0, 1, 2])).unwrap();
        assert_eq!(offers.len(), 1);
        assert!(offers[0].1[21..].starts_with(b"\x0aresources\0##action=load_rsc\0\x01"));
        let replies = s.handle(ack(&offers[0].1)).unwrap();
        let mut raw = Vec::new();
        flate2::read::GzDecoder::new(&replies[0].1[20..]).read_to_end(&mut raw).unwrap();
        for (_, pixels) in &icons {
            assert!(raw.windows(pixels.len()).any(|part| part == *pixels));
        }
        // The late file asked for in the same request follows as its own transfer.
        assert_eq!(replies.len(), 2);
        let replies = s.handle(ack(&replies[1].1)).unwrap();
        assert_eq!(&replies[0].1[20..], b"js");
        assert_eq!(replies.len(), 1);
        // Re-requesting an already-delivered login slot is ignored.
        assert!(s.handle(ask(&[0])).unwrap().is_empty());
    }

    #[test]
    fn duplicate_post_ready_login_slot_is_ignored_and_preserves_latest_cache() {
        let root = tempfile::tempdir().unwrap();
        let a_pixels = include_bytes!("../../tests/native/garments.dmi").as_slice();
        let b_pixels = include_bytes!("../../examples/hello/icons/toy.dmi").as_slice();
        std::fs::write(root.path().join("a.dmi"), a_pixels).unwrap();
        std::fs::write(root.path().join("b.dmi"), b_pixels).unwrap();
        let resources = Arc::new(
            crate::byond_resources::Resources::load(
                root.path(),
                vec!["a.dmi".into(), "b.dmi".into()],
                &root.path().join("room.rsc"),
                false,
            )
            .unwrap(),
        );
        let both: Vec<u8> = [0u32, 1].into_iter().flat_map(u32::to_le_bytes).collect();
        let initial_cached = resources.transfer(&both).unwrap();

        let mut s = Session::new(Arc::new(Mutex::new(Catalog::new(2))), resources.clone());
        let ask = |slots: &[u32]| Event::Request(slots.iter().flat_map(|s| s.to_le_bytes()).collect());
        let ack = |offer: &[u8]| Event::Ack([&offer[..8], &[0, 1, 0, 0, 0]].concat());

        // First post-READY request for slot 0 succeeds without evicting Resources::latest.
        let offers = s.handle(ask(&[0])).unwrap();
        assert_eq!(offers.len(), 1);
        // Duplicate request while slot 0 is in flight is skipped.
        assert!(s.handle(ask(&[0])).unwrap().is_empty());
        let replies = s.handle(ack(&offers[0].1)).unwrap();
        assert_eq!(replies.len(), 1);
        assert!(initial_cached.same_bundle(&resources.transfer(&both).unwrap()));

        // Duplicate request after delivery is ignored.
        assert!(s.handle(ask(&[0])).unwrap().is_empty());

        // Requesting [0, 1] delivers only undelivered slot 1 and keeps Resources::latest intact.
        let offers = s.handle(ask(&[0, 1])).unwrap();
        assert_eq!(offers.len(), 1);
        let replies = s.handle(ack(&offers[0].1)).unwrap();
        let mut raw = Vec::new();
        flate2::read::GzDecoder::new(&replies[0].1[20..]).read_to_end(&mut raw).unwrap();
        assert!(!raw.windows(a_pixels.len()).any(|part| part == a_pixels));
        assert!(raw.windows(b_pixels.len()).any(|part| part == b_pixels));
        assert!(initial_cached.same_bundle(&resources.transfer(&both).unwrap()));
        assert!(s.handle(ask(&[1])).unwrap().is_empty());

        // Per-session request and byte caps reject abusive login-slot floods.
        let mut capped_reqs = Session::new(Arc::new(Mutex::new(Catalog::new(2))), resources.clone());
        capped_reqs.login_requests = MAX_LOGIN_REQUESTS;
        assert!(capped_reqs.handle(ask(&[0])).is_err());

        let mut capped_bytes = Session::new(Arc::new(Mutex::new(Catalog::new(2))), resources);
        capped_bytes.login_bytes = MAX_LOGIN_BYTES;
        assert!(capped_bytes.handle(ask(&[0])).is_err());
    }

    #[test]
    fn combined_cold_request_returns_one_ordered_archive() {
        let mut session = session(3);
        for (name, bytes) in [("a.js", &b"js"[..]), ("b.css", &b"css"[..])] {
            let asset = Asset {
                name: name.into(),
                id: content_id(bytes),
                kind: 0,
                bytes: bytes.into(),
            };
            publish(&mut session, name, Arc::new(asset)).unwrap();
        }
        let request = [4u32, 3].into_iter().flat_map(u32::to_le_bytes).collect();
        let offers = session.handle(Event::Request(request)).unwrap();
        assert_eq!(offers.len(), 1);
        let offer = &offers[0].1;
        assert!(offer[21..].starts_with(b"\x0aresources\0##action=load_rsc\0\x01"));
        let mut ack = offer[..8].to_vec();
        ack.extend([0, 1, 0, 0, 0]);
        let chunks = session.handle(Event::Ack(ack)).unwrap();
        assert_eq!(chunks.len(), 1);
        let mut raw = Vec::new();
        flate2::read::GzDecoder::new(&chunks[0].1[20..])
            .read_to_end(&mut raw)
            .unwrap();
        let mut rest = raw.as_slice();
        for (name, payload) in [
            (b"b.css\0".as_slice(), b"css".as_slice()),
            (b"a.js\0", b"js"),
        ] {
            let size = u32::from_le_bytes(rest[..4].try_into().unwrap()) as usize + 5;
            let (record, next) = rest.split_at(size);
            assert_eq!(&record[6..10], &content_id(payload).to_le_bytes());
            assert_eq!(record[22..].strip_prefix(name), Some(payload));
            rest = next;
        }
        assert!(rest.is_empty());
    }

    #[test]
    fn late_view_icon_is_announced_before_use_and_downloads_from_its_own_session() {
        use crate::net::{Login, WsOut, WsPayload};
        use std::sync::mpsc::channel;

        let root = tempfile::tempdir().unwrap();
        let pixels = include_bytes!("../../tests/native/garments.dmi");
        let digest = crate::natives::hash("md5", pixels).unwrap();
        let name = format!("icon-{digest}.dmi");
        let path = format!("data/dmrun-rsc/{name}");
        std::fs::create_dir_all(root.path().join("data/dmrun-rsc")).unwrap();
        std::fs::write(root.path().join(&path), pixels).unwrap();
        let dme = root.path().join("room.dme");
        std::fs::write(&dme, format!(r#"
/world
    maxx = 1
    maxy = 1
    maxz = 1
/mob/Login()
    ..()
    loc = locate(1,1,1)
    spawn(2)
        var/obj/item = new(loc)
        item.name = "LatePixels"
        item.icon = file("{path}")
"#)).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = crate::interp::Vm::new(ctx, tree, root.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let slot = 7u32;
        let mut client = session(slot);
        let (tx, rx) = channel();
        let out = WsOut::with_native_catalog(tx, client.catalog.clone());
        let login = Login { key: "Fixture".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false };
        vm.connect(&login, out.clone());
        for _ in 0..6 { vm.tick(); }
        let mut announced = false;
        let mut appeared = false;
        for event in rx.try_iter() {
            match event {
                WsPayload::BrowserResource(event) => {
                    let mut row = content_id(pixels).to_le_bytes().to_vec();
                    row.push(3);
                    assert_eq!(client.handle(event).unwrap(), [(14, row)]);
                    assert!(!announced);
                    announced = true;
                }
                WsPayload::Native(38, body) => {
                    // After the appearance ID come two C strings, then the icon slot.
                    if let Some(rest) = body[4..].strip_prefix(b"LatePixels\0\0") {
                        assert!(announced);
                        assert_eq!(&rest[..4], &slot.to_le_bytes());
                        appeared = true;
                    }
                }
                _ => {}
            }
        }
        assert!(appeared);

        // Cold transfer after unlink: the slot holds the registered bytes.
        std::fs::remove_file(root.path().join(&path)).unwrap();
        assert_eq!(out.generated_icon_slot(root.path(), &path), Some(slot));
        assert!(rx.try_recv().is_err());
        let request = || Event::Request(slot.to_le_bytes().to_vec());
        assert!(session(slot).handle(request()).is_err());
        let offer = client.handle(request()).unwrap();
        assert_eq!(offer[0].0, 159);
        let mut ack = offer[0].1[..8].to_vec();
        ack.extend([0, 1, 0, 0, 0]);
        let chunks = client.handle(Event::Ack(ack)).unwrap();
        assert_eq!(chunks[0].0, 159);
        let mut record = Vec::new();
        flate2::read::GzDecoder::new(&chunks[0].1[20..]).read_to_end(&mut record).unwrap();
        assert_eq!(&record[4..6], &[1, 3]);
        assert_eq!(&record[6..10], &content_id(pixels).to_le_bytes());
        assert_eq!(&record[18..22], &(pixels.len() as u32).to_le_bytes());
        assert_eq!(record[22..].strip_prefix(format!("{name}\0").as_bytes()), Some(pixels.as_slice()));
    }

    #[cfg(unix)]
    #[test]
    fn generated_icons_resolve_when_the_data_directory_is_a_link() {
        let root = tempfile::tempdir().unwrap();
        let shared = tempfile::tempdir().unwrap();
        let pixels = include_bytes!("../../tests/native/garments.dmi");
        let digest = crate::natives::hash("md5", pixels).unwrap();
        std::fs::create_dir(shared.path().join("dmrun-rsc")).unwrap();
        std::os::unix::fs::symlink(shared.path(), root.path().join("data")).unwrap();
        for path in [
            crate::icons::rendered_path(pixels, None),
            crate::icons::rendered_path(pixels, Some(&[7; 32])),
            format!("data/dmrun-rsc/{digest}-dyed-suit-#3f3f3f.dmi"),
        ] {
            std::fs::write(root.path().join(&path), pixels).unwrap();
            let (slot, frames) = Catalog::new(3).generated_icon(root.path(), &path).unwrap();
            assert_eq!((slot, frames.len()), (3, 1), "{path}");
        }
    }

    #[test]
    fn late_sound_is_announced_per_recipient_before_play_and_snapshotted() {
        use crate::net::{Login, WsOut, WsPayload};
        use crate::value::Value;
        use std::sync::mpsc::channel;

        let root = tempfile::tempdir().unwrap();
        let dme = root.path().join("room.dme");
        std::fs::write(&dme, "/world/maxx = 1\n/world/maxy = 1\n").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = crate::interp::Vm::new(ctx, tree, root.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let mut clients = Vec::new();
        for (name, first) in [("Alice", 7), ("Bob", 12)] {
            let session = session(first);
            let (tx, rx) = channel();
            let login = Login {
                key: name.into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "127.0.0.1".into(),
                view_delta: false,
            };
            let id = vm.connect(
                &login,
                WsOut::with_native_catalog(tx, session.catalog.clone()),
            );
            rx.try_iter().for_each(drop);
            clients.push((id, session, rx, first));
        }
        let targets = Value::list(clients.iter().map(|c| Value::Ref(c.0)).collect());
        let name = "runtime.wav";
        let audio = include_bytes!("../../tests/native/protocol-probe/beep.wav");
        std::fs::write(root.path().join(name), audio).unwrap();
        let sound = vm
            .native_sound(vec![(None, Value::Resource(name.into()))])
            .unwrap();
        vm.output(&targets, &sound);
        vm.output(&targets, &sound);
        let mut changed = audio.to_vec();
        *changed.last_mut().unwrap() ^= 1;
        std::fs::write(root.path().join(name), &changed).unwrap();
        vm.output(&targets, &sound);
        std::fs::remove_file(root.path().join(name)).unwrap();
        for (_, mut s, rx, first) in clients {
            let mut heard = Vec::new();
            let mut ids = Vec::new();
            for event in rx.try_iter() {
                match event {
                    WsPayload::BrowserResource(event) => {
                        let frames = s.handle(event).unwrap();
                        assert_eq!((frames.len(), frames[0].0, frames[0].1[4]), (1, 14, 2));
                        ids.push(u32::from_le_bytes(frames[0].1[..4].try_into().unwrap()));
                    }
                    WsPayload::Native(crate::byond_media::SOUND, b) => {
                        let slot = crate::byond_media::decode_sound(&b).unwrap().slot;
                        assert!((slot - first) < ids.len() as u32);
                        heard.push(slot);
                    }
                    _ => {}
                }
            }
            assert_eq!(ids, [content_id(audio), content_id(&changed)]);
            assert_eq!(heard, [first, first, first + 1]);
            let offer = s
                .handle(Event::Request(first.to_le_bytes().to_vec()))
                .unwrap();
            assert_eq!(offer[0].1[21], 2);
            let mut ack = offer[0].1[..8].to_vec();
            ack.extend([0, 1, 0, 0, 0]);
            assert_eq!(
                &s.handle(Event::Ack(ack)).unwrap()[0].1[20..],
                audio.as_slice()
            );
        }
    }

    #[test]
    fn browser_aliases_are_relative_and_unambiguous() {
        for invalid in [
            "",
            "/a.js",
            "../a.js",
            "a/./b.js",
            "a//b",
            "a\\b",
            "a.js:other",
            "aux.js",
            "x/NUL",
            "a%2fb",
            "s\0.js",
        ] {
            assert!(!valid_alias(invalid), "{invalid:?}");
        }
        assert!(valid_alias("ui/fixture-图像.png"));
    }

    #[test]
    fn extra_asset_kinds_match_capture_c() {
        let dir = tempfile::tempdir().unwrap();
        let cases: &[(&str, &[u8], u8)] = &[
            ("font1.ttf", b"\x00\x01\x00\x00font", 14),
            ("font2.otf", b"OTTOfont", 14),
            ("font3.woff", b"wOFFfont", 0),
            ("icon1.svg", b"<svg xmlns='http://www.w3.org/2000/svg'/>", 0),
            ("img1.jpg", b"\xff\xd8\xff\xe0jpg", 11),
            ("img2.jpeg", b"\xff\xd8\xff\xe0jpeg", 11),
            ("ico1.ico", b"\x00\x00\x01\x00ico", 0),
            ("cur1.cur", b"\x00\x00\x02\x00cur", 0),
            ("font4.eot", b"0123456789012345678901234567890123\x4c\x50eot", 0),
            ("anim1.apng", b"\x89PNG\r\n\x1a\napng", 6),
            ("snd1.ogg", b"OggSvorbis", 0),
            ("snd2.wav", b"RIFF\x00\x00\x00\x00WAVEfmt ", 0),
            ("snd3.mp3", b"ID3\x03\x00", 0),
        ];
        for &(name, payload, expected_kind) in cases {
            let p = dir.path().join(name);
            std::fs::write(&p, payload).unwrap();
            let file = crate::net::CachedFile::snapshot(&p).unwrap();
            let asset = Asset::read(&file, name).unwrap();
            assert_eq!(asset.kind, expected_kind, "{name}");
        }
        let bad = dir.path().join("bad.jpg");
        std::fs::write(&bad, b"notajpeg").unwrap();
        let file = crate::net::CachedFile::snapshot(&bad).unwrap();
        assert!(Asset::read(&file, "bad.jpg").is_err());
    }

    #[test]
    fn generated_png_hits_catalog_cache_without_rereading_disk() {
        let dir = tempfile::tempdir().unwrap();
        let png = lodepng::encode32(&[lodepng::RGBA::new(10, 20, 30, 255)], 1, 1).unwrap();
        let generated_path = "data/dmrun-rsc/icon-0123456789abcdef0123456789abcdef.png";
        let non_generated_path = "data/dmrun-rsc/render-0123456789abcdef0123456789abcdef.png";
        std::fs::create_dir_all(dir.path().join("data/dmrun-rsc")).unwrap();
        std::fs::write(dir.path().join(generated_path), &png).unwrap();
        std::fs::write(dir.path().join(non_generated_path), &png).unwrap();

        let mut catalog = Catalog::new(5);
        let (slot, frames) = catalog.generated_icon(dir.path(), generated_path).unwrap();
        assert_eq!(slot, 5);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].0, 14);

        // Removing the file proves subsequent lookups hit `self.generated` without touching disk.
        std::fs::remove_file(dir.path().join(generated_path)).unwrap();
        let (cached_slot, cached_frames) = catalog.generated_icon(dir.path(), generated_path).unwrap();
        assert_eq!(cached_slot, slot);
        assert!(cached_frames.is_empty());

        // Non-generated PNGs are not cached in `self.generated` and still read from disk.
        assert!(catalog.generated_icon(dir.path(), non_generated_path).is_some());
        std::fs::remove_file(dir.path().join(non_generated_path)).unwrap();
        assert!(catalog.generated_icon(dir.path(), non_generated_path).is_none());
    }
}
