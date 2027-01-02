pub use crate::config::{HubPassportSummary, decode_hub_passport_summary};
use crate::protocol::address::ServerEndpoint;
use crate::protocol::identity::{LocalIdentity, normalize_ckey};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fmt;
use std::io::Read;
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_BATCH_PAYLOAD: usize = 8 * 1024 * 1024;
const MAX_SINGLE_ASSET: usize = 32 * 1024 * 1024;
const MAX_RSC_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;
const CANONICAL_GLOBAL_HUB_ORIGIN: &str = "https://dmrun.org";
/// Maximum query-string byte length for `/rsc-batch` (server cap is 7000 bytes).
pub(crate) const MAX_BATCH_QUERY_BYTES: usize = 6800;
/// Cooldown duration to prefer direct HTTP connections after a configured proxy fails
/// while direct connectivity succeeds (avoids paying repeated 5s proxy connect timeouts).
const PROXY_DIRECT_COOLDOWN: Duration = Duration::from_secs(60);
const PROXY_WARN_MIN_INTERVAL: Duration = Duration::from_secs(30);

/// Structured error classification for asset HTTP requests (`/rsc-batch`, `/rsc/`, `/cache/`)
/// so `AssetManager` can distinguish definitive 404s, unsupported batch endpoints, malformed
/// batch requests, and transient network/proxy/rate-limit/server errors without triggering
/// serial fallback storms or permanently blacklisting sprites.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetHttpError {
    /// Resource does not exist on the server (`404` / `410`).
    NotFound { status: u16, message: String },
    /// Server or proxy does not implement `/rsc-batch` (`404` / `405` / `501`).
    BatchUnsupported { status: u16, message: String },
    /// `/rsc-batch` rejected the query or a path (`400` / `413`).
    BadBatchRequest { status: u16, message: String },
    /// Transient transport, proxy, timeout, rate-limit, or server error (`408`, `429`, `5xx`, transport).
    Transient {
        status: Option<u16>,
        retry_after_secs: Option<u64>,
        message: String,
    },
}

impl AssetHttpError {
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::NotFound { .. })
    }

    pub fn is_transient(&self) -> bool {
        matches!(self, Self::Transient { .. })
    }

    pub fn retry_after_secs(&self) -> Option<u64> {
        match self {
            Self::Transient {
                retry_after_secs, ..
            } => *retry_after_secs,
            _ => None,
        }
    }
}

impl fmt::Display for AssetHttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound { message, .. }
            | Self::BatchUnsupported { message, .. }
            | Self::BadBatchRequest { message, .. }
            | Self::Transient { message, .. } => f.write_str(message),
        }
    }
}

impl std::error::Error for AssetHttpError {}

fn parse_retry_after_secs(resp: &ureq::Response) -> Option<u64> {
    let raw = resp.header("Retry-After")?.trim();
    if raw.is_empty() {
        return None;
    }
    raw.parse::<u64>()
        .ok()
        .filter(|&secs| secs > 0)
        .map(|secs| secs.min(120))
}

fn classify_asset_http_error(err: ureq::Error, url: &str, is_batch: bool) -> AssetHttpError {
    match err {
        ureq::Error::Status(code, resp) => {
            let retry_after_secs = parse_retry_after_secs(&resp);
            let message = format!("GET {url} failed: HTTP {code}");
            if is_batch {
                match code {
                    404 | 405 | 501 => AssetHttpError::BatchUnsupported {
                        status: code,
                        message,
                    },
                    400 | 413 => AssetHttpError::BadBatchRequest {
                        status: code,
                        message,
                    },
                    _ => AssetHttpError::Transient {
                        status: Some(code),
                        retry_after_secs,
                        message,
                    },
                }
            } else {
                match code {
                    404 | 410 => AssetHttpError::NotFound {
                        status: code,
                        message,
                    },
                    _ => AssetHttpError::Transient {
                        status: Some(code),
                        retry_after_secs,
                        message,
                    },
                }
            }
        }
        ureq::Error::Transport(t) => AssetHttpError::Transient {
            status: None,
            retry_after_secs: None,
            message: format!("GET {url} failed: {t}"),
        },
    }
}

/// Response from `GET /rsc-manifest` (server-wide resource path-hash -> version-hash table).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RscManifestFetch {
    /// `304 Not Modified` — client's locally persisted manifest matches the server.
    NotModified,
    /// `200 OK` — updated `DMRM` binary manifest bytes and optional `ETag`.
    Updated {
        bytes: Vec<u8>,
        etag: Option<String>,
    },
    /// Server does not implement `/rsc-manifest` (`404`/`405`).
    Unsupported,
}

fn deserialize_opt_string_or_int<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val: Option<Value> = Option::deserialize(deserializer)?;
    Ok(match val {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s),
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(other) => Some(other.to_string()),
    })
}

// An unknown extension must not turn a reachable legacy server into an offline one.
fn deserialize_admission_open<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Value::deserialize(deserializer)?.as_bool())
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdmissionPhase {
    Booting,
    Verifying,
    ShuttingDown,
}

fn deserialize_admission_phase<'de, D>(deserializer: D) -> Result<Option<AdmissionPhase>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    // Future phase names and malformed hints must not fail the status probe.
    let phase = Value::deserialize(deserializer)?;
    if !phase.is_string() {
        return Ok(None);
    }
    Ok(serde_json::from_value(phase).ok())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerStatus {
    #[serde(
        default,
        deserialize_with = "deserialize_admission_open",
        skip_serializing_if = "Option::is_none"
    )]
    pub admission_open: Option<bool>,
    #[serde(
        default,
        deserialize_with = "deserialize_admission_phase",
        skip_serializing_if = "Option::is_none"
    )]
    pub admission_phase: Option<AdmissionPhase>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub players: u64,
    #[serde(default)]
    pub map: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_string_or_int")]
    pub boot: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub tagline: Option<String>,
    #[serde(default)]
    pub banner_url: Option<String>,
    #[serde(default, alias = "bannerUrls", skip_serializing_if = "Vec::is_empty")]
    pub banner_urls: Vec<String>,
    #[serde(default)]
    pub codebase: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl ServerStatus {
    /// Collect deduplicated non-empty banner URLs with `banner_url` first (capped at 12).
    pub fn resolved_banner_urls(&self) -> Vec<String> {
        let mut out = Vec::new();
        for raw in self.banner_url.iter().chain(&self.banner_urls) {
            let trimmed = raw.trim();
            if trimmed.is_empty() || out.len() >= 12 {
                continue;
            }
            if !out.iter().any(|u| u == trimmed) {
                out.push(trimmed.to_owned());
            }
        }
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassportHubConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub issuer: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AuthSsoConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub provider_id: Option<String>,
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub entry_url: String,
    #[serde(default)]
    pub login_url: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub label_en: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AuthConfig {
    #[serde(default = "default_auth_mode")]
    pub mode: String,
    #[serde(default)]
    pub byond_native_enabled: bool,
    #[serde(default)]
    pub byond_port: Option<u16>,
    #[serde(default)]
    pub allow_guest: bool,
    #[serde(default)]
    pub mail_enabled: bool,
    #[serde(default)]
    pub mail_available: bool,
    #[serde(default)]
    pub sso: Option<AuthSsoConfig>,
    #[serde(default)]
    pub pubkey_auth: bool,
    #[serde(default)]
    pub passport_hub: Option<PassportHubConfig>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PubkeyChallenge {
    #[serde(default)]
    pub nonce: String,
    #[serde(default)]
    pub ckey: String,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub expires_in: Option<u64>,
    #[serde(default)]
    pub expires_at: Option<u64>,
}

fn default_auth_mode() -> String {
    "legacy".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AuthSession {
    #[serde(default)]
    pub session_token: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub ckey: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub email_verified: bool,
    #[serde(default)]
    pub byond_ckey: Option<String>,
}

/// Wire DMI metadata returned by `/meta/<path>` and `/meta-batch`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IconMeta {
    #[serde(default = "default_tile_dim")]
    pub w: u32,
    #[serde(default = "default_tile_dim")]
    pub h: u32,
    #[serde(default)]
    pub states: HashMap<String, IconStateMeta>,
}

fn default_tile_dim() -> u32 {
    32
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IconStateMeta {
    #[serde(default = "default_one")]
    pub dirs: u8,
    #[serde(default = "default_one")]
    pub frames: u32,
    #[serde(default)]
    pub delays: Vec<f32>,
    #[serde(default)]
    pub rewind: bool,
    #[serde(default)]
    pub movement: bool,
    #[serde(default)]
    pub offset: u32,
}

fn default_one<T: From<u8>>() -> T {
    T::from(1)
}

/// Authenticated global DMRun Hub Passport returned by `/api/v1/auth/*` endpoints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubPassportResult {
    pub passport: String,
    pub key: String,
    pub ckey: String,
    pub byond_ckey: Option<String>,
    pub byond_verified: bool,
    pub has_dmrun_account: bool,
    pub email: Option<String>,
}

/// Outcome of `POST /api/v1/auth/email-otp` (unified passwordless login + auto-register).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HubEmailOtpResult {
    Authenticated(HubPassportResult),
    NeedsUsername {
        setup_token: String,
        email: String,
        has_password: bool,
        hub_origin: String,
    },
}

/// Public metadata for a Hub-configured external Community SSO / OAuth2 IdP.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubExternalProvider {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub label_en: Option<String>,
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub icon_url: Option<String>,
}

/// Public configuration returned by `GET /api/v1/auth/config` on DMRun Hub.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubAuthConfig {
    #[serde(default)]
    pub issuer: Option<String>,
    #[serde(default)]
    pub byond_one_click_enabled: bool,
    #[serde(default)]
    pub mail_enabled: bool,
    #[serde(default)]
    pub external_providers: Vec<HubExternalProvider>,
}

/// Active Hub External SSO session returned by `POST /api/v1/auth/external/:provider/start`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubExternalStartResult {
    pub hub_origin: String,
    pub session_id: String,
    pub provider_id: String,
    pub mode: String,
    pub authorize_url: String,
    pub expires_in: u64,
}

/// Poll outcome from `GET /api/v1/auth/external/poll?session_id=<id>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HubExternalPollResult {
    Pending,
    Expired,
    Error(String),
    Verified(HubPassportResult),
}

/// Active BYOND One-Click verification session returned by `POST /api/v1/auth/byond/start`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubByondStartResult {
    pub hub_origin: String,
    pub session_id: String,
    pub mode: String,
    pub byond_url: String,
    pub expires_in: u64,
}

/// Poll outcome from `GET /api/v1/auth/byond/poll?session_id=<id>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HubByondPollResult {
    Pending,
    Expired,
    Error(String),
    Verified(HubPassportResult),
}

/// Derive deduplicated `<scheme>://<host>[:port]` Hub API origins from configured
/// `directory_mirrors`, canonicalizing legacy `hub.*` / `dl.*` subdomains and always
/// appending `https://dmrun.org` as the final canonical fallback.
pub fn derive_hub_api_origins(directory_mirrors: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_unique = |candidate: String| {
        if !candidate.is_empty()
            && !out
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(&candidate))
        {
            out.push(candidate);
        }
    };

    for raw in directory_mirrors {
        if let Some(origin) = mirror_to_hub_origin(raw) {
            push_unique(origin);
        }
    }

    push_unique(CANONICAL_GLOBAL_HUB_ORIGIN.to_string());
    out
}

