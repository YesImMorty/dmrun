//! SS14 Launcher discovery HTTP server (`/status`, `/info`) and Robust Content
//! Manifest 1 ACZ delta asset server (`/manifest.txt`, `OPTIONS /download`,
//! `POST /download`).
//!
//! Supports merging a static MIT `OpenDreamClient` content zip/directory with
//! world DM resources injected under `Rsc/<resource_id>` so `OpenDreamClient`
//! loads them directly from SS14.Launcher's persistent SQLite content cache
//! with zero UDP transfers.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{Cursor, Read};
use std::net::{SocketAddr, TcpListener};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::thread::{self, JoinHandle};

use anyhow::{anyhow, bail, Context, Result};
use blake2::digest::consts::U32;
use blake2::{Blake2b, Digest};
use serde::{Deserialize, Serialize};
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};
use zip::ZipArchive;

/// Robust Content Manifest format 1 header line.
pub const MANIFEST_HEADER_LINE: &str = "Robust Content Manifest 1";

/// Default RobustToolbox engine version advertised in `GET /info`.
pub const DEFAULT_ENGINE_VERSION: &str = "299.2.2";

/// Default fork ID advertised in `GET /info`.
pub const DEFAULT_FORK_ID: &str = "dmrun-opendream";

/// Robust Content Download Protocol v1 stream header flag: uncompressed raw blobs.
pub const DOWNLOAD_FLAG_NONE: u32 = 0;

/// Robust Content Download Protocol v1 stream header flag: per-blob zstd pre-compressed blobs.
pub const DOWNLOAD_FLAG_PRECOMPRESSED: u32 = 1;

/// Default maximum number of manifest indices accepted in a single `POST /download` request.
pub const DEFAULT_MAX_DOWNLOAD_ENTRIES: usize = 65_536;

type Blake2b256 = Blake2b<U32>;

/// Compute the 64-character UPPERCASE hex BLAKE2b-256 digest of `bytes`.
pub fn blake2b_256_upper_hex(bytes: &[u8]) -> String {
    let digest = Blake2b256::digest(bytes);
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(64);
    for &b in digest.as_slice() {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

/// Normalize a manifest relative path (forward slashes, no leading `/`, no `..`).
fn normalize_manifest_path(raw: &str) -> Result<String> {
    let replaced = raw.replace('\\', "/");
    let trimmed = replaced.trim_start_matches('/');
    if trimmed.is_empty() {
        bail!("manifest path must not be empty");
    }
    if trimmed.contains('\n') || trimmed.contains('\r') || trimmed.contains('\0') {
        bail!("manifest path contains invalid control characters: {raw:?}");
    }
    for segment in trimmed.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            bail!("manifest path contains invalid segment: {raw:?}");
        }
    }
    Ok(trimmed.to_string())
}

/// A single immutable content blob in a `ManifestStore`.
#[derive(Debug, Clone)]
pub struct ManifestEntry {
    /// Manifest-relative path (e.g. `Assemblies/OpenDreamClient.dll` or `Rsc/42`).
    pub path: String,
    /// 64-character uppercase hex BLAKE2b-256 of `raw`.
    pub hash_hex: String,
    /// Uncompressed file bytes.
    pub raw: Vec<u8>,
    /// Pre-compressed zstd blob, populated only when smaller than `raw`.
    pub compressed: Option<Vec<u8>>,
}

/// Builder for assembling an immutable [`ManifestStore`] from zips, directories,
/// and dynamic DM `Rsc/<id>` world resources.
#[derive(Debug, Clone)]
pub struct ManifestBuilder {
    files: BTreeMap<String, Vec<u8>>,
    zstd_level: i32,
    precompress: bool,
}

impl Default for ManifestBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl ManifestBuilder {
    pub fn new() -> Self {
        Self {
            files: BTreeMap::new(),
            zstd_level: 3,
            precompress: true,
        }
    }

    /// True if no files have been added to this builder yet.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Number of files currently staged in this builder.
    #[inline]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Set the zstd compression level used for `manifest.txt` and pre-compressed blobs.
    pub fn zstd_level(mut self, level: i32) -> Self {
        self.zstd_level = level;
        self
    }

    /// Control whether individual blobs are pre-compressed for `PreCompressed` streaming.
    pub fn precompress(mut self, enable: bool) -> Self {
        self.precompress = enable;
        self
    }

    /// Add or overwrite a single file at `rel_path`.
    pub fn add_file(&mut self, rel_path: impl AsRef<str>, data: Vec<u8>) -> Result<&mut Self> {
        let norm = normalize_manifest_path(rel_path.as_ref())?;
        self.files.insert(norm, data);
        Ok(self)
    }

    /// Inject a DM world resource at `Rsc/<resource_id>` so `OpenDreamClient`
    /// loads it from SS14.Launcher's persistent SQLite content cache in 0 ms.
    pub fn add_rsc(&mut self, resource_id: u32, data: Vec<u8>) -> Result<&mut Self> {
        self.add_file(format!("Rsc/{resource_id}"), data)
    }

