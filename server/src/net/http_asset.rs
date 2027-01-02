//! Representation-specific validators and content negotiation on HTTP workers.
use std::fs::File;
use std::io::{self, Read};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, RwLock};
use std::time::SystemTime;
#[cfg(unix)]
use std::time::UNIX_EPOCH;

use flate2::{read::GzEncoder, Compression};
use sha2::{Digest, Sha256};
use tiny_http::{Header, Request, Response, ResponseBox};

pub(super) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn file_version(file: &File, offset: u64, length: u64) -> io::Result<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = file.metadata()?;
        let time = meta.modified()?.duration_since(UNIX_EPOCH).map_err(io::Error::other)?.as_nanos();
        Ok(format!("f-{:x}-{:x}-{time:x}-{:x}-{:x}-{offset:x}-{length:x}",
            meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()))
    }
    #[cfg(windows)]
    {
        let (volume, index, written, size) = dmrun_core::cached_file::win32::stamp(file)?;
        Ok(format!("f-{volume:x}-{index:x}-{written:x}-{size:x}-{offset:x}-{length:x}"))
    }
}

pub(super) fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name, value).unwrap()
}

pub(crate) use dmrun_core::media_path::{generated_icon, generated_sound};

pub(super) fn named_hash(path: &str) -> Option<&str> {
    path.rsplit('/').next()?.split(['.', '-', '_'])
        .find(|s| matches!(s.len(), 32 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub(super) const COMPLETE_BATCH_CACHE_CONTROL: &str =
    "public, max-age=300, stale-while-revalidate=3600";

fn policy(path: &str, version: &str) -> &'static str {
    let immutable = "public, max-age=31536000, immutable";
    if path
        .strip_prefix("/rsc/")
        .and_then(crate::icons::generated_resource_name)
        .is_some_and(|name| generated_icon(name) || generated_sound(name))
    {
        return immutable;
    }
    if path.starts_with("/cache/") {
        if named_hash(path).is_some_and(|hash| hash.eq_ignore_ascii_case(version.split('.').next().unwrap_or(""))) {
            return immutable;
        }
        return "private, no-cache";
    }
    if path.starts_with("/dist/") || matches!(path, "/" | "/skin" | "/status" | "/meta-batch" | "/rsc-batch" | "/rsc-manifest") { "no-cache" } else { "public, max-age=86400, stale-while-revalidate=604800" }
}

pub(crate) struct AssetCdn(url::Url);

impl AssetCdn {
    pub(crate) fn parse(value: &str) -> anyhow::Result<Self> {
        let url = url::Url::parse(value)?;
        anyhow::ensure!(
            url.scheme() == "https"
                && url.host().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none(),
            "--asset-cdn-url expects an HTTPS base URL without credentials, query or fragment"
        );
        Ok(Self(url))
    }

    pub(super) fn redirect(&self, req: Request, rel: &str) {
        let mut url = self.0.clone();
        url.path_segments_mut()
            .unwrap()
            .pop_if_empty()
            .extend(rel.split('/'));
        let _ = req.respond(
            super::empty_cors(307)
                .with_header(header("Location", url.as_str()))
                .with_header(header("Cache-Control", "no-store")),
        );
    }
}

// File reads, encoding and writes never run on the HTTP routing thread.
// A dedicated work-stealing pool keeps disk and codec jobs away from view
// workers. Bound waiting requests independently of the 16 running jobs.
pub(super) struct Workers {
    pool: rayon::ThreadPool,
    queued: Arc<std::sync::atomic::AtomicUsize>,
}

impl Workers {
    pub(super) fn new() -> Self {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(16)
            .thread_name(|i| format!("dmrun-http-{i}"))
            .panic_handler(|_| eprintln!("[net] HTTP worker dropped a panicking request"))
            .build().expect("HTTP workers");
        Self { pool, queued: Arc::default() }
    }

    pub(super) fn submit(&self, req: Request, serve: impl FnOnce(Request) + Send + 'static) {
        if let Some(req) = self.try_submit(req, serve) {
            let _ = req
                .respond(super::empty_cors(503).with_header(header("Cache-Control", "no-store")));
        }
    }

    pub(super) fn try_submit(&self, req: Request, serve: impl FnOnce(Request) + Send + 'static) -> Option<Request> {
        use std::sync::atomic::Ordering::Relaxed;
        if self.queued.fetch_add(1, Relaxed) >= 1024 {
            self.queued.fetch_sub(1, Relaxed);
            return Some(req);
        }
        let queued = self.queued.clone();
        self.pool.spawn_fifo(move || {
            queued.fetch_sub(1, Relaxed);
            serve(req);
        });
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Encoding {
    Identity,
    Gzip,
    Brotli,
}

impl Encoding {
    fn name(self) -> &'static str {
        match self {
            Self::Identity => "identity",
            Self::Gzip => "gzip",
            Self::Brotli => "br",
        }
    }

    fn suffix(self, quality: u32) -> &'static str {
        match self {
            Self::Identity => "",
            Self::Gzip => "-gz1",
            Self::Brotli if quality == 6 => "-br6",
            Self::Brotli => "-br4",
        }
    }

    fn reader(self, body: ResponseBox, quality: u32) -> Box<dyn Read + Send> {
        let reader = body.into_reader();
        match self {
            Self::Identity => reader,
            Self::Gzip => Box::new(GzEncoder::new(reader, Compression::fast())),
            Self::Brotli => Box::new(brotli::CompressorReader::new(
                reader,
                16 * 1024,
                quality,
                20,
            )),
        }
    }
}

fn negotiate(req: &Request, compressible: bool, brotli: bool) -> Option<Encoding> {
    let (mut br, mut gzip, mut identity, mut wildcard) = (None, None, None, None);
    for entry in req
        .headers()
        .iter()
        .filter(|h| h.field.equiv("Accept-Encoding"))
        .flat_map(|h| h.value.as_str().split(','))
    {
        let mut parts = entry.split(';').map(str::trim);
        let coding = parts.next().unwrap_or("");
        let quality = match parts.next() {
            None => 1.0,
            Some(param) => param
                .split_once('=')
                .filter(|(name, _)| name.trim().eq_ignore_ascii_case("q") && parts.next().is_none())
                .and_then(|(_, value)| value.trim().parse::<f32>().ok())
                .filter(|q| (0.0..=1.0).contains(q))
                .unwrap_or(0.0),
        };
        let weight = if coding.eq_ignore_ascii_case("br") {
            &mut br
        } else if coding.eq_ignore_ascii_case("gzip") {
            &mut gzip
        } else if coding.eq_ignore_ascii_case("identity") {
            &mut identity
        } else if coding == "*" {
            &mut wildcard
        } else {
            continue;
        };
        *weight = Some(quality);
    }
    let weight = |coding: Option<f32>| {
        if compressible {
            coding.or(wildcard).unwrap_or(0.0)
        } else {
            0.0
        }
    };
    let br = if brotli { weight(br) } else { 0.0 };
    let gzip = weight(gzip);
    // Implicit identity remains a fallback unless the client excludes it.
    let plain = identity.unwrap_or(if wildcard == Some(0.0) {
        0.0
    } else {
        f32::MIN_POSITIVE
    });
    if br > 0.0 && br >= gzip && br >= plain {
        Some(Encoding::Brotli)
    } else if gzip > 0.0 && gzip >= plain {
        Some(Encoding::Gzip)
    } else if plain > 0.0 {
        Some(Encoding::Identity)
    } else {
        None
    }
}

pub(super) fn accepts_gzip(req: &Request) -> bool {
    negotiate(req, true, false) == Some(Encoding::Gzip)
}

// Serialize only misses on the same key. Release the last caller's reference
// under the map lock so two departing waiters cannot strand a stale entry.
pub(super) fn singleflight<T>(key: &str, run: impl FnOnce() -> T) -> T {
    type Flights = crate::fast::HashMap<String, Arc<Mutex<()>>>;
    static FLIGHTS: LazyLock<Mutex<Flights>> = LazyLock::new(Default::default);
    struct Ticket<'a>(&'a str, Option<Arc<Mutex<()>>>);
    impl Drop for Ticket<'_> {
        fn drop(&mut self) {
            let mut map = FLIGHTS.lock().unwrap();
            self.1.take();
            if map.get_mut(self.0).and_then(Arc::get_mut).is_some() {
                map.remove(self.0);
            }
        }
    }
    let ticket = {
        let mut map = FLIGHTS.lock().unwrap();
        let lock = map.entry(key.to_owned()).or_default().clone();
        Ticket(key, Some(lock))
    };
    let _guard = ticket.1.as_ref().unwrap().lock().unwrap_or_else(|e| e.into_inner());
    run()
}

