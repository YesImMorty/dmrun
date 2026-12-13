//! BYOND browse windows use a DM resource reference as a relative image URL.
//! Decode and crop on a bounded HTTP worker pool, outside the world and accept loops.
use std::borrow::Cow;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use dm::dmi::Metadata;
use lodepng::{Bitmap, RGBA};
use tiny_http::Request;

const ATLAS_CACHE_CAP: usize = 24;
const TILE_CACHE_CAP: usize = 512;
const TILE_CACHE_MAX_BYTES: usize = 16 * 1024 * 1024;
const QUEUE_CAPACITY: usize = 512;
const WORKER_THREADS: usize = 4;
const ICON_FRAME_CACHE_CONTROL: &str = "private, max-age=3600";

type TileKey = (PathBuf, Option<SystemTime>, u64, usize);

struct Atlas {
    modified: Option<SystemTime>,
    size: u64,
    pixels: Bitmap<RGBA>,
    meta: Metadata,
}

#[derive(Clone)]
struct CachedTile {
    bytes: Arc<[u8]>,
    version: Arc<str>,
}

struct TileCache {
    entries: lru::LruCache<TileKey, CachedTile>,
    bytes: usize,
    limit: usize,
}

impl TileCache {
    fn new(entries: usize, limit: usize) -> Self {
        Self {
            entries: lru::LruCache::new(NonZeroUsize::new(entries).unwrap()),
            bytes: 0,
            limit,
        }
    }

    fn get(&mut self, key: &TileKey) -> Option<CachedTile> {
        self.entries.get(key).cloned()
    }

    fn insert(&mut self, key: TileKey, tile: CachedTile) {
        let len = tile.bytes.len();
        if len > self.limit {
            return;
        }
        if let Some(previous) = self.entries.pop(&key) {
            self.bytes -= previous.bytes.len();
        }
        while self.bytes + len > self.limit || self.entries.len() == self.entries.cap().get() {
            let Some((_, evicted)) = self.entries.pop_lru() else {
                break;
            };
            self.bytes -= evicted.bytes.len();
        }
        self.bytes += len;
        self.entries.put(key, tile);
    }
}

struct FrameCache {
    atlases: lru::LruCache<PathBuf, Arc<Atlas>>,
    tiles: TileCache,
}

impl FrameCache {
    fn new() -> Self {
        Self {
            atlases: lru::LruCache::new(NonZeroUsize::new(ATLAS_CACHE_CAP).unwrap()),
            tiles: TileCache::new(TILE_CACHE_CAP, TILE_CACHE_MAX_BYTES),
        }
    }
}

/// Some TGUI retry helpers (e.g. `tgui-core/Image.js`) append `?attempt=N` onto
/// URLs that already have a query string, yielding `frame=1?attempt=0`. Treat
/// any stray `?` inside the query string as a `&` separator.
fn sanitize_query(query: &str) -> Cow<'_, str> {
    if query.contains('?') {
        Cow::Owned(query.replace('?', "&"))
    } else {
        Cow::Borrowed(query)
    }
}

fn frame_index(meta: &Metadata, query: &str) -> Option<usize> {
    let query = sanitize_query(query);
    let query = query.as_ref();
    // Goon explicitly sends state= for its cursor. An omitted parameter has
    // different semantics when the empty-named state is not first.
    let name = query
        .split('&')
        .find_map(|part| part.strip_prefix("state="))
        .map(super::percent_decode);
    let parameter = |key| query.split('&')
        .map(|part| part.split_once('=').unwrap_or((part, "")))
        .find_map(|(name, value)| (name == key).then(|| super::percent_decode(value)));
    let frame = match parameter("frame") {
        Some(raw) => {
            let frame = raw.parse::<usize>().ok()?.checked_sub(1)?;
            if frame >= dm::dmi::MAX_DMI_SPRITES { return None; }
            frame
        }
        None => 0,
    };
    let dir = match parameter("dir") {
        Some(raw) => dm::dmi::Dir::from_int(raw.parse().ok()?)?.to_int(),
        None => 2,
    };
    let moving = matches!(super::query_param(query, "movement").as_str(), "true" | "1");
    let Some(first) = meta.states.first() else {
        return (name.as_deref().unwrap_or_default().is_empty() && frame == 0).then_some(0);
    };
    let state = match name {
        None => first,
        Some(name) => {
            let state = meta
                .states
                .iter()
                .find(|s| s.name == name && s.movement == moving)
                .or_else(|| meta.states.iter().find(|s| s.name == name && !s.movement));
            // DreamSeeker returns the first tile for a missing name, even
            // when dir and frame would select another tile of the first state.
            let Some(state) = state else { return Some(0) };
            state
        }
    };
    if frame >= state.frames.count() {
        return None;
    }
    let dirs = state.dirs.count();
    let face = crate::icons::dir_index(dir);
    state
        .offset
        .checked_add(frame.checked_mul(dirs)?)?
        .checked_add(if face < dirs { face } else { 0 })
}

