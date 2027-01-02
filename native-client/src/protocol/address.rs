use std::collections::HashMap;
use std::sync::OnceLock;

use parking_lot::RwLock;
use url::Url;

/// Parsed destination from the Quick-Connect bar or CLI argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedAddress {
    /// Standard DMRun HTTP(S)/WS(S) server endpoint (preserving reverse-proxy mount paths).
    Dmrun(ServerEndpoint),
    /// Native BYOND DreamDaemon address (`byond://host:port` or `byond://BYOND.world.<id>`).
    Byond {
        host: String,
        port: Option<u16>,
        raw: String,
    },
}

impl ParsedAddress {
    /// Concise display label for window titles and toast notifications.
    pub fn display_label(&self) -> String {
        match self {
            Self::Dmrun(ep) => ep.display_host.clone(),
            Self::Byond { host, port, .. } => match port {
                Some(p) => format!("{host}:{p}"),
                None => host.clone(),
            },
        }
    }
}

/// Process-local registry mapping ephemeral embedded loopback bridge bases
/// (`http://127.0.0.1:<port>`) to their per-session `auth_token`.
///
/// Kept outside `ServerEndpoint`'s serialized struct fields so tokens can NEVER
/// leak into `config.json`, recent addresses, or URLs.
static LOOPBACK_BRIDGE_TOKENS: OnceLock<RwLock<HashMap<String, String>>> = OnceLock::new();

fn loopback_token_store() -> &'static RwLock<HashMap<String, String>> {
    LOOPBACK_BRIDGE_TOKENS.get_or_init(|| RwLock::new(HashMap::new()))
}

fn canonical_loopback_key(base: &str) -> Option<String> {
    let parsed = Url::parse(base.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "ws")
        || parsed.host_str() != Some("127.0.0.1")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return None;
    }
    let port = parsed.port()?;
    Some(format!("http://127.0.0.1:{port}"))
}

/// Register the ephemeral auth token for an embedded `LoopbackBridge` bound to `http_base`.
pub fn register_loopback_bridge_token(http_base: &str, token: &str) {
    if let Some(key) = canonical_loopback_key(http_base) {
        let tok = token.trim();
        if !tok.is_empty() {
            loopback_token_store()
                .write()
                .insert(key, tok.to_string());
        }
    }
}

/// Remove the registered auth token for an embedded `LoopbackBridge` on disconnect/shutdown.
pub fn unregister_loopback_bridge_token(http_base: &str) {
    if let Some(key) = canonical_loopback_key(http_base) {
        loopback_token_store().write().remove(&key);
    }
}

/// Look up the registered auth token for a local `127.0.0.1` loopback bridge URL.
pub fn lookup_loopback_bridge_token(url_or_base: &str) -> Option<String> {
    let key = canonical_loopback_key(url_or_base)?;
    loopback_token_store().read().get(&key).cloned()
}

/// Normalized DMRun HTTP + WebSocket endpoint preserving base mount path
/// (e.g., `https://station.example.org/play/` -> `/play/status`, `wss://.../play/?...`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ServerEndpoint {
    /// Canonical HTTP(S) base URL always ending with `/`.
    pub http_base: String,
    /// Canonical WS(S) base URL always ending with `/`.
    pub ws_base: String,
    /// Optional explicit WebSocket port override (`?ws=...`).
    pub ws_port_override: Option<u16>,
    /// Display host[:port][/mount] label.
    pub display_host: String,
    /// True when TLS (`https://` / `wss://`) is used.
    pub secure: bool,
}

#[derive(Debug, Clone)]
pub struct WsConnectOptions {
    pub key: String,
    pub token: String,
    pub cid: String,
    pub session: Option<String>,
    pub locale: String,
    pub compress_deflate: bool,
    pub view_delta: bool,
    pub edge_guard: bool,
    pub sight_shade: bool,
    pub poses: bool,
    pub rejoin_from: Option<u64>,
    pub delegate_winget_to_ui: bool,
}

impl Default for WsConnectOptions {
    fn default() -> Self {
        Self {
            key: "Guest".to_string(),
            token: String::new(),
            cid: "native-client".to_string(),
            session: None,
            locale: "zh-Hans".to_string(),
            compress_deflate: true,
            view_delta: true,
            edge_guard: true,
            sight_shade: true,
            poses: true,
            rejoin_from: None,
            delegate_winget_to_ui: false,
        }
    }
}

impl ServerEndpoint {
    /// Return the ephemeral auth token if this endpoint points at a local embedded
    /// `LoopbackBridge` registered via [`register_loopback_bridge_token`].
    pub fn bridge_token(&self) -> Option<String> {
        lookup_loopback_bridge_token(&self.http_base)
    }