pub(super) struct ByteCache {
    entries: lru::LruCache<String, Arc<[u8]>>,
    bytes: usize,
    limit: usize,
}

impl ByteCache {
    pub(super) fn new(entries: usize, limit: usize) -> Self {
        Self {
            entries: lru::LruCache::new(NonZeroUsize::new(entries).unwrap()),
            bytes: 0,
            limit,
        }
    }

    pub(super) fn clear(&mut self) { self.entries.clear(); self.bytes = 0; }

    pub(super) fn get(&mut self, key: &str) -> Option<Arc<[u8]>> {
        self.entries.get(key).cloned()
    }

    pub(super) fn insert(&mut self, key: String, data: Arc<[u8]>) {
        if data.len() > self.limit {
            return;
        }
        if let Some(previous) = self.entries.pop(&key) {
            self.bytes -= previous.len();
        }
        while self.bytes + data.len() > self.limit || self.entries.len() == self.entries.cap().get()
        {
            self.bytes -= self.entries.pop_lru().unwrap().1.len();
        }
        self.bytes += data.len();
        self.entries.put(key, data);
    }
}

static ENCODED: LazyLock<Mutex<ByteCache>> =
    LazyLock::new(|| Mutex::new(ByteCache::new(4096, 64 * 1024 * 1024)));
const MAX_CACHE_INPUT: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    #[cfg(unix)]
    ctime: i64,
    #[cfg(unix)]
    ctime_nsec: i64,
}

