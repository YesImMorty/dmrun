//! Directory configuration, registration, token persistence and heartbeat workers.
use super::*;

pub const DEFAULT_HUB_URL: &str = "https://dmrun.org";
pub const DEFAULT_HUB_TOKEN_FILE: &str = "data/dmrun-hub-token.json";
const DEFAULT_HUB_HEARTBEAT_SECS: u64 = 45;
const HUB_HEARTBEAT_TTL_MS: u64 = 180_000;
const HUB_HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(5);
const HUB_CLAIM_TIMEOUT: Duration = Duration::from_secs(10);
const HUB_HEARTBEAT_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

/// Configuration for outbound `POST <hub>/api/v1/servers/heartbeat` and automatic
/// one-click `POST <hub>/api/v1/servers/claim` registration matching `services/cf-hub`
/// directory JSON schema v1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubHeartbeatConfig {
    pub hub_base_url: String,
    pub claim_url: String,
    pub heartbeat_url: String,
    pub token: Option<String>,
    pub token_file: PathBuf,
    pub token_file_display: String,
    pub server_id: String,
    pub server_name: Option<String>,
    pub public_url: String,
    pub public_url_is_fallback: bool,
    pub web_url: Option<String>,
    pub tagline: String,
    pub banner_url: Option<String>,
    pub banner_urls: Vec<String>,
    pub banner_rotate_secs: Option<u64>,
    pub codebase: String,
    pub language: String,
    pub tags: Vec<String>,
    pub max_players: u64,
    pub auth_mode: String,
    pub pubkey_auth: bool,
    pub sso_label: Option<String>,
    pub interval: Duration,
    pub ttl_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HubCliArg {
    Auto,
    Url(String),
}

pub(crate) fn parse_hub_cli_args(args: &[String]) -> Vec<HubCliArg> {
    let mut results = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--hub" {
            if let Some(next) = args.get(i + 1) {
                let is_val = !next.starts_with('-')
                    && (next.eq_ignore_ascii_case("auto")
                        || next.starts_with("http://")
                        || next.starts_with("https://")
                        || !next.ends_with(".dme"));
                if is_val {
                    for part in next.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                        if part.eq_ignore_ascii_case("auto") {
                            results.push(HubCliArg::Auto);
                        } else {
                            results.push(HubCliArg::Url(part.to_owned()));
                        }
                    }
                    i += 2;
                    continue;
                }
            }
            results.push(HubCliArg::Auto);
        } else if let Some(val) = arg.strip_prefix("--hub=") {
            let trimmed = val.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
                results.push(HubCliArg::Auto);
            } else {
                for part in trimmed.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    if part.eq_ignore_ascii_case("auto") {
                        results.push(HubCliArg::Auto);
                    } else {
                        results.push(HubCliArg::Url(part.to_owned()));
                    }
                }
            }
        }
        i += 1;
    }
    results
}

fn split_csv_urls(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn cli_flag_value(args: &[String], flag: &str) -> anyhow::Result<Option<String>> {
    let prefix = format!("{flag}=");
    for (i, arg) in args.iter().enumerate() {
        if arg == flag {
            let val = args
                .get(i + 1)
                .filter(|v| !v.starts_with("--"))
                .ok_or_else(|| anyhow::anyhow!("{flag} requires a value"))?;
            return Ok(Some(val.clone()));
        }
        if let Some(val) = arg.strip_prefix(&prefix) {
            if val.trim().is_empty() {
                anyhow::bail!("{flag} requires a non-empty value");
            }
            return Ok(Some(val.to_owned()));
        }
    }
    Ok(None)
}

/// Normalize a Hub base URL (or full heartbeat URL) to `<origin>[/subpath]/api/v1/servers/heartbeat`.
pub fn normalize_hub_heartbeat_url(raw: &str) -> anyhow::Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 512
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
        || !(trimmed.starts_with("http://") || trimmed.starts_with("https://"))
    {
        anyhow::bail!("invalid Hub URL '{trimmed}' (expected http:// or https:// URL)");
    }
    let mut parsed = url::Url::parse(trimmed)
        .map_err(|e| anyhow::anyhow!("invalid Hub URL '{trimmed}': {e}"))?;
    if !parsed.has_host() || !parsed.username().is_empty() || parsed.password().is_some() {
        anyhow::bail!("invalid Hub URL '{trimmed}' (must have a host and no embedded credentials)");
    }
    parsed.set_query(None);
    parsed.set_fragment(None);
    let clean_path = parsed.path().trim_end_matches('/');
    let next_path = if clean_path.ends_with("/api/v1/servers/heartbeat") {
        clean_path.to_owned()
    } else if clean_path.ends_with("/api/v1/servers/claim") {
        format!(
            "{}/heartbeat",
            clean_path.trim_end_matches("/claim")
        )
    } else if clean_path.ends_with("/api/v1/servers") {
        format!("{clean_path}/heartbeat")
    } else if clean_path.is_empty() {
        "/api/v1/servers/heartbeat".to_owned()
    } else {
        format!("{clean_path}/api/v1/servers/heartbeat")
    };
    parsed.set_path(&next_path);
    Ok(parsed.to_string())
}

pub fn hub_claim_url_from_heartbeat(heartbeat_url: &str) -> String {
    if let Some(prefix) = heartbeat_url.strip_suffix("/heartbeat") {
        format!("{prefix}/claim")
    } else {
        format!("{}/api/v1/servers/claim", heartbeat_url.trim_end_matches('/'))
    }
}