fn mirror_to_hub_origin(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let parsed = url::Url::parse(&with_scheme).ok()?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    if host == "hub.dmrun.org" || host == "dl.dmrun.org" {
        return Some(CANONICAL_GLOBAL_HUB_ORIGIN.to_string());
    }
    let port_suffix = match (scheme.as_str(), parsed.port()) {
        ("http", Some(80)) | ("https", Some(443)) | (_, None) => String::new(),
        (_, Some(p)) => format!(":{p}"),
    };
    Some(format!("{scheme}://{host}{port_suffix}"))
}

fn is_loopback_url(url: &str) -> bool {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .is_some_and(|h| {
            h.eq_ignore_ascii_case("localhost") || h == "127.0.0.1" || h == "::1" || h == "[::1]"
        })
}

struct ProxyFallbackState {
    cached_proxy: Option<(String, ureq::Agent)>,
    direct_preferred_until: Option<Instant>,
    last_warn_at: Option<Instant>,
    #[cfg(test)]
    test_proxy_override: Option<Option<String>>,
}

/// Blocking HTTP client (executed on worker/tokio blocking threads) for DMRun endpoints:
/// `/status`, `/skin`, `/auth/config`, `/auth/login`, `/auth/register`, `/auth/send-code`,
/// `/meta-batch`, `/rsc-batch`, `/rsc/<path>`, `/cache/<path>`, and global Hub `/api/v1/auth/*`.
///
/// Uses an explicit direct `ureq::Agent` (`try_proxy_from_env(false)`) and resolves env +
/// Windows System Proxy via `updater::detect_http_proxy_for_url`: unsupported schemes such as
/// `socks://`/`socks5://` are skipped cleanly, and any proxied transport/407 failure falls back
/// automatically to direct (remembering direct preference for 60s when direct succeeds).
#[derive(Clone)]
pub struct HttpClient {
    direct_agent: ureq::Agent,
    connect_timeout: Duration,
    read_timeout: Duration,
    write_timeout: Duration,
    proxy_state: Arc<Mutex<ProxyFallbackState>>,
}

impl Default for HttpClient {
    fn default() -> Self {
        Self::new()
    }
}

fn is_proxy_fallback_error(err: &ureq::Error) -> bool {
    matches!(err, ureq::Error::Transport(_) | ureq::Error::Status(407, _))
}

/// Read an HTTP response body with a strict decompressed size cap, transparently
/// decompressing `Content-Encoding: br` via `brotli::Decompressor` (while `ureq`
/// handles `gzip` automatically).
fn read_response_bytes(resp: ureq::Response, max_bytes: u64, label: &str) -> Result<Vec<u8>, String> {
    let is_br = resp
        .header("Content-Encoding")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("br"));
    let mut out = Vec::new();
    if is_br {
        let mut decoder = brotli::Decompressor::new(resp.into_reader(), 16 * 1024);
        decoder
            .by_ref()
            .take(max_bytes)
            .read_to_end(&mut out)
            .map_err(|e| format!("Failed reading brotli {label}: {e}"))?;
    } else {
        resp.into_reader()
            .take(max_bytes)
            .read_to_end(&mut out)
            .map_err(|e| format!("Failed reading {label}: {e}"))?;
    }
    Ok(out)
}

impl HttpClient {
    pub fn new() -> Self {
        Self::with_timeouts(
            Duration::from_secs(5),
            Duration::from_secs(12),
            Duration::from_secs(10),
        )
    }

