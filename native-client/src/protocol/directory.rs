use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::io::Read;
use std::time::Duration;

/// Maximum JSON response size accepted from a server directory mirror (2 MiB).
pub const MAX_DIRECTORY_BYTES: usize = 2 * 1024 * 1024;
/// Maximum custom server hero banner image size (4 MiB).
pub const MAX_BANNER_BYTES: usize = 4 * 1024 * 1024;
/// Short per-mirror timeout so fallback across Mainland China & global mirrors feels instant.
pub const DIRECTORY_MIRROR_TIMEOUT: Duration = Duration::from_secs(4);
/// Banner download timeout.
pub const BANNER_FETCH_TIMEOUT: Duration = Duration::from_secs(6);

fn default_online() -> bool {
    true
}

fn default_auth_mode() -> String {
    "legacy".to_string()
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

/// Server listing entry matching D1's `/api/v1/servers` and static `/servers.json` schema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectoryServerEntry {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub address: String,
    #[serde(default, alias = "webUrl")]
    pub web_url: Option<String>,
    #[serde(default)]
    pub tagline: Option<String>,
    #[serde(default)]
    pub banner_url: Option<String>,
    #[serde(default)]
    pub codebase: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub players: u64,
    #[serde(default)]
    pub max_players: u64,
    #[serde(default = "default_auth_mode")]
    pub auth_mode: String,
    #[serde(default)]
    pub pubkey_auth: bool,
    #[serde(default)]
    pub sso_label: Option<String>,
    #[serde(default = "default_online")]
    pub online: bool,
    #[serde(default)]
    pub last_seen_ms: u64,
}

/// Convenience alias matching Hub directory terminology.
pub type DirectoryServer = DirectoryServerEntry;

impl DirectoryServerEntry {
    /// Resolve browser-playable URL: explicit `web_url` when valid `http(s)://`,
    /// otherwise `address` when `address` starts with `http://` or `https://`.
    /// Returns `None` for `byond://`-only servers without an explicit `web_url`.
    pub fn resolved_web_url(&self) -> Option<&str> {
        if let Some(url) = self
            .web_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let lower = url.to_ascii_lowercase();
            if lower.starts_with("http://") || lower.starts_with("https://") {
                return Some(url);
            }
        }
        let addr = self.address.trim();
        let lower = addr.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") {
            Some(addr)
        } else {
            None
        }
    }
}

impl Default for DirectoryServerEntry {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            address: String::new(),
            web_url: None,
            tagline: None,
            banner_url: None,
            codebase: None,
            language: None,
            tags: Vec::new(),
            players: 0,
            max_players: 0,
            auth_mode: default_auth_mode(),
            pubkey_auth: false,
            sso_label: None,
            online: true,
            last_seen_ms: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DirectoryMirrorEntry {
    pub url: String,
    #[serde(default)]
    pub operator: String,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub last_verified_ms: u64,
}

/// Top-level payload returned by `/api/v1/servers` or `/servers.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectoryResponse {
    #[serde(default)]
    pub mirrors: Vec<DirectoryMirrorEntry>,
    #[serde(
        default,
        alias = "version",
        deserialize_with = "deserialize_opt_string_or_int"
    )]
    pub schema_version: Option<String>,
    #[serde(default, alias = "generated_at_ms")]
    pub generated_at: Option<u64>,
    #[serde(default)]
    pub hub_name: Option<String>,
    #[serde(default)]
    pub pubkey_hex: Option<String>,
    #[serde(default)]
    pub servers: Vec<DirectoryServerEntry>,
}