    /// Construct a `ServerEndpoint` targeting an embedded loopback bridge bound to `port`.
    pub fn loopback_bridge(port: u16, display_host: String) -> Self {
        Self {
            http_base: format!("http://127.0.0.1:{port}/"),
            ws_base: format!("ws://127.0.0.1:{port}/ws"),
            ws_port_override: None,
            display_host,
            secure: false,
        }
    }

    /// Resolve a relative API path (`status`, `/skin`, `/auth/config`, `/rsc/...`, `/cache/...`)
    /// anchored under this server's mount path.
    pub fn api_url(&self, path: &str) -> String {
        let trimmed = path.trim_start_matches('/');
        format!("{}{}", self.http_base, trimmed)
    }

    /// Build the full DMRun WebSocket upgrade URL with delta, appearance cache,
    /// order runs, layer cache, poses, sight shade, and raw-DEFLATE compression.
    pub fn ws_url(&self, opts: &WsConnectOptions) -> Result<Url, url::ParseError> {
        let mut url = Url::parse(&self.ws_base)?;
        if let Some(port) = self.ws_port_override {
            let _ = url.set_port(Some(port));
        }
        let bridge_tok = self.bridge_token();
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("ext2", "1");
            if let Some(tok) = bridge_tok.as_deref() {
                q.append_pair("token", tok);
                if !opts.key.is_empty() {
                    q.append_pair("key", &opts.key);
                }
            } else if let Some(session) = opts.session.as_deref().filter(|s| !s.is_empty()) {
                q.append_pair("session", session);
            } else {
                q.append_pair("key", &opts.key);
                if !opts.token.is_empty() {
                    q.append_pair("token", &opts.token);
                }
            }
            if !opts.locale.is_empty() {
                q.append_pair("locale", &opts.locale);
            }
            if !opts.cid.is_empty() {
                q.append_pair("cid", &opts.cid);
            }
            if opts.view_delta {
                q.append_pair("view", "delta");
                q.append_pair("appearances", "cache");
                q.append_pair("order", "runs");
                q.append_pair("layers", "cache");
            }
            if opts.edge_guard {
                q.append_pair("edge", "guard");
            }
            if opts.sight_shade {
                q.append_pair("sight", "shade");
            }
            q.append_pair("sight_turf", "1");
            if opts.poses {
                q.append_pair("poses", "1");
            }
            if opts.compress_deflate {
                q.append_pair("compress", "deflate");
            }
        }
        Ok(url)
    }
}

/// Unwrap `dmrun://connect?url=...`, `dmrun://connect?address=...`, or `dmrun://connect?server=...`
/// (case-insensitive `dmrun://` / `dmruns://`) into the inner target address.
fn unwrap_dmrun_connect_deep_link(raw: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    if !(lower.starts_with("dmrun://") || lower.starts_with("dmruns://")) {
        return None;
    }
    let parsed = Url::parse(raw).ok()?;
    let host = parsed.host_str()?;
    if !host.eq_ignore_ascii_case("connect") || parsed.port().is_some() {
        return None;
    }
    for (k, v) in parsed.query_pairs() {
        if k.eq_ignore_ascii_case("url")
            || k.eq_ignore_ascii_case("address")
            || k.eq_ignore_ascii_case("server")
        {
            let inner = v.trim();
            if !inner.is_empty() {
                return Some(inner.to_string());
            }
        }
    }
    None
}

