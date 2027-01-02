//! Space Station 14 Hub server advertiser and `auth.spacestation14.com`
//! session verification client.

use std::io::Read as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Default official Space Station 14 server list hub URL.
pub const DEFAULT_HUB_URL: &str = "https://hub.spacestation14.com/";

/// Default official Space Station 14 authentication server URL.
pub const DEFAULT_AUTH_URL: &str = "https://auth.spacestation14.com/";

/// Default interval between hub advertisement heartbeats (120 seconds).
pub const DEFAULT_ADVERTISE_INTERVAL: Duration = Duration::from_secs(120);

/// Default HTTP timeout for hub and auth API requests.
pub const DEFAULT_HTTP_TIMEOUT: Duration = Duration::from_secs(15);

/// Configuration for [`HubAdvertiser`].
#[derive(Debug, Clone)]
pub struct HubConfig {
    pub hub_urls: Vec<String>,
    /// Public address advertised to the hub (e.g. `"ss14://host:1212/"`).
    pub advertise_address: String,
    pub interval: Duration,
    pub request_timeout: Duration,
}

impl HubConfig {
    pub fn new(advertise_address: impl Into<String>) -> Self {
        Self {
            hub_urls: vec![DEFAULT_HUB_URL.to_string()],
            advertise_address: advertise_address.into(),
            interval: DEFAULT_ADVERTISE_INTERVAL,
            request_timeout: DEFAULT_HTTP_TIMEOUT,
        }
    }
}

#[derive(Serialize)]
struct AdvertisePayload<'a> {
    #[serde(rename = "Address")]
    address: &'a str,
}

/// Maximum bytes read from `auth.spacestation14.com/api/session/hasJoined` (64 KiB).
const MAX_AUTH_RESPONSE_BYTES: u64 = 64 * 1024;

fn build_agent(timeout: Duration) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(timeout)
        .timeout_connect(timeout)
        .timeout_read(timeout)
        .timeout_write(timeout)
        .user_agent("dmrun-ss14/0.1")
        .build()
}

/// Send a single hub advertisement `POST <hub_url>/api/servers/advertise` with
/// `{"Address": advertise_address}`.
pub fn advertise_once(hub_url: &str, advertise_address: &str) -> Result<()> {
    advertise_once_with_timeout(hub_url, advertise_address, DEFAULT_HTTP_TIMEOUT)
}

/// Send a single hub advertisement with an explicit HTTP timeout.
pub fn advertise_once_with_timeout(
    hub_url: &str,
    advertise_address: &str,
    timeout: Duration,
) -> Result<()> {
    let agent = build_agent(timeout);
    advertise_with_agent(&agent, hub_url, advertise_address)
}

fn advertise_with_agent(agent: &ureq::Agent, hub_url: &str, advertise_address: &str) -> Result<()> {
    let endpoint = format!("{}/api/servers/advertise", hub_url.trim_end_matches('/'));
    let body = serde_json::to_vec(&AdvertisePayload {
        address: advertise_address,
    })
    .context("failed to serialize hub advertise payload")?;

    agent
        .post(&endpoint)
        .set("Content-Type", "application/json")
        .send_bytes(&body)
        .map_err(|e| anyhow!("hub advertise POST {endpoint} failed: {e}"))?;
    Ok(())
}

/// Background hub heartbeat advertiser with non-fatal error handling and clean shutdown.
pub struct HubAdvertiser {
    stop: Arc<(Mutex<bool>, Condvar)>,
    success_count: Arc<AtomicU64>,
    error_count: Arc<AtomicU64>,
    handle: Option<JoinHandle<()>>,
}