/// Validate a remote `http://` or `https://` URL (rejecting `file://`, credentials,
/// control characters, whitespace, or missing host).
pub fn validate_http_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("URL cannot be empty".to_string());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("URL contains invalid control or whitespace characters".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err(format!(
            "Unsupported URL scheme (must be http:// or https://): {trimmed}"
        ));
    }
    let parsed = url::Url::parse(trimmed).map_err(|e| format!("Invalid URL '{trimmed}': {e}"))?;
    if !parsed.has_host() {
        return Err(format!("URL is missing host: {trimmed}"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("URL must not embed credentials".to_string());
    }
    Ok(parsed.to_string())
}

/// Normalize a user-supplied directory mirror URL.
///
/// If the user enters a bare hub origin (`https://hub.dmrun.org` or `https://hub.dmrun.org/`),
/// appends `/api/v1/servers`. Explicit paths (`/servers.json`, `/hub/api/v1/servers`, etc.)
/// are preserved verbatim.
pub fn normalize_directory_mirror_url(raw: &str) -> Result<String, String> {
    let validated = validate_http_url(raw)?;
    let mut url = url::Url::parse(&validated).map_err(|e| format!("Invalid mirror URL: {e}"))?;
    if url.path().is_empty() || url.path() == "/" {
        url.set_path("/api/v1/servers");
    }
    Ok(url.to_string())
}

/// Parse a directory document, including legacy mirror-only discovery metadata.
pub fn parse_directory_json(text: &str) -> Result<DirectoryResponse, String> {
    parse_directory_document(text, false)
}

fn parse_directory_document(text: &str, require_servers: bool) -> Result<DirectoryResponse, String> {
    let raw: Value =
        serde_json::from_str(text).map_err(|e| format!("Invalid directory JSON: {e}"))?;
    let mut directory = if raw.is_array() {
        let servers: Vec<DirectoryServerEntry> =
            serde_json::from_value(raw).map_err(|e| format!("Invalid server list JSON: {e}"))?;
        DirectoryResponse {
            servers,
            ..Default::default()
        }
    } else if raw.is_object() && (!require_servers || raw.get("servers").is_some_and(Value::is_array)) {
        serde_json::from_value(raw).map_err(|e| format!("Invalid directory response JSON: {e}"))?
    } else {
        return Err("Directory JSON must contain a server array".to_string());
    };
    if require_servers && !directory.servers.is_empty() {
        directory.servers.retain(|s| usable_station_address(&s.address));
        if directory.servers.is_empty() {
            return Err("Directory has no usable addresses".to_string());
        }
    }
    Ok(directory)
}

// Accept legacy bare hosts as well as the launcher's supported schemes.
// Parse only for validation. Keep the original scheme, port and mount path.
fn usable_station_address(raw: &str) -> bool {
    let address = raw.trim();
    let endpoint = match address.split_once("://") {
        Some((scheme, rest)) => {
            if !matches!(scheme.to_ascii_lowercase().as_str(),
                "http" | "https" | "ws" | "wss" | "byond" | "dmrun" | "dmruns") {
                return false;
            }
            rest
        }
        None => address,
    };
    if endpoint.is_empty() || endpoint.starts_with('/') || endpoint.contains('\\')
        || endpoint.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    url::Url::parse(&format!("https://{endpoint}")).is_ok_and(|url| {
        url.has_host() && url.username().is_empty() && url.password().is_none() && url.port() != Some(0)
    })
}

/// Aggregated result from querying multiple federated Hubs/mirrors in parallel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FederatedDirectoryResult {
    /// Normalized URLs of all Hubs/mirrors that responded successfully (in input priority order).
    pub responding_hubs: Vec<String>,
    /// Primary responding Hub URL (first healthy Hub in input order) for compact UI badges.
    pub primary_hub: String,
    /// Non-fatal per-Hub errors for any Hubs that failed or timed out.
    pub errors: Vec<String>,
    /// Merged and deduplicated directory response across all responding Hubs.
    pub directory: DirectoryResponse,
}

fn build_directory_agent(url: &str, timeout: Duration) -> ureq::Agent {
    let is_loopback = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .is_some_and(|h| h == "localhost" || h == "127.0.0.1" || h == "::1" || h == "[::1]");
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(timeout)
        .timeout_read(timeout)
        .timeout_write(timeout)
        .timeout(timeout)
        .user_agent("DMRun-NativeClient/0.1");
    if is_loopback {
        builder = builder.try_proxy_from_env(false);
    }
    builder.build()
}