impl FileStamp {
    fn from_metadata(meta: &std::fs::Metadata) -> Self {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Self {
                len: meta.len(),
                modified: meta.modified().ok(),
                dev: meta.dev(),
                ino: meta.ino(),
                ctime: meta.ctime(),
                ctime_nsec: meta.ctime_nsec(),
            }
        }
        #[cfg(not(unix))]
        {
            Self {
                len: meta.len(),
                modified: meta.modified().ok(),
            }
        }
    }

    fn synthetic(len: usize) -> Self {
        Self {
            len: len as u64,
            modified: None,
            #[cfg(unix)]
            dev: 0,
            #[cfg(unix)]
            ino: 0,
            #[cfg(unix)]
            ctime: 0,
            #[cfg(unix)]
            ctime_nsec: 0,
        }
    }
}

pub(super) struct CachedStaticFile {
    stamp: FileStamp,
    pub(super) raw: Arc<[u8]>,
    pub(super) sha256: String,
    br6: RwLock<Option<Arc<[u8]>>>,
    gz1: RwLock<Option<Arc<[u8]>>>,
}

impl CachedStaticFile {
    fn new(stamp: FileStamp, raw: Arc<[u8]>, sha256: String) -> Self {
        Self {
            stamp,
            raw,
            sha256,
            br6: RwLock::new(None),
            gz1: RwLock::new(None),
        }
    }

    fn from_bytes(raw: Vec<u8>) -> Self {
        let sha256 = digest(&raw);
        let stamp = FileStamp::synthetic(raw.len());
        Self::new(stamp, raw.into(), sha256)
    }

    fn version_prefix(&self, len: usize) -> &str {
        &self.sha256[..self.sha256.len().min(len)]
    }

    fn encoded(&self, encoding: Encoding, quality: u32) -> io::Result<Arc<[u8]>> {
        let slot = match encoding {
            Encoding::Brotli if quality == 6 => &self.br6,
            Encoding::Gzip => &self.gz1,
            _ => return encode_slice(&self.raw, encoding, quality).map(Arc::from),
        };
        if let Some(hit) = slot.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
            return Ok(hit.clone());
        }
        let mut guard = slot.write().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = guard.as_ref() {
            return Ok(hit.clone());
        }
        let data: Arc<[u8]> = encode_slice(&self.raw, encoding, quality)?.into();
        *guard = Some(data.clone());
        Ok(data)
    }
}

fn encode_slice(raw: &[u8], encoding: Encoding, quality: u32) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    match encoding {
        Encoding::Identity => data.extend_from_slice(raw),
        Encoding::Gzip => {
            GzEncoder::new(raw, Compression::fast()).read_to_end(&mut data)?;
        }
        Encoding::Brotli => {
            brotli::CompressorReader::new(raw, 16 * 1024, quality, 20).read_to_end(&mut data)?;
        }
    }
    Ok(data)
}

struct StaticFileCache {
    entries: lru::LruCache<PathBuf, Arc<CachedStaticFile>>,
    bytes: usize,
    limit: usize,
}

impl StaticFileCache {
    fn new(entries: usize, limit: usize) -> Self {
        Self {
            entries: lru::LruCache::new(NonZeroUsize::new(entries).unwrap()),
            bytes: 0,
            limit,
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }

    fn get(&mut self, path: &Path, stamp: &FileStamp) -> Option<Arc<CachedStaticFile>> {
        if self.entries.peek(path).is_some_and(|e| e.stamp == *stamp) {
            return self.entries.get(path).cloned();
        }
        if let Some(stale) = self.entries.pop(path) {
            self.bytes = self.bytes.saturating_sub(stale.raw.len());
        }
        None
    }

    fn insert(&mut self, path: PathBuf, entry: Arc<CachedStaticFile>) {
        let len = entry.raw.len();
        if len > self.limit {
            return;
        }
        if let Some(previous) = self.entries.pop(&path) {
            self.bytes = self.bytes.saturating_sub(previous.raw.len());
        }
        while self.bytes + len > self.limit || self.entries.len() == self.entries.cap().get() {
            if let Some((_, evicted)) = self.entries.pop_lru() {
                self.bytes = self.bytes.saturating_sub(evicted.raw.len());
            } else {
                break;
            }
        }
        self.bytes += len;
        self.entries.put(path, entry);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RenderedIndexKey {
    path: PathBuf,
    index_sha: String,
    has_cdn: bool,
    entry_v: Option<String>,
    hero_v: Option<String>,
    banner_url: Option<String>,
}

fn safe_banner_html_attr(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let allowed = lower.starts_with("https://")
        || lower.starts_with("http://")
        || (trimmed.starts_with('/') && !trimmed.starts_with("//"));
    if !allowed {
        return None;
    }
    let mut escaped = String::with_capacity(trimmed.len());
    for ch in trimmed.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            _ => escaped.push(ch),
        }
    }
    Some(escaped)
}

static STATIC_FILES: LazyLock<Mutex<StaticFileCache>> =
    LazyLock::new(|| Mutex::new(StaticFileCache::new(128, 32 * 1024 * 1024)));
static RENDERED_INDEX: LazyLock<Mutex<lru::LruCache<RenderedIndexKey, Arc<CachedStaticFile>>>> =
    LazyLock::new(|| Mutex::new(lru::LruCache::new(NonZeroUsize::new(8).unwrap())));

pub(super) fn invalidate() {
    ENCODED.lock().unwrap().clear();
    STATIC_FILES.lock().unwrap().clear();
    RENDERED_INDEX.lock().unwrap().clear();
}

pub(super) fn load_static_file(path: &Path) -> Option<Arc<CachedStaticFile>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let stamp = FileStamp::from_metadata(&meta);
    if let Some(hit) = STATIC_FILES.lock().unwrap().get(path, &stamp) {
        return Some(hit);
    }
    singleflight(&format!("static:{}", path.display()), || {
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_file() {
            return None;
        }
        let stamp = FileStamp::from_metadata(&meta);
        if let Some(hit) = STATIC_FILES.lock().unwrap().get(path, &stamp) {
            return Some(hit);
        }
        let mut file = File::open(path).ok()?;
        let open_meta = file.metadata().ok()?;
        if !open_meta.is_file() {
            return None;
        }
        let open_stamp = FileStamp::from_metadata(&open_meta);
        let mut raw = Vec::with_capacity(open_stamp.len.min(MAX_CACHE_INPUT as u64) as usize);
        file.read_to_end(&mut raw).ok()?;
        let after_stamp = FileStamp::from_metadata(&file.metadata().ok()?);
        let sha256 = digest(&raw);
        let entry = Arc::new(CachedStaticFile::new(open_stamp.clone(), raw.into(), sha256));
        if open_stamp == after_stamp && entry.raw.len() <= MAX_CACHE_INPUT {
            STATIC_FILES.lock().unwrap().insert(path.to_path_buf(), entry.clone());
        }
        Some(entry)
    })
}