    /// Load all files from an in-memory zip archive (e.g. `Content.Client.zip`).
    pub fn add_zip_bytes(&mut self, zip_bytes: &[u8]) -> Result<&mut Self> {
        let cursor = Cursor::new(zip_bytes);
        let mut archive = ZipArchive::new(cursor).context("failed to open zip archive")?;
        for idx in 0..archive.len() {
            let mut file = archive
                .by_index(idx)
                .with_context(|| format!("failed to read zip entry #{idx}"))?;
            if file.is_dir() {
                continue;
            }
            let name = file.name().to_string();
            let mut buf = Vec::with_capacity(file.size() as usize);
            file.read_to_end(&mut buf)
                .with_context(|| format!("failed to extract zip entry {name:?}"))?;
            self.add_file(&name, buf)?;
        }
        Ok(self)
    }

    /// Load all files from a zip archive on disk.
    pub fn add_zip_file(&mut self, path: impl AsRef<Path>) -> Result<&mut Self> {
        let bytes = fs::read(path.as_ref())
            .with_context(|| format!("failed to read zip file {}", path.as_ref().display()))?;
        self.add_zip_bytes(&bytes)
    }

    /// Recursively load all files from a directory on disk.
    pub fn add_directory(&mut self, dir: impl AsRef<Path>) -> Result<&mut Self> {
        let root = dir.as_ref();
        if !root.is_dir() {
            bail!("manifest source directory does not exist: {}", root.display());
        }
        let mut stack = vec![root.to_path_buf()];
        while let Some(current) = stack.pop() {
            let mut entries: Vec<_> = fs::read_dir(&current)
                .with_context(|| format!("failed to read directory {}", current.display()))?
                .collect::<std::io::Result<Vec<_>>>()?;
            entries.sort_by_key(|e| e.file_name());
            for entry in entries {
                let path = entry.path();
                let meta = entry.metadata()?;
                if meta.is_dir() {
                    stack.push(path);
                } else if meta.is_file() {
                    let rel = path
                        .strip_prefix(root)
                        .context("failed to compute relative path")?;
                    let rel_str = rel
                        .to_str()
                        .ok_or_else(|| anyhow!("non-UTF-8 path in manifest dir: {}", path.display()))?;
                    let data = fs::read(&path)
                        .with_context(|| format!("failed to read file {}", path.display()))?;
                    self.add_file(rel_str, data)?;
                }
            }
        }
        Ok(self)
    }

    /// Finalize hashes, `manifest.txt`, and zstd pre-compression into an immutable [`ManifestStore`].
    pub fn build(self) -> Result<ManifestStore> {
        let mut entries = Vec::with_capacity(self.files.len());
        let mut path_index = BTreeMap::new();
        let mut manifest_txt = String::with_capacity(MANIFEST_HEADER_LINE.len() + 1 + self.files.len() * 96);
        manifest_txt.push_str(MANIFEST_HEADER_LINE);
        manifest_txt.push('\n');

        for (idx, (path, raw)) in self.files.into_iter().enumerate() {
            let hash_hex = blake2b_256_upper_hex(&raw);
            manifest_txt.push_str(&hash_hex);
            manifest_txt.push(' ');
            manifest_txt.push_str(&path);
            manifest_txt.push('\n');

            let compressed = if self.precompress && !raw.is_empty() {
                let comp = zstd::bulk::compress(&raw, self.zstd_level)
                    .with_context(|| format!("zstd compression failed for {path}"))?;
                if comp.len() < raw.len() {
                    Some(comp)
                } else {
                    None
                }
            } else {
                None
            };

            path_index.insert(path.clone(), idx);
            entries.push(ManifestEntry {
                path,
                hash_hex,
                raw,
                compressed,
            });
        }

        let manifest_bytes = manifest_txt.into_bytes();
        let manifest_hash = blake2b_256_upper_hex(&manifest_bytes);
        let manifest_zstd = zstd::bulk::compress(&manifest_bytes, self.zstd_level)
            .context("zstd compression failed for manifest.txt")?;

        Ok(ManifestStore {
            entries,
            path_index,
            manifest_bytes,
            manifest_zstd,
            manifest_hash,
            precompressed: self.precompress,
            zstd_level: self.zstd_level,
        })
    }
}

/// Immutable in-memory Robust Content Manifest 1 bundle with pre-compressed blobs.
#[derive(Debug, Clone)]
pub struct ManifestStore {
    entries: Vec<ManifestEntry>,
    path_index: BTreeMap<String, usize>,
    manifest_bytes: Vec<u8>,
    manifest_zstd: Vec<u8>,
    manifest_hash: String,
    precompressed: bool,
    zstd_level: i32,
}

impl ManifestStore {
    /// Start building a new `ManifestStore`.
    pub fn builder() -> ManifestBuilder {
        ManifestBuilder::new()
    }

    /// 64-character uppercase hex BLAKE2b-256 of the uncompressed `manifest.txt` bytes.
    #[inline]
    pub fn manifest_hash(&self) -> &str {
        &self.manifest_hash
    }