/// Canonicalize a server address for federated deduplication (lowercased scheme/host,
/// default ports omitted, trailing slash stripped).
pub fn canonical_server_address(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(mut parsed) = url::Url::parse(trimmed) {
        parsed.set_fragment(None);
        let scheme = parsed.scheme().to_ascii_lowercase();
        if let Some(host) = parsed.host_str() {
            let host_lower = host.to_ascii_lowercase();
            let port_suffix = match (scheme.as_str(), parsed.port()) {
                ("http", Some(80)) | ("https", Some(443)) | (_, None) => String::new(),
                (_, Some(p)) => format!(":{p}"),
            };
            let path = parsed.path().trim_end_matches('/');
            let query = parsed
                .query()
                .map(|q| format!("?{q}"))
                .unwrap_or_default();
            return format!("{scheme}://{host_lower}{port_suffix}{path}{query}");
        }
    }
    trimmed.trim_end_matches('/').to_ascii_lowercase()
}

fn canonical_server_key(entry: &DirectoryServerEntry) -> (String, String) {
    (
        entry.id.trim().to_ascii_lowercase(),
        canonical_server_address(&entry.address),
    )
}

fn server_metadata_score(entry: &DirectoryServerEntry) -> u8 {
    let mut score = 0u8;
    if entry.web_url.as_deref().is_some_and(|s| !s.trim().is_empty()) {
        score += 1;
    }
    if entry.banner_url.as_deref().is_some_and(|s| !s.trim().is_empty()) {
        score += 1;
    }
    if entry.tagline.as_deref().is_some_and(|s| !s.trim().is_empty()) {
        score += 1;
    }
    if entry.codebase.as_deref().is_some_and(|s| !s.trim().is_empty() && s != "unknown") {
        score += 1;
    }
    if entry.language.as_deref().is_some_and(|s| !s.trim().is_empty()) {
        score += 1;
    }
    if entry.sso_label.as_deref().is_some_and(|s| !s.trim().is_empty()) {
        score += 1;
    }
    if !entry.tags.is_empty() {
        score += 1;
    }
    if entry.pubkey_auth {
        score += 1;
    }
    score
}

fn server_merge_rank(entry: &DirectoryServerEntry) -> (u64, bool, u64, u64, u8) {
    (
        entry.last_seen_ms,
        entry.online,
        entry.players,
        entry.max_players,
        server_metadata_score(entry),
    )
}

fn merge_server_entries(
    existing: DirectoryServerEntry,
    candidate: DirectoryServerEntry,
) -> DirectoryServerEntry {
    let (mut winner, other) = if server_merge_rank(&candidate) > server_merge_rank(&existing) {
        (candidate, existing)
    } else {
        (existing, candidate)
    };

    if winner.id.trim().is_empty() && !other.id.trim().is_empty() {
        winner.id = other.id;
    }
    if winner.name.trim().is_empty() && !other.name.trim().is_empty() {
        winner.name = other.name;
    }
    if winner.web_url.as_deref().map(str::trim).unwrap_or("").is_empty() {
        winner.web_url = other.web_url;
    }
    if winner.tagline.as_deref().map(str::trim).unwrap_or("").is_empty() {
        winner.tagline = other.tagline;
    }
    if winner.banner_url.as_deref().map(str::trim).unwrap_or("").is_empty() {
        winner.banner_url = other.banner_url;
    }
    if winner.codebase.as_deref().map(str::trim).unwrap_or("").is_empty()
        || winner.codebase.as_deref() == Some("unknown")
    {
        if other.codebase.as_deref().is_some_and(|s| !s.trim().is_empty()) {
            winner.codebase = other.codebase;
        }
    }
    if winner.language.as_deref().map(str::trim).unwrap_or("").is_empty() {
        winner.language = other.language;
    }
    if winner.tags.is_empty() && !other.tags.is_empty() {
        winner.tags = other.tags;
    }
    if winner.max_players == 0 && other.max_players > 0 {
        winner.max_players = other.max_players;
    }
    if winner.sso_label.as_deref().map(str::trim).unwrap_or("").is_empty() {
        winner.sso_label = other.sso_label;
    }
    if !winner.pubkey_auth && other.pubkey_auth {
        winner.pubkey_auth = true;
    }
    winner
}