pub fn hub_base_url_from_heartbeat(heartbeat_url: &str) -> String {
    heartbeat_url
        .strip_suffix("/api/v1/servers/heartbeat")
        .unwrap_or_else(|| heartbeat_url.trim_end_matches('/'))
        .to_owned()
}

fn is_valid_hub_server_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    (2..=64).contains(&bytes.len())
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Derive a CF Hub compatible server ID matching `^[a-zA-Z0-9][a-zA-Z0-9._-]{1,63}$`.
pub fn sanitize_hub_server_id(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(64));
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_') {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 64 {
            break;
        }
    }
    let trimmed = out.trim_matches('-').to_owned();
    if is_valid_hub_server_id(&trimmed) {
        trimmed
    } else if !trimmed.is_empty() && trimmed.as_bytes()[0].is_ascii_alphanumeric() {
        format!("srv-{trimmed}")
    } else {
        format!("srv-{}", trimmed.trim_start_matches(|c: char| !c.is_ascii_alphanumeric()))
            .trim_end_matches('-')
            .to_owned()
    }
}

impl HubHeartbeatConfig {
    /// Resolve all configured Federated Multi-Hub heartbeat configs from CLI args +
    /// environment variables + `dmrun.toml` + active auth config.
    /// Precedence: CLI flags > Environment variables > `dmrun.toml`/`config.toml` > defaults.
    pub fn from_args_env_and_toml_all(
        args: &[String],
        http_port: u16,
        dme_dir: &Path,
        dme_stem: &str,
        auth_cfg: &serde_json::Value,
        toml_cfg: &crate::DmrunTomlConfig,
        env_hub_url_snapshot: Option<String>,
    ) -> anyhow::Result<Vec<Self>> {
        Self::from_sources_with_toml_all(
            args,
            |key| {
                if key == "DMRUN_HUB_URL" {
                    env_hub_url_snapshot.clone()
                } else {
                    crate::settings::env_var(key).ok()
                }
            },
            http_port,
            dme_dir,
            dme_stem,
            auth_cfg,
            toml_cfg,
        )
    }

    /// Build the primary Hub heartbeat config from CLI args + environment variables + `dmrun.toml`.
    /// Precedence: CLI flags > Environment variables > `dmrun.toml`/`config.toml` > defaults.
    #[allow(dead_code)]
    pub fn from_args_env_and_toml(
        args: &[String],
        http_port: u16,
        dme_dir: &Path,
        dme_stem: &str,
        auth_cfg: &serde_json::Value,
        toml_cfg: &crate::DmrunTomlConfig,
        env_hub_url_snapshot: Option<String>,
    ) -> anyhow::Result<Option<Self>> {
        Ok(Self::from_args_env_and_toml_all(
            args,
            http_port,
            dme_dir,
            dme_stem,
            auth_cfg,
            toml_cfg,
            env_hub_url_snapshot,
        )?
        .into_iter()
        .next())
    }

    /// Build Hub heartbeat config from CLI args + environment variables + active auth config.
    /// Returns `Ok(None)` when neither `--hub` nor `DMRUN_HUB_URL`/`DMRUN_HUB_URLS` is set.
    #[allow(dead_code)]
    pub fn from_args_and_env(
        args: &[String],
        http_port: u16,
        dme_stem: &str,
        auth_cfg: &serde_json::Value,
    ) -> anyhow::Result<Option<Self>> {
        let default_toml = crate::DmrunTomlConfig::default();
        Ok(Self::from_sources_with_toml_all(
            args,
            |key| crate::settings::env_var(key).ok(),
            http_port,
            Path::new("."),
            dme_stem,
            auth_cfg,
            &default_toml,
        )?
        .into_iter()
        .next())
    }

    #[cfg(test)]
    pub(crate) fn from_sources(
        args: &[String],
        lookup: impl FnMut(&str) -> Option<String>,
        http_port: u16,
        dme_stem: &str,
        auth_cfg: &serde_json::Value,
    ) -> anyhow::Result<Option<Self>> {
        let default_toml = crate::DmrunTomlConfig::default();
        Self::from_sources_with_toml(
            args,
            lookup,
            http_port,
            Path::new("."),
            dme_stem,
            auth_cfg,
            &default_toml,
        )
    }

    #[cfg(test)]
    pub(crate) fn from_sources_with_toml(
        args: &[String],
        lookup: impl FnMut(&str) -> Option<String>,
        http_port: u16,
        dme_dir: &Path,
        dme_stem: &str,
        auth_cfg: &serde_json::Value,
        toml_cfg: &crate::DmrunTomlConfig,
    ) -> anyhow::Result<Option<Self>> {
        Ok(Self::from_sources_with_toml_all(
            args, lookup, http_port, dme_dir, dme_stem, auth_cfg, toml_cfg,
        )?
        .into_iter()
        .next())
    }

    pub(crate) fn from_sources_with_toml_all(
        args: &[String],
        mut lookup: impl FnMut(&str) -> Option<String>,
        http_port: u16,
        dme_dir: &Path,
        dme_stem: &str,
        auth_cfg: &serde_json::Value,
        toml_cfg: &crate::DmrunTomlConfig,
    ) -> anyhow::Result<Vec<Self>> {
        let non_empty = |val: Option<String>| {
            val.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
        };

        if args.iter().any(|a| a == "--no-hub") {
            return Ok(Vec::new());
        }

        let mut env_hub_urls = Vec::new();
        if let Some(raw) = non_empty(lookup("DMRUN_HUB_URLS")) {
            env_hub_urls.extend(split_csv_urls(&raw));
        }
        if let Some(raw) = non_empty(lookup("DMRUN_HUB_URL")) {
            env_hub_urls.extend(split_csv_urls(&raw));
        }
        let env_hub_enabled = non_empty(lookup("DMRUN_HUB_ENABLED")).and_then(|v| {
            if matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on") {
                Some(true)
            } else if matches!(v.to_ascii_lowercase().as_str(), "0" | "false" | "no" | "off") {
                Some(false)
            } else {
                None
            }
        });
        let toml_hub_urls = toml_cfg.hub.configured_urls();

