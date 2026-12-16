//! Authentication, constant-time token verification, loopback guards, and GitHub Webhook HMAC-SHA256.

use std::net::IpAddr;

use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

/// Generate `num_bytes` of cryptographically secure random data encoded as lowercase hex.
/// For a 32-character hex token, pass `16`.
pub fn generate_hex_token(num_bytes: usize) -> String {
    let rng = SystemRandom::new();
    let mut buf = vec![0u8; num_bytes];
    if rng.fill(&mut buf).is_err() {
        // Extremely rare fallback if OS CSPRNG call returns an error.
        for b in &mut buf {
            *b = rand::random();
        }
    }
    hex_encode(&buf)
}

pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn hex_decode(hex: &str) -> Option<Vec<u8>> {
    if hex.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    let bytes = hex.as_bytes();
    for i in (0..bytes.len()).step_by(2) {
        let hi = from_hex_digit(bytes[i])?;
        let lo = from_hex_digit(bytes[i + 1])?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

#[inline]
fn from_hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Constant-time token comparison using SHA-256 digests so secret length is not leaked.
pub fn constant_time_token_eq(expected: &str, provided: &str) -> bool {
    if expected.is_empty() || provided.is_empty() {
        return false;
    }
    let a = Sha256::digest(expected.as_bytes());
    let b = Sha256::digest(provided.as_bytes());
    a.ct_eq(&b).into()
}

/// Verify a GitHub `X-Hub-Signature-256` header (`sha256=<64-hex>`) using HMAC-SHA256 in constant time.
pub fn verify_github_webhook_signature(
    secret: &str,
    payload: &[u8],
    signature_header: Option<&str>,
) -> bool {
    if secret.is_empty() {
        return false;
    }
    let Some(header) = signature_header.map(str::trim) else {
        return false;
    };
    let Some(hex_sig) = header.strip_prefix("sha256=") else {
        return false;
    };
    if hex_sig.len() != 64 {
        return false;
    }
    let Some(sig_bytes) = hex_decode(hex_sig) else {
        return false;
    };
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    hmac::verify(&key, payload, &sig_bytes).is_ok()
}

/// Compute a GitHub-format `sha256=<hex>` HMAC-SHA256 signature for `payload`.
pub fn sign_github_webhook(secret: &str, payload: &[u8]) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let tag = hmac::sign(&key, payload);
    format!("sha256={}", hex_encode(tag.as_ref()))
}

/// Auth policy for the Studio HTTP API.
#[derive(Clone, Debug)]
pub struct AuthGuard {
    /// Active Bearer token (`None` only when `no_auth` is true).
    token: Option<String>,
    /// True when started with `--no-auth` (strict loopback-only + no cross-origin).
    no_auth: bool,
    /// True if the token was auto-generated at startup.
    generated: bool,
}

impl AuthGuard {
    pub fn from_config(
        bind: IpAddr,
        configured_token: Option<String>,
        no_auth: bool,
    ) -> anyhow::Result<Self> {
        if no_auth {
            anyhow::ensure!(
                bind.is_loopback(),
                "refusing --no-auth on non-loopback bind address {bind}; bind to 127.0.0.1 or ::1, or configure a token"
            );
            return Ok(Self {
                token: None,
                no_auth: true,
                generated: false,
            });
        }
        match configured_token.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()) {
            Some(tok) => Ok(Self {
                token: Some(tok),
                no_auth: false,
                generated: false,
            }),
            None => Ok(Self {
                token: Some(generate_hex_token(16)),
                no_auth: false,
                generated: true,
            }),
        }
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    pub fn is_no_auth(&self) -> bool {
        self.no_auth
    }

    pub fn is_generated(&self) -> bool {
        self.generated
    }

    pub fn auth_required(&self) -> bool {
        !self.no_auth
    }

    /// Check whether a raw candidate token matches the configured secret.
    pub fn verify_token_value(&self, candidate: &str) -> bool {
        if self.no_auth {
            return true;
        }
        self.token
            .as_deref()
            .is_some_and(|expected| constant_time_token_eq(expected, candidate))
    }

    /// Authorize an HTTP request using parsed headers, query string, and peer IP.
    pub fn authorize_parts(
        &self,
        peer_ip: Option<IpAddr>,
        host: Option<&str>,
        authorization: Option<&str>,
        query: &str,
        origin: Option<&str>,
        has_forwarded_for: bool,
    ) -> bool {
        if let Some(expected) = self.token.as_deref() {
            if let Some(bearer) = authorization.and_then(|v| {
                let v = v.trim();
                v.strip_prefix("Bearer ")
                    .or_else(|| v.strip_prefix("bearer "))
                    .map(str::trim)
            }) {
                if constant_time_token_eq(expected, bearer) {
                    return true;
                }
            }
            if let Some(qtok) = query_param(query, "token") {
                if constant_time_token_eq(expected, &qtok) {
                    return true;
                }
            }
            return false;
        }

        // Strict --no-auth mode: loopback peer, loopback Host header, no proxy forwarding,
        // and reject any cross-origin Origin header.
        let peer_loopback = peer_ip.is_some_and(|ip| ip.to_canonical().is_loopback());
        if !peer_loopback || has_forwarded_for {
            return false;
        }
        let Some(host_val) = host.map(str::trim).filter(|h| !h.is_empty()) else {
            return false;
        };
        if !is_loopback_host_header(host_val) {
            return false;
        }
        match origin.map(str::trim).filter(|o| !o.is_empty()) {
            None => true,
            Some(orig) => is_same_loopback_origin(orig, host_val),
        }
    }

    /// Authorize a `tiny_http::Request`.
    pub fn authorize_request(&self, req: &tiny_http::Request) -> bool {
        let header = |key: &str| {
            req.headers()
                .iter()
                .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(key))
                .map(|h| h.value.as_str())
        };
        let query = req.url().split_once('?').map(|(_, q)| q).unwrap_or("");
        let peer_ip = req.remote_addr().map(|a| a.ip());
        let has_xff = header("X-Forwarded-For").is_some() || header("Forwarded").is_some();
        self.authorize_parts(
            peer_ip,
            header("Host"),
            header("Authorization"),
            query,
            header("Origin"),
            has_xff,
        )
    }

    /// Authenticate a raw candidate token against the master root token or scoped RBAC tokens.
    pub fn authenticate_token_value(
        &self,
        candidate: &str,
        access: &crate::rbac::AccessStore,
        client_ip: Option<&str>,
    ) -> Option<crate::rbac::Principal> {
        if self.no_auth {
            return Some(crate::rbac::Principal::no_auth_owner());
        }
        if let Some(expected) = self.token.as_deref() {
            if constant_time_token_eq(expected, candidate) {
                return Some(crate::rbac::Principal::root_owner());
            }
        }
        access.authenticate(candidate, client_ip)
    }

    /// Authenticate a `tiny_http::Request` and resolve its RBAC [`crate::rbac::Principal`].
    pub fn authenticate_request(
        &self,
        req: &tiny_http::Request,
        access: &crate::rbac::AccessStore,
    ) -> Option<crate::rbac::Principal> {
        let header = |key: &str| {
            req.headers()
                .iter()
                .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(key))
                .map(|h| h.value.as_str())
        };
        let query = req.url().split_once('?').map(|(_, q)| q).unwrap_or("");
        let peer_ip = req.remote_addr().map(|a| a.ip());
        let has_xff = header("X-Forwarded-For").is_some() || header("Forwarded").is_some();

        if self.no_auth {
            return self
                .authorize_parts(peer_ip, header("Host"), None, query, header("Origin"), has_xff)
                .then(crate::rbac::Principal::no_auth_owner);
        }

        let audit_ip = client_ip_for_audit(req);
        if let Some(bearer) = header("Authorization").and_then(|v| {
            let v = v.trim();
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
                .map(str::trim)
        }) {
            if let Some(p) = self.authenticate_token_value(bearer, access, Some(&audit_ip)) {
                return Some(p);
            }
        }
        if let Some(qtok) = query_param(query, "token") {
            if let Some(p) = self.authenticate_token_value(&qtok, access, Some(&audit_ip)) {
                return Some(p);
            }
        }
        None
    }
}