impl HubAdvertiser {
    /// Spawn a background thread advertising to all configured hubs on `config.interval`.
    pub fn start(config: HubConfig) -> Result<Self> {
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let success_count = Arc::new(AtomicU64::new(0));
        let error_count = Arc::new(AtomicU64::new(0));

        let worker_stop = Arc::clone(&stop);
        let worker_ok = Arc::clone(&success_count);
        let worker_err = Arc::clone(&error_count);

        let handle = thread::Builder::new()
            .name("ss14-hub-advertiser".to_string())
            .spawn(move || {
                let agent = build_agent(config.request_timeout);
                let mut consecutive_failures: u32 = 0;
                loop {
                    let mut round_errors = 0usize;
                    let mut stopped_mid_round = false;
                    for hub_url in &config.hub_urls {
                        {
                            let guard = match worker_stop.0.lock() {
                                Ok(g) => g,
                                Err(poisoned) => poisoned.into_inner(),
                            };
                            if *guard {
                                stopped_mid_round = true;
                                break;
                            }
                        }
                        match advertise_with_agent(&agent, hub_url, &config.advertise_address) {
                            Ok(()) => {
                                worker_ok.fetch_add(1, Ordering::Relaxed);
                            }
                            Err(err) => {
                                round_errors += 1;
                                worker_err.fetch_add(1, Ordering::Relaxed);
                                eprintln!("[dmrun-ss14::hub] advertise error: {err}");
                            }
                        }
                    }
                    if stopped_mid_round {
                        break;
                    }

                    let wait_duration = if round_errors == 0 {
                        consecutive_failures = 0;
                        config.interval
                    } else {
                        consecutive_failures = consecutive_failures.saturating_add(1);
                        let base = Duration::from_secs(5)
                            .min(config.interval.max(Duration::from_millis(50)));
                        let factor = 1u32 << consecutive_failures.saturating_sub(1).min(6);
                        let max_backoff = config.interval.max(Duration::from_secs(300));
                        base.saturating_mul(factor).min(max_backoff)
                    };

                    let (lock, cvar) = &*worker_stop;
                    let guard = match lock.lock() {
                        Ok(g) => g,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    if *guard {
                        break;
                    }
                    let (guard, _) = match cvar.wait_timeout(guard, wait_duration) {
                        Ok(res) => res,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    if *guard {
                        break;
                    }
                }
            })
            .context("failed to spawn SS14 hub advertiser thread")?;

        Ok(Self {
            stop,
            success_count,
            error_count,
            handle: Some(handle),
        })
    }

    /// Number of successful hub advertise POST calls performed so far.
    #[inline]
    pub fn success_count(&self) -> u64 {
        self.success_count.load(Ordering::Relaxed)
    }

    /// Number of failed hub advertise POST calls encountered so far.
    #[inline]
    pub fn error_count(&self) -> u64 {
        self.error_count.load(Ordering::Relaxed)
    }

    /// Signal the background advertiser thread to exit and wait for it to join.
    pub fn stop(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        let (lock, cvar) = &*self.stop;
        if let Ok(mut guard) = lock.lock() {
            *guard = true;
            cvar.notify_all();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for HubAdvertiser {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

/// Verified player identity returned by `GET /api/session/hasJoined`.
#[derive(Debug, Clone, PartialEq)]
pub struct VerifiedSs14User {
    pub user_id: Uuid,
    pub user_name: String,
    pub patron_tier: Option<String>,
    pub created_time: Option<String>,
    pub hwids: Vec<String>,
    pub trust: f32,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum HwidValue {
    Plain(String),
    Typed { hwid: String },
}

impl HwidValue {
    fn into_string(self) -> String {
        match self {
            Self::Plain(s) => s,
            Self::Typed { hwid } => hwid,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HasJoinedUserData {
    user_name: String,
    user_id: String,
    #[serde(default)]
    patron_tier: Option<String>,
    #[serde(default)]
    created_time: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct HasJoinedConnectionData {
    #[serde(default)]
    hwids: Vec<HwidValue>,
    #[serde(default)]
    trust: f32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HasJoinedResponse {
    is_valid: bool,
    #[serde(default)]
    user_data: Option<HasJoinedUserData>,
    #[serde(default)]
    connection_data: Option<HasJoinedConnectionData>,
}

/// RFC 3986 percent-encoding for URL query parameter values.
fn percent_encode_query_value(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        let unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if unreserved {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
    out
}

/// Client for verifying SS14 player sessions against `auth.spacestation14.com`.
#[derive(Clone)]
pub struct AuthClient {
    auth_server_url: String,
    agent: ureq::Agent,
}

impl std::fmt::Debug for AuthClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthClient")
            .field("auth_server_url", &self.auth_server_url)
            .finish()
    }
}

impl Default for AuthClient {
    fn default() -> Self {
        Self::new(DEFAULT_AUTH_URL)
    }
}

impl AuthClient {
    /// Construct an `AuthClient` targeting `auth_server_url` with default timeout.
    pub fn new(auth_server_url: impl Into<String>) -> Self {
        Self::with_timeout(auth_server_url, DEFAULT_HTTP_TIMEOUT)
    }

    /// Construct an `AuthClient` with a custom HTTP request timeout.
    pub fn with_timeout(auth_server_url: impl Into<String>, timeout: Duration) -> Self {
        Self {
            auth_server_url: auth_server_url.into(),
            agent: build_agent(timeout),
        }
    }

    /// Verify a joining player's session hash via
    /// `GET <auth_url>/api/session/hasJoined?hash=<hash>&userId=<uuid>[&serverUrl=<url>]`.
    pub fn verify_has_joined(
        &self,
        user_id: Uuid,
        auth_hash_b64url: &str,
        server_url: Option<&str>,
    ) -> Result<VerifiedSs14User> {
        let base = self.auth_server_url.trim_end_matches('/');
        let mut url = format!(
            "{base}/api/session/hasJoined?hash={}&userId={}",
            percent_encode_query_value(auth_hash_b64url),
            user_id.hyphenated()
        );
        if let Some(srv) = server_url.filter(|s| !s.is_empty()) {
            url.push_str("&serverUrl=");
            url.push_str(&percent_encode_query_value(srv));
        }

        let resp = self
            .agent
            .get(&url)
            .call()
            .map_err(|e| anyhow!("auth hasJoined request failed: {e}"))?;

        let mut body = Vec::new();
        resp.into_reader()
            .take(MAX_AUTH_RESPONSE_BYTES + 1)
            .read_to_end(&mut body)
            .context("failed to read hasJoined response body")?;
        if body.len() as u64 > MAX_AUTH_RESPONSE_BYTES {
            bail!(
                "auth server hasJoined response exceeded {MAX_AUTH_RESPONSE_BYTES} byte limit"
            );
        }
        let parsed: HasJoinedResponse = serde_json::from_slice(&body)
            .context("failed to parse hasJoined JSON response")?;

        if !parsed.is_valid {
            bail!("auth server rejected session for user {user_id} (isValid = false)");
        }

        let user_data = parsed
            .user_data
            .ok_or_else(|| anyhow!("auth server returned isValid = true without userData"))?;

        let returned_uid = Uuid::parse_str(&user_data.user_id).with_context(|| {
            format!(
                "auth server returned invalid userId UUID: {:?}",
                user_data.user_id
            )
        })?;
        if returned_uid != user_id {
            bail!(
                "auth server userId mismatch: expected {}, got {}",
                user_id,
                returned_uid
            );
        }

        let conn = parsed.connection_data.unwrap_or_default();
        Ok(VerifiedSs14User {
            user_id: returned_uid,
            user_name: user_data.user_name,
            patron_tier: user_data.patron_tier,
            created_time: user_data.created_time,
            hwids: conn.hwids.into_iter().map(HwidValue::into_string).collect(),
            trust: conn.trust,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc;
    use tiny_http::{Header, Response, Server, StatusCode};

    #[test]
    fn advertise_once_and_background_advertiser_post_exact_json() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = Arc::new(Server::from_listener(listener, None).unwrap());
        let (tx, rx) = mpsc::channel();

        let srv_clone = Arc::clone(&server);
        let handle = thread::spawn(move || {
            for _ in 0..2 {
                let mut req = srv_clone.recv().unwrap();
                let url = req.url().to_string();
                let method = req.method().as_str().to_string();
                let mut body = String::new();
                req.as_reader().read_to_string(&mut body).unwrap();
                let _ = req.respond(Response::empty(StatusCode(204)));
                tx.send((method, url, body)).unwrap();
            }
        });

        let hub_url = format!("http://{addr}/");
        advertise_once(&hub_url, "ss14://play.example.org:1212/").unwrap();
        let (method, url, body) = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(method, "POST");
        assert_eq!(url, "/api/servers/advertise");
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(json["Address"], "ss14://play.example.org:1212/");

        // Background advertiser runs immediately on start and shuts down cleanly
        let mut cfg = HubConfig::new("ss14://bg.example.org:1212/");
        cfg.hub_urls = vec![hub_url];
        cfg.interval = Duration::from_secs(60);
        let advertiser = HubAdvertiser::start(cfg).unwrap();
        let (method2, url2, body2) = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(method2, "POST");
        assert_eq!(url2, "/api/servers/advertise");
        let json2: serde_json::Value = serde_json::from_str(&body2).unwrap();
        assert_eq!(json2["Address"], "ss14://bg.example.org:1212/");
        advertiser.stop();

        handle.join().unwrap();
    }

    #[test]
    fn auth_client_verifies_valid_and_rejects_invalid_or_mismatched_sessions() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = Arc::new(Server::from_listener(listener, None).unwrap());
        let expected_uid = Uuid::parse_str("12345678-9abc-4def-8123-456789abcdef").unwrap();
        let wrong_uid = Uuid::parse_str("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee").unwrap();

        let (url_tx, url_rx) = mpsc::channel();
        let srv_clone = Arc::clone(&server);
        let handle = thread::spawn(move || {
            for case in 0..3 {
                let req = srv_clone.recv().unwrap();
                let url = req.url().to_string();
                url_tx.send(url).unwrap();
                let body = match case {
                    0 => format!(
                        r#"{{
                            "isValid": true,
                            "userData": {{
                                "userName": "GreyTider",
                                "userId": "{expected_uid}",
                                "patronTier": "Robust",
                                "createdTime": "2024-05-01T12:00:00Z"
                            }},
                            "connectionData": {{
                                "hwids": ["hwid-1", {{"hwid": "hwid-2"}}],
                                "trust": 0.85
                            }}
                        }}"#
                    ),
                    1 => r#"{"isValid": false, "userData": null}"#.to_string(),
                    _ => format!(
                        r#"{{
                            "isValid": true,
                            "userData": {{
                                "userName": "Impostor",
                                "userId": "{wrong_uid}"
                            }}
                        }}"#
                    ),
                };
                let resp = Response::from_string(body)
                    .with_status_code(StatusCode(200))
                    .with_header(
                        Header::from_bytes("Content-Type", "application/json").unwrap(),
                    );
                let _ = req.respond(resp);
            }
        });

        let client = AuthClient::new(format!("http://{addr}/"));

        // 1. Valid session with serverUrl percent-encoding check
        let verified = client
            .verify_has_joined(
                expected_uid,
                "AbC_123-xyz",
                Some("ss14://play.example.org:1212/"),
            )
            .unwrap();
        let seen_url = url_rx.recv().unwrap();
        assert_eq!(
            seen_url,
            format!(
                "/api/session/hasJoined?hash=AbC_123-xyz&userId={expected_uid}&serverUrl=ss14%3A%2F%2Fplay.example.org%3A1212%2F"
            )
        );
        assert_eq!(verified.user_id, expected_uid);
        assert_eq!(verified.user_name, "GreyTider");
        assert_eq!(verified.patron_tier.as_deref(), Some("Robust"));
        assert_eq!(verified.hwids, vec!["hwid-1", "hwid-2"]);
        assert!((verified.trust - 0.85).abs() < 1e-5);

        // 2. isValid = false rejected
        assert!(client
            .verify_has_joined(expected_uid, "AbC_123-xyz", None)
            .is_err());
        let seen_url2 = url_rx.recv().unwrap();
        assert_eq!(
            seen_url2,
            format!("/api/session/hasJoined?hash=AbC_123-xyz&userId={expected_uid}")
        );

        // 3. Mismatched userId rejected
        assert!(client
            .verify_has_joined(expected_uid, "AbC_123-xyz", None)
            .is_err());
        let _ = url_rx.recv().unwrap();

        handle.join().unwrap();
    }

    #[test]
    fn auth_client_rejects_oversized_response_body() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = Arc::new(Server::from_listener(listener, None).unwrap());
        let srv_clone = Arc::clone(&server);
        let handle = thread::spawn(move || {
            if let Ok(req) = srv_clone.recv() {
                let huge = " ".repeat(MAX_AUTH_RESPONSE_BYTES as usize + 512);
                let _ = req.respond(Response::from_string(huge).with_status_code(StatusCode(200)));
            }
        });

        let uid = Uuid::parse_str("12345678-9abc-4def-8123-456789abcdef").unwrap();
        let client = AuthClient::new(format!("http://{addr}/"));
        let err = client
            .verify_has_joined(uid, "hash", None)
            .expect_err("oversized auth response must fail");
        assert!(err.to_string().contains("exceeded"));
        handle.join().unwrap();
    }
}