    /// Uncompressed UTF-8 `manifest.txt` bytes.
    #[inline]
    pub fn manifest_txt_bytes(&self) -> &[u8] {
        &self.manifest_bytes
    }

    /// Pre-compressed zstd `manifest.txt` bytes.
    #[inline]
    pub fn manifest_txt_zstd(&self) -> &[u8] {
        &self.manifest_zstd
    }

    /// Ordered slice of all manifest entries (indexed by the 0-based `i32` download index).
    #[inline]
    pub fn entries(&self) -> &[ManifestEntry] {
        &self.entries
    }

    /// Number of entries in this manifest.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if this manifest contains no entries.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether individual blobs were pre-compressed for `DOWNLOAD_FLAG_PRECOMPRESSED`.
    #[inline]
    pub fn is_precompressed(&self) -> bool {
        self.precompressed
    }

    /// Look up the 0-based manifest index of a normalized path.
    pub fn index_of(&self, path: &str) -> Option<usize> {
        self.path_index.get(path).copied()
    }
}

/// SS14 authentication mode advertised in `GET /info`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthMode {
    Optional,
    Required,
    Disabled,
}

/// External community link entry advertised in `GET /info`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfoLink {
    pub name: String,
    pub icon: String,
    pub url: String,
}

/// Live server status snapshot served via `GET /status` and `GET /info`.
#[derive(Debug, Clone)]
pub struct Ss14StatusSnapshot {
    pub name: String,
    pub players: u32,
    pub soft_max_players: u32,
    /// Optional ISO-8601 UTC round start timestamp (e.g. `"2026-01-01T00:00:00Z"`).
    pub round_start_time: Option<String>,
    /// `0 = PreRoundLobby`, `1 = InRound`, `2 = PostRound`.
    pub run_level: u8,
    pub tags: Vec<String>,
    pub map: Option<String>,
    pub round_id: Option<u32>,
    pub preset: Option<String>,
    pub panic_bunker: Option<bool>,
    pub desc: String,
    pub links: Vec<ServerInfoLink>,
    /// Optional explicit UDP connect address (e.g. `"udp://host:1212"`).
    pub connect_address: Option<String>,
    pub auth_mode: AuthMode,
    /// Base64-encoded 32-byte X25519 server public key.
    pub server_pub_key_b64: String,
    pub engine_version: String,
    pub fork_id: String,
}

impl Ss14StatusSnapshot {
    /// Construct a default status snapshot advertising engine `299.2.2` and fork `dmrun-opendream`.
    pub fn new(name: impl Into<String>, server_pub_key_b64: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            players: 0,
            soft_max_players: 60,
            round_start_time: None,
            run_level: 1,
            tags: Vec::new(),
            map: None,
            round_id: None,
            preset: None,
            panic_bunker: None,
            desc: String::new(),
            links: Vec::new(),
            connect_address: None,
            auth_mode: AuthMode::Optional,
            server_pub_key_b64: server_pub_key_b64.into(),
            engine_version: DEFAULT_ENGINE_VERSION.to_string(),
            fork_id: DEFAULT_FORK_ID.to_string(),
        }
    }
}

/// Optional external CDN build URLs to advertise in `GET /info` instead of built-in ACZ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalBuildUrls {
    pub download_url: String,
    pub hash: String,
    pub manifest_url: String,
    pub manifest_download_url: String,
    pub acz: bool,
}

/// Configuration for [`Ss14HttpServer`].
#[derive(Debug, Clone)]
pub struct Ss14HttpConfig {
    pub bind_addr: SocketAddr,
    pub status: Arc<RwLock<Ss14StatusSnapshot>>,
    pub manifest: Option<Arc<ManifestStore>>,
    pub external_build: Option<ExternalBuildUrls>,
    pub max_download_entries: usize,
}

impl Ss14HttpConfig {
    /// Create a standard ACZ-enabled HTTP server config backed by `status` and `manifest`.
    pub fn new(
        bind_addr: SocketAddr,
        status: Arc<RwLock<Ss14StatusSnapshot>>,
        manifest: Arc<ManifestStore>,
    ) -> Self {
        Self {
            bind_addr,
            status,
            manifest: Some(manifest),
            external_build: None,
            max_download_entries: DEFAULT_MAX_DOWNLOAD_ENTRIES,
        }
    }
}

#[derive(Serialize)]
struct StatusJson<'a> {
    name: &'a str,
    players: u32,
    soft_max_players: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    round_start_time: Option<&'a str>,
    run_level: u8,
    tags: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    map: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    round_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    preset: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    panic_bunker: Option<bool>,
}

#[derive(Serialize)]
struct InfoAuthJson<'a> {
    mode: AuthMode,
    public_key: &'a str,
}

#[derive(Serialize)]
struct InfoBuildJson<'a> {
    engine_version: &'a str,
    fork_id: &'a str,
    version: &'a str,
    download_url: &'a str,
    hash: &'a str,
    acz: bool,
    manifest_download_url: &'a str,
    manifest_url: &'a str,
    manifest_hash: &'a str,
}