pub(super) fn load_rendered_index(
    client_dir: &Path,
    has_cdn: bool,
    banner_url: Option<&str>,
) -> Option<Arc<CachedStaticFile>> {
    let index_path = client_dir.join("index.html");
    let index = load_static_file(&index_path)?;
    let entry_v = load_static_file(&client_dir.join("dist").join("entry.js"))
        .map(|entry| entry.version_prefix(8).to_owned());
    let hero_v = load_static_file(&client_dir.join("dist").join("hero-station.webp"))
        .map(|hero| hero.version_prefix(8).to_owned());
    let safe_banner = banner_url.and_then(safe_banner_html_attr);
    let key = RenderedIndexKey {
        path: index_path,
        index_sha: index.sha256.clone(),
        has_cdn,
        entry_v: entry_v.clone(),
        hero_v: hero_v.clone(),
        banner_url: safe_banner.clone(),
    };
    if let Some(hit) = RENDERED_INDEX.lock().unwrap().get(&key).cloned() {
        return Some(hit);
    }
    let rendered = match std::str::from_utf8(&index.raw) {
        Ok(text) => {
            let mut html = text.to_owned();
            if has_cdn || safe_banner.is_some() {
                if let Some(pos) = html.find("<head>") {
                    let mut head_inject = String::new();
                    if has_cdn {
                        head_inject.push_str("<meta name=dmrun-asset-cdn>");
                    }
                    if let Some(escaped) = safe_banner.as_deref() {
                        head_inject.push_str(&format!(
                            "<link rel=\"preload\" as=\"image\" href=\"{escaped}\" referrerpolicy=\"no-referrer\">"
                        ));
                    }
                    html.insert_str(pos + 6, &head_inject);
                }
            }
            if let Some(escaped) = safe_banner.as_deref() {
                html = html
                    .replace(
                        "<div id=\"server-banner-wrap\" class=\"server-banner\" hidden>",
                        "<div id=\"server-banner-wrap\" class=\"server-banner\">",
                    )
                    .replace(
                        "<img id=\"server-banner\" alt=\"\" decoding=\"async\" referrerpolicy=\"no-referrer\">",
                        &format!(
                            "<img id=\"server-banner\" src=\"{escaped}\" data-banner-src=\"{escaped}\" alt=\"\" decoding=\"async\" referrerpolicy=\"no-referrer\" onerror=\"this.parentElement.hidden=true\">"
                        ),
                    );
            }
            if let Some(v) = entry_v.as_deref() {
                html = html
                    .replace("./dist/entry.js\"", &format!("./dist/entry.js?v={v}\""))
                    .replace("./dist/entry.js'", &format!("./dist/entry.js?v={v}'"));
            }
            if let Some(v) = hero_v.as_deref() {
                html = html
                    .replace("./dist/hero-station.webp\"", &format!("./dist/hero-station.webp?v={v}\""))
                    .replace("./dist/hero-station.webp'", &format!("./dist/hero-station.webp?v={v}'"));
            }
            html.into_bytes()
        }
        Err(_) => {
            let mut page = index.raw.to_vec();
            if has_cdn {
                if let Some(head) = page.windows(6).position(|tag| tag == b"<head>") {
                    page.splice(head + 6..head + 6, b"<meta name=dmrun-asset-cdn>".iter().copied());
                }
            }
            page
        }
    };
    let entry = Arc::new(CachedStaticFile::from_bytes(rendered));
    RENDERED_INDEX.lock().unwrap().put(key, entry.clone());
    Some(entry)
}