    pub fn with_timeouts(connect: Duration, read: Duration, write: Duration) -> Self {
        let direct_agent = Self::build_agent(connect, read, write, None);
        Self {
            direct_agent,
            connect_timeout: connect,
            read_timeout: read,
            write_timeout: write,
            proxy_state: Arc::new(Mutex::new(ProxyFallbackState {
                cached_proxy: None,
                direct_preferred_until: None,
                last_warn_at: None,
                #[cfg(test)]
                test_proxy_override: None,
            })),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_test_proxy(
        connect: Duration,
        read: Duration,
        write: Duration,
        raw_proxy: Option<String>,
    ) -> Self {
        let client = Self::with_timeouts(connect, read, write);
        client.proxy_state.lock().test_proxy_override = Some(raw_proxy);
        client
    }

    #[cfg(test)]
    pub(crate) fn is_direct_preferred(&self) -> bool {
        self.proxy_state
            .lock()
            .direct_preferred_until
            .is_some_and(|until| Instant::now() < until)
    }

    fn build_agent(
        connect: Duration,
        read: Duration,
        write: Duration,
        proxy: Option<ureq::Proxy>,
    ) -> ureq::Agent {
        let mut builder = ureq::AgentBuilder::new()
            .timeout_connect(connect)
            .timeout_read(read)
            .timeout_write(write)
            .max_idle_connections(32)
            .max_idle_connections_per_host(8)
            .user_agent("DMRun-NativeClient/0.1")
            .try_proxy_from_env(false);
        if let Some(p) = proxy {
            builder = builder.proxy(p);
        }
        builder.build()
    }

    fn resolve_proxy_agent(&self, url: &str) -> Option<(String, ureq::Agent)> {
        let now = Instant::now();
        let mut state = self.proxy_state.lock();
        if state
            .direct_preferred_until
            .is_some_and(|until| now < until)
        {
            return None;
        }

        #[cfg(test)]
        let detected_proxy = if let Some(ref override_raw) = state.test_proxy_override {
            override_raw
                .as_deref()
                .and_then(crate::updater::normalize_http_proxy_value)
        } else if is_loopback_url(url) {
            None
        } else {
            crate::updater::detect_http_proxy_for_url(url)
        };

        #[cfg(not(test))]
        let detected_proxy = if is_loopback_url(url) {
            None
        } else {
            crate::updater::detect_http_proxy_for_url(url)
        };

        let proxy_url = detected_proxy?;
        if let Some((ref cached_url, ref cached_agent)) = state.cached_proxy {
            if cached_url == &proxy_url {
                return Some((proxy_url, cached_agent.clone()));
            }
        }
        let proxy = ureq::Proxy::new(&proxy_url).ok()?;
        let agent = Self::build_agent(
            self.connect_timeout,
            self.read_timeout,
            self.write_timeout,
            Some(proxy),
        );
        state.cached_proxy = Some((proxy_url.clone(), agent.clone()));
        Some((proxy_url, agent))
    }

    fn call_with_proxy_fallback<F>(
        &self,
        url: &str,
        mut run: F,
    ) -> Result<ureq::Response, ureq::Error>
    where
        F: FnMut(&ureq::Agent) -> Result<ureq::Response, ureq::Error>,
    {
        if let Some((proxy_url, proxy_agent)) = self.resolve_proxy_agent(url) {
            match run(&proxy_agent) {
                Ok(resp) => return Ok(resp),
                Err(proxy_err) if is_proxy_fallback_error(&proxy_err) => {
                    let direct_res = run(&self.direct_agent);
                    let direct_reached_origin = match &direct_res {
                        Ok(_) => true,
                        Err(ureq::Error::Status(code, _)) => *code != 407,
                        Err(ureq::Error::Transport(_)) => false,
                    };
                    if direct_reached_origin {
                        let now = Instant::now();
                        let mut state = self.proxy_state.lock();
                        state.direct_preferred_until = Some(now + PROXY_DIRECT_COOLDOWN);
                        let should_warn = state
                            .last_warn_at
                            .is_none_or(|t| now.saturating_duration_since(t) >= PROXY_WARN_MIN_INTERVAL);
                        if should_warn {
                            state.last_warn_at = Some(now);
                            drop(state);
                            tracing::warn!(
                                proxy = %proxy_url,
                                error = %proxy_err,
                                cooldown_secs = PROXY_DIRECT_COOLDOWN.as_secs(),
                                "HTTP proxy failed; switched to direct connection fallback"
                            );
                        }
                    }
                    return direct_res;
                }
                Err(other) => return Err(other),
            }
        }
        run(&self.direct_agent)
    }

    fn apply_endpoint_auth(req: ureq::Request, endpoint: &ServerEndpoint) -> ureq::Request {
        if let Some(tok) = endpoint.bridge_token() {
            req.set("Authorization", &format!("Bearer {tok}"))
        } else {
            req
        }
    }

    pub fn fetch_status(
        &self,
        endpoint: &ServerEndpoint,
    ) -> Result<(ServerStatus, Duration), String> {
        let url = endpoint.api_url("/status");
        let start = Instant::now();
        let resp = self
            .call_with_proxy_fallback(&url, |agent| {
                Self::apply_endpoint_auth(
                    agent.get(&url).set("Cache-Control", "no-store"),
                    endpoint,
                )
                .call()
            })
            .map_err(|e| format!("GET /status failed: {e}"))?;
        let rtt = start.elapsed();
        let status: ServerStatus = resp
            .into_json()
            .map_err(|e| format!("Invalid /status JSON: {e}"))?;
        Ok((status, rtt))
    }

    pub fn fetch_skin(&self, endpoint: &ServerEndpoint) -> Result<Value, String> {
        let url = endpoint.api_url("/skin");
        let resp = self
            .call_with_proxy_fallback(&url, |agent| {
                Self::apply_endpoint_auth(
                    agent.get(&url).set("Accept-Encoding", "br, gzip"),
                    endpoint,
                )
                .call()
            })
            .map_err(|e| format!("GET /skin failed: {e}"))?;
        let bytes = read_response_bytes(resp, MAX_SINGLE_ASSET as u64, "/skin")?;
        serde_json::from_slice(&bytes).map_err(|e| format!("Invalid /skin JSON: {e}"))
    }

    pub fn fetch_auth_config(&self, endpoint: &ServerEndpoint) -> Result<AuthConfig, String> {
        let url = endpoint.api_url("/auth/config");
        let resp = self
            .call_with_proxy_fallback(&url, |agent| agent.get(&url).call())
            .map_err(|e| format!("GET /auth/config failed: {e}"))?;
        resp.into_json()
            .map_err(|e| format!("Invalid /auth/config JSON: {e}"))
    }

    pub fn auth_login(
        &self,
        endpoint: &ServerEndpoint,
        email: &str,
        password: &str,
    ) -> Result<AuthSession, String> {
        let url = endpoint.api_url("/auth/login");
        let payload = serde_json::json!({
            "email": email.trim(),
            "password": password,
        });
        let resp = self
            .call_with_proxy_fallback(&url, |agent| agent.post(&url).send_json(payload.clone()))
            .map_err(format_ureq_error)?;
        resp.into_json()
            .map_err(|e| format!("Invalid /auth/login response: {e}"))
    }

    pub fn auth_send_code(
        &self,
        endpoint: &ServerEndpoint,
        email: &str,
        purpose: &str,
    ) -> Result<(), String> {
        let url = endpoint.api_url("/auth/send-code");
        let payload = serde_json::json!({
            "email": email.trim(),
            "purpose": purpose,
        });
        self.call_with_proxy_fallback(&url, |agent| agent.post(&url).send_json(payload.clone()))
            .map_err(format_ureq_error)?;
        Ok(())
    }

    pub fn auth_register(
        &self,
        endpoint: &ServerEndpoint,
        email: &str,
        password: &str,
        key: &str,
        code: Option<&str>,
    ) -> Result<AuthSession, String> {
        let url = endpoint.api_url("/auth/register");
        let mut body = serde_json::json!({
            "email": email.trim(),
            "password": password,
            "key": key.trim(),
        });
        if let Some(c) = code.map(str::trim).filter(|s| !s.is_empty()) {
            body["code"] = Value::String(c.to_string());
        }
        let resp = self
            .call_with_proxy_fallback(&url, |agent| agent.post(&url).send_json(body.clone()))
            .map_err(format_ureq_error)?;
        resp.into_json()
            .map_err(|e| format!("Invalid /auth/register response: {e}"))
    }

    pub fn auth_reset_password(
        &self,
        endpoint: &ServerEndpoint,
        email: &str,
        code: &str,
        password: &str,
    ) -> Result<(), String> {
        let url = endpoint.api_url("/auth/reset-password");
        let payload = serde_json::json!({
            "email": email.trim(),
            "code": code.trim(),
            "password": password,
        });
        self.call_with_proxy_fallback(&url, |agent| agent.post(&url).send_json(payload.clone()))
            .map_err(format_ureq_error)?;
        Ok(())
    }

    pub fn auth_me(&self, endpoint: &ServerEndpoint, token: &str) -> Result<AuthSession, String> {
        let url = endpoint.api_url("/auth/me");
        let auth = format!("Bearer {}", token.trim());
        let resp = self
            .call_with_proxy_fallback(&url, |agent| {
                agent.get(&url).set("Authorization", &auth).call()
            })
            .map_err(format_ureq_error)?;
        let mut session: AuthSession = resp
            .into_json()
            .map_err(|e| format!("Invalid /auth/me response: {e}"))?;
        if session.session_token.is_empty() {
            session.session_token = token.trim().to_string();
        }
        Ok(session)
    }

    pub fn auth_logout(&self, endpoint: &ServerEndpoint, token: &str) -> Result<(), String> {
        let url = endpoint.api_url("/auth/logout");
        let auth = format!("Bearer {}", token.trim());
        let _ = self.call_with_proxy_fallback(&url, |agent| {
            agent.post(&url).set("Authorization", &auth).call()
        });
        Ok(())
    }

    /// Step 1 of zero-server Ed25519 TOFU authentication: request a server challenge nonce.
    pub fn auth_pubkey_challenge(
        &self,
        endpoint: &ServerEndpoint,
        key: &str,
        pubkey_hex: &str,
    ) -> Result<PubkeyChallenge, String> {
        let url = endpoint.api_url("/auth/pubkey/challenge");
        let payload = serde_json::json!({
            "key": key.trim(),
            "pubkey": pubkey_hex.trim(),
        });
        let resp = self
            .call_with_proxy_fallback(&url, |agent| agent.post(&url).send_json(payload.clone()))
            .map_err(format_ureq_error)?;
        resp.into_json()
            .map_err(|e| format!("Invalid /auth/pubkey/challenge response: {e}"))
    }

    /// Step 2 of zero-server Ed25519 TOFU authentication: submit the Ed25519 signature.
    pub fn auth_pubkey_verify(
        &self,
        endpoint: &ServerEndpoint,
        key: &str,
        pubkey_hex: &str,
        nonce: &str,
        signature_hex: &str,
    ) -> Result<AuthSession, String> {
        let url = endpoint.api_url("/auth/pubkey/verify");
        let payload = serde_json::json!({
            "key": key.trim(),
            "pubkey": pubkey_hex.trim(),
            "nonce": nonce.trim(),
            "signature": signature_hex.trim(),
        });
        let resp = self
            .call_with_proxy_fallback(&url, |agent| agent.post(&url).send_json(payload.clone()))
            .map_err(format_ureq_error)?;
        resp.into_json()
            .map_err(|e| format!("Invalid /auth/pubkey/verify response: {e}"))
    }

    /// Two-step zero-server Ed25519 TOFU login (`challenge` -> `sign` -> `verify`).
    pub fn auth_pubkey_tofu_login(
        &self,
        endpoint: &ServerEndpoint,
        key: &str,
        identity: &LocalIdentity,
    ) -> Result<AuthSession, String> {
        let trimmed_key = key.trim();
        let pubkey_hex = identity.pubkey_hex();
        let challenge = self.auth_pubkey_challenge(endpoint, trimmed_key, &pubkey_hex)?;
        let nonce = challenge.nonce.trim();
        if nonce.is_empty() {
            return Err("Server returned empty Ed25519 challenge nonce".to_string());
        }
        let ckey = if challenge.ckey.trim().is_empty() {
            normalize_ckey(trimmed_key)
        } else {
            challenge.ckey.trim().to_string()
        };
        let sig_hex = identity.sign_tofu_challenge(&ckey, nonce);
        self.auth_pubkey_verify(endpoint, trimmed_key, &pubkey_hex, nonce, &sig_hex)
    }

    /// Exchange an offline Ed25519-signed Hub passport (`dmrp1...`) for a server session token.
    pub fn auth_passport_exchange(
        &self,
        endpoint: &ServerEndpoint,
        passport: &str,
    ) -> Result<AuthSession, String> {
        let url = endpoint.api_url("/auth/passport/exchange");
        let payload = serde_json::json!({
            "passport": passport.trim(),
        });
        let resp = self
            .call_with_proxy_fallback(&url, |agent| agent.post(&url).send_json(payload.clone()))
            .map_err(format_ureq_error)?;
        resp.into_json()
            .map_err(|e| format!("Invalid /auth/passport/exchange response: {e}"))
    }

    fn hub_post_json_failover(
        &self,
        origins: &[String],
        path: &str,
        bearer_passport: Option<&str>,
        body: &Value,
    ) -> Result<(String, Value), String> {
        if origins.is_empty() {
            return Err("No Hub API origins configured".to_string());
        }
        let mut last_err: Option<String> = None;
        for raw_origin in origins {
            let origin = raw_origin.trim().trim_end_matches('/');
            if origin.is_empty() {
                continue;
            }
            let url = format!("{origin}{path}");
            let auth = bearer_passport
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|tok| format!("Bearer {tok}"));
            match self.call_with_proxy_fallback(&url, |agent| {
                let mut req = agent.post(&url);
                if let Some(ref a) = auth {
                    req = req.set("Authorization", a);
                }
                req.send_json(body.clone())
            }) {
                Ok(resp) => match resp.into_json::<Value>() {
                    Ok(val) => return Ok((origin.to_string(), val)),
                    Err(e) => {
                        last_err = Some(format!("Invalid JSON from {url}: {e}"));
                    }
                },
                Err(ureq::Error::Transport(t)) => {
                    last_err = Some(format!("Network error ({origin}): {t}"));
                }
                Err(ureq::Error::Status(code, resp)) => {
                    let parsed_err = resp
                        .into_json::<Value>()
                        .ok()
                        .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string));
                    let formatted = match &parsed_err {
                        Some(reason) => format!("{reason} (HTTP {code})"),
                        None => format!("HTTP {code}"),
                    };
                    let should_failover = code >= 500
                        || matches!(code, 404 | 405 | 408 | 421)
                        || (code == 403 && parsed_err.is_none());
                    if should_failover {
                        last_err = Some(formatted);
                        continue;
                    }
                    return Err(formatted);
                }
            }
        }
        Err(last_err.unwrap_or_else(|| "All Hub origins failed".to_string()))
    }

    /// Start a global Hub BYOND One-Click verification session across mirror origins in order,
    /// returning the winning `hub_origin` to poll against.
    pub fn hub_byond_start(
        &self,
        origins: &[String],
        mode: &str,
        bearer_passport: Option<&str>,
    ) -> Result<HubByondStartResult, String> {
        let norm_mode = match mode.trim().to_ascii_lowercase().as_str() {
            "link" => "link",
            _ => "login",
        };
        let body = serde_json::json!({ "mode": norm_mode });
        let (hub_origin, v) = self.hub_post_json_failover(
            origins,
            "/api/v1/auth/byond/start",
            bearer_passport,
            &body,
        )?;
        let session_id = v
            .get("session_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Hub /api/v1/auth/byond/start missing session_id".to_string())?
            .to_string();
        let byond_url = v
            .get("byond_url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Hub /api/v1/auth/byond/start missing byond_url".to_string())?
            .to_string();
        let lower_url = byond_url.to_ascii_lowercase();
        if !(lower_url.starts_with("byond://")
            || lower_url.starts_with("http://")
            || lower_url.starts_with("https://"))
            || byond_url
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(format!("Hub returned invalid byond_url: '{byond_url}'"));
        }
        let resp_mode = v
            .get("mode")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(norm_mode)
            .to_string();
        let expires_in = v
            .get("expires_in")
            .and_then(Value::as_u64)
            .filter(|&s| s > 0)
            .unwrap_or(300);
        Ok(HubByondStartResult {
            hub_origin,
            session_id,
            mode: resp_mode,
            byond_url,
            expires_in,
        })
    }

    /// Poll a specific winning `hub_origin` for BYOND One-Click verification status.
    pub fn hub_byond_poll(
        &self,
        hub_origin: &str,
        session_id: &str,
    ) -> Result<HubByondPollResult, String> {
        let origin = hub_origin.trim().trim_end_matches('/');
        if origin.is_empty() {
            return Err("Missing Hub origin for BYOND poll".to_string());
        }
        let sid = session_id.trim();
        if sid.is_empty() {
            return Err("Missing BYOND session_id".to_string());
        }
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("session_id", sid)
            .finish();
        let url = format!("{origin}/api/v1/auth/byond/poll?{query}");
        let resp = match self.call_with_proxy_fallback(&url, |agent| {
            agent.get(&url).set("Cache-Control", "no-store").call()
        }) {
            Ok(r) => r,
            Err(ureq::Error::Status(code, r)) => {
                if let Ok(v) = r.into_json::<Value>() {
                    if let Some(status) = v.get("status").and_then(Value::as_str) {
                        if status.eq_ignore_ascii_case("expired") {
                            return Ok(HubByondPollResult::Expired);
                        }
                        if status.eq_ignore_ascii_case("error") {
                            let msg = v
                                .get("error")
                                .and_then(Value::as_str)
                                .unwrap_or("byond_verification_failed");
                            return Ok(HubByondPollResult::Error(msg.to_string()));
                        }
                    }
                    if let Some(reason) = v.get("error").and_then(Value::as_str) {
                        if code == 410
                            || reason.eq_ignore_ascii_case("expired")
                            || reason.eq_ignore_ascii_case("session_expired")
                            || reason.eq_ignore_ascii_case("session_not_found")
                        {
                            return Ok(HubByondPollResult::Expired);
                        }
                        return Err(format!("{reason} (HTTP {code})"));
                    }
                }
                if code == 410 {
                    return Ok(HubByondPollResult::Expired);
                }
                return Err(format!("HTTP {code}"));
            }
            Err(ureq::Error::Transport(t)) => return Err(format!("Network error: {t}")),
        };
        let v: Value = resp
            .into_json()
            .map_err(|e| format!("Invalid /api/v1/auth/byond/poll response: {e}"))?;
        let status = v
            .get("status")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_ascii_lowercase();
        match status.as_str() {
            "pending" => Ok(HubByondPollResult::Pending),
            "expired" => Ok(HubByondPollResult::Expired),
            "verified" | "ok" => Ok(HubByondPollResult::Verified(parse_hub_passport_result(&v)?)),
            "error" | "failed" => {
                let err = v
                    .get("error")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("byond_verification_failed")
                    .to_string();
                Ok(HubByondPollResult::Error(err))
            }
            other => Err(format!("Unexpected BYOND poll status: '{other}'")),
        }
    }

    /// Redeem an 8-character fallback BYOND verification code for a global Hub Passport.
    pub fn hub_byond_redeem(
        &self,
        origins: &[String],
        code: &str,
        mode: &str,
        bearer_passport: Option<&str>,
    ) -> Result<HubPassportResult, String> {
        let norm_mode = match mode.trim().to_ascii_lowercase().as_str() {
            "link" => "link",
            _ => "login",
        };
        let body = serde_json::json!({
            "code": code.trim(),
            "mode": norm_mode,
        });
        let (_, v) = self.hub_post_json_failover(
            origins,
            "/api/v1/auth/byond/redeem",
            bearer_passport,
            &body,
        )?;
        parse_hub_passport_result(&v)
    }

    /// Request a global Hub Resend email verification code (`"bind"` | `"register"` | `"reset"`).
    /// Returns the server-advised cooldown in seconds (default 60).
    pub fn hub_send_code(
        &self,
        origins: &[String],
        email: &str,
        purpose: &str,
    ) -> Result<u64, String> {
        let body = serde_json::json!({
            "email": email.trim(),
            "purpose": purpose.trim(),
        });
        let (_, v) =
            self.hub_post_json_failover(origins, "/api/v1/auth/send-code", None, &body)?;
        Ok(v.get("cooldown")
            .and_then(Value::as_u64)
            .filter(|&c| c > 0)
            .unwrap_or(60))
    }

    /// Bind an email (and optional password) DMRun account onto an existing BYOND-verified Hub Passport.
    pub fn hub_bind_dmrun(
        &self,
        origins: &[String],
        bearer_passport: &str,
        email: &str,
        code: &str,
        password: &str,
        key: Option<&str>,
    ) -> Result<HubPassportResult, String> {
        let mut body = serde_json::json!({
            "email": email.trim(),
            "code": code.trim(),
        });
        if !password.is_empty() {
            body["password"] = Value::String(password.to_string());
        }
        if let Some(k) = key.map(str::trim).filter(|s| !s.is_empty()) {
            body["key"] = Value::String(k.to_string());
        }
        let (_, v) = self.hub_post_json_failover(
            origins,
            "/api/v1/auth/byond/bind-dmrun",
            Some(bearer_passport),
            &body,
        )?;
        parse_hub_passport_result(&v)
    }

    /// Unified passwordless email OTP login + auto-register on DMRun Hub (`POST /api/v1/auth/email-otp`).
    pub fn hub_email_otp(
        &self,
        origins: &[String],
        email: &str,
        code: &str,
    ) -> Result<HubEmailOtpResult, String> {
        let body = serde_json::json!({
            "email": email.trim(),
            "code": code.trim(),
        });
        let (hub_origin, v) =
            self.hub_post_json_failover(origins, "/api/v1/auth/email-otp", None, &body)?;
        if v.get("needs_username")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            let setup_token = v
                .get("setup_token")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "Hub response missing setup_token".to_string())?
                .to_string();
            let resp_email = v
                .get("email")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(email.trim())
                .to_string();
            let has_password = v
                .get("has_password")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            return Ok(HubEmailOtpResult::NeedsUsername {
                setup_token,
                email: resp_email,
                has_password,
                hub_origin,
            });
        }
        Ok(HubEmailOtpResult::Authenticated(parse_hub_passport_result(
            &v,
        )?))
    }

    /// Complete a new DMRun email-OTP profile by setting game name and optional password (`POST /api/v1/auth/complete-profile`).
    pub fn hub_complete_profile(
        &self,
        origins: &[String],
        setup_token: &str,
        key: &str,
        password: Option<&str>,
    ) -> Result<HubPassportResult, String> {
        let mut body = serde_json::json!({
            "setup_token": setup_token.trim(),
            "key": key.trim(),
        });
        if let Some(pw) = password.filter(|s| !s.is_empty()) {
            body["password"] = Value::String(pw.to_string());
        }
        let (_, v) =
            self.hub_post_json_failover(origins, "/api/v1/auth/complete-profile", None, &body)?;
        parse_hub_passport_result(&v)
    }

    /// Set or change an optional password on an authenticated DMRun Hub account (`POST /api/v1/auth/set-password`).
    pub fn hub_set_password(
        &self,
        origins: &[String],
        bearer_passport: &str,
        password: &str,
    ) -> Result<HubPassportResult, String> {
        let body = serde_json::json!({
            "password": password,
        });
        let (_, v) = self.hub_post_json_failover(
            origins,
            "/api/v1/auth/set-password",
            Some(bearer_passport),
            &body,
        )?;
        parse_hub_passport_result(&v)
    }

    /// Sign in with email + password on the global DMRun Hub to obtain a `dmrp1` Passport.
    pub fn hub_email_login(
        &self,
        origins: &[String],
        email: &str,
        password: &str,
    ) -> Result<HubPassportResult, String> {
        let body = serde_json::json!({
            "email": email.trim(),
            "password": password,
        });
        let (_, v) = self.hub_post_json_failover(origins, "/api/v1/auth/login", None, &body)?;
        parse_hub_passport_result(&v)
    }

    /// Register a new global DMRun Hub account with email + verification code + key + password.
    pub fn hub_email_register(
        &self,
        origins: &[String],
        email: &str,
        code: &str,
        key: &str,
        password: &str,
    ) -> Result<HubPassportResult, String> {
        let body = serde_json::json!({
            "email": email.trim(),
            "code": code.trim(),
            "key": key.trim(),
            "password": password,
        });
        let (_, v) = self.hub_post_json_failover(origins, "/api/v1/auth/register", None, &body)?;
        parse_hub_passport_result(&v)
    }

    /// Fetch public DMRun Hub auth configuration (`GET /api/v1/auth/config`), including any
    /// generic Hub-configured external Community SSO / OAuth2 identity providers.
    pub fn hub_auth_config(&self, origins: &[String]) -> Result<HubAuthConfig, String> {
        let mut last_err = "No Hub API origins configured".to_string();
        for origin in origins {
            let trimmed = origin.trim().trim_end_matches('/');
            if trimmed.is_empty() {
                continue;
            }
            let url = format!("{trimmed}/api/v1/auth/config");
            match self.call_with_proxy_fallback(&url, |agent| agent.get(&url).call()) {
                Ok(resp) => {
                    let parsed: HubAuthConfig = resp
                        .into_json()
                        .map_err(|e| format!("Invalid /api/v1/auth/config response: {e}"))?;
                    return Ok(parsed);
                }
                Err(ureq::Error::Status(code, resp)) => {
                    last_err = format_ureq_error(ureq::Error::Status(code, resp));
                    if code == 404 || code >= 500 {
                        continue;
                    }
                    return Err(last_err);
                }
                Err(err) => {
                    last_err = format_ureq_error(err);
                }
            }
        }
        Err(last_err)
    }

    /// Start an External Community SSO -> DMRun Hub Passport sign-in or account-link flow.
    pub fn hub_external_start(
        &self,
        origins: &[String],
        provider_id: &str,
        mode: &str,
        bearer_passport: Option<&str>,
        desktop_port: u16,
        desktop_state: &str,
    ) -> Result<HubExternalStartResult, String> {
        let pid = provider_id.trim().to_ascii_lowercase();
        if pid.is_empty() {
            return Err("Missing external provider ID".to_string());
        }
        let norm_mode = if mode.trim().eq_ignore_ascii_case("link") {
            "link"
        } else {
            "login"
        };
        let path = format!("/api/v1/auth/external/{pid}/start");
        let body = serde_json::json!({
            "mode": norm_mode,
            "return_mode": "desktop_callback",
            "desktop_port": desktop_port,
            "desktop_state": desktop_state,
        });
        let (hub_origin, v) =
            self.hub_post_json_failover(origins, &path, bearer_passport, &body)?;
        let session_id = v
            .get("session_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Hub external start missing session_id".to_string())?
            .to_string();
        let authorize_url = v
            .get("authorize_url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
            .ok_or_else(|| "Hub external start missing valid authorize_url".to_string())?
            .to_string();
        let expires_in = v
            .get("expires_in")
            .and_then(Value::as_u64)
            .filter(|&n| n > 0)
            .unwrap_or(600);
        Ok(HubExternalStartResult {
            hub_origin,
            session_id,
            provider_id: pid,
            mode: norm_mode.to_string(),
            authorize_url,
            expires_in,
        })
    }

    /// Poll a pending Hub External SSO session (`GET /api/v1/auth/external/poll?session_id=...`).
    pub fn hub_external_poll(
        &self,
        hub_origin: &str,
        session_id: &str,
    ) -> Result<HubExternalPollResult, String> {
        let base = hub_origin.trim().trim_end_matches('/');
        if base.is_empty() || session_id.trim().is_empty() {
            return Err("Invalid external SSO poll arguments".to_string());
        }
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        ser.append_pair("session_id", session_id.trim());
        let url = format!("{base}/api/v1/auth/external/poll?{}", ser.finish());
        let resp = self
            .call_with_proxy_fallback(&url, |agent| agent.get(&url).call())
            .map_err(format_ureq_error)?;
        let v: Value = resp
            .into_json()
            .map_err(|e| format!("Invalid /api/v1/auth/external/poll response: {e}"))?;
        let status = v
            .get("status")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_ascii_lowercase();
        match status.as_str() {
            "pending" => Ok(HubExternalPollResult::Pending),
            "expired" => Ok(HubExternalPollResult::Expired),
            "verified" | "ok" => Ok(HubExternalPollResult::Verified(parse_hub_passport_result(&v)?)),
            "error" | "failed" => {
                let err = v
                    .get("error")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("external_auth_failed")
                    .to_string();
                Ok(HubExternalPollResult::Error(err))
            }
            other => Err(format!("Unexpected external SSO poll status: '{other}'")),
        }
    }

    /// Reset password on a global DMRun Hub account using an email verification code.
    pub fn hub_reset_password(
        &self,
        origins: &[String],
        email: &str,
        code: &str,
        password: &str,
    ) -> Result<(), String> {
        let body = serde_json::json!({
            "email": email.trim(),
            "code": code.trim(),
            "new_password": password,
        });
        let _ = self.hub_post_json_failover(origins, "/api/v1/auth/reset-password", None, &body)?;
        Ok(())
    }

    pub fn fetch_meta_batch(
        &self,
        endpoint: &ServerEndpoint,
        paths: &[String],
    ) -> Result<Vec<Option<IconMeta>>, String> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let query = encode_batch_query(paths);
        let url = format!("{}?{query}", endpoint.api_url("/meta-batch"));
        let resp = self
            .call_with_proxy_fallback(&url, |agent| {
                Self::apply_endpoint_auth(
                    agent.get(&url).set("Accept-Encoding", "br, gzip"),
                    endpoint,
                )
                .call()
            })
            .map_err(|e| format!("GET /meta-batch failed: {e}"))?;
        let bytes = read_response_bytes(resp, MAX_BATCH_PAYLOAD as u64, "/meta-batch")?;
        let raw: Value = serde_json::from_slice(&bytes)
            .map_err(|e| format!("Invalid /meta-batch JSON: {e}"))?;
        if let Some(arr) = raw.as_array() {
            Ok(arr
                .iter()
                .map(|v| {
                    if v.is_null() {
                        None
                    } else {
                        serde_json::from_value::<IconMeta>(v.clone()).ok()
                    }
                })
                .collect())
        } else if let Some(obj) = raw.as_object() {
            Ok(paths
                .iter()
                .map(|p| {
                    obj.get(p)
                        .filter(|v| !v.is_null())
                        .and_then(|v| serde_json::from_value::<IconMeta>(v.clone()).ok())
                })
                .collect())
        } else {
            Err("Unexpected /meta-batch response format".to_string())
        }
    }

    /// Fetch `/rsc-batch?path=...` using DMRun's `application/vnd.dmrun.atlas-batch`
    /// binary wire framing (`[len_le: u32][png_bytes...]` per requested path).
    pub fn fetch_rsc_batch(
        &self,
        endpoint: &ServerEndpoint,
        paths: &[String],
    ) -> Result<Vec<Option<Vec<u8>>>, AssetHttpError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let query = encode_batch_query(paths);
        let url = format!("{}?{query}", endpoint.api_url("/rsc-batch"));
        let resp = self
            .call_with_proxy_fallback(&url, |agent| {
                Self::apply_endpoint_auth(
                    agent
                        .get(&url)
                        .set("Accept", "application/vnd.dmrun.atlas-batch, image/webp")
                        .set("Accept-Encoding", "br, gzip"),
                    endpoint,
                )
                .call()
            })
            .map_err(|e| classify_asset_http_error(e, &url, true))?;
        let bytes = read_response_bytes(
            resp,
            (MAX_BATCH_PAYLOAD + paths.len() * 4 + 64) as u64,
            "/rsc-batch",
        )
        .map_err(|message| AssetHttpError::Transient {
            status: Some(200),
            retry_after_secs: None,
            message,
        })?;
        parse_atlas_batch(&bytes, paths.len()).map_err(|message| AssetHttpError::Transient {
            status: Some(200),
            retry_after_secs: None,
            message,
        })
    }

    pub fn fetch_rsc_typed(
        &self,
        endpoint: &ServerEndpoint,
        rel_path: &str,
    ) -> Result<Vec<u8>, AssetHttpError> {
        let encoded = encode_path_segments(rel_path);
        let url = endpoint.api_url(&format!("/rsc/{encoded}"));
        self.fetch_bytes_with_accept_typed(
            endpoint,
            &url,
            Some("image/webp, image/png, */*;q=0.8"),
        )
    }

    pub fn fetch_rsc(&self, endpoint: &ServerEndpoint, rel_path: &str) -> Result<Vec<u8>, String> {
        self.fetch_rsc_typed(endpoint, rel_path)
            .map_err(|e| e.to_string())
    }

    /// Fetch `GET /rsc-manifest` with optional `If-None-Match` ETag revalidation so clients
    /// can validate persistent `/rsc/` disk caches against server-side resource updates.
    pub fn fetch_rsc_manifest(
        &self,
        endpoint: &ServerEndpoint,
        if_none_match: Option<&str>,
    ) -> Result<RscManifestFetch, String> {
        let url = endpoint.api_url("/rsc-manifest");
        let etag_hdr = if_none_match.map(str::trim).filter(|s| !s.is_empty());
        match self.call_with_proxy_fallback(&url, |agent| {
            let mut req = Self::apply_endpoint_auth(
                agent
                    .get(&url)
                    .set("Accept", "application/vnd.dmrun.rsc-manifest")
                    .set("Accept-Encoding", "br, gzip"),
                endpoint,
            );
            if let Some(etag) = etag_hdr {
                req = req.set("If-None-Match", etag);
            }
            req.call()
        }) {
            Ok(resp) => {
                if resp.status() == 304 {
                    return Ok(RscManifestFetch::NotModified);
                }
                let etag = resp.header("etag").map(ToString::to_string);
                let bytes = read_response_bytes(resp, MAX_RSC_MANIFEST_BYTES, "/rsc-manifest")?;
                Ok(RscManifestFetch::Updated { bytes, etag })
            }
            Err(ureq::Error::Status(404 | 405, _)) => Ok(RscManifestFetch::Unsupported),
            Err(e) => Err(format!("GET /rsc-manifest failed: {e}")),
        }
    }

    /// Fetch a `/rsc/<sound>` audio file advertising compact Ogg Vorbis (fully
    /// supported by `symphonia` 0.5) without requesting Opus.
    pub fn fetch_audio(&self, endpoint: &ServerEndpoint, rel_path: &str) -> Result<Vec<u8>, String> {
        let encoded = encode_path_segments(rel_path);
        let url = endpoint.api_url(&format!("/rsc/{encoded}"));
        self.fetch_bytes_with_accept_typed(
            endpoint,
            &url,
            Some("audio/ogg;codecs=vorbis, audio/mpeg;q=0.9, audio/*;q=0.8"),
        )
        .map_err(|e| e.to_string())
    }

    pub fn fetch_cache_typed(
        &self,
        endpoint: &ServerEndpoint,
        rel_path: &str,
    ) -> Result<Vec<u8>, AssetHttpError> {
        let encoded = encode_path_segments(rel_path);
        let url = endpoint.api_url(&format!("/cache/{encoded}"));
        self.fetch_bytes_with_accept_typed(
            endpoint,
            &url,
            Some("image/webp, image/png, */*;q=0.8"),
        )
    }

    pub fn fetch_cache(
        &self,
        endpoint: &ServerEndpoint,
        rel_path: &str,
    ) -> Result<Vec<u8>, String> {
        self.fetch_cache_typed(endpoint, rel_path)
            .map_err(|e| e.to_string())
    }

    fn fetch_bytes_with_accept_typed(
        &self,
        endpoint: &ServerEndpoint,
        url: &str,
        accept: Option<&str>,
    ) -> Result<Vec<u8>, AssetHttpError> {
        let resp = self
            .call_with_proxy_fallback(url, |agent| {
                let mut req = Self::apply_endpoint_auth(
                    agent.get(url).set("Accept-Encoding", "br, gzip"),
                    endpoint,
                );
                if let Some(a) = accept {
                    req = req.set("Accept", a);
                }
                req.call()
            })
            .map_err(|e| classify_asset_http_error(e, url, false))?;
        read_response_bytes(resp, MAX_SINGLE_ASSET as u64, url).map_err(|message| {
            AssetHttpError::Transient {
                status: Some(200),
                retry_after_secs: None,
                message,
            }
        })
    }
}