impl Atlas {
    fn encode_frame(&self, index: usize) -> Option<Vec<u8>> {
        let (w, h) = (self.meta.width as usize, self.meta.height as usize);
        let cols = self.pixels.width.checked_div(w)?;
        let x = index.checked_rem(cols)?.checked_mul(w)?;
        let y = index.checked_div(cols)?.checked_mul(h)?;
        if h == 0 || y.checked_add(h)? > self.pixels.height {
            return None;
        }
        let mut tile = Vec::with_capacity(w.checked_mul(h)?);
        for row in y..y + h {
            let offset = row.checked_mul(self.pixels.width)?.checked_add(x)?;
            tile.extend_from_slice(self.pixels.buffer.get(offset..offset.checked_add(w)?)?);
        }
        lodepng::encode32(&tile, w, h).ok()
    }
}

fn render(cache: &Mutex<FrameCache>, path: &Path, query: &str) -> Option<CachedTile> {
    let info = path.metadata().ok()?;
    let modified = info.modified().ok();
    let size = info.len();

    let atlas = if modified.is_some() {
        let mut guard = cache.lock().unwrap();
        guard
            .atlases
            .get(path)
            .filter(|a| a.modified == modified && a.size == size)
            .cloned()
    } else {
        None
    };

    let atlas = match atlas {
        Some(atlas) => atlas,
        None => {
            let bytes = super::CachedFile::from(path.to_owned())
                .read_vec(dm::dmi::MAX_PNG_BYTES)
                .ok()?;
            let (pixels, meta) = Metadata::from_bytes(&bytes).ok()?;
            let atlas = Arc::new(Atlas {
                modified,
                size,
                pixels,
                meta,
            });
            if modified.is_some() {
                cache
                    .lock()
                    .unwrap()
                    .atlases
                    .put(path.to_owned(), Arc::clone(&atlas));
            }
            atlas
        }
    };

    let index = frame_index(&atlas.meta, query)?;
    let tile_key = (path.to_owned(), modified, size, index);
    if modified.is_some() {
        if let Some(tile) = cache.lock().unwrap().tiles.get(&tile_key) {
            return Some(tile);
        }
    }

    let png = atlas.encode_frame(index)?;
    let version: Arc<str> = super::http_asset::digest(&png).into();
    let tile = CachedTile {
        bytes: png.into(),
        version,
    };
    if modified.is_some() {
        cache.lock().unwrap().tiles.insert(tile_key, tile.clone());
    }
    Some(tile)
}

fn serve_request(req: Request, path: &Path, cache: &Mutex<FrameCache>, trace_cache: bool) {
    let query = req.url().split_once('?').map_or("", |(_, q)| q);
    if let Some(tile) = render(cache, path, query) {
        super::http_asset::cached_bytes(
            req,
            tile.bytes,
            "image/png",
            &tile.version,
            ICON_FRAME_CACHE_CONTROL,
        );
    } else {
        super::respond_cache_error(req, 404, trace_cache);
    }
}