        let resolve_auto_url = |raw: &str| -> String {
            if raw.eq_ignore_ascii_case("auto") {
                DEFAULT_HUB_URL.to_owned()
            } else {
                raw.to_owned()
            }
        };

        let cli_hub_args = parse_hub_cli_args(args);
        let mut raw_hubs: Vec<String> = Vec::new();
        if !cli_hub_args.is_empty() {
            for cli_arg in cli_hub_args {
                match cli_arg {
                    HubCliArg::Url(u) => raw_hubs.push(resolve_auto_url(&u)),
                    HubCliArg::Auto => {
                        let non_auto_env: Vec<String> = env_hub_urls
                            .iter()
                            .filter(|v| !v.eq_ignore_ascii_case("auto"))
                            .cloned()
                            .collect();
                        if !non_auto_env.is_empty() {
                            raw_hubs.extend(non_auto_env);
                        } else if !toml_hub_urls.is_empty() {
                            raw_hubs.extend(toml_hub_urls.iter().map(|u| resolve_auto_url(u)));
                        } else {
                            raw_hubs.push(DEFAULT_HUB_URL.to_owned());
                        }
                    }
                }
            }
        } else if !env_hub_urls.is_empty() {
            raw_hubs.extend(env_hub_urls.iter().map(|u| resolve_auto_url(u)));
        } else if env_hub_enabled == Some(true) {
            if !toml_hub_urls.is_empty() {
                raw_hubs.extend(toml_hub_urls.iter().map(|u| resolve_auto_url(u)));
            } else {
                raw_hubs.push(DEFAULT_HUB_URL.to_owned());
            }
        } else if env_hub_enabled == Some(false) {
            return Ok(Vec::new());
        } else if toml_cfg.hub.is_enabled() {
            if !toml_hub_urls.is_empty() {
                raw_hubs.extend(toml_hub_urls.iter().map(|u| resolve_auto_url(u)));
            } else {
                raw_hubs.push(DEFAULT_HUB_URL.to_owned());
            }
        } else {
            return Ok(Vec::new());
        }

        let mut normalized_hubs: Vec<(String, String, String)> = Vec::new();
        for raw_hub in raw_hubs {
            let heartbeat_url = normalize_hub_heartbeat_url(&raw_hub)?;
            if normalized_hubs
                .iter()
                .any(|(_, _, hb)| hb.eq_ignore_ascii_case(&heartbeat_url))
            {
                continue;
            }
            let claim_url = hub_claim_url_from_heartbeat(&heartbeat_url);
            let hub_base_url = hub_base_url_from_heartbeat(&heartbeat_url);
            normalized_hubs.push((hub_base_url, claim_url, heartbeat_url));
        }
        if normalized_hubs.is_empty() {
            return Ok(Vec::new());
        }

        let token = match cli_flag_value(args, "--hub-token")? {
            Some(v) => non_empty(Some(v)),
            None => non_empty(lookup("DMRUN_HUB_HEARTBEAT_SECRET"))
                .or_else(|| non_empty(lookup("DMRUN_HUB_TOKEN")))
                .or_else(|| non_empty(toml_cfg.hub.token.clone())),
        };

        let token_file_raw = match cli_flag_value(args, "--hub-token-file")? {
            Some(v) => non_empty(Some(v)),
            None => non_empty(lookup("DMRUN_HUB_TOKEN_FILE"))
                .or_else(|| non_empty(toml_cfg.hub.token_file.clone())),
        }
        .unwrap_or_else(|| DEFAULT_HUB_TOKEN_FILE.to_owned());
        let token_file_path = PathBuf::from(&token_file_raw);
        let token_file = if token_file_path.is_absolute() {
            token_file_path
        } else {
            dme_dir.join(&token_file_path)
        };

        let server_name = match cli_flag_value(args, "--server-name")? {
            Some(v) => non_empty(Some(v)),
            None => non_empty(lookup("DMRUN_SERVER_NAME"))
                .or_else(|| non_empty(toml_cfg.server.name.clone())),
        };

        let explicit_id = match cli_flag_value(args, "--server-id")? {
            Some(v) => non_empty(Some(v)),
            None => non_empty(lookup("DMRUN_SERVER_ID"))
                .or_else(|| non_empty(toml_cfg.server.id.clone())),
        };
        let server_id = if let Some(id) = explicit_id {
            anyhow::ensure!(
                is_valid_hub_server_id(&id),
                "invalid server id '{id}' (must match ^[a-zA-Z0-9][a-zA-Z0-9._-]{{1,63}}$)"
            );
            id
        } else {
            let seed = server_name
                .as_deref()
                .filter(|s| s.chars().any(|c| c.is_ascii_alphanumeric()))
                .unwrap_or(dme_stem);
            let derived = sanitize_hub_server_id(seed);
            if is_valid_hub_server_id(&derived) {
                derived
            } else {
                format!("dmrun-{http_port}")
            }
        };