/// Parse `application/vnd.dmrun.atlas-batch`: sequence of `members` little-endian `u32`
/// lengths followed by that many bytes (`0` indicates missing/skipped slot).
pub fn parse_atlas_batch(bytes: &[u8], members: usize) -> Result<Vec<Option<Vec<u8>>>, String> {
    let mut out = Vec::with_capacity(members);
    let mut offset = 0usize;
    for _ in 0..members {
        if offset + 4 > bytes.len() {
            return Err("truncated atlas batch length header".to_string());
        }
        let len = u32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]) as usize;
        offset += 4;
        if len > MAX_BATCH_PAYLOAD {
            return Err(format!("oversized atlas batch member: {len}"));
        }
        if len == 0 {
            out.push(None);
            continue;
        }
        if offset + len > bytes.len() {
            return Err("truncated atlas batch member payload".to_string());
        }
        out.push(Some(bytes[offset..offset + len].to_vec()));
        offset += len;
    }
    if offset != bytes.len() {
        return Err(format!(
            "trailing atlas batch bytes: {} unread",
            bytes.len() - offset
        ));
    }
    Ok(out)
}

/// Encode a single path value for `/rsc-batch?path=...` matching `server/src/net.rs`
/// (`path_decode` with `plus_is_space = false`) and `client/src/sprites.ts::encodeAtlasPath`:
/// preserves `/` segment separators and percent-encodes spaces as `%20` (NEVER `+`).
pub(crate) fn encode_batch_path_value(path: &str) -> String {
    path.split('/')
        .map(|seg| {
            url::form_urlencoded::byte_serialize(seg.as_bytes())
                .collect::<String>()
                .replace('+', "%20")
        })
        .collect::<Vec<_>>()
        .join("/")
}