/// Best-effort client IP string for audit logging and token usage metadata.
/// Only trusts `X-Real-IP` / `X-Forwarded-For` when the direct socket peer is loopback.
pub fn client_ip_for_audit(req: &tiny_http::Request) -> String {
    let header = |key: &str| {
        req.headers()
            .iter()
            .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(key))
            .map(|h| h.value.as_str().trim())
            .filter(|v| !v.is_empty())
    };
    let peer = req.remote_addr().map(|a| a.ip().to_canonical());
    if peer.is_some_and(|ip| ip.is_loopback()) {
        if let Some(real) = header("X-Real-IP") {
            return real.to_string();
        }
        if let Some(xff) = header("X-Forwarded-For") {
            if let Some(first) = xff.split(',').next().map(str::trim).filter(|s| !s.is_empty()) {
                return first.to_string();
            }
        }
    }
    peer.map(|ip| ip.to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

/// Extract a URL-decoded query parameter by exact key.
pub fn query_param(query: &str, key: &str) -> Option<String> {
    if query.is_empty() {
        return None;
    }
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        if k == key {
            return Some(v.into_owned());
        }
    }
    None
}

fn extract_host_without_port(host_header: &str) -> Option<(&str, Option<u16>)> {
    let trimmed = host_header.trim();
    if trimmed.is_empty() || trimmed.contains('/') || trimmed.contains('@') {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        let close = rest.find(']')?;
        let ip_part = &rest[..close];
        let after = &rest[close + 1..];
        let port = if after.is_empty() {
            None
        } else {
            Some(after.strip_prefix(':')?.parse::<u16>().ok()?)
        };
        return Some((ip_part, port));
    }
    match trimmed.rsplit_once(':') {
        Some((h, p)) => Some((h, Some(p.parse::<u16>().ok()?))),
        None => Some((trimmed, None)),
    }
}