/// Merge and deduplicate responses from multiple federated Hubs/mirrors.
///
/// Servers are deduplicated by canonical `(id, address)`, preferring the entry with the
/// freshest `last_seen_ms` and highest online metadata while backfilling missing optional
/// fields (such as `web_url` or `banner_url`) from secondary sources.
pub fn merge_federated_directories(responses: &[(String, DirectoryResponse)]) -> DirectoryResponse {
    let mut merged = DirectoryResponse::default();
    let mut servers_by_key: HashMap<(String, String), DirectoryServerEntry> = HashMap::new();
    let mut mirrors_by_url: HashMap<String, DirectoryMirrorEntry> = HashMap::new();
    let mut mirror_order: Vec<String> = Vec::new();

    for (_, resp) in responses {
        if merged.schema_version.is_none() {
            merged.schema_version = resp.schema_version.clone();
        }
        if let Some(ts) = resp.generated_at {
            merged.generated_at = Some(merged.generated_at.map_or(ts, |prev| prev.max(ts)));
        }
        if merged.hub_name.is_none() {
            merged.hub_name = resp.hub_name.clone();
        }
        if merged.pubkey_hex.is_none() {
            merged.pubkey_hex = resp.pubkey_hex.clone();
        }

        for server in &resp.servers {
            let key = canonical_server_key(server);
            match servers_by_key.remove(&key) {
                Some(existing) => {
                    servers_by_key.insert(key, merge_server_entries(existing, server.clone()));
                }
                None => {
                    servers_by_key.insert(key, server.clone());
                }
            }
        }

        for mirror in &resp.mirrors {
            let key = mirror.url.trim().trim_end_matches('/').to_ascii_lowercase();
            if key.is_empty() {
                continue;
            }
            match mirrors_by_url.get_mut(&key) {
                Some(existing) => {
                    if mirror.last_verified_ms > existing.last_verified_ms {
                        *existing = mirror.clone();
                    }
                }
                None => {
                    mirror_order.push(key.clone());
                    mirrors_by_url.insert(key, mirror.clone());
                }
            }
        }
    }

    let mut servers: Vec<DirectoryServerEntry> = servers_by_key.into_values().collect();
    servers.sort_by(|a, b| {
        (
            !a.online,
            Reverse(a.players),
            Reverse(a.last_seen_ms),
            a.name.to_ascii_lowercase(),
            a.id.to_ascii_lowercase(),
        )
            .cmp(&(
                !b.online,
                Reverse(b.players),
                Reverse(b.last_seen_ms),
                b.name.to_ascii_lowercase(),
                b.id.to_ascii_lowercase(),
            ))
    });

    merged.servers = servers;
    merged.mirrors = mirror_order
        .into_iter()
        .filter_map(|k| mirrors_by_url.remove(&k))
        .collect();
    merged
}

/// Query all configured federated Hubs/mirrors in parallel (bounded 4-second timeout each),
/// merging and deduplicating servers by canonical `(id, address)` while preferring freshest
/// `last_seen_ms` and highest online metadata.
///
/// Gracefully succeeds as long as ANY Hub responds, eliminating single-Hub SPOF while
/// preserving regional mirror speed.
pub fn fetch_directory_federated(hubs: &[String]) -> Result<FederatedDirectoryResult, String> {
    if hubs.is_empty() {
        return Err("No directory hubs configured".to_string());
    }

    let mut normalized_hubs: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    for raw in hubs {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        match normalize_directory_mirror_url(trimmed) {
            Ok(url) => {
                if !normalized_hubs.iter().any(|u| u.eq_ignore_ascii_case(&url)) {
                    normalized_hubs.push(url);
                }
            }
            Err(e) => errors.push(format!("{trimmed}: {e}")),
        }
    }

    if normalized_hubs.is_empty() {
        return if errors.is_empty() {
            Err("No valid directory hubs configured".to_string())
        } else {
            Err(format!("All federated hubs failed: {}", errors.join(" | ")))
        };
    }

    let outcomes: Vec<(String, Result<DirectoryResponse, String>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = normalized_hubs
            .iter()
            .map(|url| {
                scope.spawn(move || {
                    let agent = build_directory_agent(url, DIRECTORY_MIRROR_TIMEOUT);
                    (url.clone(), fetch_directory_single(&agent, url))
                })
            })
            .collect();

        handles
            .into_iter()
            .map(|h| match h.join() {
                Ok(pair) => pair,
                Err(_) => (String::new(), Err("federated fetch thread panicked".to_string())),
            })
            .collect()
    });

    let mut successes: Vec<(String, DirectoryResponse)> = Vec::new();
    for (url, outcome) in outcomes {
        match outcome {
            Ok(dir) => successes.push((url, dir)),
            Err(e) => {
                if url.is_empty() {
                    errors.push(e);
                } else {
                    errors.push(format!("{url}: {e}"));
                }
            }
        }
    }

    if successes.is_empty() {
        return Err(format!(
            "All federated hubs failed: {}",
            errors.join(" | ")
        ));
    }

    let responding_hubs: Vec<String> = successes.iter().map(|(u, _)| u.clone()).collect();
    let primary_hub = responding_hubs[0].clone();
    let directory = merge_federated_directories(&successes);

    Ok(FederatedDirectoryResult {
        responding_hubs,
        primary_hub,
        errors,
        directory,
    })
}