fn encoded_body(
    body: ResponseBox,
    etag: String,
    encoding: Encoding,
    quality: u32,
) -> io::Result<ResponseBox> {
    if !body.data_length().is_some_and(|n| n <= MAX_CACHE_INPUT) {
        return Ok(Response::new(
            200.into(),
            vec![],
            encoding.reader(body, quality),
            None,
            None,
        )
        .boxed());
    }
    if let Some(hit) = ENCODED.lock().unwrap().get(&etag) { return Ok(shared_body(hit)); }
    let data = singleflight(&format!("http:{etag}"), || -> io::Result<_> {
        if let Some(hit) = ENCODED.lock().unwrap().get(&etag) { return Ok(hit); }
        let mut data = Vec::new();
        encoding.reader(body, quality).read_to_end(&mut data)?;
        let data: Arc<[u8]> = data.into();
        ENCODED.lock().unwrap().insert(etag, data.clone());
        Ok(data)
    })?;
    Ok(shared_body(data))
}

fn shared_body(data: Arc<[u8]>) -> ResponseBox {
    let len = data.len();
    Response::new(200.into(), vec![], io::Cursor::new(data), Some(len), None).boxed()
}

pub(super) fn respond(req: Request, body: ResponseBox, mime: &str, version: &str) {
    respond_representation(req, body, mime, version, false, None)
}

pub(super) fn respond_with_cache_control(
    req: Request,
    body: ResponseBox,
    mime: &str,
    version: &str,
    cache_control: &str,
) {
    respond_representation(req, body, mime, version, false, Some(cache_control))
}

pub(super) fn respond_gzip(req: Request, bytes: Vec<u8>, mime: &str) {
    let version = digest(&bytes);
    respond_representation(req, Response::from_data(bytes).boxed(), mime, &version, true, None);
}

pub(super) fn respond_gzip_with_cache_control(
    req: Request,
    bytes: Vec<u8>,
    mime: &str,
    cache_control: &str,
) {
    let version = digest(&bytes);
    respond_representation(
        req,
        Response::from_data(bytes).boxed(),
        mime,
        &version,
        true,
        Some(cache_control),
    );
}

pub(super) fn cached_bytes(
    req: Request,
    data: Arc<[u8]>,
    mime: &str,
    version: &str,
    cache_control: &str,
) {
    respond_representation(req, shared_body(data), mime, version, false, Some(cache_control));
}

fn is_compressible(raw_pixels: bool, mime: &str) -> bool {
    raw_pixels
        || mime.starts_with("text/")
        || matches!(
            mime,
            "application/javascript"
                | "application/json"
                | "image/svg+xml"
                | "font/ttf"
                | "font/otf"
                | "application/font-sfnt"
        )
}

fn matching_dist_version_query(url: &str, path: &str, version: &str) -> bool {
    if !path.starts_with("/dist/") {
        return false;
    }
    let Some((_, query)) = url.split_once('?') else {
        return false;
    };
    let v = super::query_param(query, "v");
    (8..=64).contains(&v.len())
        && v.bytes().all(|b| b.is_ascii_hexdigit())
        && version.len() >= v.len()
        && version.as_bytes()[..v.len()].eq_ignore_ascii_case(v.as_bytes())
}

fn cache_policy_for<'a>(
    url: &str,
    path: &str,
    version: &str,
    cache_control: Option<&'a str>,
) -> &'a str {
    if matching_dist_version_query(url, path, version) {
        "public, max-age=31536000, immutable"
    } else if url.contains("?v=") {
        "no-cache"
    } else {
        cache_control.unwrap_or_else(|| policy(&super::path_decode(path), version))
    }
}

fn matches_if_none_match(req: &Request, etag: &str) -> bool {
    req.headers()
        .iter()
        .filter(|h| h.field.equiv("If-None-Match"))
        .flat_map(|h| h.value.as_str().split(','))
        .map(str::trim)
        .any(|tag| tag == "*" || tag.strip_prefix("W/").unwrap_or(tag) == etag)
}

