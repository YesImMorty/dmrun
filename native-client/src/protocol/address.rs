use url::Url;

/// Parsed destination from the Quick-Connect bar or CLI argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedAddress {
    /// Standard DMRun HTTP(S)/WS(S) server endpoint (preserving reverse-proxy mount paths).
    Dmrun(ServerEndpoint),
    /// Native BYOND DreamDaemon address (`byond://host:port`), flagged for bridge/native path.
    Byond { host: String, port: u16, raw: String },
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
        }
    }
}

impl ServerEndpoint {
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
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("ext2", "1");
            if let Some(session) = opts.session.as_deref().filter(|s| !s.is_empty()) {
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
                q.append_pair("sight_turf", "1");
            }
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

/// Parse user-entered addresses supporting `dmrun://`, `dmruns://`, `https://`, `http://`,
/// `ws://`, `wss://`, `byond://`, and bare host[:port][/path].
pub fn parse_address(input: &str) -> Result<ParsedAddress, String> {
    let raw = input.trim();
    if raw.is_empty() {
        return Err("Address cannot be empty".to_string());
    }

    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("byond://") {
        let rest = &raw[8..];
        let host_port = rest.split(['/', '?', '#']).next().unwrap_or("").trim();
        if host_port.is_empty() {
            return Err("Missing host in byond:// address".to_string());
        }
        let parsed = Url::parse(&format!("http://{host_port}"))
            .map_err(|e| format!("Invalid byond:// address: {e}"))?;
        let host = parsed
            .host_str()
            .ok_or_else(|| "Missing host in byond:// address".to_string())?
            .to_string();
        // The HTTP URL parser validates the authority but drops explicit :80.
        // Preserve the BYOND port. A bracketed IPv6 host ends in ']' without one.
        let port = host_port.rsplit_once(':')
            .and_then(|(_, suffix)| suffix.parse::<u16>().ok())
            .unwrap_or(1337);
        return Ok(ParsedAddress::Byond {
            host,
            port,
            raw: raw.to_string(),
        });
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