fn is_loopback_hostname(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.trim_matches(['[', ']'])
        .parse::<IpAddr>()
        .is_ok_and(|ip| ip.to_canonical().is_loopback())
}

fn is_loopback_host_header(host_header: &str) -> bool {
    extract_host_without_port(host_header)
        .is_some_and(|(host, _)| is_loopback_hostname(host))
}

/// In `--no-auth` mode, allow `Origin` ONLY if it is strictly same-origin with the
/// loopback `Host` header (same loopback hostname & same port, http/https scheme, no path/query).
fn is_same_loopback_origin(origin: &str, host_header: &str) -> bool {
    let Ok(parsed) = url::Url::parse(origin) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(orig_host) = parsed.host_str() else {
        return false;
    };
    if !is_loopback_hostname(orig_host) {
        return false;
    }
    let Some((req_host, req_port)) = extract_host_without_port(host_header) else {
        return false;
    };
    let orig_host_norm = orig_host.trim_matches(['[', ']']);
    let req_host_norm = req_host.trim_matches(['[', ']']);
    if !orig_host_norm.eq_ignore_ascii_case(req_host_norm) {
        return false;
    }
    let orig_port = parsed.port_or_known_default();
    let expected_port = req_port.or(match parsed.scheme() {
        "https" => Some(443),
        _ => Some(80),
    });
    orig_port == expected_port
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn generates_32_hex_random_tokens() {
        let a = generate_hex_token(16);
        let b = generate_hex_token(16);
        assert_eq!(a.len(), 32);
        assert_eq!(b.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn bearer_and_query_token_auth() {
        let guard = AuthGuard::from_config(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            Some("super-secret-token-123".into()),
            false,
        )
        .unwrap();
        assert!(!guard.is_generated());
        assert!(guard.auth_required());

        // Bearer header works from any IP.
        assert!(guard.authorize_parts(
            Some(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5))),
            Some("studio.example.com"),
            Some("Bearer super-secret-token-123"),
            "",
            Some("https://studio.example.com"),
            true,
        ));
        // Query ?token= works for EventSource SSE.
        assert!(guard.authorize_parts(
            Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            Some("127.0.0.1:8400"),
            None,
            "tail=50&token=super-secret-token-123",
            None,
            false,
        ));
        // Wrong or missing token rejected.
        assert!(!guard.authorize_parts(
            Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            Some("127.0.0.1:8400"),
            Some("Bearer wrong-token"),
            "",
            None,
            false,
        ));
        assert!(!guard.authorize_parts(
            Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            Some("127.0.0.1:8400"),
            None,
            "",
            None,
            false,
        ));
    }

    #[test]
    fn no_auth_enforces_loopback_and_rejects_cross_origin_and_dns_rebinding() {
        // Refuses non-loopback bind.
        assert!(AuthGuard::from_config(
            IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            None,
            true,
        )
        .is_err());

        let guard =
            AuthGuard::from_config(IpAddr::V4(Ipv4Addr::LOCALHOST), None, true).unwrap();
        assert!(guard.is_no_auth());
        assert!(guard.token().is_none());

        // Loopback without Origin -> allowed.
        assert!(guard.authorize_parts(
            Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            Some("127.0.0.1:8400"),
            None,
            "",
            None,
            false,
        ));
        assert!(guard.authorize_parts(
            Some(IpAddr::V6(Ipv6Addr::LOCALHOST)),
            Some("localhost:8400"),
            None,
            "",
            None,
            false,
        ));
        // Same-origin loopback POST from Studio SPA -> allowed.
        assert!(guard.authorize_parts(
            Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            Some("127.0.0.1:8400"),
            None,
            "",
            Some("http://127.0.0.1:8400"),
            false,
        ));
        // Cross-origin attacker Origin -> REJECTED.
        assert!(!guard.authorize_parts(
            Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            Some("127.0.0.1:8400"),
            None,
            "",
            Some("https://evil.example"),
            false,
        ));
        // Cross-port localhost Origin -> REJECTED.
        assert!(!guard.authorize_parts(
            Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            Some("127.0.0.1:8400"),
            None,
            "",
            Some("http://127.0.0.1:9999"),
            false,
        ));
        // Null origin -> REJECTED.
        assert!(!guard.authorize_parts(
            Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            Some("127.0.0.1:8400"),
            None,
            "",
            Some("null"),
            false,
        ));
        // Non-loopback peer -> REJECTED.
        assert!(!guard.authorize_parts(
            Some(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10))),
            Some("127.0.0.1:8400"),
            None,
            "",
            None,
            false,
        ));
        // DNS-rebound Host -> REJECTED.
        assert!(!guard.authorize_parts(
            Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            Some("rebind.evil.example:8400"),
            None,
            "",
            None,
            false,
        ));
        // Reverse-proxied X-Forwarded-For -> REJECTED.
        assert!(!guard.authorize_parts(
            Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            Some("127.0.0.1:8400"),
            None,
            "",
            None,
            true,
        ));
    }

    #[test]
    fn github_webhook_hmac_sha256_accepts_valid_and_rejects_tampered() {
        let secret = "whsec_test_998877665544";
        let body = br#"{"ref":"refs/heads/master","after":"deadbeef"}"#;
        let valid_sig = sign_github_webhook(secret, body);
        assert!(valid_sig.starts_with("sha256="));
        assert_eq!(valid_sig.len(), 7 + 64);

        assert!(verify_github_webhook_signature(
            secret,
            body,
            Some(&valid_sig)
        ));
        // Tampered payload rejected.
        assert!(!verify_github_webhook_signature(
            secret,
            br#"{"ref":"refs/heads/master","after":"deadbeee"}"#,
            Some(&valid_sig)
        ));
        // Tampered signature rejected.
        let mut bad_sig = valid_sig.clone();
        let last = if bad_sig.ends_with('0') { '1' } else { '0' };
        bad_sig.pop();
        bad_sig.push(last);
        assert!(!verify_github_webhook_signature(secret, body, Some(&bad_sig)));
        // Missing / malformed header / empty secret rejected.
        assert!(!verify_github_webhook_signature(secret, body, None));
        assert!(!verify_github_webhook_signature(secret, body, Some("sha1=deadbeef")));
        assert!(!verify_github_webhook_signature("", body, Some(&valid_sig)));
    }
}