fn parse_byond_address(raw: &str) -> Result<ParsedAddress, String> {
    let rest = &raw[8..];
    let host_port = rest.split(['/', '?', '#']).next().unwrap_or("").trim();
    if host_port.is_empty() {
        return Err("Missing host in byond:// address".to_string());
    }
    if host_port.contains('@')
        || host_port.contains('\\')
        || host_port
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("Invalid byond:// address".to_string());
    }

    // BYOND Hub world reference (`byond://BYOND.world.<id>`): no port required.
    if let Some(world_ref) = dmrun_protocol::byond_auth::normalize_byond_world_ref(host_port) {
        return Ok(ParsedAddress::Byond {
            raw: format!("byond://{world_ref}"),
            host: world_ref,
            port: None,
        });
    }

    let parsed = Url::parse(&format!("http://{host_port}"))
        .map_err(|e| format!("Invalid byond:// address: {e}"))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("byond:// address must not contain credentials".to_string());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "Missing host in byond:// address".to_string())?
        .to_string();

    // Extract explicit port (including `:80`, which `Url` elides for `http://`).
    // Bracketed IPv6 hosts may omit `:port` (e.g. `byond://[::1]`).
    let explicit_port = if let Some(rest_v6) = host_port.strip_prefix('[') {
        let (_, tail) = rest_v6
            .split_once(']')
            .ok_or_else(|| "Invalid IPv6 host in byond:// address".to_string())?;
        if tail.is_empty() {
            None
        } else if let Some(p_str) = tail.strip_prefix(':') {
            let p = p_str
                .parse::<u16>()
                .map_err(|_| format!("Invalid port in byond:// address: '{p_str}'"))?;
            if p == 0 {
                return Err("Port 0 is not allowed in byond:// address".to_string());
            }
            Some(p)
        } else {
            return Err("Invalid authority in byond:// address".to_string());
        }
    } else if let Some((_, p_str)) = host_port.rsplit_once(':') {
        let p = p_str
            .parse::<u16>()
            .map_err(|_| format!("Invalid port in byond:// address: '{p_str}'"))?;
        if p == 0 {
            return Err("Port 0 is not allowed in byond:// address".to_string());
        }
        Some(p)
    } else {
        None
    };

    let canonical_raw = match explicit_port {
        Some(p) => format!("byond://{host}:{p}"),
        None => format!("byond://{host}"),
    };
    let port = explicit_port.or(Some(1337));
    Ok(ParsedAddress::Byond {
        host,
        port,
        raw: canonical_raw,
    })
}

/// Parse user-entered addresses supporting `dmrun://`, `dmruns://`, `dmrun://connect?url=...`,
/// `https://`, `http://`, `ws://`, `wss://`, `byond://host:port`, `byond://BYOND.world.<id>`,
/// and bare host[:port][/path].
pub fn parse_address(input: &str) -> Result<ParsedAddress, String> {
    let mut current = input.trim().to_string();
    if current.is_empty() {
        return Err("Address cannot be empty".to_string());
    }

    // Unwrap up to 2 layers of `dmrun://connect?url=...` / `dmrun://connect?address=...`.
    for _ in 0..2 {
        if let Some(unwrapped) = unwrap_dmrun_connect_deep_link(&current) {
            current = unwrapped;
        } else {
            break;
        }
    }

    let raw = current.trim();
    if raw.is_empty() {
        return Err("Address cannot be empty".to_string());
    }

    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("byond://") {
        return parse_byond_address(raw);
    }

    let (normalized, secure) = if let Some(rest) = strip_scheme_ci(raw, "dmruns://") {
        (format!("https://{rest}"), true)
    } else if let Some(rest) = strip_scheme_ci(raw, "dmrun://") {
        let is_local = is_local_host_prefix(rest);
        let scheme = if is_local { "http" } else { "https" };
        (format!("{scheme}://{rest}"), !is_local)
    } else if let Some(rest) = strip_scheme_ci(raw, "wss://") {
        (format!("https://{rest}"), true)
    } else if let Some(rest) = strip_scheme_ci(raw, "ws://") {
        (format!("http://{rest}"), false)
    } else if lower.starts_with("https://") {
        (raw.to_string(), true)
    } else if lower.starts_with("http://") {
        (raw.to_string(), false)
    } else {
        let is_local = is_local_host_prefix(raw);
        let scheme = if is_local { "http" } else { "https" };
        (format!("{scheme}://{raw}"), !is_local)
    };

    let mut url = Url::parse(&normalized).map_err(|e| format!("Invalid server URL: {e}"))?;
    let host = url
        .host_str()
        .ok_or_else(|| "Server URL is missing a host".to_string())?
        .to_string();

    let ws_port_override = url.query_pairs().find_map(|(k, v)| {
        if k == "ws" {
            v.parse::<u16>().ok()
        } else {
            None
        }
    });

    // Preserve directory mount path, strip query & fragment, always end with `/`.
    let path = normalize_mount_path(url.path());
    url.set_query(None);
    url.set_fragment(None);
    url.set_path(&path);

    let http_base = url.to_string();
    let mut ws_url = url.clone();
    let _ = ws_url.set_scheme(if secure { "wss" } else { "ws" });
    let ws_base = ws_url.to_string();

    let display_host = match url.port() {
        Some(p) => {
            if path == "/" {
                format!("{host}:{p}")
            } else {
                format!("{host}:{p}{}", path.trim_end_matches('/'))
            }
        }
        None => {
            if path == "/" {
                host
            } else {
                format!("{host}{}", path.trim_end_matches('/'))
            }
        }
    };

    Ok(ParsedAddress::Dmrun(ServerEndpoint {
        http_base,
        ws_base,
        ws_port_override,
        display_host,
        secure,
    }))
}