/// Try configured community directory mirrors in order (Mainland China mirror first,
/// then global custom-domain Cloudflare Worker endpoint) with a 4-second timeout per mirror.
///
/// Returns `(responding_mirror_url, parsed_directory)` from the first healthy mirror.
pub fn fetch_directory_with_fallback(
    mirrors: &[String],
) -> Result<(String, DirectoryResponse), String> {
    if mirrors.is_empty() {
        return Err("No directory mirrors configured".to_string());
    }

    let mut errors = Vec::new();
    for raw_mirror in mirrors {
        let trimmed = raw_mirror.trim();
        if trimmed.is_empty() {
            continue;
        }
        let url = match normalize_directory_mirror_url(trimmed) {
            Ok(u) => u,
            Err(e) => {
                errors.push(format!("{trimmed}: {e}"));
                continue;
            }
        };

        let agent = build_directory_agent(&url, DIRECTORY_MIRROR_TIMEOUT);
        match fetch_directory_single(&agent, &url) {
            Ok(dir) => return Ok((url, dir)),
            Err(e) => errors.push(format!("{url}: {e}")),
        }
    }

    if errors.is_empty() {
        Err("No valid directory mirrors configured".to_string())
    } else {
        Err(format!(
            "All directory mirrors failed: {}",
            errors.join(" | ")
        ))
    }
}

fn fetch_directory_single(agent: &ureq::Agent, url: &str) -> Result<DirectoryResponse, String> {
    let resp = agent
        .get(url)
        .set("Accept", "application/json")
        .set("Accept-Encoding", "identity")
        .set("Cache-Control", "no-cache")
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("HTTP {code}"),
            ureq::Error::Transport(t) => format!("network error: {t}"),
        })?;

    let mut bytes = Vec::new();
    resp.into_reader()
        .take((MAX_DIRECTORY_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("read error: {e}"))?;
    if bytes.len() > MAX_DIRECTORY_BYTES {
        return Err(format!(
            "directory payload exceeds {} MiB limit",
            MAX_DIRECTORY_BYTES / (1024 * 1024)
        ));
    }
    // Defense-in-depth: if a reverse proxy cache ever serves raw gzipped JSON without
    // setting `Content-Encoding: gzip`, decompress safely with the same size cap.
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut decoded = Vec::new();
        flate2::read::GzDecoder::new(&bytes[..])
            .take((MAX_DIRECTORY_BYTES + 1) as u64)
            .read_to_end(&mut decoded)
            .map_err(|e| format!("gzip decode error: {e}"))?;
        if decoded.len() > MAX_DIRECTORY_BYTES {
            return Err(format!(
                "decompressed directory payload exceeds {} MiB limit",
                MAX_DIRECTORY_BYTES / (1024 * 1024)
            ));
        }
        bytes = decoded;
    }
    let text = String::from_utf8(bytes).map_err(|e| format!("invalid UTF-8: {e}"))?;
    // A metadata-only document cannot satisfy a server list request. Try another mirror.
    parse_directory_document(&text, true)
}

