//! Representation-specific validators and content negotiation on HTTP workers.
use std::fs::File;
use std::io::{self, Read};
use std::num::NonZeroUsize;
use std::sync::{Arc, LazyLock, Mutex};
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

pub(crate) use dmrun_core::media_path::generated_icon;

pub(super) fn named_hash(path: &str) -> Option<&str> {
    path.rsplit('/').next()?.split(['.', '-', '_'])
        .find(|s| matches!(s.len(), 32 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn policy(path: &str, version: &str) -> &'static str {
    let immutable = "public, max-age=31536000, immutable";
    if path.strip_prefix("/rsc/").and_then(crate::icons::generated_resource_name).is_some_and(generated_icon) {
        return immutable;
    }
    if path.starts_with("/cache/") {
        if named_hash(path).is_some_and(|hash| hash.eq_ignore_ascii_case(version.split('.').next().unwrap_or(""))) {
            return immutable;
        }
        return "private, no-cache";
    }
    if path.starts_with("/dist/") || matches!(path, "/" | "/skin" | "/status" | "/meta-batch" | "/rsc-batch") { "no-cache" } else { "public, max-age=86400, stale-while-revalidate=604800" }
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
pub(super) fn invalidate() { ENCODED.lock().unwrap().clear(); }
const MAX_CACHE_INPUT: usize = 16 * 1024 * 1024;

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

pub(super) fn respond_gzip(req: Request, bytes: Vec<u8>, mime: &str) {
    let version = digest(&bytes);
    respond_representation(req, Response::from_data(bytes).boxed(), mime, &version, true, None);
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
    let compressible = raw_pixels
        || mime.starts_with("text/")
        || matches!(
            mime,
            "application/javascript"
                | "application/json"
                | "image/svg+xml"
                | "font/ttf"
                | "font/otf"
                | "application/font-sfnt"
        );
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
    let cache_policy = if req.url().contains("?v=") {
        "no-cache"
    } else {
        cache_control.unwrap_or_else(|| policy(&super::path_decode(path), version))
    };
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
    let matches = req
        .headers()
        .iter()
        .filter(|h| h.field.equiv("If-None-Match"))
        .flat_map(|h| h.value.as_str().split(','))
        .map(str::trim)
        .any(|tag| tag == "*" || tag.strip_prefix("W/").unwrap_or(tag) == etag);
    if matches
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
    }
}