#[derive(Serialize)]
struct InfoJson<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    connect_address: Option<&'a str>,
    auth: InfoAuthJson<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    build: Option<InfoBuildJson<'a>>,
    desc: &'a str,
    links: &'a [ServerInfoLink],
}

/// Running SS14 HTTP discovery + ACZ server handle with clean background shutdown.
pub struct Ss14HttpServer {
    local_addr: SocketAddr,
    status: Arc<RwLock<Ss14StatusSnapshot>>,
    server: Arc<Server>,
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Ss14HttpServer {
    /// Bind and start serving SS14 HTTP endpoints on a background thread.
    pub fn start(config: Ss14HttpConfig) -> Result<Self> {
        let listener = TcpListener::bind(config.bind_addr)
            .with_context(|| format!("failed to bind SS14 HTTP listener on {}", config.bind_addr))?;
        let local_addr = listener.local_addr()?;
        let server = Arc::new(
            Server::from_listener(listener, None)
                .map_err(|e| anyhow!("failed to initialize tiny_http server: {e}"))?,
        );
        let shutdown = Arc::new(AtomicBool::new(false));
        let status = Arc::clone(&config.status);

        let worker_server = Arc::clone(&server);
        let worker_shutdown = Arc::clone(&shutdown);
        let handle = thread::Builder::new()
            .name(format!("ss14-http-{}", local_addr.port()))
            .spawn(move || {
                while !worker_shutdown.load(Ordering::Acquire) {
                    let req = match worker_server.recv() {
                        Ok(r) => r,
                        Err(_) => {
                            if worker_shutdown.load(Ordering::Acquire) {
                                break;
                            }
                            continue;
                        }
                    };
                    handle_request(req, &config);
                }
            })
            .context("failed to spawn SS14 HTTP server thread")?;

        Ok(Self {
            local_addr,
            status,
            server,
            shutdown,
            handle: Some(handle),
        })
    }

    /// Bound local socket address (useful when binding to port 0 in tests).
    #[inline]
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Shared live status snapshot handle.
    #[inline]
    pub fn status(&self) -> &Arc<RwLock<Ss14StatusSnapshot>> {
        &self.status
    }

    /// Gracefully stop the HTTP server and join its worker thread.
    pub fn shutdown(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        self.server.unblock();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Ss14HttpServer {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid static HTTP header")
}

fn find_header<'a>(req: &'a Request, name: &str) -> Option<&'a str> {
    req.headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

fn accepts_zstd(req: &Request) -> bool {
    let Some(val) = find_header(req, "Accept-Encoding") else {
        return false;
    };
    val.split(',').any(|item| {
        let mut parts = item.split(';');
        let encoding = parts.next().unwrap_or("").trim();
        if !encoding.eq_ignore_ascii_case("zstd") {
            return false;
        }
        // Respect explicit q=0 rejection if provided.
        for param in parts {
            let param = param.trim();
            if let Some(q) = param
                .strip_prefix("q=")
                .or_else(|| param.strip_prefix("Q="))
            {
                if q.trim().parse::<f32>().ok() == Some(0.0) {
                    return false;
                }
            }
        }
        true
    })
}

fn send_text(req: Request, status: u16, body: &str) {
    let resp = Response::from_data(body.as_bytes().to_vec())
        .with_status_code(StatusCode(status))
        .with_header(header("Content-Type", "text/plain; charset=utf-8"))
        .with_header(header("Access-Control-Allow-Origin", "*"));
    let _ = req.respond(resp);
}

fn handle_request(req: Request, config: &Ss14HttpConfig) {
    let url = req.url();
    let path = url.split('?').next().unwrap_or(url);
    let method = req.method().clone();

    match (method, path) {
        (Method::Get, "/status") => handle_status(req, config),
        (Method::Get, "/info") => handle_info(req, config),
        (Method::Get, "/manifest.txt") => handle_manifest(req, config),
        (Method::Options, "/download") => handle_download_options(req),
        (Method::Post, "/download") => handle_download_post(req, config),
        (Method::Options, "/status" | "/info" | "/manifest.txt") => {
            let resp = Response::empty(StatusCode(204))
                .with_header(header("Access-Control-Allow-Origin", "*"))
                .with_header(header("Access-Control-Allow-Methods", "GET, OPTIONS"));
            let _ = req.respond(resp);
        }
        (_, "/status" | "/info" | "/manifest.txt" | "/download") => {
            send_text(req, 405, "Method Not Allowed");
        }
        _ => {
            send_text(req, 404, "Not Found");
        }
    }
}

fn handle_status(req: Request, config: &Ss14HttpConfig) {
    let guard = match config.status.read() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    let payload = StatusJson {
        name: &guard.name,
        players: guard.players,
        soft_max_players: guard.soft_max_players,
        round_start_time: guard.round_start_time.as_deref(),
        run_level: guard.run_level,
        tags: &guard.tags,
        map: guard.map.as_deref(),
        round_id: guard.round_id,
        preset: guard.preset.as_deref(),
        panic_bunker: guard.panic_bunker,
    };
    let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
    let resp = Response::from_data(body)
        .with_status_code(StatusCode(200))
        .with_header(header("Content-Type", "application/json; charset=utf-8"))
        .with_header(header("Access-Control-Allow-Origin", "*"));
    let _ = req.respond(resp);
}

fn handle_info(req: Request, config: &Ss14HttpConfig) {
    let guard = match config.status.read() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    let build = config.manifest.as_ref().map(|manifest| {
        let hash = manifest.manifest_hash();
        match &config.external_build {
            Some(ext) => InfoBuildJson {
                engine_version: &guard.engine_version,
                fork_id: &guard.fork_id,
                version: hash,
                download_url: &ext.download_url,
                hash: &ext.hash,
                acz: ext.acz,
                manifest_download_url: &ext.manifest_download_url,
                manifest_url: &ext.manifest_url,
                manifest_hash: hash,
            },
            None => InfoBuildJson {
                engine_version: &guard.engine_version,
                fork_id: &guard.fork_id,
                version: hash,
                download_url: "",
                hash: "",
                acz: true,
                manifest_download_url: "",
                manifest_url: "",
                manifest_hash: hash,
            },
        }
    });

    let payload = InfoJson {
        connect_address: guard.connect_address.as_deref(),
        auth: InfoAuthJson {
            mode: guard.auth_mode,
            public_key: &guard.server_pub_key_b64,
        },
        build,
        desc: &guard.desc,
        links: &guard.links,
    };
    let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
    let resp = Response::from_data(body)
        .with_status_code(StatusCode(200))
        .with_header(header("Content-Type", "application/json; charset=utf-8"))
        .with_header(header("Access-Control-Allow-Origin", "*"));
    let _ = req.respond(resp);
}

fn handle_manifest(req: Request, config: &Ss14HttpConfig) {
    let Some(manifest) = config.manifest.as_ref() else {
        send_text(req, 404, "ACZ manifest not configured");
        return;
    };

    let use_zstd = accepts_zstd(&req);
    let data = if use_zstd {
        manifest.manifest_txt_zstd().to_vec()
    } else {
        manifest.manifest_txt_bytes().to_vec()
    };

    let mut resp = Response::from_data(data)
        .with_status_code(StatusCode(200))
        .with_header(header("Content-Type", "text/plain; charset=utf-8"))
        .with_header(header("Vary", "Accept-Encoding"))
        .with_header(header("Access-Control-Allow-Origin", "*"));
    if use_zstd {
        resp = resp.with_header(header("Content-Encoding", "zstd"));
    }
    let _ = req.respond(resp);
}

fn handle_download_options(req: Request) {
    let resp = Response::empty(StatusCode(204))
        .with_header(header("X-Robust-Download-Min-Protocol", "1"))
        .with_header(header("X-Robust-Download-Max-Protocol", "1"))
        .with_header(header("Access-Control-Allow-Origin", "*"))
        .with_header(header("Access-Control-Allow-Methods", "OPTIONS, POST"))
        .with_header(header(
            "Access-Control-Allow-Headers",
            "Content-Type, X-Robust-Download-Protocol",
        ));
    let _ = req.respond(resp);
}

fn handle_download_post(mut req: Request, config: &Ss14HttpConfig) {
    let Some(manifest) = config.manifest.as_ref() else {
        send_text(req, 404, "ACZ manifest not configured");
        return;
    };

    // Validate X-Robust-Download-Protocol: 1
    let proto_ok = find_header(&req, "X-Robust-Download-Protocol")
        .map(|v| v.trim() == "1")
        .unwrap_or(false);
    if !proto_ok {
        send_text(req, 400, "Missing or unsupported X-Robust-Download-Protocol");
        return;
    }

    // Validate Content-Type: application/octet-stream
    let ct_ok = find_header(&req, "Content-Type")
        .map(|v| {
            v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("application/octet-stream")
        })
        .unwrap_or(false);
    if !ct_ok {
        send_text(req, 400, "Content-Type must be application/octet-stream");
        return;
    }

    let max_entries = config.max_download_entries.min(manifest.len());
    let max_body_bytes = max_entries.saturating_mul(4);

    let mut body = Vec::new();
    let read_limit = (max_body_bytes as u64).saturating_add(4);
    if req
        .as_reader()
        .take(read_limit)
        .read_to_end(&mut body)
        .is_err()
    {
        send_text(req, 400, "Failed to read request body");
        return;
    }
    if body.len() > max_body_bytes {
        send_text(req, 400, "Too many manifest entries requested");
        return;
    }
    if body.len() % 4 != 0 {
        send_text(req, 400, "Request body length must be a multiple of 4 bytes");
        return;
    }

    let count = body.len() / 4;
    let mut indices = Vec::with_capacity(count);
    let mut seen = HashSet::with_capacity(count);
    let entries = manifest.entries();

    let (chunks, _) = body.as_chunks::<4>();
    for &chunk in chunks {
        let idx = i32::from_le_bytes(chunk);
        if idx < 0 || (idx as usize) >= entries.len() {
            send_text(req, 400, "Requested manifest index out of bounds");
            return;
        }
        let idx_usize = idx as usize;
        if !seen.insert(idx_usize) {
            send_text(req, 400, "Duplicate manifest index in download request");
            return;
        }
        indices.push(idx_usize);
    }

    let client_accepts_zstd = accepts_zstd(&req);

    if manifest.is_precompressed() {
        // Stream pre-compressed individual blobs directly from memory with
        // DownloadStreamHeaderFlags::PreCompressed = 1 (no outer HTTP zstd wrapper).
        let mut total_size = 4usize;
        for &idx in &indices {
            let e = &entries[idx];
            let blob_len = e.compressed.as_ref().map_or(e.raw.len(), Vec::len);
            total_size = total_size.saturating_add(8 + blob_len);
        }
        let mut out = Vec::with_capacity(total_size);
        out.extend_from_slice(&DOWNLOAD_FLAG_PRECOMPRESSED.to_le_bytes());
        for &idx in &indices {
            let e = &entries[idx];
            out.extend_from_slice(&(e.raw.len() as u32).to_le_bytes());
            match &e.compressed {
                Some(comp) => {
                    out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
                    out.extend_from_slice(comp);
                }
                None => {
                    out.extend_from_slice(&0u32.to_le_bytes());
                    out.extend_from_slice(&e.raw);
                }
            }
        }
        let total_str = out.len().to_string();
        let resp = Response::from_data(out)
            .with_status_code(StatusCode(200))
            .with_header(header("Content-Type", "application/octet-stream"))
            .with_header(header("X-Robust-Download-Total-Size", &total_str))
            .with_header(header("Access-Control-Allow-Origin", "*"));
        let _ = req.respond(resp);
    } else {
        // Raw stream mode (flags = 0), optionally wrapped in HTTP Content-Encoding: zstd.
        let mut total_raw = 4usize;
        for &idx in &indices {
            total_raw = total_raw.saturating_add(4 + entries[idx].raw.len());
        }
        let mut stream = Vec::with_capacity(total_raw);
        stream.extend_from_slice(&DOWNLOAD_FLAG_NONE.to_le_bytes());
        for &idx in &indices {
            let e = &entries[idx];
            stream.extend_from_slice(&(e.raw.len() as u32).to_le_bytes());
            stream.extend_from_slice(&e.raw);
        }
        let total_str = stream.len().to_string();
        let (wire_body, encoded_zstd) = if client_accepts_zstd {
            match zstd::bulk::compress(&stream, manifest.zstd_level) {
                Ok(comp) => (comp, true),
                Err(_) => (stream, false),
            }
        } else {
            (stream, false)
        };
        let mut resp = Response::from_data(wire_body)
            .with_status_code(StatusCode(200))
            .with_header(header("Content-Type", "application/octet-stream"))
            .with_header(header("X-Robust-Download-Total-Size", &total_str))
            .with_header(header("Vary", "Accept-Encoding"))
            .with_header(header("Access-Control-Allow-Origin", "*"));
        if encoded_zstd {
            resp = resp.with_header(header("Content-Encoding", "zstd"));
        }
        let _ = req.respond(resp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn build_sample_zip() -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zw = ZipWriter::new(&mut buf);
            let opts = SimpleFileOptions::default();
            zw.start_file("Assemblies/OpenDreamClient.dll", opts).unwrap();
            // Compressible payload so zstd pre-compression definitely activates
            zw.write_all(&vec![b'A'; 4096]).unwrap();
            zw.start_file("Resources/config.txt", opts).unwrap();
            zw.write_all(b"tiny").unwrap(); // too small -> stored raw with comp_len = 0
            zw.finish().unwrap();
        }
        buf.into_inner()
    }

    fn decode_precompressed_stream(body: &[u8], expected_count: usize) -> Vec<Vec<u8>> {
        assert!(body.len() >= 4);
        let flags = u32::from_le_bytes(body[0..4].try_into().unwrap());
        assert_eq!(flags, DOWNLOAD_FLAG_PRECOMPRESSED);
        let mut off = 4usize;
        let mut blobs = Vec::with_capacity(expected_count);
        for _ in 0..expected_count {
            let raw_len = u32::from_le_bytes(body[off..off + 4].try_into().unwrap()) as usize;
            let comp_len = u32::from_le_bytes(body[off + 4..off + 8].try_into().unwrap()) as usize;
            off += 8;
            if comp_len > 0 {
                let comp = &body[off..off + comp_len];
                off += comp_len;
                let decompressed = zstd::bulk::decompress(comp, raw_len + 16).unwrap();
                assert_eq!(decompressed.len(), raw_len);
                blobs.push(decompressed);
            } else {
                let raw = body[off..off + raw_len].to_vec();
                off += raw_len;
                blobs.push(raw);
            }
        }
        assert_eq!(off, body.len());
        blobs
    }

    #[test]
    fn http_acz_server_end_to_end_manifest_and_download() {
        let zip_bytes = build_sample_zip();
        let mut rsc42 = Vec::new();
        for i in 0..2048u32 {
            rsc42.extend_from_slice(&(i % 13).to_le_bytes());
        }

        let mut builder = ManifestStore::builder();
        builder.add_zip_bytes(&zip_bytes).unwrap();
        builder.add_rsc(42, rsc42.clone()).unwrap();
        let manifest = Arc::new(builder.build().unwrap());

        assert_eq!(manifest.len(), 3);
        assert!(manifest.index_of("Assemblies/OpenDreamClient.dll").is_some());
        assert!(manifest.index_of("Resources/config.txt").is_some());
        assert!(manifest.index_of("Rsc/42").is_some());

        let mut snap = Ss14StatusSnapshot::new("DMRun Test Station", "AAAA_TEST_PUBKEY");
        snap.players = 7;
        snap.soft_max_players = 80;
        snap.map = Some("Box Station".to_string());
        snap.round_id = Some(12);
        snap.tags = vec!["lang:en".to_string()];
        snap.desc = "Pure-Rust DMRun SS14 server".to_string();
        snap.links.push(ServerInfoLink {
            name: "Repo".to_string(),
            icon: "web".to_string(),
            url: "https://example.invalid".to_string(),
        });
        let status = Arc::new(RwLock::new(snap));

        let cfg = Ss14HttpConfig::new("127.0.0.1:0".parse().unwrap(), status, Arc::clone(&manifest));
        let server = Ss14HttpServer::start(cfg).unwrap();
        let base = format!("http://{}", server.local_addr());

        // 1. GET /status
        let resp = ureq::get(&format!("{base}/status")).call().unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.header("Access-Control-Allow-Origin"), Some("*"));
        let status_json: serde_json::Value =
            serde_json::from_reader(resp.into_reader()).unwrap();
        assert_eq!(status_json["name"], "DMRun Test Station");
        assert_eq!(status_json["players"], 7);
        assert_eq!(status_json["soft_max_players"], 80);
        assert_eq!(status_json["run_level"], 1);
        assert_eq!(status_json["map"], "Box Station");
        assert_eq!(status_json["round_id"], 12);

        // 2. GET /info?can_skip_build=1
        let resp = ureq::get(&format!("{base}/info?can_skip_build=1"))
            .call()
            .unwrap();
        assert_eq!(resp.status(), 200);
        let info_json: serde_json::Value =
            serde_json::from_reader(resp.into_reader()).unwrap();
        assert_eq!(info_json["auth"]["mode"], "Optional");
        assert_eq!(info_json["auth"]["public_key"], "AAAA_TEST_PUBKEY");
        assert_eq!(info_json["build"]["acz"], true);
        assert_eq!(info_json["build"]["engine_version"], "299.2.2");
        assert_eq!(info_json["build"]["fork_id"], "dmrun-opendream");
        assert_eq!(info_json["build"]["manifest_hash"], manifest.manifest_hash());
        assert_eq!(info_json["build"]["version"], manifest.manifest_hash());
        assert_eq!(info_json["build"]["download_url"], "");
        assert_eq!(info_json["build"]["manifest_url"], "");
        assert_eq!(info_json["build"]["manifest_download_url"], "");

        // 3. GET /manifest.txt (raw)
        let resp = ureq::get(&format!("{base}/manifest.txt"))
            .set("Accept-Encoding", "identity")
            .call()
            .unwrap();
        assert_eq!(resp.status(), 200);
        assert!(resp.header("Content-Encoding").is_none());
        let raw_manifest = resp.into_string().unwrap();
        assert_eq!(
            blake2b_256_upper_hex(raw_manifest.as_bytes()),
            manifest.manifest_hash()
        );
        let manifest_lines: Vec<&str> = raw_manifest.lines().collect();
        assert_eq!(manifest_lines[0], MANIFEST_HEADER_LINE);
        assert_eq!(manifest_lines.len(), 1 + manifest.len());

        // 4. GET /manifest.txt (zstd)
        let resp = ureq::get(&format!("{base}/manifest.txt"))
            .set("Accept-Encoding", "gzip, zstd")
            .call()
            .unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.header("Content-Encoding"), Some("zstd"));
        let mut zstd_bytes = Vec::new();
        resp.into_reader().read_to_end(&mut zstd_bytes).unwrap();
        let decompressed_manifest = zstd::bulk::decompress(&zstd_bytes, 64 * 1024).unwrap();
        assert_eq!(decompressed_manifest, raw_manifest.as_bytes());

        // 5. OPTIONS /download
        let resp = ureq::request("OPTIONS", &format!("{base}/download"))
            .call()
            .unwrap();
        assert_eq!(resp.status(), 204);
        assert_eq!(resp.header("X-Robust-Download-Min-Protocol"), Some("1"));
        assert_eq!(resp.header("X-Robust-Download-Max-Protocol"), Some("1"));

        // 6. POST /download (PreCompressed): fetch all 3 entries and verify BLAKE2b-256 against manifest.txt
        let mut req_indices = Vec::new();
        for idx in 0..manifest.len() as i32 {
            req_indices.extend_from_slice(&idx.to_le_bytes());
        }
        let resp = ureq::post(&format!("{base}/download"))
            .set("X-Robust-Download-Protocol", "1")
            .set("Content-Type", "application/octet-stream")
            .send_bytes(&req_indices)
            .unwrap();
        assert_eq!(resp.status(), 200);
        let total_size_hdr: usize = resp
            .header("X-Robust-Download-Total-Size")
            .unwrap()
            .parse()
            .unwrap();
        let mut dl_body = Vec::new();
        resp.into_reader().read_to_end(&mut dl_body).unwrap();
        assert_eq!(dl_body.len(), total_size_hdr);

        let blobs = decode_precompressed_stream(&dl_body, manifest.len());
        for (idx, blob) in blobs.iter().enumerate() {
            let line = manifest_lines[idx + 1];
            let expected_hash = line.split_once(' ').unwrap().0;
            assert_eq!(blake2b_256_upper_hex(blob), expected_hash);
        }
        let rsc_idx = manifest.index_of("Rsc/42").unwrap();
        assert_eq!(blobs[rsc_idx], rsc42);

        // 7. POST /download error cases -> 400
        // Out-of-bounds index
        let oob = 99i32.to_le_bytes();
        let err = ureq::post(&format!("{base}/download"))
            .set("X-Robust-Download-Protocol", "1")
            .set("Content-Type", "application/octet-stream")
            .send_bytes(&oob)
            .unwrap_err();
        assert!(matches!(err, ureq::Error::Status(400, _)));

        // Negative index
        let neg = (-1i32).to_le_bytes();
        let err = ureq::post(&format!("{base}/download"))
            .set("X-Robust-Download-Protocol", "1")
            .set("Content-Type", "application/octet-stream")
            .send_bytes(&neg)
            .unwrap_err();
        assert!(matches!(err, ureq::Error::Status(400, _)));

        // Duplicate index
        let mut dup = Vec::new();
        dup.extend_from_slice(&0i32.to_le_bytes());
        dup.extend_from_slice(&0i32.to_le_bytes());
        let err = ureq::post(&format!("{base}/download"))
            .set("X-Robust-Download-Protocol", "1")
            .set("Content-Type", "application/octet-stream")
            .send_bytes(&dup)
            .unwrap_err();
        assert!(matches!(err, ureq::Error::Status(400, _)));

        // Wrong protocol header
        let err = ureq::post(&format!("{base}/download"))
            .set("X-Robust-Download-Protocol", "2")
            .set("Content-Type", "application/octet-stream")
            .send_bytes(&0i32.to_le_bytes())
            .unwrap_err();
        assert!(matches!(err, ureq::Error::Status(400, _)));

        // Wrong Content-Type
        let err = ureq::post(&format!("{base}/download"))
            .set("X-Robust-Download-Protocol", "1")
            .set("Content-Type", "text/plain")
            .send_bytes(&0i32.to_le_bytes())
            .unwrap_err();
        assert!(matches!(err, ureq::Error::Status(400, _)));

        // Body length not a multiple of 4
        let err = ureq::post(&format!("{base}/download"))
            .set("X-Robust-Download-Protocol", "1")
            .set("Content-Type", "application/octet-stream")
            .send_bytes(&[0u8, 1, 2])
            .unwrap_err();
        assert!(matches!(err, ureq::Error::Status(400, _)));

        server.shutdown();
    }