        let explicit_public_url = match cli_flag_value(args, "--public-url")? {
            Some(v) => non_empty(Some(v)),
            None => non_empty(lookup("DMRUN_PUBLIC_URL"))
                .or_else(|| non_empty(lookup("DMRUN_SERVER_ADDRESS")))
                .or_else(|| non_empty(toml_cfg.server.public_url.clone())),
        };
        let (public_url, public_url_is_fallback) = match explicit_public_url {
            Some(u) => (validate_public_http_url(&u, "--public-url")?, false),
            None => (format!("http://127.0.0.1:{http_port}/"), true),
        };

        let explicit_web_url = match cli_flag_value(args, "--web-url")? {
            Some(v) => non_empty(Some(v)),
            None => non_empty(lookup("DMRUN_WEB_URL"))
                .or_else(|| non_empty(lookup("DMRUN_SERVER_WEB_URL")))
                .or_else(|| non_empty(toml_cfg.server.web_url.clone())),
        };
        let web_url = match explicit_web_url {
            Some(u) => Some(validate_public_http_url(&u, "--web-url")?),
            None => None,
        };

        let tagline = non_empty(lookup("DMRUN_SERVER_TAGLINE"))
            .or_else(|| non_empty(toml_cfg.server.tagline.clone()))
            .unwrap_or_default();
        let env_banner_url = non_empty(lookup("DMRUN_SERVER_BANNER_URL"));
        let env_banner_urls = non_empty(lookup("DMRUN_SERVER_BANNER_URLS"))
            .map(|raw| parse_banner_url_list(&raw))
            .unwrap_or_default();
        let (raw_banner_url, raw_banner_urls) =
            if env_banner_url.is_some() || !env_banner_urls.is_empty() {
                (env_banner_url, env_banner_urls)
            } else {
                (
                    non_empty(toml_cfg.server.banner_url.clone()),
                    toml_cfg.server.banner_urls.clone(),
                )
            };
        let validated_banner_url = match raw_banner_url {
            Some(u) => Some(validate_public_http_url(&u, "banner_url")?),
            None => None,
        };
        let mut validated_banner_urls = Vec::with_capacity(raw_banner_urls.len());
        for u in raw_banner_urls {
            let trimmed = u.trim();
            if trimmed.is_empty() {
                continue;
            }
            validated_banner_urls.push(validate_public_http_url(trimmed, "banner_urls")?);
        }
        let (banner_url, banner_urls) =
            normalize_banner_urls(validated_banner_url, validated_banner_urls);
        let banner_rotate_secs = non_empty(lookup("DMRUN_SERVER_BANNER_ROTATE_SECS"))
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&n| n > 0)
            .or_else(|| toml_cfg.server.banner_rotate_secs.filter(|&n| n > 0));
        let codebase = non_empty(lookup("DMRUN_SERVER_CODEBASE"))
            .or_else(|| non_empty(toml_cfg.server.codebase.clone()))
            .unwrap_or_else(|| "unknown".into());
        let language = non_empty(lookup("DMRUN_SERVER_LANGUAGE"))
            .or_else(|| non_empty(toml_cfg.server.language.clone()))
            .unwrap_or_else(|| "en".into());
        let tags: Vec<String> = match non_empty(lookup("DMRUN_SERVER_TAGS")) {
            Some(raw) => raw
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 32)
                .take(12)
                .map(str::to_owned)
                .collect(),
            None => toml_cfg
                .server
                .tags
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty() && s.len() <= 32)
                .take(12)
                .map(str::to_owned)
                .collect(),
        };

        let cli_max_players = cli_flag_value(args, "--max-players")?
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|&n| n > 0);
        let env_max_players = non_empty(lookup("DMRUN_SERVER_MAX_PLAYERS"))
            .or_else(|| non_empty(lookup("DMRUN_MAX_PLAYERS")))
            .and_then(|v| v.parse::<u64>().ok());
        let max_players = cli_max_players
            .or(env_max_players)
            .or(toml_cfg.server.max_players)
            .unwrap_or(0);

        let auth_mode = auth_cfg
            .get("mode")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("legacy")
            .to_owned();
        let pubkey_auth = auth_cfg
            .get("pubkey_auth")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let sso_label = non_empty(lookup("DMRUN_SSO_LABEL"))
            .or_else(|| non_empty(lookup("DMRUN_SSO_FEEDBACK_LABEL")))
            .or_else(|| {
                auth_cfg
                    .get("sso")
                    .and_then(|s| s.get("label"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            })
            .or_else(|| non_empty(toml_cfg.sso.label.clone()));

        let heartbeat_secs = non_empty(lookup("DMRUN_HUB_HEARTBEAT_SECS"))
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&n| n > 0)
            .or_else(|| toml_cfg.hub.heartbeat_secs.filter(|&n| n > 0))
            .unwrap_or(DEFAULT_HUB_HEARTBEAT_SECS)
            .clamp(5, 240);

        let out = normalized_hubs
            .into_iter()
            .map(|(hub_base_url, claim_url, heartbeat_url)| Self {
                hub_base_url,
                claim_url,
                heartbeat_url,
                token: token.clone(),
                token_file: token_file.clone(),
                token_file_display: token_file_raw.clone(),
                server_id: server_id.clone(),
                server_name: server_name.clone(),
                public_url: public_url.clone(),
                public_url_is_fallback,
                web_url: web_url.clone(),
                tagline: tagline.clone(),
                banner_url: banner_url.clone(),
                banner_urls: banner_urls.clone(),
                banner_rotate_secs,
                codebase: codebase.clone(),
                language: language.clone(),
                tags: tags.clone(),
                max_players,
                auth_mode: auth_mode.clone(),
                pubkey_auth,
                sso_label: sso_label.clone(),
                interval: Duration::from_secs(heartbeat_secs),
                ttl_ms: HUB_HEARTBEAT_TTL_MS,
            })
            .collect();

        Ok(out)
    }

    /// Resolve the browser-playable `web_url` advertised in Hub claim & heartbeat payloads:
    /// prefers explicit `--web-url`/`DMRUN_WEB_URL`/`[server].web_url`, otherwise defaults to
    /// `public_url` when a non-fallback `http(s)://` address is configured.
    pub fn effective_web_url(&self) -> Option<&str> {
        if let Some(u) = self.web_url.as_deref() {
            return Some(u);
        }
        if !self.public_url_is_fallback
            && (self.public_url.starts_with("http://") || self.public_url.starts_with("https://"))
        {
            return Some(self.public_url.as_str());
        }
        None
    }

    pub(crate) fn active_banner_url_at(&self, unix_secs: u64) -> Option<&str> {
        if self.banner_urls.len() > 1 {
            if let Some(rotate) = self.banner_rotate_secs.filter(|&n| n > 0) {
                let idx = ((unix_secs / rotate) as usize) % self.banner_urls.len();
                return Some(self.banner_urls[idx].as_str());
            }
        }
        self.banner_url.as_deref()
    }

    pub(crate) fn active_banner_url(&self) -> Option<&str> {
        self.active_banner_url_at(current_unix_secs())
    }

    pub(crate) fn with_live_branding(&self, branding: &ServerBranding) -> Self {
        let mut next = self.clone();
        next.server_name = branding.name.clone();
        next.tagline = branding.tagline.clone().unwrap_or_default();
        next.banner_url = branding.banner_url.clone();
        next.banner_urls = branding.banner_urls.clone();
        next.banner_rotate_secs = branding.banner_rotate_secs.filter(|&n| n > 0);
        next.codebase = branding
            .codebase
            .clone()
            .unwrap_or_else(|| "unknown".into());
        next.language = branding.language.clone().unwrap_or_else(|| "en".into());
        next.tags = branding
            .tags
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty() && s.chars().count() <= 32)
            .take(12)
            .map(str::to_owned)
            .collect();
        next
    }

    pub(crate) fn build_claim_payload(&self, live_name: Option<&str>, players: u64) -> serde_json::Value {
        let resolved_name = self
            .server_name
            .as_deref()
            .or_else(|| live_name.map(str::trim).filter(|s| !s.is_empty()))
            .unwrap_or(self.server_id.as_str());
        let mut payload = serde_json::json!({
            "id": self.server_id,
            "name": resolved_name,
            "address": self.public_url,
            "web_url": self.effective_web_url(),
            "tagline": self.tagline,
            "banner_url": self.active_banner_url(),
            "codebase": self.codebase,
            "language": self.language,
            "tags": self.tags,
            "players": players,
            "max_players": self.max_players,
            "auth_mode": self.auth_mode,
            "pubkey_auth": self.pubkey_auth,
            "sso_label": self.sso_label,
        });
        if !self.banner_urls.is_empty() {
            if let Some(obj) = payload.as_object_mut() {
                obj.insert("banner_urls".into(), serde_json::json!(self.banner_urls));
            }
        }
        payload
    }

    pub(crate) fn build_payload(&self, live_name: Option<&str>, players: u64, online: bool) -> serde_json::Value {
        let resolved_name = self
            .server_name
            .as_deref()
            .or_else(|| live_name.map(str::trim).filter(|s| !s.is_empty()))
            .unwrap_or(self.server_id.as_str());
        let mut payload = serde_json::json!({
            "id": self.server_id,
            "name": resolved_name,
            "address": self.public_url,
            "web_url": self.effective_web_url(),
            "tagline": self.tagline,
            "banner_url": self.active_banner_url(),
            "codebase": self.codebase,
            "language": self.language,
            "tags": self.tags,
            "players": players,
            "max_players": self.max_players,
            "auth_mode": self.auth_mode,
            "pubkey_auth": self.pubkey_auth,
            "sso_label": self.sso_label,
            "online": online,
            "ttl_ms": self.ttl_ms,
        });
        if !self.banner_urls.is_empty() {
            if let Some(obj) = payload.as_object_mut() {
                obj.insert("banner_urls".into(), serde_json::json!(self.banner_urls));
            }
        }
        payload
    }
}