pub(super) fn respond_static(req: Request, entry: &CachedStaticFile, mime: &str) {
    let path = req.url().split('?').next().unwrap_or("/");
    let compressible = is_compressible(false, mime);
    let quality = if entry.raw.len() <= MAX_CACHE_INPUT { 6 } else { 4 };
    let Some(encoding) = negotiate(&req, compressible, true) else {
        let _ = req.respond(super::empty_cors(406).with_header(header("Vary", "Accept-Encoding")));
        return;
    };
    let etag = format!("\"{}{}\"", entry.sha256, encoding.suffix(quality));
    let cache_policy = cache_policy_for(req.url(), path, &entry.sha256, None);
    let mut headers = vec![
        header("Content-Type", mime),
        header("ETag", &etag),
        header("Cache-Control", cache_policy),
        header("Access-Control-Allow-Origin", "*"),
    ];
    if compressible {
        headers.push(header("Vary", "Accept-Encoding"));
    }
    if encoding != Encoding::Identity {
        headers.push(header("Content-Encoding", encoding.name()));
    }
    if matches_if_none_match(&req, &etag)
        && matches!(
            req.method(),
            tiny_http::Method::Get | tiny_http::Method::Head
        )
    {
        let _ = req.respond(Response::new(304.into(), headers, io::empty(), None, None));
        return;
    }
    if encoding == Encoding::Identity {
        let len = entry.raw.len();
        let _ = req.respond(Response::new(
            200.into(),
            headers,
            io::Cursor::new(entry.raw.clone()),
            Some(len),
            None,
        ));
    } else if entry.raw.len() <= MAX_CACHE_INPUT {
        match entry.encoded(encoding, quality) {
            Ok(encoded) => {
                let len = encoded.len();
                let _ = req.respond(Response::new(
                    200.into(),
                    headers,
                    io::Cursor::new(encoded),
                    Some(len),
                    None,
                ));
            }
            Err(_) => {
                let _ = req.respond(super::empty_cors(500));
            }
        }
    } else {
        let reader = encoding.reader(shared_body(entry.raw.clone()), quality);
        let _ = req.respond(Response::new(200.into(), headers, reader, None, None));
    }
}

fn respond_representation(
    req: Request,
    body: ResponseBox,
    mime: &str,
    version: &str,
    already_gzip: bool,
    cache_control: Option<&str>,
) {
    let path = req.url().split('?').next().unwrap_or("/");
    let raw_pixels = path.starts_with("/rgba/");
    let compressible = is_compressible(raw_pixels, mime);
    let quality = if raw_pixels
        || matches!(path, "/status" | "/meta-batch")
        || !body.data_length().is_some_and(|len| len <= MAX_CACHE_INPUT)
    {
        4
    } else {
        6
    };
    let Some(encoding) = negotiate(&req, compressible || already_gzip, !already_gzip) else {
        let _ = req.respond(super::empty_cors(406).with_header(header("Vary", "Accept-Encoding")));
        return;
    };
    let etag = format!("\"{version}{}\"", encoding.suffix(quality));
    let mut headers = body.headers().to_vec();
    let cache_policy = cache_policy_for(req.url(), path, version, cache_control);
    headers.extend([
        header("Content-Type", mime),
        header("ETag", &etag),
        header("Cache-Control", cache_policy),
        header("Access-Control-Allow-Origin", "*"),
    ]);
    if path == "/rsc-batch" || path.starts_with("/rsc/") {
        headers.push(header("Vary", "Accept, Accept-Encoding"));
    } else if compressible {
        headers.push(header("Vary", "Accept-Encoding"));
    }
    if encoding != Encoding::Identity {
        headers.push(header("Content-Encoding", encoding.name()));
    }
    if matches_if_none_match(&req, &etag)
        && matches!(
            req.method(),
            tiny_http::Method::Get | tiny_http::Method::Head
        )
    {
        let _ = req.respond(Response::new(304.into(), headers, io::empty(), None, None));
    } else {
        let body = if encoding != Encoding::Identity && !already_gzip {
            match encoded_body(body, etag, encoding, quality) {
                Ok(encoded) => encoded,
                Err(_) => {
                    let _ = req.respond(super::empty_cors(500));
                    return;
                }
            }
        } else {
            body
        };
        let len = body.data_length();
        let _ = req.respond(Response::new(
            200.into(),
            headers,
            body.into_reader(),
            len,
            None,
        ));
    }
}