/// Fetch a community server's custom hero banner image safely.
///
/// Validates `http://`/`https://` URL and enforces a strict 4 MiB download cap.
pub fn fetch_server_banner_bytes(banner_url: &str) -> Result<Vec<u8>, String> {
    let url = validate_http_url(banner_url)?;
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(BANNER_FETCH_TIMEOUT)
        .timeout_read(BANNER_FETCH_TIMEOUT)
        .timeout(BANNER_FETCH_TIMEOUT)
        .user_agent("DMRun-NativeClient/0.1")
        .build();

    let resp = agent
        .get(&url)
        .set("Accept", "image/png,image/jpeg,image/webp,image/*;q=0.8")
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("Banner HTTP {code}"),
            ureq::Error::Transport(t) => format!("Banner network error: {t}"),
        })?;

    let mut bytes = Vec::new();
    resp.into_reader()
        .take((MAX_BANNER_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Failed reading banner image: {e}"))?;
    if bytes.len() > MAX_BANNER_BYTES {
        return Err(format!(
            "Banner image exceeds {} MiB limit",
            MAX_BANNER_BYTES / (1024 * 1024)
        ));
    }
    if bytes.is_empty() {
        return Err("Banner image body was empty".to_string());
    }
    Ok(bytes)
}

/// Extract a concise host label from a mirror URL for compact UI pills.
pub fn mirror_display_host(mirror_url: &str) -> String {
    if let Ok(u) = url::Url::parse(mirror_url) {
        if let Some(host) = u.host_str() {
            return match u.port() {
                Some(p) => format!("{host}:{p}"),
                None => host.to_string(),
            };
        }
    }
    mirror_url.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn directory_distinguishes_empty_lists_from_malformed_mirrors() {
        let cases: Value = serde_json::from_str(include_str!("../../tests/launcher-addresses.json")).unwrap();
        for key in ["valid", "invalid"] {
            for address in cases[key].as_array().unwrap() {
                let body = serde_json::json!([{ "address": address }]).to_string();
                assert_eq!(parse_directory_document(&body, true).is_ok(), key == "valid", "{address}");
                if key == "valid" {
                    assert!(crate::protocol::parse_address(address.as_str().unwrap()).is_ok(), "{address}");
                }
            }
        }
        for bad in [
            r#"{}"#, r#"{"error":"maintenance"}"#, r#"{"servers":null}"#, r#"{"mirrors":[]}"#,
            r#"{"servers":[{"name":"admin list","play_url":"https://example.test/"}]}"#,
        ] {
            assert!(parse_directory_document(bad, true).is_err());
        }
        for empty in ["[]", r#"{"servers":[]}"#] {
            assert!(parse_directory_document(empty, true).unwrap().servers.is_empty());
        }
    }

    #[test]
    fn parses_optional_web_url_and_resolves_browser_play_url() {
        let payload = serde_json::json!({
            "schema_version": 1,
            "generated_at": 1_800_000_000_000u64,
            "hub_name": "DMRun Community Directory",
            "servers": [
                {
                    "id": "http-default",
                    "name": "Orbit Station",
                    "address": "https://station.example.org/play/",
                    "players": 24,
                    "online": true,
                    "last_seen_ms": 1_800_000_000_000u64
                },
                {
                    "id": "explicit-web",
                    "name": "Hybrid Station",
                    "address": "byond://hybrid.example.org:8382",
                    "web_url": "https://play.hybrid.example.org/",
                    "players": 12,
                    "online": true,
                    "last_seen_ms": 1_800_000_000_000u64
                },
                {
                    "id": "byond-only",
                    "name": "Classic BYOND",
                    "address": "byond://classic.example.org:8382",
                    "web_url": null,
                    "players": 8,
                    "online": true,
                    "last_seen_ms": 1_800_000_000_000u64
                },
                {
                    "id": "camel-alias",
                    "name": "Camel Web",
                    "address": "byond://camel.example.org:8382",
                    "webUrl": "https://camel.example.org/play/",
                    "players": 4,
                    "online": true,
                    "last_seen_ms": 1_800_000_000_000u64
                }
            ]
        })
        .to_string();

        let dir = parse_directory_json(&payload).expect("parse directory with web_url");
        assert_eq!(dir.servers.len(), 4);
        assert_eq!(dir.servers[0].web_url, None);
        assert_eq!(
            dir.servers[0].resolved_web_url(),
            Some("https://station.example.org/play/")
        );
        assert_eq!(
            dir.servers[1].web_url.as_deref(),
            Some("https://play.hybrid.example.org/")
        );
        assert_eq!(
            dir.servers[1].resolved_web_url(),
            Some("https://play.hybrid.example.org/")
        );
        assert_eq!(dir.servers[2].web_url, None);
        assert_eq!(dir.servers[2].resolved_web_url(), None);
        assert_eq!(
            dir.servers[3].web_url.as_deref(),
            Some("https://camel.example.org/play/")
        );
    }

    #[test]
    fn merges_and_deduplicates_federated_directories_by_canonical_id_and_address() {
        let hub_a = DirectoryResponse {
            schema_version: Some("1".into()),
            generated_at: Some(1000),
            hub_name: Some("Hub A".into()),
            pubkey_hex: Some("a".repeat(64)),
            mirrors: vec![DirectoryMirrorEntry {
                url: "https://mirror.example.org/".into(),
                operator: "CN".into(),
                region: "CN".into(),
                last_verified_ms: 500,
            }],
            servers: vec![
                DirectoryServerEntry {
                    id: "Shared-Station".into(),
                    name: "Shared Station (Stale)".into(),
                    address: "https://PLAY.example.org:443/play/".into(),
                    web_url: None,
                    banner_url: Some("https://cdn.example.org/banner.png".into()),
                    players: 18,
                    max_players: 100,
                    online: true,
                    last_seen_ms: 1000,
                    ..Default::default()
                },
                DirectoryServerEntry {
                    id: "same-id".into(),
                    name: "Community One".into(),
                    address: "https://one.example.org/".into(),
                    players: 10,
                    online: true,
                    last_seen_ms: 1000,
                    ..Default::default()
                },
            ],
        };

        let hub_b = DirectoryResponse {
            schema_version: Some("1".into()),
            generated_at: Some(2500),
            hub_name: Some("Hub B".into()),
            pubkey_hex: Some("b".repeat(64)),
            mirrors: vec![
                DirectoryMirrorEntry {
                    url: "https://mirror.example.org".into(),
                    operator: "CN Fresh".into(),
                    region: "CN".into(),
                    last_verified_ms: 900,
                },
                DirectoryMirrorEntry {
                    url: "https://mirror-eu.example.org".into(),
                    operator: "EU".into(),
                    region: "EU".into(),
                    last_verified_ms: 800,
                },
            ],
            servers: vec![
                DirectoryServerEntry {
                    id: "shared-station".into(),
                    name: "Shared Station (Fresh)".into(),
                    address: "https://play.example.org/play".into(),
                    web_url: Some("https://play.example.org/play/".into()),
                    banner_url: None,
                    players: 32,
                    max_players: 0,
                    online: true,
                    last_seen_ms: 2500,
                    ..Default::default()
                },
                // Same id on a DIFFERENT address must NOT collide!
                DirectoryServerEntry {
                    id: "same-id".into(),
                    name: "Community Two".into(),
                    address: "https://two.example.org/".into(),
                    players: 20,
                    online: true,
                    last_seen_ms: 2000,
                    ..Default::default()
                },
            ],
        };

        let merged = merge_federated_directories(&[
            ("https://hub-a.example/api/v1/servers".into(), hub_a),
            ("https://hub-b.example/api/v1/servers".into(), hub_b),
        ]);

        assert_eq!(merged.generated_at, Some(2500));
        assert_eq!(merged.mirrors.len(), 2);
        assert_eq!(merged.mirrors[0].operator, "CN Fresh");
        assert_eq!(merged.servers.len(), 3);

        // Ordered by online DESC, players DESC -> Shared Station (32), Community Two (20), Community One (10)
        assert_eq!(merged.servers[0].name, "Shared Station (Fresh)");
        assert_eq!(merged.servers[0].players, 32);
        assert_eq!(merged.servers[0].last_seen_ms, 2500);
        // Backfilled optional fields from older Hub A record!
        assert_eq!(
            merged.servers[0].banner_url.as_deref(),
            Some("https://cdn.example.org/banner.png")
        );
        assert_eq!(merged.servers[0].max_players, 100);
        assert_eq!(
            merged.servers[0].web_url.as_deref(),
            Some("https://play.example.org/play/")
        );

        assert_eq!(merged.servers[1].name, "Community Two");
        assert_eq!(merged.servers[2].name, "Community One");
    }

    #[test]
    fn fetch_directory_federated_queries_in_parallel_and_tolerates_partial_hub_failure() {
        fn spawn_once_http(status_line: &'static str, body: String) -> (String, std::thread::JoinHandle<()>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let handle = std::thread::spawn(move || {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut buf = [0u8; 512];
                    let _ = stream.read(&mut buf);
                    let resp = format!(
                        "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            });
            (format!("http://{addr}/api/v1/servers"), handle)
        }

        let hub_b_json = serde_json::json!({
            "schema_version": 1,
            "generated_at": 1500,
            "hub_name": "Hub B",
            "servers": [
                {
                    "id": "orbit",
                    "name": "Orbit Station",
                    "address": "https://station.example.org/play/",
                    "players": 22,
                    "max_players": 100,
                    "online": true,
                    "last_seen_ms": 1500
                },
                {
                    "id": "hub-b-only",
                    "name": "Hub B Station",
                    "address": "https://b.example.org/",
                    "players": 9,
                    "online": true,
                    "last_seen_ms": 1500
                }
            ]
        })
        .to_string();

        let hub_c_json = serde_json::json!({
            "schema_version": 1,
            "generated_at": 3000,
            "hub_name": "Hub C",
            "servers": [
                {
                    "id": "orbit",
                    "name": "Orbit Station",
                    "address": "https://station.example.org/play",
                    "web_url": "https://station.example.org/play/",
                    "players": 41,
                    "max_players": 100,
                    "online": true,
                    "last_seen_ms": 3000
                },
                {
                    "id": "hub-c-only",
                    "name": "Hub C Station",
                    "address": "byond://c.example.org:8382",
                    "web_url": null,
                    "players": 15,
                    "online": true,
                    "last_seen_ms": 3000
                }
            ]
        })
        .to_string();

        let (url_fail, t_fail) = spawn_once_http("503 Service Unavailable", String::new());
        let (url_b, t_b) = spawn_once_http("200 OK", hub_b_json);
        let (url_c, t_c) = spawn_once_http("200 OK", hub_c_json);

        let result = fetch_directory_federated(&[url_fail.clone(), url_b.clone(), url_c.clone()])
            .expect("federated fetch succeeds when any Hub responds");

        t_fail.join().unwrap();
        t_b.join().unwrap();
        t_c.join().unwrap();

        assert_eq!(result.responding_hubs, vec![url_b, url_c]);
        assert_eq!(result.primary_hub, result.responding_hubs[0]);
        assert_eq!(result.errors.len(), 1);
        assert!(result.errors[0].contains("HTTP 503"));

        // Union of 3 unique servers, with `orbit` deduplicated to fresher Hub C data (41 players)
        assert_eq!(result.directory.servers.len(), 3);
        assert_eq!(result.directory.servers[0].id, "orbit");
        assert_eq!(result.directory.servers[0].players, 41);
        assert_eq!(result.directory.servers[0].last_seen_ms, 3000);
        assert_eq!(
            result.directory.servers[0].resolved_web_url(),
            Some("https://station.example.org/play/")
        );
        assert_eq!(result.directory.servers[1].id, "hub-c-only");
        assert_eq!(result.directory.servers[1].resolved_web_url(), None);
        assert_eq!(result.directory.servers[2].id, "hub-b-only");
    }

    #[test]
    fn fetch_directory_single_transparently_handles_unlabelled_gzip_mirror_cache() {
        use flate2::{Compression, write::GzEncoder};

        let raw_json = serde_json::json!({
            "schema_version": 1,
            "servers": [{
                "id": "gzip-mirror-test",
                "name": "Orbit Station",
                "address": "https://station.example.org/play/",
                "web_url": "https://station.example.org/play/",
                "online": true
            }]
        })
        .to_string();
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(raw_json.as_bytes()).unwrap();
        let gz_bytes = enc.finish().unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    gz_bytes.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&gz_bytes);
            }
        });

        let url = format!("http://{addr}/api/v1/servers");
        let agent = build_directory_agent(&url, DIRECTORY_MIRROR_TIMEOUT);
        let parsed = fetch_directory_single(&agent, &url)
            .expect("should transparently decode raw gzipped mirror payload");
        handle.join().unwrap();
        assert_eq!(parsed.servers.len(), 1);
        assert_eq!(parsed.servers[0].id, "gzip-mirror-test");
        assert_eq!(
            parsed.servers[0].resolved_web_url(),
            Some("https://station.example.org/play/")
        );
    }
}