static HUB_TOKEN_FILE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct HubTokenStore {
    schema_version: u32,
    #[serde(default)]
    tokens: std::collections::BTreeMap<String, HubTokenEntry>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
struct HubTokenEntry {
    hub_url: String,
    server_id: String,
    server_token: String,
    claimed_at: u64,
}

fn hub_token_store_key(hub_base_url: &str, server_id: &str) -> String {
    format!("{}|{}", hub_base_url.trim_end_matches('/'), server_id)
}

pub(crate) fn load_cached_hub_token(
    token_file: &Path,
    hub_base_url: &str,
    server_id: &str,
) -> Option<String> {
    let _guard = HUB_TOKEN_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let raw = std::fs::read_to_string(token_file).ok()?;
    let store: HubTokenStore = serde_json::from_str(&raw).ok()?;
    let key = hub_token_store_key(hub_base_url, server_id);
    store
        .tokens
        .get(&key)
        .map(|entry| entry.server_token.trim().to_owned())
        .filter(|tok| !tok.is_empty())
}

pub(crate) fn save_cached_hub_token(
    token_file: &Path,
    hub_base_url: &str,
    server_id: &str,
    server_token: &str,
) -> anyhow::Result<()> {
    let _guard = HUB_TOKEN_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut store: HubTokenStore = std::fs::read_to_string(token_file)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    store.schema_version = 1;
    let claimed_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let key = hub_token_store_key(hub_base_url, server_id);
    store.tokens.insert(
        key,
        HubTokenEntry {
            hub_url: hub_base_url.trim_end_matches('/').to_owned(),
            server_id: server_id.to_owned(),
            server_token: server_token.to_owned(),
            claimed_at,
        },
    );

    let mut serialized = serde_json::to_vec_pretty(&store)?;
    serialized.push(b'\n');
    dmrun_core::persistence::replace_private(token_file, &serialized)?;
    Ok(())
}

#[derive(Default)]
pub(super) struct HubControlState {
    pub(super) stop: bool,
    pub(super) wake_seq: u64,
}

pub(super) type HubStop = (std::sync::Mutex<HubControlState>, std::sync::Condvar);

/// Handle to one or more background Hub heartbeat threads; sends best-effort `online: false`
/// heartbeats to every configured Hub in parallel on clean shutdown without blocking the VM tick loop.
pub struct HubHeartbeatHandle {
    stop: Arc<HubStop>,
    workers: Vec<thread::JoinHandle<()>>,
}

impl HubHeartbeatHandle {
    pub(super) fn request_stop((lock, cv): &HubStop) {
        lock.lock().unwrap().stop = true;
        cv.notify_all();
    }

    pub(super) fn request_refresh((lock, cv): &HubStop) {
        let mut st = lock.lock().unwrap();
        st.wake_seq = st.wake_seq.wrapping_add(1);
        cv.notify_all();
    }

    pub fn shutdown(&mut self) {
        Self::request_stop(&self.stop);
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

impl Drop for HubHeartbeatHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn read_live_status_snapshot(status: &ServerStatus) -> (Option<String>, u64) {
    let raw = status.lock().unwrap().clone();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
        let name = v
            .get("name")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let players = v.get("players").and_then(serde_json::Value::as_u64).unwrap_or(0);
        return (name, players);
    }
    (None, 0)
}

enum ClaimError {
    AlreadyClaimed(String),
    Transient(String),
}

fn post_hub_claim(
    agent: &ureq::Agent,
    claim_url: &str,
    payload: &serde_json::Value,
) -> std::result::Result<String, ClaimError> {
    let req = agent
        .post(claim_url)
        .set("Content-Type", "application/json")
        .set("Accept", "application/json")
        .set("Connection", "close");
    match req.send_string(&payload.to_string()) {
        Ok(resp) => {
            let body = resp
                .into_string()
                .map_err(|e| ClaimError::Transient(format!("read claim response: {e}")))?;
            let json: serde_json::Value = serde_json::from_str(&body)
                .map_err(|e| ClaimError::Transient(format!("parse claim JSON: {e}")))?;
            let token = json
                .get("server_token")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ClaimError::Transient("claim response missing server_token".into()))?;
            Ok(token.to_owned())
        }
        Err(ureq::Error::Status(409, resp)) => {
            let body = resp.into_string().unwrap_or_default();
            let brief = body.trim();
            Err(ClaimError::AlreadyClaimed(if brief.is_empty() {
                "HTTP 409 Conflict".into()
            } else {
                format!("HTTP 409: {}", &brief[..brief.floor_char_boundary(160.min(brief.len()))])
            }))
        }
        Err(ureq::Error::Status(code, resp)) => {
            let body = resp.into_string().unwrap_or_default();
            let brief = body.trim();
            Err(ClaimError::Transient(if brief.is_empty() {
                format!("HTTP {code}")
            } else {
                format!("HTTP {code}: {}", &brief[..brief.floor_char_boundary(160.min(brief.len()))])
            }))
        }
        Err(ureq::Error::Transport(err)) => Err(ClaimError::Transient(format!("transport error: {err}"))),
    }
}

fn post_hub_heartbeat(
    agent: &ureq::Agent,
    heartbeat_url: &str,
    token: Option<&str>,
    payload: &serde_json::Value,
) -> std::result::Result<u16, String> {
    use std::io::Read as _;
    let body_str = payload.to_string();
    for attempt in 0..2 {
        let mut req = agent
            .post(heartbeat_url)
            .set("Content-Type", "application/json")
            .set("Accept", "application/json")
            .set("Connection", "close");
        if let Some(tok) = token {
            req = req.set("Authorization", &format!("Bearer {tok}"));
        }
        match req.send_string(&body_str) {
            Ok(resp) => {
                let status = resp.status();
                let _ = std::io::copy(&mut resp.into_reader().take(4096), &mut std::io::sink());
                return Ok(status);
            }
            Err(ureq::Error::Status(code, resp)) => {
                let body = resp.into_string().unwrap_or_default();
                let brief = body.trim();
                return if brief.is_empty() {
                    Err(format!("HTTP {code}"))
                } else {
                    Err(format!(
                        "HTTP {code}: {}",
                        &brief[..brief.floor_char_boundary(160.min(brief.len()))]
                    ))
                };
            }
            Err(ureq::Error::Transport(err)) => {
                if attempt == 0 {
                    thread::sleep(Duration::from_millis(200));
                    continue;
                }
                return Err(format!("transport error: {err}"));
            }
        }
    }
    unreachable!()
}

fn build_hub_agent(url: &str, timeout: Duration) -> ureq::Agent {
    let is_loopback = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .is_some_and(|h| h == "localhost" || h == "127.0.0.1" || h == "::1" || h == "[::1]");
    let mut builder = ureq::AgentBuilder::new()
        .max_idle_connections(0)
        .max_idle_connections_per_host(0)
        .timeout_connect(timeout)
        .timeout_read(timeout)
        .timeout_write(timeout)
        .timeout(timeout)
        .user_agent("DMRun-Server/0.1");
    if is_loopback {
        builder = builder.try_proxy_from_env(false);
    }
    builder.build()
}

/// Spawn independent non-blocking background heartbeat/claim threads for one or more
/// federated CF Hubs. Each Hub maintains its own claimed token keyed by `(hub_url, server_id)`
/// in `cfg.token_file`, retries independently with exponential backoff, and receives a
/// best-effort `online: false` heartbeat in parallel on clean shutdown.
pub fn spawn_hub_heartbeats(
    cfgs: Vec<HubHeartbeatConfig>,
    status: ServerStatus,
) -> HubHeartbeatHandle {
    start_hub_workers(cfgs, status, Arc::new(HubStop::default()), None)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn spawn_hub_heartbeats_with_branding(
    cfgs: Vec<HubHeartbeatConfig>,
    status: ServerStatus,
    live_branding: Option<LiveServerBranding>,
) -> HubHeartbeatHandle {
    start_hub_workers(cfgs, status, Arc::new(HubStop::default()), live_branding)
}

fn start_hub_workers(
    cfgs: Vec<HubHeartbeatConfig>,
    status: ServerStatus,
    stop: Arc<HubStop>,
    live_branding: Option<LiveServerBranding>,
) -> HubHeartbeatHandle {
    if let Some(first) = cfgs.first() {
        if first.public_url_is_fallback {
            eprintln!(
                "[hub] warning: --public-url / DMRUN_PUBLIC_URL not set; advertising fallback address {}",
                first.public_url
            );
        }
    }

    let mut workers = Vec::with_capacity(cfgs.len());

    for (idx, cfg) in cfgs.into_iter().enumerate() {
        let stop_worker = Arc::clone(&stop);
        let status_worker = status.clone();
        let branding_worker = live_branding.clone();
        let thread_name = if idx == 0 {
            "dmrun-hub-heartbeat".to_owned()
        } else {
            format!("dmrun-hub-heartbeat-{}", idx + 1)
        };
        let worker = thread::Builder::new()
            .name(thread_name)
            .spawn(move || {
                run_hub_heartbeat_loop(cfg, status_worker, stop_worker, branding_worker);
            })
            .expect("spawn dmrun-hub-heartbeat thread");
        workers.push(worker);
    }

    HubHeartbeatHandle { stop, workers }
}

/// Bind only the serving world's workers to its lifecycle. Library callers
/// of spawn_hub_heartbeats still control their independent handles.
pub(crate) fn spawn_world_heartbeats(
    cfgs: Vec<HubHeartbeatConfig>,
    status: ServerStatus,
    live_branding: Option<LiveServerBranding>,
) -> HubHeartbeatHandle {
    // Register before spawning. A new thread may run after the old world
    // has already sealed admission, even if the caller saw Ready.
    let stop = Arc::new(HubStop::default());
    *probe().hub_stop.lock().unwrap() = Some(Arc::downgrade(&stop));
    if probe().phase() == ProbePhase::ShuttingDown {
        HubHeartbeatHandle::request_stop(&stop);
    }
    start_hub_workers(cfgs, status, stop, live_branding)
}

/// Spawn a single background Hub heartbeat thread (convenience wrapper around [`spawn_hub_heartbeats`]).
#[allow(dead_code)]
pub fn spawn_hub_heartbeat(cfg: HubHeartbeatConfig, status: ServerStatus) -> HubHeartbeatHandle {
    spawn_hub_heartbeats(vec![cfg], status)
}

fn run_hub_heartbeat_loop(
    cfg: HubHeartbeatConfig,
    status: ServerStatus,
    stop_worker: Arc<HubStop>,
    live_branding: Option<LiveServerBranding>,
) {
    let agent = build_hub_agent(&cfg.heartbeat_url, HUB_HEARTBEAT_TIMEOUT);
    let claim_agent = build_hub_agent(&cfg.claim_url, HUB_CLAIM_TIMEOUT);
    let mut active_token: Option<String> = cfg.token.clone();
    if active_token.is_none() {
        if let Some(cached) =
            load_cached_hub_token(&cfg.token_file, &cfg.hub_base_url, &cfg.server_id)
        {
            eprintln!(
                "[hub] loaded cached token for '{}' on {} from {}",
                cfg.server_id, cfg.hub_base_url, cfg.token_file_display
            );
            active_token = Some(cached);
        }
    }
    let mut registered_once = false;
    let mut consecutive_failures: u32 = 0;

    loop {
        // A stop can predate the first iteration or arrive while reading
        // the snapshot. Never hold this lock across a network request.
        // Snapshot wake_seq before reading live_branding so a branding refresh
        // arriving mid-request triggers an immediate follow-up heartbeat.
        let seen_wake_seq = {
            let st = stop_worker.0.lock().unwrap();
            if st.stop {
                break;
            }
            st.wake_seq
        };
        let (live_name, players) = read_live_status_snapshot(&status);
        let effective_cfg = match live_branding.as_ref() {
            Some(live) => {
                let snap = live.read().unwrap().clone();
                cfg.with_live_branding(&snap)
            }
            None => cfg.clone(),
        };
        let wait_dur = if active_token.is_none() {
            let claim_payload = effective_cfg.build_claim_payload(live_name.as_deref(), players);
            match post_hub_claim(&claim_agent, &effective_cfg.claim_url, &claim_payload) {
                Ok(server_token) => {
                    if let Err(err) = save_cached_hub_token(
                        &effective_cfg.token_file,
                        &effective_cfg.hub_base_url,
                        &effective_cfg.server_id,
                        &server_token,
                    ) {
                        eprintln!(
                            "[hub] Registered with DMRun Hub ({}) (warning: failed to save token to {}: {err})",
                            effective_cfg.hub_base_url, effective_cfg.token_file_display
                        );
                    } else {
                        eprintln!(
                            "[hub] Registered with DMRun Hub ({}) and saved token to {}",
                            effective_cfg.hub_base_url, effective_cfg.token_file_display
                        );
                    }
                    active_token = Some(server_token);
                    registered_once = true;
                    consecutive_failures = 0;
                    effective_cfg.interval
                }
                Err(ClaimError::AlreadyClaimed(err)) => {
                    consecutive_failures = consecutive_failures.saturating_add(1);
                    if consecutive_failures == 1 || consecutive_failures.is_power_of_two() {
                        eprintln!(
                            "[hub] server id '{}' is already claimed on {} ({err}); supply --hub-token / [hub].token or choose a different server id",
                            effective_cfg.server_id, effective_cfg.hub_base_url
                        );
                    }
                    effective_cfg.interval
                }
                Err(ClaimError::Transient(err)) => {
                    consecutive_failures = consecutive_failures.saturating_add(1);
                    if consecutive_failures == 1 || consecutive_failures.is_power_of_two() {
                        eprintln!(
                            "[hub] self-claim failed for '{}' at {} (attempt #{consecutive_failures}): {err}",
                            effective_cfg.server_id, effective_cfg.claim_url
                        );
                    }
                    let backoff_secs = (15u64)
                        .saturating_mul(1u64 << (consecutive_failures.saturating_sub(1).min(2)));
                    Duration::from_secs(backoff_secs).min(effective_cfg.interval)
                }
            }
        } else {
            let payload = effective_cfg.build_payload(live_name.as_deref(), players, true);
            match post_hub_heartbeat(
                &agent,
                &effective_cfg.heartbeat_url,
                active_token.as_deref(),
                &payload,
            ) {
                Ok(_) => {
                    if !registered_once {
                        eprintln!(
                            "[hub] registered server '{}' ({}) -> {}",
                            effective_cfg.server_id,
                            effective_cfg.public_url,
                            effective_cfg.heartbeat_url
                        );
                        registered_once = true;
                    } else if consecutive_failures > 0 {
                        eprintln!(
                            "[hub] heartbeat recovered for '{}' on {} after {} failure(s)",
                            effective_cfg.server_id,
                            effective_cfg.hub_base_url,
                            consecutive_failures
                        );
                    }
                    consecutive_failures = 0;
                    effective_cfg.interval
                }
                Err(err) => {
                    consecutive_failures = consecutive_failures.saturating_add(1);
                    // Log first error and exponential powers of two to avoid stderr floods.
                    if consecutive_failures == 1 || consecutive_failures.is_power_of_two() {
                        eprintln!(
                            "[hub] heartbeat failed for '{}' on {} (attempt #{consecutive_failures}): {err}",
                            effective_cfg.server_id, effective_cfg.hub_base_url
                        );
                    }
                    let backoff_secs = (15u64)
                        .saturating_mul(1u64 << (consecutive_failures.saturating_sub(1).min(2)));
                    Duration::from_secs(backoff_secs).min(effective_cfg.interval)
                }
            }
        };

        let (lock, cv) = &*stop_worker;
        let guard = lock.lock().unwrap();
        if guard.stop {
            break;
        }
        let (guard, _) = cv
            .wait_timeout_while(guard, wait_dur, |st| {
                !st.stop && st.wake_seq == seen_wake_seq
            })
            .unwrap();
        if guard.stop {
            break;
        }
    }

    // Best-effort offline announcement on clean shutdown (only when we hold a token).
    if let Some(tok) = active_token.as_deref() {
        let effective_cfg = match live_branding.as_ref() {
            Some(live) => {
                let snap = live.read().unwrap().clone();
                cfg.with_live_branding(&snap)
            }
            None => cfg.clone(),
        };
        let (live_name, _) = read_live_status_snapshot(&status);
        let offline_payload = effective_cfg.build_payload(live_name.as_deref(), 0, false);
        let shutdown_agent =
            build_hub_agent(&effective_cfg.heartbeat_url, HUB_HEARTBEAT_SHUTDOWN_TIMEOUT);
        match post_hub_heartbeat(
            &shutdown_agent,
            &effective_cfg.heartbeat_url,
            Some(tok),
            &offline_payload,
        ) {
            Ok(_) => eprintln!(
                "[hub] sent offline heartbeat for '{}' to {}",
                effective_cfg.server_id, effective_cfg.hub_base_url
            ),
            Err(err) => eprintln!(
                "[hub] best-effort offline heartbeat skipped for '{}' on {}: {err}",
                effective_cfg.server_id, effective_cfg.hub_base_url
            ),
        }
    }
}

#[cfg(test)]
mod tests;