    #[test]
    fn http_raw_mode_download_supports_zstd_content_encoding() {
        let mut builder = ManifestStore::builder().precompress(false);
        builder.add_rsc(7, vec![0x77; 1024]).unwrap();
        let manifest = Arc::new(builder.build().unwrap());
        let status = Arc::new(RwLock::new(Ss14StatusSnapshot::new("RawTest", "PUB")));
        let cfg = Ss14HttpConfig::new("127.0.0.1:0".parse().unwrap(), status, manifest);
        let server = Ss14HttpServer::start(cfg).unwrap();
        let base = format!("http://{}", server.local_addr());

        let resp = ureq::post(&format!("{base}/download"))
            .set("X-Robust-Download-Protocol", "1")
            .set("Content-Type", "application/octet-stream")
            .set("Accept-Encoding", "zstd")
            .send_bytes(&0i32.to_le_bytes())
            .unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.header("Content-Encoding"), Some("zstd"));
        let mut body = Vec::new();
        resp.into_reader().read_to_end(&mut body).unwrap();
        let raw_stream = zstd::bulk::decompress(&body, 64 * 1024).unwrap();
        assert_eq!(
            u32::from_le_bytes(raw_stream[0..4].try_into().unwrap()),
            DOWNLOAD_FLAG_NONE
        );
        assert_eq!(
            u32::from_le_bytes(raw_stream[4..8].try_into().unwrap()),
            1024
        );
        assert_eq!(&raw_stream[8..], vec![0x77; 1024].as_slice());

        server.shutdown();
    }
}