pub(crate) fn encode_batch_query(paths: &[String]) -> String {
    let mut out = String::new();
    for (idx, path) in paths.iter().enumerate() {
        if idx > 0 {
            out.push('&');
        }
        out.push_str("path=");
        out.push_str(&encode_batch_path_value(path));
    }
    out
}

fn encode_path_segments(path: &str) -> String {
    path.trim_start_matches('/')
        .split('/')
        .map(|seg| {
            url::form_urlencoded::byte_serialize(seg.as_bytes())
                .collect::<String>()
                .replace('+', "%20")
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn parse_hub_passport_result(v: &Value) -> Result<HubPassportResult, String> {
    let passport = v
        .get("passport")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Hub response missing passport token".to_string())?
        .to_string();

    let claims = v.get("claims");
    let user = v.get("user");
    let decoded = decode_hub_passport_summary(&passport);

    let str_field = |name: &str| -> Option<String> {
        claims
            .and_then(|c| c.get(name))
            .or_else(|| user.and_then(|u| u.get(name)))
            .or_else(|| v.get(name))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let bool_field = |name: &str| -> Option<bool> {
        claims
            .and_then(|c| c.get(name))
            .or_else(|| user.and_then(|u| u.get(name)))
            .or_else(|| v.get(name))
            .and_then(Value::as_bool)
    };

    let key = str_field("key")
        .or_else(|| str_field("display_key"))
        .or_else(|| decoded.as_ref().map(|d| d.key.clone()))
        .unwrap_or_default();
    let ckey = str_field("ckey")
        .or_else(|| decoded.as_ref().map(|d| d.ckey.clone()))
        .unwrap_or_else(|| normalize_ckey(&key));
    let email = str_field("email").or_else(|| decoded.as_ref().and_then(|d| d.email.clone()));
    let byond_ckey =
        str_field("byond_ckey").or_else(|| decoded.as_ref().and_then(|d| d.byond_ckey.clone()));
    let byond_verified = bool_field("byond_verified")
        .or_else(|| decoded.as_ref().map(|d| d.byond_verified))
        .unwrap_or(false);
    let has_dmrun_account = bool_field("has_dmrun_account")
        .or_else(|| decoded.as_ref().map(|d| d.has_dmrun_account))
        .unwrap_or_else(|| email.is_some());

    Ok(HubPassportResult {
        passport,
        key,
        ckey,
        byond_ckey,
        byond_verified,
        has_dmrun_account,
        email,
    })
}

fn format_ureq_error(err: ureq::Error) -> String {
    match err {
        ureq::Error::Status(code, resp) => {
            if let Ok(v) = resp.into_json::<Value>() {
                if let Some(reason) = v.get("error").and_then(Value::as_str) {
                    return format!("{reason} (HTTP {code})");
                }
            }
            format!("HTTP {code}")
        }
        ureq::Error::Transport(t) => format!("Network error: {t}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn encode_b64url_nopad(bytes: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::with_capacity((bytes.len() * 4).div_ceil(3));
        for chunk in bytes.chunks(3) {
            let b0 = chunk[0];
            let b1 = *chunk.get(1).unwrap_or(&0);
            let b2 = *chunk.get(2).unwrap_or(&0);
            out.push(TABLE[(b0 >> 2) as usize] as char);
            out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
            if chunk.len() > 1 {
                out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
            }
            if chunk.len() > 2 {
                out.push(TABLE[(b2 & 0x3f) as usize] as char);
            }
        }
        out
    }

    fn make_test_passport(claims: &Value) -> String {
        let payload = serde_json::to_vec(claims).expect("serialize claims");
        format!("dmrp1.{}.test_sig_payload_ok", encode_b64url_nopad(&payload))
    }

    fn now_secs() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(1_700_000_000)
    }

    #[test]
    fn derive_hub_api_origins_canonicalizes_deduplicates_and_appends_canonical_fallback() {
        let mirrors = vec![
            "https://mirror.example.org:8443/api/v1/servers".to_string(),
            "https://MIRROR.EXAMPLE.ORG:8443/servers.json".to_string(),
            "http://127.0.0.1:8787/api/v1/servers".to_string(),
            "https://hub.dmrun.org/api/v1/servers".to_string(),
            "https://dl.dmrun.org/".to_string(),
            "ftp://ignored.example/servers".to_string(),
            "https://user:pass@blocked.example/api/v1/servers".to_string(),
            "".to_string(),
        ];
        assert_eq!(
            derive_hub_api_origins(&mirrors),
            vec![
                "https://mirror.example.org:8443".to_string(),
                "http://127.0.0.1:8787".to_string(),
                "https://dmrun.org".to_string(),
            ]
        );

        // Empty or custom-only mirror list always appends `https://dmrun.org` as final fallback.
        assert_eq!(
            derive_hub_api_origins(&[]),
            vec!["https://dmrun.org".to_string()]
        );
        assert_eq!(
            derive_hub_api_origins(&["https://community.example:443/api/v1/servers".to_string()]),
            vec![
                "https://community.example".to_string(),
                "https://dmrun.org".to_string(),
            ]
        );
    }

    #[test]
    fn decode_hub_passport_summary_parses_valid_and_rejects_expired_or_malformed() {
        let now = now_secs();

        // Valid BYOND-only passport (not yet bound to DMRun email account).
        let byond_only = make_test_passport(&serde_json::json!({
            "iss": "https://dmrun.org",
            "sub": "usr-byond-1",
            "key": "SpacemanJoe",
            "ckey": "spacemanjoe",
            "email": null,
            "email_verified": false,
            "byond_ckey": "spacemanjoe",
            "byond_display_key": "SpacemanJoe",
            "byond_verified": true,
            "has_dmrun_account": false,
            "iat": now - 10,
            "exp": now + 3600
        }));
        let summary = decode_hub_passport_summary(&byond_only).expect("valid BYOND passport");
        assert_eq!(summary.sub, "usr-byond-1");
        assert_eq!(summary.key, "SpacemanJoe");
        assert_eq!(summary.ckey, "spacemanjoe");
        assert_eq!(summary.email, None);
        assert!(!summary.email_verified);
        assert_eq!(summary.byond_ckey.as_deref(), Some("spacemanjoe"));
        assert_eq!(summary.byond_display_key.as_deref(), Some("SpacemanJoe"));
        assert!(summary.byond_verified);
        assert!(!summary.has_dmrun_account);
        assert_eq!(summary.exp, now + 3600);

        // Legacy email-only passport omitting `has_dmrun_account` infers true from `email`.
        let legacy_email = make_test_passport(&serde_json::json!({
            "iss": "https://dmrun.org",
            "sub": "usr-email-1",
            "key": "Alice",
            "ckey": "alice",
            "email": "alice@example.com",
            "email_verified": true,
            "iat": now - 10,
            "exp": now + 7200
        }));
        let summary2 = decode_hub_passport_summary(&legacy_email).expect("valid email passport");
        assert_eq!(summary2.email.as_deref(), Some("alice@example.com"));
        assert!(summary2.email_verified);
        assert!(!summary2.byond_verified);
        assert!(summary2.has_dmrun_account);

        // Expired passport returns None.
        let expired = make_test_passport(&serde_json::json!({
            "sub": "usr-exp",
            "key": "Expired",
            "ckey": "expired",
            "exp": now - 5
        }));
        assert!(decode_hub_passport_summary(&expired).is_none());

        // Malformed tokens return None.
        assert!(decode_hub_passport_summary("").is_none());
        assert!(decode_hub_passport_summary("jwt.abc.def").is_none());
        assert!(decode_hub_passport_summary("dmrp1.only_two").is_none());
        assert!(decode_hub_passport_summary("dmrp1.a.b.c").is_none());
        assert!(decode_hub_passport_summary("dmrp1.!!!.sig").is_none());
        assert!(decode_hub_passport_summary("dmrp1.e30.sig").is_none()); // `{}` missing fields
    }

    fn spawn_mock_hub_server(
        handler: impl Fn(String, String, HashMap<String, String>, String) -> (u16, Value)
            + Send
            + Sync
            + 'static,
        max_requests: usize,
    ) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let origin = format!("http://127.0.0.1:{}", addr.port());
        let handler = Arc::new(handler);
        let handle = std::thread::spawn(move || {
            for _ in 0..max_requests {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
                let mut req_line = String::new();
                if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
                    continue;
                }
                let mut parts = req_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let target = parts.next().unwrap_or("").to_string();
                let mut headers = HashMap::new();
                let mut content_len = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        break;
                    }
                    if let Some((k, v)) = trimmed.split_once(':') {
                        let key = k.trim().to_ascii_lowercase();
                        let val = v.trim().to_string();
                        if key == "content-length" {
                            content_len = val.parse().unwrap_or(0);
                        }
                        headers.insert(key, val);
                    }
                }
                let mut body_bytes = vec![0u8; content_len];
                if content_len > 0 {
                    let _ = reader.read_exact(&mut body_bytes);
                }
                let body = String::from_utf8_lossy(&body_bytes).into_owned();
                let (status, json_body) = handler(method, target, headers, body);
                let payload = serde_json::to_string(&json_body).expect("encode json");
                let reason = match status {
                    200 => "OK",
                    201 => "Created",
                    400 => "Bad Request",
                    401 => "Unauthorized",
                    410 => "Gone",
                    503 => "Service Unavailable",
                    _ => "Status",
                };
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });
        (origin, handle)
    }

    #[test]
    fn hub_byond_start_poll_and_bind_dmrun_loopback_flow() {
        let now = now_secs();
        let initial_passport = make_test_passport(&serde_json::json!({
            "iss": "https://dmrun.org",
            "sub": "usr-42",
            "key": "CaptTest",
            "ckey": "capttest",
            "email": null,
            "email_verified": false,
            "byond_ckey": "capttest",
            "byond_display_key": "CaptTest",
            "byond_verified": true,
            "has_dmrun_account": false,
            "iat": now - 5,
            "exp": now + 3600
        }));
        let bound_passport = make_test_passport(&serde_json::json!({
            "iss": "https://dmrun.org",
            "sub": "usr-42",
            "key": "CaptTest",
            "ckey": "capttest",
            "email": "capt@example.com",
            "email_verified": true,
            "byond_ckey": "capttest",
            "byond_display_key": "CaptTest",
            "byond_verified": true,
            "has_dmrun_account": true,
            "iat": now,
            "exp": now + 3600
        }));

        // First mirror returns 503 to verify failover.
        let (bad_origin, bad_handle) = spawn_mock_hub_server(
            |_m, _t, _h, _b| (503, serde_json::json!({ "error": "mirror_overloaded" })),
            1,
        );

        let poll_count = Arc::new(AtomicUsize::new(0));
        let poll_count_srv = Arc::clone(&poll_count);
        let init_p_srv = initial_passport.clone();
        let bound_p_srv = bound_passport.clone();

        let (good_origin, good_handle) = spawn_mock_hub_server(
            move |method, target, headers, body| match (method.as_str(), target.as_str()) {
                ("POST", "/api/v1/auth/byond/start") => {
                    let req: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                    assert_eq!(req["mode"], "login");
                    (
                        200,
                        serde_json::json!({
                            "ok": true,
                            "session_id": "sess-999",
                            "mode": "login",
                            "byond_url": "byond://verify.dmrun.org:12345",
                            "expires_in": 300
                        }),
                    )
                }
                ("GET", "/api/v1/auth/byond/poll?session_id=sess-999") => {
                    let n = poll_count_srv.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        (200, serde_json::json!({ "status": "pending" }))
                    } else {
                        (
                            200,
                            serde_json::json!({
                                "status": "verified",
                                "passport": init_p_srv,
                                "claims": {
                                    "sub": "usr-42",
                                    "key": "CaptTest",
                                    "ckey": "capttest",
                                    "email": null,
                                    "byond_ckey": "capttest",
                                    "byond_verified": true,
                                    "has_dmrun_account": false
                                }
                            }),
                        )
                    }
                }
                ("POST", "/api/v1/auth/send-code") => {
                    let req: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                    assert_eq!(req["email"], "capt@example.com");
                    assert_eq!(req["purpose"], "bind");
                    (
                        200,
                        serde_json::json!({ "ok": true, "expires_in": 900, "cooldown": 45 }),
                    )
                }
                ("POST", "/api/v1/auth/byond/bind-dmrun") => {
                    let expected_auth = format!("Bearer {init_p_srv}");
                    assert_eq!(
                        headers.get("authorization").map(String::as_str),
                        Some(expected_auth.as_str())
                    );
                    let req: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                    assert_eq!(req["email"], "capt@example.com");
                    assert_eq!(req["code"], "123456");
                    assert_eq!(req["password"], "supersecretpass");
                    assert_eq!(req["key"], "CaptTest");
                    (
                        200,
                        serde_json::json!({
                            "ok": true,
                            "passport": bound_p_srv,
                            "claims": {
                                "sub": "usr-42",
                                "key": "CaptTest",
                                "ckey": "capttest",
                                "email": "capt@example.com",
                                "byond_ckey": "capttest",
                                "byond_verified": true,
                                "has_dmrun_account": true
                            }
                        }),
                    )
                }
                ("GET", "/api/v1/auth/byond/poll?session_id=sess-expired") => {
                    (200, serde_json::json!({ "status": "expired" }))
                }
                _ => (400, serde_json::json!({ "error": "unexpected_route" })),
            },
            6,
        );

        let http = HttpClient::new();
        let origins = vec![bad_origin, good_origin.clone()];

        // 1. Start fails over from bad_origin (503) to good_origin (200) and remembers winning origin.
        let started = http
            .hub_byond_start(&origins, "login", None)
            .expect("byond start failover succeeds");
        assert_eq!(started.hub_origin, good_origin);
        assert_eq!(started.session_id, "sess-999");
        assert_eq!(started.mode, "login");
        assert_eq!(started.byond_url, "byond://verify.dmrun.org:12345");
        assert_eq!(started.expires_in, 300);

        // 2. First poll -> Pending; second poll -> Verified(HubPassportResult).
        let p1 = http
            .hub_byond_poll(&started.hub_origin, &started.session_id)
            .expect("first poll");
        assert_eq!(p1, HubByondPollResult::Pending);

        let p2 = http
            .hub_byond_poll(&started.hub_origin, &started.session_id)
            .expect("second poll");
        let verified = match p2 {
            HubByondPollResult::Verified(v) => v,
            other => panic!("expected Verified, got {other:?}"),
        };
        assert_eq!(verified.passport, initial_passport);
        assert_eq!(verified.key, "CaptTest");
        assert_eq!(verified.ckey, "capttest");
        assert_eq!(verified.byond_ckey.as_deref(), Some("capttest"));
        assert!(verified.byond_verified);
        assert!(!verified.has_dmrun_account);
        assert_eq!(verified.email, None);

        // 3. Send verification code for bind purpose.
        let cooldown = http
            .hub_send_code(&[good_origin.clone()], "capt@example.com", "bind")
            .expect("send code succeeds");
        assert_eq!(cooldown, 45);

        // 4. Bind DMRun account using BYOND passport bearer token.
        let bound = http
            .hub_bind_dmrun(
                &[good_origin.clone()],
                &verified.passport,
                "capt@example.com",
                "123456",
                "supersecretpass",
                Some("CaptTest"),
            )
            .expect("bind dmrun succeeds");
        assert_eq!(bound.passport, bound_passport);
        assert!(bound.byond_verified);
        assert!(bound.has_dmrun_account);
        assert_eq!(bound.email.as_deref(), Some("capt@example.com"));

        // 5. Expired poll returns HubByondPollResult::Expired.
        let p_exp = http
            .hub_byond_poll(&good_origin, "sess-expired")
            .expect("expired poll");
        assert_eq!(p_exp, HubByondPollResult::Expired);

        bad_handle.join().expect("bad mock server thread");
        good_handle.join().expect("good mock server thread");
    }

    #[test]
    fn hub_byond_redeem_email_login_register_and_401_no_failover() {
        let now = now_secs();
        let p_redeem = make_test_passport(&serde_json::json!({
            "sub": "usr-r1",
            "key": "RedeemUser",
            "ckey": "redeemuser",
            "email": null,
            "byond_ckey": "redeemuser",
            "byond_verified": true,
            "has_dmrun_account": false,
            "exp": now + 3600
        }));
        let p_email = make_test_passport(&serde_json::json!({
            "sub": "usr-e1",
            "key": "EmailUser",
            "ckey": "emailuser",
            "email": "user@example.com",
            "email_verified": true,
            "byond_verified": false,
            "has_dmrun_account": true,
            "exp": now + 3600
        }));

        let p_r = p_redeem.clone();
        let p_e = p_email.clone();
        let (origin, srv_handle) = spawn_mock_hub_server(
            move |method, target, _headers, body| match (method.as_str(), target.as_str()) {
                ("POST", "/api/v1/auth/byond/redeem") => {
                    let req: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                    assert_eq!(req["code"], "ABCD1234");
                    assert_eq!(req["mode"], "login");
                    (
                        200,
                        serde_json::json!({
                            "ok": true,
                            "passport": p_r
                        }),
                    )
                }
                ("POST", "/api/v1/auth/login") => {
                    let req: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                    if req["password"] == "wrong" {
                        (401, serde_json::json!({ "error": "invalid_credentials" }))
                    } else {
                        (
                            200,
                            serde_json::json!({
                                "ok": true,
                                "passport": p_e,
                                "user": {
                                    "key": "EmailUser",
                                    "ckey": "emailuser",
                                    "email": "user@example.com"
                                }
                            }),
                        )
                    }
                }
                ("POST", "/api/v1/auth/register") => {
                    let req: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                    assert_eq!(req["email"], "user@example.com");
                    assert_eq!(req["code"], "654321");
                    assert_eq!(req["key"], "EmailUser");
                    assert_eq!(req["password"], "goodpassword");
                    (
                        201,
                        serde_json::json!({
                            "ok": true,
                            "passport": p_e
                        }),
                    )
                }
                _ => (400, serde_json::json!({ "error": "unexpected" })),
            },
            4,
        );

        let http = HttpClient::new();
        let origins = vec![origin];

        let redeemed = http
            .hub_byond_redeem(&origins, "ABCD1234", "login", None)
            .expect("redeem succeeds");
        assert_eq!(redeemed.passport, p_redeem);
        assert_eq!(redeemed.key, "RedeemUser");
        assert!(redeemed.byond_verified);
        assert!(!redeemed.has_dmrun_account);

        let bad_login = http.hub_email_login(&origins, "user@example.com", "wrong");
        assert!(bad_login.unwrap_err().contains("invalid_credentials"));

        let ok_login = http
            .hub_email_login(&origins, "user@example.com", "goodpassword")
            .expect("login succeeds");
        assert_eq!(ok_login.passport, p_email);
        assert_eq!(ok_login.email.as_deref(), Some("user@example.com"));
        assert!(ok_login.has_dmrun_account);

        let reg = http
            .hub_email_register(
                &origins,
                "user@example.com",
                "654321",
                "EmailUser",
                "goodpassword",
            )
            .expect("register succeeds");
        assert_eq!(reg.passport, p_email);
        assert_eq!(reg.ckey, "emailuser");

        srv_handle.join().expect("mock server thread");
    }

    #[test]
    fn http_client_negotiates_brotli_and_webp_for_assets_and_meta() {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let payload = b"{\"ok\":true,\"font\":\"fusion_pixel_12px_zh_hans.ttf\"}";
        let mut br_body = Vec::new();
        {
            let mut enc = brotli::CompressorWriter::new(&mut br_body, 4096, 5, 20);
            enc.write_all(payload).unwrap();
        }
        let br_body_clone = br_body.clone();
        let srv = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut req_buf = [0u8; 2048];
            let n = sock.read(&mut req_buf).unwrap();
            let req_str = String::from_utf8_lossy(&req_buf[..n]).to_ascii_lowercase();
            assert!(req_str.contains("accept-encoding: br, gzip"), "req={req_str}");
            assert!(req_str.contains("image/webp"), "req={req_str}");
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: font/ttf\r\nContent-Encoding: br\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                br_body_clone.len()
            );
            sock.write_all(header.as_bytes()).unwrap();
            sock.write_all(&br_body_clone).unwrap();
        });

        let ep = ServerEndpoint {
            http_base: format!("http://{addr}/"),
            ws_base: format!("ws://{addr}/"),
            ws_port_override: None,
            display_host: addr.to_string(),
            secure: false,
        };
        let client = HttpClient::new();
        let got = client.fetch_rsc(&ep, "fonts/test.ttf").expect("brotli fetch succeeds");
        assert_eq!(got, payload);
        srv.join().unwrap();

        // Also verify fetch_audio advertises Vorbis (never Opus, since symphonia 0.5 has no Opus decoder).
        let listener2 = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr2 = listener2.local_addr().unwrap();
        let srv2 = std::thread::spawn(move || {
            let (mut sock, _) = listener2.accept().unwrap();
            let mut req_buf = [0u8; 2048];
            let n = sock.read(&mut req_buf).unwrap();
            let req_str = String::from_utf8_lossy(&req_buf[..n]).to_ascii_lowercase();
            assert!(req_str.contains("audio/ogg;codecs=vorbis"), "req={req_str}");
            assert!(!req_str.contains("codecs=opus"), "native client must not request opus: {req_str}");
            sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: audio/ogg\r\nContent-Length: 4\r\nConnection: close\r\n\r\nOggS").unwrap();
        });
        let ep2 = ServerEndpoint {
            http_base: format!("http://{addr2}/"),
            ws_base: format!("ws://{addr2}/"),
            ws_port_override: None,
            display_host: addr2.to_string(),
            secure: false,
        };
        let audio_bytes = client.fetch_audio(&ep2, "sound/music/title3.ogg").expect("audio fetch");
        assert_eq!(audio_bytes, b"OggS");
        srv2.join().unwrap();
    }

    #[test]
    fn hub_auth_config_and_external_sso_start_poll_loopback_flow() {
        let now = now_secs();
        let issued = make_test_passport(&serde_json::json!({
            "iss": "https://dmrun.org",
            "sub": "usr-ext-7",
            "key": "ExtPilot",
            "ckey": "extpilot",
            "byond_ckey": "extpilot",
            "byond_display_key": "ExtPilot",
            "byond_verified": true,
            "has_dmrun_account": false,
            "iat": now - 5,
            "exp": now + 3600
        }));
        let issued_srv = issued.clone();
        let (origin, handle) = spawn_mock_hub_server(
            move |method, target, _headers, body| match (method.as_str(), target.as_str()) {
                ("GET", "/api/v1/auth/config") => (
                    200,
                    serde_json::json!({
                        "issuer": "https://dmrun.org",
                        "byond_one_click_enabled": true,
                        "mail_enabled": true,
                        "external_providers": [{
                            "id": "community-portal",
                            "label": "社区通行证",
                            "label_en": "Community Portal",
                            "protocol": "signed_handoff"
                        }]
                    }),
                ),
                ("POST", "/api/v1/auth/external/community-portal/start") => {
                    let req: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                    assert_eq!(req["return_mode"], "desktop_callback");
                    assert_eq!(req["desktop_port"], 41234);
                    (
                        200,
                        serde_json::json!({
                            "ok": true,
                            "session_id": "0123456789abcdef0123456789abcdef",
                            "provider_id": "community-portal",
                            "mode": "login",
                            "authorize_url": "https://sso.community.example/handoff?state=0123",
                            "expires_in": 600
                        }),
                    )
                }
                ("GET", "/api/v1/auth/external/poll?session_id=0123456789abcdef0123456789abcdef") => (
                    200,
                    serde_json::json!({
                        "status": "verified",
                        "ok": true,
                        "passport": issued_srv,
                    }),
                ),
                other => panic!("unexpected mock hub request: {other:?}"),
            },
            3,
        );

        let http = HttpClient::new();
        let origins = vec![origin.clone()];
        let cfg = http.hub_auth_config(&origins).expect("fetch hub auth config");
        assert_eq!(cfg.external_providers.len(), 1);
        assert_eq!(cfg.external_providers[0].id, "community-portal");

        let started = http
            .hub_external_start(
                &origins,
                "community-portal",
                "login",
                None,
                41234,
                "abcdef0123456789abcdef0123456789",
            )
            .expect("start external sso");
        assert_eq!(started.provider_id, "community-portal");
        assert!(started.authorize_url.starts_with("https://sso.community.example/"));

        match http
            .hub_external_poll(&started.hub_origin, &started.session_id)
            .expect("poll external sso")
        {
            HubExternalPollResult::Verified(res) => {
                assert_eq!(res.passport, issued);
                assert_eq!(res.ckey, "extpilot");
                assert!(res.byond_verified);
            }
            other => panic!("expected Verified, got {other:?}"),
        }
        handle.join().unwrap();
    }

    #[test]
    fn hub_email_otp_complete_profile_and_set_password_loopback_flow() {
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let passport_no_pw = make_test_passport(&serde_json::json!({
            "iss": "https://dmrun.org",
            "sub": "usr-otp-1",
            "key": "NovaPilot",
            "ckey": "novapilot",
            "email": "nova@example.com",
            "email_verified": true,
            "byond_verified": false,
            "has_dmrun_account": true,
            "has_password": false,
            "iat": now_secs,
            "exp": now_secs + 3600,
        }));
        let passport_with_pw = make_test_passport(&serde_json::json!({
            "iss": "https://dmrun.org",
            "sub": "usr-otp-1",
            "key": "NovaPilot",
            "ckey": "novapilot",
            "email": "nova@example.com",
            "email_verified": true,
            "byond_verified": false,
            "has_dmrun_account": true,
            "has_password": true,
            "iat": now_secs,
            "exp": now_secs + 3600,
        }));
        let p_no_pw_srv = passport_no_pw.clone();
        let p_with_pw_srv = passport_with_pw.clone();
        let otp_calls = Arc::new(AtomicUsize::new(0));
        let otp_calls_srv = Arc::clone(&otp_calls);

        let (origin, handle) = spawn_mock_hub_server(
            move |method, path, headers, body| match (method.as_str(), path.as_str()) {
                ("POST", "/api/v1/auth/email-otp") => {
                    let req: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                    assert_eq!(req["email"], "nova@example.com");
                    assert_eq!(req["code"], "123456");
                    if otp_calls_srv.fetch_add(1, Ordering::SeqCst) == 0 {
                        (
                            200,
                            serde_json::json!({
                                "ok": true,
                                "needs_username": true,
                                "setup_token": "dmrs1.setuppayload.sig",
                                "email": "nova@example.com",
                                "has_password": false,
                            }),
                        )
                    } else {
                        (
                            200,
                            serde_json::json!({
                                "ok": true,
                                "needs_username": false,
                                "passport": p_no_pw_srv,
                            }),
                        )
                    }
                }
                ("POST", "/api/v1/auth/complete-profile") => {
                    let req: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                    assert_eq!(req["setup_token"], "dmrs1.setuppayload.sig");
                    assert_eq!(req["key"], "NovaPilot");
                    assert!(req.get("password").is_none());
                    (200, serde_json::json!({ "ok": true, "passport": p_no_pw_srv }))
                }
                ("POST", "/api/v1/auth/set-password") => {
                    let expected_auth = format!("Bearer {p_no_pw_srv}");
                    assert_eq!(
                        headers.get("authorization").map(String::as_str),
                        Some(expected_auth.as_str())
                    );
                    let req: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                    assert_eq!(req["password"], "OptionalPassword!42");
                    (200, serde_json::json!({ "ok": true, "passport": p_with_pw_srv }))
                }
                other => panic!("unexpected mock hub request: {other:?}"),
            },
            4,
        );

        let http = HttpClient::new();
        let origins = vec![origin.clone()];

        match http
            .hub_email_otp(&origins, "nova@example.com", "123456")
            .expect("first otp")
        {
            HubEmailOtpResult::NeedsUsername {
                setup_token,
                email,
                has_password,
                hub_origin,
            } => {
                assert_eq!(setup_token, "dmrs1.setuppayload.sig");
                assert_eq!(email, "nova@example.com");
                assert!(!has_password);
                assert_eq!(hub_origin, origin);
            }
            other => panic!("expected NeedsUsername, got {other:?}"),
        }

        let completed = http
            .hub_complete_profile(&origins, "dmrs1.setuppayload.sig", "NovaPilot", None)
            .expect("complete profile");
        assert_eq!(completed.ckey, "novapilot");
        let summary_no_pw = decode_hub_passport_summary(&completed.passport).unwrap();
        assert_eq!(summary_no_pw.has_password, Some(false));

        match http
            .hub_email_otp(&origins, "nova@example.com", "123456")
            .expect("second otp")
        {
            HubEmailOtpResult::Authenticated(res) => {
                assert_eq!(res.passport, passport_no_pw);
                assert_eq!(res.ckey, "novapilot");
            }
            other => panic!("expected Authenticated, got {other:?}"),
        }

        let updated = http
            .hub_set_password(&origins, &passport_no_pw, "OptionalPassword!42")
            .expect("set password");
        assert_eq!(updated.passport, passport_with_pw);
        let summary_with_pw = decode_hub_passport_summary(&updated.passport).unwrap();
        assert_eq!(summary_with_pw.has_password, Some(true));
        handle.join().unwrap();
    }

    #[test]
    fn encode_batch_query_uses_percent20_for_spaces_and_preserves_slashes() {
        let paths = vec![
            "icons/mob/human head.dmi".to_string(),
            "icons/name+#.DMI".to_string(),
            "icons/a&b=c.png".to_string(),
        ];
        let query = encode_batch_query(&paths);
        assert_eq!(
            query,
            "path=icons/mob/human%20head.dmi&path=icons/name%2B%23.DMI&path=icons/a%26b%3Dc.png"
        );
        assert!(
            !query.contains('+'),
            "encode_batch_query must never emit literal '+' for spaces (server plus_is_space=false)"
        );
    }

    #[test]
    fn asset_http_client_skips_unsupported_socks5_proxy_and_uses_direct_agent() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind origin");
        let addr = listener.local_addr().unwrap();
        let srv = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut req_buf = [0u8; 1024];
            let _ = sock.read(&mut req_buf);
            let resp = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nPNG!";
            sock.write_all(resp.as_bytes()).unwrap();
        });
        let ep = ServerEndpoint {
            http_base: format!("http://{addr}/"),
            ws_base: format!("ws://{addr}/"),
            ws_port_override: None,
            display_host: addr.to_string(),
            secure: false,
        };
        let client = HttpClient::with_test_proxy(
            Duration::from_millis(300),
            Duration::from_millis(500),
            Duration::from_millis(500),
            Some("socks5://127.0.0.1:1".to_string()),
        );
        let bytes = client
            .fetch_rsc_typed(&ep, "icons/mob/human.dmi")
            .expect("unsupported socks5:// proxy must be skipped cleanly in favor of direct agent");
        assert_eq!(bytes, b"PNG!");
        srv.join().unwrap();
    }

    #[test]
    fn asset_http_client_falls_back_from_wedged_http_proxy_to_direct_and_caches_preference() {
        // 1. Mock origin server serving 2 requests cleanly.
        let origin_listener = TcpListener::bind("127.0.0.1:0").expect("bind origin");
        let origin_addr = origin_listener.local_addr().unwrap();
        let origin_hits = Arc::new(AtomicUsize::new(0));
        let origin_hits_srv = Arc::clone(&origin_hits);
        let origin_srv = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut sock, _) = origin_listener.accept().unwrap();
                origin_hits_srv.fetch_add(1, Ordering::SeqCst);
                let mut req_buf = [0u8; 1024];
                let _ = sock.read(&mut req_buf);
                let resp =
                    "HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nDIRECT";
                sock.write_all(resp.as_bytes()).unwrap();
            }
        });

        // 2. Mock wedged HTTP proxy: accepts TCP connection and stalls past read timeout.
        let proxy_listener = TcpListener::bind("127.0.0.1:0").expect("bind wedged proxy");
        let proxy_addr = proxy_listener.local_addr().unwrap();
        let proxy_hits = Arc::new(AtomicUsize::new(0));
        let proxy_hits_srv = Arc::clone(&proxy_hits);
        let proxy_srv = std::thread::spawn(move || {
            if let Ok((sock, _)) = proxy_listener.accept() {
                proxy_hits_srv.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(600));
                drop(sock);
            }
        });

        let ep = ServerEndpoint {
            http_base: format!("http://{origin_addr}/"),
            ws_base: format!("ws://{origin_addr}/"),
            ws_port_override: None,
            display_host: origin_addr.to_string(),
            secure: false,
        };
        let client = HttpClient::with_test_proxy(
            Duration::from_millis(200),
            Duration::from_millis(200),
            Duration::from_millis(200),
            Some(format!("http://{proxy_addr}")),
        );
        assert!(!client.is_direct_preferred());

        // First request hits wedged proxy, times out cleanly, falls back to direct, and succeeds!
        let first = client
            .fetch_rsc_typed(&ep, "icons/obj/item.dmi")
            .expect("wedged HTTP proxy must fall back to direct agent");
        assert_eq!(first, b"DIRECT");
        assert_eq!(proxy_hits.load(Ordering::SeqCst), 1);
        assert!(
            client.is_direct_preferred(),
            "successful direct fallback must remember direct preference during cooldown"
        );

        // Second request skips the wedged proxy immediately without paying another timeout!
        let t0 = Instant::now();
        let second = client
            .fetch_rsc_typed(&ep, "icons/obj/item2.dmi")
            .expect("second request during direct cooldown succeeds immediately");
        assert_eq!(second, b"DIRECT");
        assert!(
            t0.elapsed() < Duration::from_millis(150),
            "second request must skip wedged proxy during cooldown (took {:?})",
            t0.elapsed()
        );
        assert_eq!(proxy_hits.load(Ordering::SeqCst), 1);
        assert_eq!(origin_hits.load(Ordering::SeqCst), 2);

        origin_srv.join().unwrap();
        proxy_srv.join().unwrap();
    }

    #[test]
    fn asset_http_error_classifies_404_405_413_429_retry_after_and_503() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind status server");
        let addr = listener.local_addr().unwrap();
        let srv = std::thread::spawn(move || {
            let responses = [
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                "HTTP/1.1 413 Payload Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 17\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            ];
            for resp in responses {
                let (mut sock, _) = listener.accept().unwrap();
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf);
                sock.write_all(resp.as_bytes()).unwrap();
            }
        });
        let ep = ServerEndpoint {
            http_base: format!("http://{addr}/"),
            ws_base: format!("ws://{addr}/"),
            ws_port_override: None,
            display_host: addr.to_string(),
            secure: false,
        };
        let client = HttpClient::new();
        let batch_paths = vec!["icons/a.dmi".to_string(), "icons/b.dmi".to_string()];

        assert!(matches!(
            client.fetch_rsc_typed(&ep, "icons/missing.dmi"),
            Err(AssetHttpError::NotFound { status: 404, .. })
        ));
        assert!(matches!(
            client.fetch_rsc_batch(&ep, &batch_paths),
            Err(AssetHttpError::BatchUnsupported { status: 405, .. })
        ));
        assert!(matches!(
            client.fetch_rsc_batch(&ep, &batch_paths),
            Err(AssetHttpError::BadBatchRequest { status: 413, .. })
        ));
        assert!(matches!(
            client.fetch_rsc_batch(&ep, &batch_paths),
            Err(AssetHttpError::Transient {
                status: Some(429),
                retry_after_secs: Some(17),
                ..
            })
        ));
        assert!(matches!(
            client.fetch_rsc_batch(&ep, &batch_paths),
            Err(AssetHttpError::Transient {
                status: Some(503),
                retry_after_secs: None,
                ..
            })
        ));
        srv.join().unwrap();
    }
}