pub(super) fn worker(trace_cache: bool) -> SyncSender<(Request, PathBuf)> {
    let (tx, rx) = sync_channel::<(Request, PathBuf)>(QUEUE_CAPACITY);
    let rx = Arc::new(Mutex::new(rx));
    let cache = Arc::new(Mutex::new(FrameCache::new()));
    for _ in 0..WORKER_THREADS {
        let rx = Arc::clone(&rx);
        let cache = Arc::clone(&cache);
        std::thread::spawn(move || loop {
            let Ok((req, path)) = rx.lock().unwrap().recv() else {
                break;
            };
            serve_request(req, &path, &cache, trace_cache);
        });
    }
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    #[test]
    fn stock_webview_state_selection() {
        let named = "# BEGIN DMI\nversion = 4.0\nstate = \"one\"\n\tdirs = 4\n\tframes = 2\n";
        for second_name in ["two", ""] {
            let description =
                format!("{named}state = \"{second_name}\"\n\tdirs = 1\n\tframes = 1\n# END DMI\n");
            let meta = Metadata::meta_from_str(&description).unwrap();
            assert_eq!(frame_index(&meta, "dir=4&frame=2"), Some(6));
            assert_eq!(frame_index(&meta, "state=one&dir=4&frame=2"), Some(6));
            assert_eq!(frame_index(&meta, "state=one&dir=4&frame=2?attempt=0"), Some(6));
            assert_eq!(frame_index(&meta, "state=absent&dir=4&frame=2"), Some(0));
            let expected_empty = if second_name.is_empty() { 8 } else { 0 };
            assert_eq!(frame_index(&meta, "state="), Some(expected_empty));
        }
    }

    #[test]
    fn single_direction_frame_does_not_read_an_adjacent_state() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/native/equipment.dmi");
        let cache = Mutex::new(FrameCache::new());
        let south = render(&cache, &path, "state=floor&dir=2&frame=1").unwrap();
        for dir in [1, 4, 8] {
            let tile = render(&cache, &path, &format!("state=floor&dir={dir}")).unwrap();
            assert_eq!(tile.bytes.as_ref(), south.bytes.as_ref());
            assert!(Arc::ptr_eq(&tile.bytes, &south.bytes), "same frame index should reuse cached tile bytes");
        }
        assert_ne!(render(&cache, &path, "state=body").unwrap().bytes.as_ref(), south.bytes.as_ref());
        for query in [
            "state=floor&frame=2", "state=floor&frame=0", "frame=-1", "frame", "frame=",
            "state=missing&frame=18446744073709551615", "dir=-1", "dir=16", "dir=NaN",
        ] {
            assert!(render(&cache, &path, query).is_none());
        }
    }

    #[test]
    fn stray_question_mark_attempt_queries_render_cleanly_and_hit_tile_cache() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/native/equipment.dmi");
        let cache = Mutex::new(FrameCache::new());
        let baseline = render(&cache, &path, "state=floor&dir=2&frame=1").unwrap();
        for query in [
            "state=floor&dir=2&frame=1?attempt=0",
            "state=floor&dir=2&movement=false&frame=1?attempt=3&__dmrun_retry=2",
        ] {
            let rendered = render(&cache, &path, query).expect(query);
            assert_eq!(rendered.bytes.as_ref(), baseline.bytes.as_ref(), "{query}");
            assert_eq!(rendered.version.as_ref(), baseline.version.as_ref(), "{query}");
            assert!(Arc::ptr_eq(&rendered.bytes, &baseline.bytes), "{query} should hit TileCache");
        }
    }

    #[test]
    fn lru_caches_retain_multiple_atlases_and_enforce_tile_byte_limit() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/native/equipment.dmi");
        let dir = tempfile::tempdir().unwrap();
        let copy_a = dir.path().join("a.dmi");
        let copy_b = dir.path().join("b.dmi");
        std::fs::copy(&src, &copy_a).unwrap();
        std::fs::copy(&src, &copy_b).unwrap();

        let cache = Mutex::new(FrameCache::new());
        let a1 = render(&cache, &copy_a, "state=floor&dir=2&frame=1").unwrap();
        let b1 = render(&cache, &copy_b, "state=body&dir=2&frame=1").unwrap();
        {
            let guard = cache.lock().unwrap();
            assert_eq!(guard.atlases.len(), 2, "alternating .dmi files must both stay cached");
            assert_eq!(guard.tiles.entries.len(), 2);
        }
        let a2 = render(&cache, &copy_a, "state=floor&dir=2&frame=1").unwrap();
        let b2 = render(&cache, &copy_b, "state=body&dir=2&frame=1").unwrap();
        assert!(Arc::ptr_eq(&a1.bytes, &a2.bytes));
        assert!(Arc::ptr_eq(&b1.bytes, &b2.bytes));

        let mut bounded = TileCache::new(2, 5);
        let tile = |s: &[u8]| CachedTile { bytes: Arc::from(s), version: Arc::from("v") };
        let k = |i: usize| (PathBuf::from("x.dmi"), None, 10, i);
        bounded.insert(k(1), tile(b"12"));
        bounded.insert(k(2), tile(b"345"));
        assert!(bounded.get(&k(1)).is_some());
        bounded.insert(k(3), tile(b"6"));
        assert!(bounded.get(&k(2)).is_none());
        assert_eq!(bounded.bytes, 3);
        bounded.insert(k(4), tile(b"123456"));
        assert_eq!(bounded.bytes, 3);
        assert!(bounded.get(&k(4)).is_none());
    }

    #[test]
    fn worker_emits_private_max_age_etag_and_304_and_handles_attempt_query() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/native/equipment.dmi");
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = server.server_addr().to_ip().unwrap();
        let tx = worker(false);
        let router = std::thread::spawn(move || {
            for req in server.incoming_requests().take(4) {
                tx.send((req, path.clone())).unwrap();
            }
        });
        let fetch = |url: &str, inm: Option<&str>| {
            let mut socket = TcpStream::connect(addr).unwrap();
            let inm_hdr = inm.map(|v| format!("If-None-Match: {v}\r\n")).unwrap_or_default();
            write!(
                socket,
                "GET {url} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{inm_hdr}\r\n"
            )
            .unwrap();
            let mut raw = Vec::new();
            socket.read_to_end(&mut raw).unwrap();
            let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
            (String::from_utf8(raw[..split].to_vec()).unwrap(), raw[split..].to_vec())
        };

        let (h1, b1) = fetch("/cache/scope/[0xc000001]?state=floor&dir=2&frame=1", None);
        assert!(h1.contains("200 OK"), "{h1}");
        assert!(h1.contains("Content-Type: image/png"), "{h1}");
        assert!(h1.contains("Cache-Control: private, max-age=3600"), "{h1}");
        let etag = h1
            .lines()
            .find_map(|line| line.strip_prefix("ETag: "))
            .expect("ETag header")
            .trim()
            .to_owned();
        assert!(b1.starts_with(b"\x89PNG\r\n\x1a\n"));

        let (h2, b2) = fetch("/cache/scope/[0xc000001]?state=floor&dir=2&frame=1", Some(&etag));
        assert!(h2.contains("304 Not Modified"), "{h2}");
        assert!(h2.contains("Cache-Control: private, max-age=3600"), "{h2}");
        assert!(h2.contains(&format!("ETag: {etag}")), "{h2}");
        assert!(b2.is_empty());

        let (h3, b3) = fetch(
            "/cache/scope/[0xc000001]?state=floor&dir=2&movement=false&frame=1?attempt=3&__dmrun_retry=2",
            None,
        );
        assert!(h3.contains("200 OK"), "{h3}");
        assert!(h3.contains("Cache-Control: private, max-age=3600"), "{h3}");
        assert!(h3.contains(&format!("ETag: {etag}")), "{h3}");
        assert_eq!(b3, b1);

        let (h4, _) = fetch("/cache/scope/[0xc000001]?state=floor&frame=99", None);
        assert!(h4.contains("404"), "{h4}");
        assert!(h4.contains("Cache-Control: no-store"), "{h4}");

        router.join().unwrap();
    }
}