fn strip_scheme_ci<'a>(input: &'a str, scheme: &str) -> Option<&'a str> {
    if input.get(..scheme.len())?.eq_ignore_ascii_case(scheme) {
        Some(&input[scheme.len()..])
    } else {
        None
    }
}

fn is_local_host_prefix(s: &str) -> bool {
    let authority = s.split('/').next().unwrap_or("");
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    host == "localhost"
        || host == "127.0.0.1"
        || host.starts_with("192.168.")
        || host.starts_with("10.")
        || authority.starts_with("[::1]")
        || authority.contains(':') && !authority.ends_with(":443")
}

fn normalize_mount_path(path: &str) -> String {
    if path.is_empty() || path == "/" {
        return "/".to_string();
    }
    let clean = if path.ends_with("/index.html") {
        &path[..path.len() - "index.html".len()]
    } else {
        path
    };
    if clean.ends_with('/') {
        clean.to_string()
    } else {
        format!("{clean}/")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_byond_host_port_and_world_ref_and_unwraps_dmrun_connect() {
        assert_eq!(
            parse_address("byond://play.tgstation13.org:1337").unwrap(),
            ParsedAddress::Byond {
                host: "play.tgstation13.org".to_string(),
                port: Some(1337),
                raw: "byond://play.tgstation13.org:1337".to_string(),
            }
        );

        assert_eq!(
            parse_address("byond://classic.example:80").unwrap(),
            ParsedAddress::Byond {
                host: "classic.example".to_string(),
                port: Some(80),
                raw: "byond://classic.example:80".to_string(),
            }
        );

        assert_eq!(
            parse_address("BYOND://byond.world.123456/").unwrap(),
            ParsedAddress::Byond {
                host: "BYOND.world.123456".to_string(),
                port: None,
                raw: "byond://BYOND.world.123456".to_string(),
            }
        );

        assert_eq!(
            parse_address("dmrun://connect?url=byond%3A%2F%2F198.51.100.10%3A7777&title=Test")
                .unwrap(),
            ParsedAddress::Byond {
                host: "198.51.100.10".to_string(),
                port: Some(7777),
                raw: "byond://198.51.100.10:7777".to_string(),
            }
        );

        assert_eq!(
            parse_address("dmrun://connect?address=byond://BYOND.world.98765").unwrap(),
            ParsedAddress::Byond {
                host: "BYOND.world.98765".to_string(),
                port: None,
                raw: "byond://BYOND.world.98765".to_string(),
            }
        );

        assert!(matches!(
            parse_address("dmrun://connect?url=https%3A%2F%2Fstation.example%2Fplay%2F").unwrap(),
            ParsedAddress::Dmrun(ep) if ep.http_base == "https://station.example/play/"
        ));

        assert!(parse_address("byond://").is_err());
        assert!(parse_address("byond://:8382").is_err());
        assert!(parse_address("byond://[::1]:0").is_err());
        assert!(parse_address("byond://host:0").is_err());
    }

    #[test]
    fn loopback_bridge_token_registry_attaches_ws_token_and_cleans_up() {
        let ep = ServerEndpoint::loopback_bridge(45123, "BYOND.world.42".to_string());
        assert!(ep.bridge_token().is_none());
        register_loopback_bridge_token(&ep.http_base, "0123456789abcdef0123456789abcdef");
        assert_eq!(
            ep.bridge_token().as_deref(),
            Some("0123456789abcdef0123456789abcdef")
        );
        let ws_url = ep.ws_url(&WsConnectOptions::default()).unwrap();
        assert!(ws_url
            .query()
            .unwrap()
            .contains("token=0123456789abcdef0123456789abcdef"));
        unregister_loopback_bridge_token(&ep.http_base);
        assert!(ep.bridge_token().is_none());
    }

    #[test]
    fn ws_url_syncs_sight_shade_query_param_while_preserving_sight_turf() {
        let ep = match parse_address("https://station.example.org/play").unwrap() {
            ParsedAddress::Dmrun(ep) => ep,
            other => panic!("expected Dmrun, got {other:?}"),
        };
        let on_url = ep
            .ws_url(&WsConnectOptions {
                sight_shade: true,
                ..WsConnectOptions::default()
            })
            .unwrap();
        assert!(on_url.as_str().contains("sight=shade"));
        assert!(on_url.as_str().contains("sight_turf=1"));

        let off_url = ep
            .ws_url(&WsConnectOptions {
                sight_shade: false,
                ..WsConnectOptions::default()
            })
            .unwrap();
        assert!(!off_url.as_str().contains("sight=shade"));
        assert!(off_url.as_str().contains("sight_turf=1"));
    }
}