pub(super) fn bytes(req: Request, data: Vec<u8>, mime: &str) {
    let version = digest(&data);
    respond(req, Response::from_data(data).boxed(), mime, &version);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpStream;

    #[test]
    fn representation_cache_evicts_by_bytes_and_entry_count() {
        let mut cache = ByteCache::new(2, 5);
        cache.insert("one".into(), Arc::from(&b"12"[..]));
        cache.insert("two".into(), Arc::from(&b"345"[..]));
        assert!(cache.get("one").is_some());
        cache.insert("three".into(), Arc::from(&b"6"[..]));
        assert!(cache.get("two").is_none());
        cache.insert("too-large".into(), Arc::from(&b"123456"[..]));
        assert_eq!(cache.bytes, 3);
        cache.insert("four".into(), Arc::from(&b"7"[..]));
        assert!(cache.get("one").is_none());
        cache.insert("four".into(), Arc::from(&b"89"[..]));
        assert_eq!(cache.bytes, 3);
        assert_eq!(cache.get("four").as_deref(), Some(&b"89"[..]));
    }

    #[test]
    fn repeated_encoding_serves_cached_bytes_without_reading_the_source() {
        struct Unreadable;
        impl Read for Unreadable {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                panic!("encoded cache hit read the original body");
            }
        }
        let source = b"same asset at the same version";
        for encoding in [Encoding::Brotli, Encoding::Gzip] {
            let key = format!("unit-cache-hit{}", encoding.suffix(6));
            let input = Response::from_data(source.to_vec()).boxed();
            let mut cold = Vec::new();
            encoded_body(input, key.clone(), encoding, 6)
                .unwrap()
                .into_reader()
                .read_to_end(&mut cold)
                .unwrap();
            let input =
                Response::new(200.into(), vec![], Unreadable, Some(source.len()), None).boxed();
            let mut warm = Vec::new();
            encoded_body(input, key, encoding, 6)
                .unwrap()
                .into_reader()
                .read_to_end(&mut warm)
                .unwrap();
            assert_eq!(cold, warm);
        }
    }

    #[test]
    fn conditional_get_varies_by_encoding_and_keeps_sandbox_headers() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = server.server_addr().to_ip().unwrap();
        let worker = std::thread::spawn(move || {
            for req in server.incoming_requests().take(10) {
                let response = Response::from_data(b"javascript".to_vec())
                    .with_header(header("Content-Security-Policy", "sandbox allow-scripts"))
                    .boxed();
                respond(req, response, "text/javascript", "sample");
            }
        });
        let get = |encoding, condition| {
            let mut socket = TcpStream::connect(addr).unwrap();
            write!(socket, "GET /cache/scope/asset.0123456789abcdef0123456789abcdef.js HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nAccept-Encoding: {encoding}\r\nIf-None-Match: {condition}\r\n\r\n").unwrap();
            let mut all = Vec::new();
            socket.read_to_end(&mut all).unwrap();
            let i = all.windows(4).position(|s| s == b"\r\n\r\n").unwrap() + 4;
            (
                String::from_utf8(all[..i].to_vec()).unwrap(),
                all[i..].to_vec(),
            )
        };
        let (headers, body) = get("gzip", "\"sample\"");
        assert!(
            headers.contains("200 OK")
                && headers.contains("Vary: Accept-Encoding")
                && headers.contains("Content-Encoding: gzip")
        );
        let mut plain = String::new();
        flate2::read::GzDecoder::new(&body[..])
            .read_to_string(&mut plain)
            .unwrap();
        assert_eq!(plain, "javascript");
        let (headers, body) = get("gzip", "\"other\", W/\"sample-gz1\"");
        for value in [
            "304 Not Modified",
            "ETag: \"sample-gz1\"",
            "private, no-cache",
            "sandbox allow-scripts",
            "Access-Control-Allow-Origin: *",
        ] {
            assert!(headers.contains(value), "{headers}");
        }
        assert!(body.is_empty());
        assert!(!headers.contains("Transfer-Encoding:") && !headers.contains("Content-Length:"));
        let (headers, body) = get("gzip, br", "\"sample-gz1\"");
        assert!(
            headers.contains("Content-Encoding: br") && headers.contains("ETag: \"sample-br6\"")
        );
        let mut plain = String::new();
        brotli::Decompressor::new(&body[..], 4096)
            .read_to_string(&mut plain)
            .unwrap();
        assert_eq!(plain, "javascript");
        let (headers, body) = get("br", "W/\"sample-br6\"");
        assert!(headers.contains("304 Not Modified") && headers.contains("Vary: Accept-Encoding"));
        assert!(body.is_empty());
        assert!(get("gzip;q=0.9, br;q=0.5", "")
            .0
            .contains("Content-Encoding: gzip"));
        assert!(get("*;q=1, GZip;q=0", "")
            .0
            .contains("Content-Encoding: br"));
        assert_eq!(get("*;q=1, br;q=0, gzip;q=0", "").1, b"javascript");
        assert_eq!(get("br;q=0.4, identity;q=0.5", "").1, b"javascript");
        assert!(get("identity", "\"sample\"").0.contains("304"));
        assert!(get("*;q=0", "").0.contains("406 Not Acceptable"));
        worker.join().unwrap();
        assert_eq!(
            policy("/cache/scope/chart.js", "sample"),
            "private, no-cache"
        );
        assert_eq!(policy("/status", "sample"), "no-cache");
        assert_eq!(policy("/dist/main.js", "sample"), "no-cache");
        assert_eq!(policy("/rsc-batch", "sample"), "no-cache");
        assert_eq!(policy("/meta-batch", "sample"), "no-cache");
        assert_eq!(
            policy("/rsc/data/dmrun-rsc/snd-0123456789abcdef0123456789abcdef-invalid.ogg", "sample"),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(
            policy("/rsc/tmp/tts/invalid.ogg", "sample"),
            "public, max-age=86400, stale-while-revalidate=604800"
        );
    }

    #[test]
    fn static_file_cache_reuses_raw_and_precompressed_bytes_and_refreshes_on_change() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("entry.js");
        let v1 = "console.log('hello dmrun');".repeat(64);
        std::fs::write(&file, &v1).unwrap();

        let first = load_static_file(&file).unwrap();
        let second = load_static_file(&file).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(first.sha256, digest(v1.as_bytes()));

        let br1 = first.encoded(Encoding::Brotli, 6).unwrap();
        let br2 = second.encoded(Encoding::Brotli, 6).unwrap();
        assert!(Arc::ptr_eq(&br1, &br2));
        let mut decoded = String::new();
        brotli::Decompressor::new(&br1[..], 4096)
            .read_to_string(&mut decoded)
            .unwrap();
        assert_eq!(decoded, v1);

        let gz1 = first.encoded(Encoding::Gzip, 1).unwrap();
        let gz2 = second.encoded(Encoding::Gzip, 1).unwrap();
        assert!(Arc::ptr_eq(&gz1, &gz2));

        let v2 = "console.log('updated bundle v2');".repeat(80);
        std::fs::write(&file, &v2).unwrap();
        let third = load_static_file(&file).unwrap();
        assert!(!Arc::ptr_eq(&first, &third));
        assert_eq!(third.sha256, digest(v2.as_bytes()));

        invalidate();
        let fourth = load_static_file(&file).unwrap();
        assert!(!Arc::ptr_eq(&third, &fourth));
        assert_eq!(fourth.sha256, third.sha256);
    }

    #[test]
    fn dist_version_query_grants_immutable_only_when_hash_prefix_matches() {
        let sha = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(
            cache_policy_for("/dist/entry.js?v=01234567", "/dist/entry.js", sha, None),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(
            cache_policy_for("/dist/entry.js?v=0123456789ABCDEF", "/dist/entry.js", sha, None),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(
            cache_policy_for("/dist/entry.js?v=deadbeef", "/dist/entry.js", sha, None),
            "no-cache"
        );
        assert_eq!(
            cache_policy_for("/dist/entry.js?v=0123456", "/dist/entry.js", sha, None),
            "no-cache"
        );
        assert_eq!(
            cache_policy_for("/dist/entry.js", "/dist/entry.js", sha, None),
            "no-cache"
        );
        assert_eq!(
            cache_policy_for("/skin?v=01234567", "/skin", sha, None),
            "no-cache"
        );
        assert_eq!(
            cache_policy_for("/rsc/icons/a.dmi?v=2", "/rsc/icons/a.dmi", sha, None),
            "no-cache"
        );
        assert_eq!(
            cache_policy_for(
                "/rsc-batch?path=icons/a.dmi",
                "/rsc-batch",
                sha,
                Some(COMPLETE_BATCH_CACHE_CONTROL),
            ),
            COMPLETE_BATCH_CACHE_CONTROL
        );
        assert_eq!(
            cache_policy_for("/rsc-batch?path=icons/a.dmi", "/rsc-batch", sha, Some("no-cache")),
            "no-cache"
        );
    }

    #[test]
    fn batch_cache_control_override_preserves_vary_and_304_revalidation() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = server.server_addr().to_ip().unwrap();
        let worker = std::thread::spawn(move || {
            let mut reqs = server.incoming_requests();
            for cache_control in [COMPLETE_BATCH_CACHE_CONTROL, COMPLETE_BATCH_CACHE_CONTROL, "no-cache"] {
                let req = reqs.next().unwrap();
                let body = Response::from_data(b"\x04\0\0\0test".to_vec())
                    .with_header(header("X-Content-Type-Options", "nosniff"))
                    .boxed();
                respond_with_cache_control(
                    req,
                    body,
                    "application/vnd.dmrun.atlas-batch",
                    "batchver",
                    cache_control,
                );
            }
        });
        let get = |inm: &str| {
            let mut socket = TcpStream::connect(addr).unwrap();
            let cond = if inm.is_empty() {
                String::new()
            } else {
                format!("If-None-Match: {inm}\r\n")
            };
            write!(
                socket,
                "GET /rsc-batch?path=a.dmi HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{cond}\r\n"
            )
            .unwrap();
            let mut all = Vec::new();
            socket.read_to_end(&mut all).unwrap();
            let split = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
            (String::from_utf8(all[..split].to_vec()).unwrap(), all[split..].to_vec())
        };

        let (headers, body) = get("");
        assert!(headers.contains("200 OK"), "{headers}");
        assert!(headers.contains(&format!("Cache-Control: {COMPLETE_BATCH_CACHE_CONTROL}")), "{headers}");
        assert!(headers.contains("Vary: Accept, Accept-Encoding"), "{headers}");
        assert!(headers.contains("ETag: \"batchver\""), "{headers}");
        assert_eq!(body, b"\x04\0\0\0test");

        let (headers, body) = get("\"batchver\"");
        assert!(headers.contains("304 Not Modified"), "{headers}");
        assert!(headers.contains(&format!("Cache-Control: {COMPLETE_BATCH_CACHE_CONTROL}")), "{headers}");
        assert!(headers.contains("Vary: Accept, Accept-Encoding"), "{headers}");
        assert!(headers.contains("ETag: \"batchver\""), "{headers}");
        assert!(body.is_empty());

        let (headers, body) = get("");
        assert!(headers.contains("200 OK"), "{headers}");
        assert!(headers.contains("Cache-Control: no-cache"), "{headers}");
        assert!(headers.contains("Vary: Accept, Accept-Encoding"), "{headers}");
        assert_eq!(body, b"\x04\0\0\0test");

        worker.join().unwrap();
    }
}
