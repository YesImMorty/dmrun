//! Zero-server Ed25519 TOFU authentication and stateless offline Ed25519 Hub Passport verification.
use super::*;
use ring::signature::{self, UnparsedPublicKey};
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;

const TOFU_PROVIDER: &str = "ed25519-tofu";
const PASSPORT_PROVIDER: &str = "dmrun-passport";
const TOFU_CHALLENGE_TTL: Duration = Duration::from_secs(60);
const TOFU_CHALLENGE_EXPIRES_IN: u64 = 60;
const MAX_TOFU_CHALLENGES: usize = 4096;
const PASSPORT_PREFIX: &str = "dmrp1";
const PASSPORT_NAMESPACE_SUFFIX: &str = "@dmrun";
const PASSPORT_MAX_CKEY_CHARS: usize = 32;
const MAX_PASSPORT_PAYLOAD_BYTES: usize = 4096;
const CLOCK_SKEW_SECS: i64 = 300;
const CONFLICT: Error = Error(409, "ckey_conflict");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PassportCkeyPolicy {
    Namespace,
    Plain,
}

impl PassportCkeyPolicy {
    fn parse(raw: &str) -> anyhow::Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "namespace" | "dmrun" | "hybrid" => Ok(Self::Namespace),
            "plain" | "bare" => Ok(Self::Plain),
            _ => anyhow::bail!(
                "invalid DMRUN_PASSPORT_CKEY_POLICY: expected namespace, dmrun, hybrid, plain, or bare"
            ),
        }
    }
}

/// Validates a Hub Passport display key matching `services/cf-hub/src/auth.ts`:
/// 1..=24 Unicode scalar values, Unicode alphanumerics plus ASCII space/`_`/`-`
/// (rejecting `@` and control characters), with non-empty non-`guest*` ckey.
fn passport_key(s: &str) -> Result<(&str, String)> {
    let key = s.trim();
    let chars = key.chars().count();
    if chars == 0
        || chars > 24
        || !key
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '_' | '-'))
    {
        return Err(Error(400, "invalid_key"));
    }
    let ckey = dmrun_core::keys::ckey(key);
    if ckey.is_empty() || ckey.starts_with("guest") {
        return Err(Error(400, "invalid_key"));
    }
    Ok((key, ckey))
}

pub(super) fn allow_pubkey_env() -> bool {
    dmrun_core::settings::env_var("DMRUN_AUTH_ALLOW_PUBKEY").as_deref() == Ok("1")
}

pub(super) fn passport_key_env_present() -> bool {
    dmrun_core::settings::env_var("DMRUN_HUB_PUBLIC_KEY")
        .ok()
        .is_some_and(|v| !v.trim().is_empty())
}

/// Strict RFC 4648 §5 unpadded base64url decoder (`[A-Za-z0-9\-_]`).
/// Rejects padding characters, non-canonical trailing bits, and invalid lengths.
pub(super) fn decode_base64url_nopad(input: &str) -> Option<Vec<u8>> {
    decode_base64_core(input.as_bytes(), false)
}

/// Flexible RFC 4648 base64 / base64url decoder (for parsing configured public keys).
/// Accepts either standard (`+`/`/`) or URL-safe (`-`/`_`) alphabet (not mixed),
/// with optional valid trailing `=` padding.
fn decode_base64_flex(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    let has_std = bytes.iter().any(|&b| b == b'+' || b == b'/');
    let has_url = bytes.iter().any(|&b| b == b'-' || b == b'_');
    if has_std && has_url {
        return None;
    }
    let trimmed = if let Some(pad_pos) = bytes.iter().position(|&b| b == b'=') {
        if bytes.len() % 4 != 0 {
            return None;
        }
        let pad_len = bytes.len() - pad_pos;
        if pad_len > 2 || !bytes[pad_pos..].iter().all(|&b| b == b'=') {
            return None;
        }
        &bytes[..pad_pos]
    } else {
        bytes
    };
    decode_base64_core(trimmed, has_std)
}

fn decode_base64_core(bytes: &[u8], standard: bool) -> Option<Vec<u8>> {
    let rem = bytes.len() % 4;
    if rem == 1 {
        return None;
    }
    let val = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'-' if !standard => Some(62),
            b'_' if !standard => Some(63),
            b'+' if standard => Some(62),
            b'/' if standard => Some(63),
            _ => None,
        }
    };
    let full_groups = bytes.len() / 4;
    let out_len = full_groups * 3 + match rem {
        0 => 0,
        2 => 1,
        3 => 2,
        _ => unreachable!(),
    };
    let mut out = Vec::with_capacity(out_len);
    for chunk in bytes[..full_groups * 4].chunks_exact(4) {
        let (a, b, c, d) = (val(chunk[0])?, val(chunk[1])?, val(chunk[2])?, val(chunk[3])?);
        out.push((a << 2) | (b >> 4));
        out.push((b << 4) | (c >> 2));
        out.push((c << 6) | d);
    }
    let tail = &bytes[full_groups * 4..];
    match rem {
        0 => {}
        2 => {
            let (a, b) = (val(tail[0])?, val(tail[1])?);
            if b & 0x0f != 0 {
                return None;
            }
            out.push((a << 2) | (b >> 4));
        }
        3 => {
            let (a, b, c) = (val(tail[0])?, val(tail[1])?, val(tail[2])?);
            if c & 0x03 != 0 {
                return None;
            }
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        }
        _ => unreachable!(),
    }
    Some(out)
}

#[cfg(test)]
pub(super) fn encode_base64url_nopad(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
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

/// Parses a 32-byte raw Ed25519 public key encoded as 64-char hex or base64/base64url.
pub(super) fn parse_ed25519_pubkey(raw: &str) -> Option<[u8; 32]> {
    let trimmed = raw.trim();
    if let Some(bytes) = unhex::<32>(trimmed) {
        return Some(bytes);
    }
    let decoded = decode_base64_flex(trimmed)?;
    decoded.try_into().ok()
}

pub(super) struct TofuChallenges {
    pending: Mutex<HashMap<[u8; 32], PendingChallenge>>,
}

struct PendingChallenge {
    ckey: String,
    display_key: String,
    pubkey_hex: String,
    ip: String,
    expiry: Instant,
}

const MAX_TOFU_CHALLENGES_PER_IP: usize = 16;

impl Default for TofuChallenges {
    fn default() -> Self {
        Self {
            pending: Mutex::new(HashMap::new()),
        }
    }
}

impl TofuChallenges {
    fn mint(
        &self,
        ckey: String,
        display_key: String,
        pubkey_hex: String,
        ip: &str,
    ) -> Result<String> {
        let mut pending = self.pending.lock().unwrap();
        let current = Instant::now();
        pending.retain(|_, entry| entry.expiry > current);
        let ip_count = pending.values().filter(|entry| entry.ip == ip).count();
        if ip_count >= MAX_TOFU_CHALLENGES_PER_IP {
            return Err(Error(429, "rate_limited"));
        }
        if pending.len() >= MAX_TOFU_CHALLENGES {
            return Err(Error(503, "busy"));
        }
        let nonce = hex(&rand::random::<[u8; 32]>());
        let hash: [u8; 32] = Sha256::digest(nonce.as_bytes()).into();
        pending.insert(
            hash,
            PendingChallenge {
                ckey,
                display_key,
                pubkey_hex,
                ip: ip.to_owned(),
                expiry: current + TOFU_CHALLENGE_TTL,
            },
        );
        Ok(nonce)
    }

    fn consume(&self, nonce: &str, ckey: &str, pubkey_hex: &str) -> Result<PendingChallenge> {
        if unhex::<32>(nonce).is_none() {
            return Err(DENIED);
        }
        let hash: [u8; 32] = Sha256::digest(nonce.as_bytes()).into();
        let entry = self
            .pending
            .lock()
            .unwrap()
            .remove(&hash)
            .ok_or(DENIED)?;
        if entry.expiry <= Instant::now()
            || entry.ckey != ckey
            || entry.pubkey_hex != pubkey_hex
        {
            return Err(DENIED);
        }
        Ok(entry)
    }

    #[cfg(test)]
    pub(super) fn expire(&self, nonce: &str) {
        let hash: [u8; 32] = Sha256::digest(nonce.as_bytes()).into();
        if let Some(entry) = self.pending.lock().unwrap().get_mut(&hash) {
            entry.expiry = Instant::now() - Duration::from_secs(1);
        }
    }
}

pub(super) struct HubPassport {
    public_key: [u8; 32],
    issuer: Option<String>,
    url: Option<String>,
    ckey_policy: PassportCkeyPolicy,
}

#[derive(Debug, Deserialize)]
struct PassportClaims {
    iss: String,
    sub: String,
    key: String,
    ckey: String,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    email_verified: bool,
    #[serde(default)]
    namespace: Option<String>,
    #[serde(default)]
    byond_ckey: Option<String>,
    #[serde(default)]
    byond_display_key: Option<String>,
    #[serde(default)]
    byond_verified: bool,
    iat: i64,
    exp: i64,
}

#[derive(Debug)]
struct VerifiedPassport {
    iss: String,
    sub: String,
    display_key: String,
    ckey: String,
    email: Option<String>,
    email_verified: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    namespace: Option<String>,
    byond_ckey: Option<String>,
    byond_display_key: Option<String>,
    byond_verified: bool,
}

impl HubPassport {
    pub(super) fn configured() -> anyhow::Result<Option<Self>> {
        let configured = Self::configured_from_lookup(|key| {
            dmrun_core::settings::env_var(key)
                .ok()
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        })?;
        if let Some(passport) = &configured {
            if passport.ckey_policy == PassportCkeyPolicy::Namespace {
                eprintln!(
                    "[auth] dmrun.org Passport enabled (ckey_policy=namespace, suffix=@dmrun): unlinked DMRun accounts join as '<ckey>@dmrun'; remember to include '@dmrun' in config/admins.txt and whitelists, or have admins sign in via BYOND One-Click / link BYOND."
                );
            }
        }
        Ok(configured)
    }

    fn configured_from_lookup(
        mut env: impl FnMut(&str) -> Option<String>,
    ) -> anyhow::Result<Option<Self>> {
        let Some(raw_key) = env("DMRUN_HUB_PUBLIC_KEY") else {
            return Ok(None);
        };
        let public_key = parse_ed25519_pubkey(&raw_key).ok_or_else(|| {
            anyhow::anyhow!(
                "invalid DMRUN_HUB_PUBLIC_KEY: expected 32-byte Ed25519 key in hex or base64/base64url"
            )
        })?;
        let issuer = env("DMRUN_HUB_ISSUER");
        let url = env("DMRUN_HUB_URL")
            .and_then(|u| http_url(&u).map(|parsed| parsed.as_str().trim_end_matches('/').to_owned()));
        let ckey_policy = match env("DMRUN_PASSPORT_CKEY_POLICY") {
            Some(raw) => PassportCkeyPolicy::parse(&raw)?,
            None => PassportCkeyPolicy::Namespace,
        };
        let mut passport = Self::new_with_policy(public_key, issuer, ckey_policy);
        passport.url = url;
        Ok(Some(passport))
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn new(public_key: [u8; 32], issuer: Option<String>) -> Self {
        Self::new_with_policy(public_key, issuer, PassportCkeyPolicy::Namespace)
    }

    pub(super) fn new_with_policy(
        public_key: [u8; 32],
        issuer: Option<String>,
        ckey_policy: PassportCkeyPolicy,
    ) -> Self {
        Self {
            public_key,
            issuer,
            url: None,
            ckey_policy,
        }
    }

    pub(super) fn config(&self) -> Value {
        let mut cfg = json!({
            "enabled": true,
            "issuer": self.issuer,
            "ckey_policy": match self.ckey_policy {
                PassportCkeyPolicy::Namespace => "namespace",
                PassportCkeyPolicy::Plain => "plain",
            },
            "ckey_suffix": match self.ckey_policy {
                PassportCkeyPolicy::Namespace => Some(PASSPORT_NAMESPACE_SUFFIX),
                PassportCkeyPolicy::Plain => None,
            },
        });
        if let Some(url) = self.url.as_deref() {
            cfg["url"] = json!(url);
        }
        cfg
    }

    fn verify(&self, raw: &str, current_time: i64) -> Result<VerifiedPassport> {
        let trimmed = raw.trim();
        let mut parts = trimmed.split('.');
        let (Some(prefix), Some(payload_b64), Some(sig_b64), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(DENIED);
        };
        if prefix != PASSPORT_PREFIX || payload_b64.is_empty() || sig_b64.is_empty() {
            return Err(DENIED);
        }
        let sig_bytes: [u8; 64] = decode_base64url_nopad(sig_b64)
            .and_then(|v| v.try_into().ok())
            .ok_or(DENIED)?;
        let signing_input = &trimmed[..prefix.len() + 1 + payload_b64.len()];
        UnparsedPublicKey::new(&signature::ED25519, &self.public_key)
            .verify(signing_input.as_bytes(), &sig_bytes)
            .map_err(|_| DENIED)?;

        let payload_bytes = decode_base64url_nopad(payload_b64).ok_or(DENIED)?;
        if payload_bytes.len() > MAX_PASSPORT_PAYLOAD_BYTES {
            return Err(DENIED);
        }
        let claims: PassportClaims =
            serde_json::from_slice(&payload_bytes).map_err(|_| DENIED)?;

        let iss = claims.iss.trim();
        let sub = claims.sub.trim();
        if iss.is_empty()
            || iss.len() > 256
            || iss.chars().any(char::is_control)
            || sub.is_empty()
            || sub.len() > 256
            || sub.chars().any(char::is_control)
        {
            return Err(DENIED);
        }
        if let Some(ns) = claims.namespace.as_deref() {
            if ns.len() > 64 || ns.chars().any(char::is_control) {
                return Err(DENIED);
            }
        }
        if let Some(expected_iss) = self.issuer.as_deref() {
            if claims.iss != expected_iss {
                return Err(DENIED);
            }
        }
        if claims.exp <= current_time
            || claims.iat > current_time + CLOCK_SKEW_SECS
            || claims.exp < claims.iat
        {
            return Err(DENIED);
        }
        let (display_key, derived_ckey) = passport_key(&claims.key).map_err(|_| DENIED)?;
        if claims.ckey != derived_ckey {
            return Err(DENIED);
        }

        let (byond_ckey, byond_display_key) = if claims.byond_verified {
            let raw_byond = claims.byond_ckey.as_deref().ok_or(DENIED)?;
            let (byond_key, normalized_byond_ckey) =
                registered_key(raw_byond).map_err(|_| DENIED)?;
            let resolved_display = if let Some(raw_display) = claims.byond_display_key.as_deref() {
                let (disp_key, disp_ckey) = registered_key(raw_display).map_err(|_| DENIED)?;
                if disp_ckey != normalized_byond_ckey {
                    return Err(DENIED);
                }
                disp_key.to_owned()
            } else if byond_key == normalized_byond_ckey {
                match registered_key(display_key) {
                    Ok((dk, dk_ckey)) if dk_ckey == normalized_byond_ckey => dk.to_owned(),
                    _ => normalized_byond_ckey.clone(),
                }
            } else {
                byond_key.to_owned()
            };
            (Some(normalized_byond_ckey), Some(resolved_display))
        } else {
            (None, None)
        };

        Ok(VerifiedPassport {
            iss: claims.iss,
            sub: claims.sub,
            display_key: display_key.to_owned(),
            ckey: derived_ckey,
            email: claims.email,
            email_verified: claims.email_verified,
            namespace: claims.namespace,
            byond_ckey,
            byond_display_key,
            byond_verified: claims.byond_verified,
        })
    }
}

fn verified_email_matches(
    verified: &VerifiedPassport,
    local_verified_email: Option<&str>,
) -> bool {
    if !verified.email_verified {
        return false;
    }
    let passport_email = verified
        .email
        .as_deref()
        .and_then(|address| email(address).ok());
    local_verified_email
        .zip(passport_email.as_deref())
        .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
}

fn map_constraint_conflict(err: rusqlite::Error) -> Error {
    if err.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation) {
        CONFLICT
    } else {
        Error::from(err)
    }
}

impl Auth {
    pub(super) fn pubkey_challenge(
        &self,
        db: &mut Connection,
        body: &Value,
        ip: &str,
    ) -> Result<Value> {
        if !self.pubkey_enabled() {
            return Err(Error(403, "pubkey_disabled"));
        }
        limit(db, "pubkey_challenge", &[(ip, 30, 600)], 0)?;
        let (display_key, ckey) = registered_key(field(body, "key")?)?;
        let pubkey_bytes = unhex::<32>(field(body, "pubkey")?.trim()).ok_or(INVALID)?;
        let pubkey_hex = hex(&pubkey_bytes);
        let nonce =
            self.tofu_challenges
                .mint(ckey.clone(), display_key.to_owned(), pubkey_hex, ip)?;
        Ok(json!({
            "nonce": nonce,
            "expires_in": TOFU_CHALLENGE_EXPIRES_IN,
            "ckey": ckey,
        }))
    }

    pub(super) fn pubkey_verify(
        &self,
        db: &mut Connection,
        body: &Value,
        ip: &str,
    ) -> Result<Value> {
        if !self.pubkey_enabled() {
            return Err(Error(403, "pubkey_disabled"));
        }
        let (_display_key, ckey) = registered_key(field(body, "key")?)?;
        let pubkey_bytes = unhex::<32>(field(body, "pubkey")?.trim()).ok_or(INVALID)?;
        let pubkey_hex = hex(&pubkey_bytes);
        let nonce = field(body, "nonce")?.trim();
        let sig_bytes = unhex::<64>(field(body, "signature")?.trim()).ok_or(INVALID)?;
        limit(db, "pubkey_verify", &[(ip, 30, 600)], 0)?;

        let challenge = self.tofu_challenges.consume(nonce, &ckey, &pubkey_hex)?;
        let message = format!("dmrun-tofu-v1\n{ckey}\n{nonce}");
        UnparsedPublicKey::new(&signature::ED25519, &pubkey_bytes)
            .verify(message.as_bytes(), &sig_bytes)
            .map_err(|_| DENIED)?;

        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let time = now();
        let existing: Option<(String, i64)> = tx
            .query_row(
                "SELECT pubkey_hex, user_id FROM tofu_keys WHERE ckey=?1",
                [&ckey],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let user_id = if let Some((stored_pubkey_hex, user_id)) = existing {
            if !bool::from(stored_pubkey_hex.as_bytes().ct_eq(pubkey_hex.as_bytes())) {
                return Err(DENIED);
            }
            tx.execute(
                "UPDATE tofu_keys SET last_used_at=?1 WHERE ckey=?2",
                params![time, &ckey],
            )?;
            user_id
        } else {
            let is_reserved = self
                .reserved
                .as_ref()
                .is_some_and(|keys| keys.contains(&ckey))
                || tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM reserved_keys WHERE ckey=?1)",
                    [&ckey],
                    |r| r.get::<_, bool>(0),
                )?;
            if is_reserved {
                return Err(TAKEN);
            }
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM users WHERE ckey=?1 OR byond_ckey=?1)",
                [&ckey],
                |r| r.get(0),
            )?;
            if exists {
                return Err(TAKEN);
            }
            tx.execute(
                "INSERT INTO users(email,ckey,display_key,password_hash,email_verified,created_at)
                 VALUES (NULL,?1,?2,NULL,1,?3)",
                params![&ckey, &challenge.display_key, time],
            )?;
            let user_id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO tofu_keys(ckey,display_key,pubkey_hex,user_id,created_at,last_used_at)
                 VALUES (?1,?2,?3,?4,?5,?5)",
                params![&ckey, &challenge.display_key, &pubkey_hex, user_id, time],
            )?;
            let subject = format!("{pubkey_hex}:{ckey}");
            tx.execute(
                "INSERT INTO sso_links(provider,subject,user_id,created_at) VALUES (?1,?2,?3,?4)",
                params![TOFU_PROVIDER, subject, user_id, time],
            )?;
            user_id
        };
        let session = self.issue(&tx, user_id, ip, false)?;
        tx.commit()?;
        Ok(session)
    }

    pub(super) fn exchange_passport(&self, body: &Value, ip: &str) -> Result<Value> {
        let passport = self.passport.as_ref().ok_or(Error(404, "not_found"))?;
        let raw = field(body, "passport")?;
        let current = now();
        let verified = passport.verify(raw, current)?;

        let (effective_display_key, effective_ckey) = match passport.ckey_policy {
            PassportCkeyPolicy::Namespace => (
                format!("{}{PASSPORT_NAMESPACE_SUFFIX}", verified.display_key),
                format!("{}{PASSPORT_NAMESPACE_SUFFIX}", verified.ckey),
            ),
            PassportCkeyPolicy::Plain => (verified.display_key.clone(), verified.ckey.clone()),
        };
        if effective_ckey.chars().count() > PASSPORT_MAX_CKEY_CHARS {
            return Err(DENIED);
        }

        let verified_byond = if verified.byond_verified {
            match (
                verified.byond_ckey.as_deref(),
                verified.byond_display_key.as_deref(),
            ) {
                (Some(ckey), Some(display)) => Some((ckey, display)),
                _ => return Err(DENIED),
            }
        } else {
            None
        };

        let mut db = self.connect()?;
        limit(&mut db, "passport_exchange", &[(ip, 60, 600)], 0)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let subject = format!("{}:{}", verified.iss, verified.sub);
        let linked = tx
            .query_row(
                "SELECT u.id, u.ckey, u.byond_ckey
                 FROM sso_links l JOIN users u ON l.user_id = u.id
                 WHERE l.provider=?1 AND l.subject=?2",
                params![PASSPORT_PROVIDER, &subject],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .optional()?;
        let id = if let Some((id, user_ckey, user_byond_ckey)) = linked {
            if let Some((byond_ckey, byond_display_key)) = verified_byond {
                if let Some(existing_byond) = user_byond_ckey.as_deref() {
                    if existing_byond != byond_ckey {
                        return Err(CONFLICT);
                    }
                } else {
                    if user_ckey != effective_ckey
                        && user_ckey != verified.ckey
                        && user_ckey != byond_ckey
                    {
                        return Err(CONFLICT);
                    }
                    let taken_elsewhere: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM users WHERE id<>?1 AND (ckey=?2 OR byond_ckey=?2))",
                        params![id, byond_ckey],
                        |r| r.get(0),
                    )?;
                    if taken_elsewhere {
                        return Err(CONFLICT);
                    }
                    let updated = tx
                        .execute(
                            "UPDATE users SET byond_ckey=?1, byond_display_key=?2, byond_verified_at=?3
                             WHERE id=?4 AND byond_ckey IS NULL
                               AND (ckey=?1 OR NOT EXISTS(SELECT 1 FROM sso_links WHERE user_id=?4 AND provider<>'dmrun-passport'))",
                            params![byond_ckey, byond_display_key, current, id],
                        )
                        .map_err(map_constraint_conflict)?;
                    if updated != 1 {
                        return Err(CONFLICT);
                    }
                }
            } else if user_byond_ckey.is_none()
                && user_ckey != effective_ckey
                && user_ckey != verified.ckey
            {
                return Err(CONFLICT);
            }
            id
        } else {
            let id = if let Some((byond_ckey, byond_display_key)) = verified_byond {
                let owner = tx
                    .query_row(
                        "SELECT id, ckey, byond_ckey, CASE WHEN email_verified THEN email END,
                                (password_hash IS NOT NULL),
                                EXISTS(SELECT 1 FROM sso_links WHERE user_id=users.id AND provider=?2),
                                EXISTS(SELECT 1 FROM sso_links WHERE user_id=users.id AND provider<>?2)
                         FROM users WHERE ckey=?1 OR byond_ckey=?1",
                        params![byond_ckey, PASSPORT_PROVIDER],
                        |r| {
                            Ok((
                                r.get::<_, i64>(0)?,
                                r.get::<_, String>(1)?,
                                r.get::<_, Option<String>>(2)?,
                                r.get::<_, Option<String>>(3)?,
                                r.get::<_, bool>(4)?,
                                r.get::<_, bool>(5)?,
                                r.get::<_, bool>(6)?,
                            ))
                        },
                    )
                    .optional()?;
                if let Some((
                    id,
                    owner_ckey,
                    owner_byond_ckey,
                    local_verified_email,
                    has_password,
                    has_passport_link,
                    has_external_sso_link,
                )) = owner
                {
                    if owner_byond_ckey.as_deref() == Some(byond_ckey) {
                        id
                    } else if owner_byond_ckey.is_none()
                        && owner_ckey == byond_ckey
                        && (verified_email_matches(&verified, local_verified_email.as_deref())
                            || (!has_password
                                && local_verified_email.is_none()
                                && !has_passport_link
                                && has_external_sso_link))
                    {
                        let updated = tx
                            .execute(
                                "UPDATE users SET byond_ckey=?1, byond_display_key=?2, byond_verified_at=?3
                                 WHERE id=?4 AND byond_ckey IS NULL",
                                params![byond_ckey, byond_display_key, current, id],
                            )
                            .map_err(map_constraint_conflict)?;
                        if updated != 1 {
                            return Err(CONFLICT);
                        }
                        id
                    } else {
                        return Err(CONFLICT);
                    }
                } else {
                    tx.execute(
                        "INSERT INTO users(email,ckey,display_key,password_hash,email_verified,byond_ckey,byond_display_key,byond_verified_at,created_at)
                         VALUES (NULL,?1,?2,NULL,?3,?1,?2,?4,?4)",
                        params![
                            byond_ckey,
                            byond_display_key,
                            verified.email_verified,
                            current
                        ],
                    )
                    .map_err(map_constraint_conflict)?;
                    tx.last_insert_rowid()
                }
            } else {
                let owner = tx
                    .query_row(
                        "SELECT id, coalesce(byond_ckey, ckey), CASE WHEN email_verified THEN email END
                         FROM users WHERE ckey=?1 OR byond_ckey=?1",
                        [&effective_ckey],
                        |r| {
                            Ok((
                                r.get::<_, i64>(0)?,
                                r.get::<_, String>(1)?,
                                r.get::<_, Option<String>>(2)?,
                            ))
                        },
                    )
                    .optional()?;
                if let Some((id, owned_ckey, local_verified_email)) = owner {
                    if owned_ckey != effective_ckey
                        || !verified_email_matches(&verified, local_verified_email.as_deref())
                    {
                        return Err(CONFLICT);
                    }
                    id
                } else {
                    let is_reserved = self
                        .reserved
                        .as_ref()
                        .is_some_and(|keys| keys.contains(&effective_ckey))
                        || tx.query_row(
                            "SELECT EXISTS(SELECT 1 FROM reserved_keys WHERE ckey=?1)",
                            [&effective_ckey],
                            |r| r.get::<_, bool>(0),
                        )?;
                    if is_reserved {
                        return Err(CONFLICT);
                    }
                    tx.execute(
                        "INSERT INTO users(email,ckey,display_key,password_hash,email_verified,created_at)
                         VALUES (NULL,?1,?2,NULL,?3,?4)",
                        params![
                            &effective_ckey,
                            &effective_display_key,
                            verified.email_verified,
                            current
                        ],
                    )
                    .map_err(map_constraint_conflict)?;
                    tx.last_insert_rowid()
                }
            };
            tx.execute(
                "INSERT INTO sso_links(provider,subject,user_id,created_at) VALUES (?1,?2,?3,?4)",
                params![PASSPORT_PROVIDER, &subject, id, current],
            )
            .map_err(map_constraint_conflict)?;
            id
        };
        let session = self.issue(&tx, id, ip, true)?;
        tx.commit()?;
        Ok(session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    fn gen_keypair() -> (Ed25519KeyPair, [u8; 32]) {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let pubkey: [u8; 32] = pair.public_key().as_ref().try_into().unwrap();
        (pair, pubkey)
    }

    fn sign_passport(pair: &Ed25519KeyPair, payload: &Value) -> String {
        let payload_b64 = encode_base64url_nopad(payload.to_string().as_bytes());
        let signing_input = format!("{PASSPORT_PREFIX}.{payload_b64}");
        let sig = pair.sign(signing_input.as_bytes());
        let sig_b64 = encode_base64url_nopad(sig.as_ref());
        format!("{signing_input}.{sig_b64}")
    }

    #[test]
    fn base64url_roundtrip_and_strict_validation() {
        for bytes in [
            b"".as_slice(),
            b"f",
            b"fo",
            b"foo",
            b"foob",
            b"fooba",
            b"foobar",
            &[0xfb, 0xff, 0xfe, 0x00, 0x01, 0x3f, 0x80, 0xff],
        ] {
            let encoded = encode_base64url_nopad(bytes);
            assert!(!encoded.contains(['+', '/', '=']));
            assert_eq!(decode_base64url_nopad(&encoded).as_deref(), Some(bytes));
        }
        // Reject padding, standard alphabet, invalid length, and non-canonical trailing bits.
        assert!(decode_base64url_nopad("Zm8=").is_none());
        assert!(decode_base64url_nopad("+/==").is_none());
        assert!(decode_base64url_nopad("A").is_none());
        // "Zg" encodes b"f" (0x66 = 011001_10 -> 011001='Z', 100000='g'); "Zh" has non-zero low bits.
        assert_eq!(decode_base64url_nopad("Zg").as_deref(), Some(b"f".as_slice()));
        assert!(decode_base64url_nopad("Zh").is_none());
        // "Zm8" encodes b"fo"; "Zm9" has non-zero low 2 bits (0x3d -> low 2 bits = 1).
        assert_eq!(decode_base64url_nopad("Zm8").as_deref(), Some(b"fo".as_slice()));
        assert!(decode_base64url_nopad("Zm9").is_none());
    }

    #[test]
    fn parse_ed25519_pubkey_accepts_hex_base64url_and_base64() {
        let key: [u8; 32] = [
            0xfb, 0xff, 0xfe, 0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0x10, 0x20, 0x30,
            0x40, 0x50, 0x60, 0x70, 0x80, 0x90, 0xa0, 0xb0, 0xc0, 0xd0, 0xe0, 0xf0, 0x00, 0x11,
            0x22, 0x33, 0x44, 0xff,
        ];
        let lower_hex = hex(&key);
        let upper_hex = lower_hex.to_ascii_uppercase();
        let b64url = encode_base64url_nopad(&key);
        let b64url_padded = format!("{b64url}=");
        let b64std = b64url.replace('-', "+").replace('_', "/");
        let b64std_padded = format!("{b64std}=");
        assert!(b64url.contains('-') || b64url.contains('_'));
        assert_eq!(parse_ed25519_pubkey(&lower_hex), Some(key));
        assert_eq!(parse_ed25519_pubkey(&upper_hex), Some(key));
        assert_eq!(parse_ed25519_pubkey(&b64url), Some(key));
        assert_eq!(parse_ed25519_pubkey(&b64url_padded), Some(key));
        assert_eq!(parse_ed25519_pubkey(&b64std), Some(key));
        assert_eq!(parse_ed25519_pubkey(&b64std_padded), Some(key));

        assert!(parse_ed25519_pubkey("too_short").is_none());
        assert!(parse_ed25519_pubkey(&lower_hex[..62]).is_none());
        assert!(parse_ed25519_pubkey(&format!("{b64url}==")).is_none());
        // Reject mixing standard and URL-safe alphabet characters.
        assert!(parse_ed25519_pubkey(&format!("+_{}", &b64url[2..])).is_none());
    }

    #[test]
    fn tofu_challenges_bound_and_expire() {
        let challenges = TofuChallenges::default();
        let pubkey_hex = "a".repeat(64);
        let nonce = challenges
            .mint("alice".into(), "Alice".into(), pubkey_hex.clone(), "198.51.100.1")
            .unwrap();
        challenges.expire(&nonce);
        assert_eq!(challenges.consume(&nonce, "alice", &pubkey_hex).err(), Some(DENIED));

        let nonce2 = challenges
            .mint("alice".into(), "Alice".into(), pubkey_hex.clone(), "198.51.100.1")
            .unwrap();
        assert_eq!(challenges.consume(&nonce2, "bob", &pubkey_hex).err(), Some(DENIED));
        // Consumed on first attempt (even mismatched), cannot be replayed.
        assert_eq!(challenges.consume(&nonce2, "alice", &pubkey_hex).err(), Some(DENIED));

        // One IP cannot exhaust the global challenge map.
        for _ in 0..MAX_TOFU_CHALLENGES_PER_IP {
            challenges
                .mint("alice".into(), "Alice".into(), pubkey_hex.clone(), "203.0.113.9")
                .unwrap();
        }
        assert_eq!(
            challenges
                .mint("alice".into(), "Alice".into(), pubkey_hex.clone(), "203.0.113.9")
                .err(),
            Some(Error(429, "rate_limited"))
        );

        // Distinct IPs still succeed until the global MAX_TOFU_CHALLENGES ceiling is reached.
        let remaining = MAX_TOFU_CHALLENGES - MAX_TOFU_CHALLENGES_PER_IP;
        for i in 0..remaining {
            let ip = format!("198.51.{}.{}", (i / 250) + 1, (i % 250) + 1);
            challenges
                .mint("alice".into(), "Alice".into(), pubkey_hex.clone(), &ip)
                .unwrap();
        }
        assert_eq!(
            challenges
                .mint("alice".into(), "Alice".into(), pubkey_hex, "198.51.254.254")
                .err(),
            Some(Error(503, "busy"))
        );
    }

    #[test]
    fn hub_passport_verifies_offline_and_enforces_claims() {
        let (pair, pubkey) = gen_keypair();
        let (other_pair, _) = gen_keypair();
        let verifier = HubPassport::new(pubkey, Some("https://hub.example".into()));
        let current = 1_700_000_000i64;
        let valid_payload = json!({
            "iss": "https://hub.example",
            "sub": "user-42",
            "key": "Space Captain",
            "ckey": "spacecaptain",
            "email": "captain@example.com",
            "email_verified": true,
            "iat": current - 10,
            "exp": current + 300,
        });
        let token = sign_passport(&pair, &valid_payload);
        let verified = verifier.verify(&token, current).unwrap();
        assert_eq!(verified.iss, "https://hub.example");
        assert_eq!(verified.sub, "user-42");
        assert_eq!(verified.display_key, "Space Captain");
        assert_eq!(verified.ckey, "spacecaptain");

        // Tampered signature rejected.
        let mut tampered = token.clone().into_bytes();
        let last = tampered.last_mut().unwrap();
        *last = if *last == b'A' { b'B' } else { b'A' };
        assert_eq!(
            verifier.verify(&String::from_utf8(tampered).unwrap(), current).err(),
            Some(DENIED)
        );

        // Wrong signing key rejected.
        let wrong_key_token = sign_passport(&other_pair, &valid_payload);
        assert_eq!(verifier.verify(&wrong_key_token, current).err(), Some(DENIED));

        // Expired passport rejected.
        let expired = sign_passport(
            &pair,
            &json!({
                "iss": "https://hub.example",
                "sub": "user-42",
                "key": "Space Captain",
                "ckey": "spacecaptain",
                "email": null,
                "email_verified": false,
                "iat": current - 600,
                "exp": current,
            }),
        );
        assert_eq!(verifier.verify(&expired, current).err(), Some(DENIED));

        // Future-dated iat beyond 300s clock skew rejected.
        let future = sign_passport(
            &pair,
            &json!({
                "iss": "https://hub.example",
                "sub": "user-42",
                "key": "Space Captain",
                "ckey": "spacecaptain",
                "email": null,
                "email_verified": false,
                "iat": current + 301,
                "exp": current + 600,
            }),
        );
        assert_eq!(verifier.verify(&future, current).err(), Some(DENIED));

        // Wrong issuer rejected.
        let wrong_iss = sign_passport(
            &pair,
            &json!({
                "iss": "https://evil.example",
                "sub": "user-42",
                "key": "Space Captain",
                "ckey": "spacecaptain",
                "email": null,
                "email_verified": false,
                "iat": current - 10,
                "exp": current + 300,
            }),
        );
        assert_eq!(verifier.verify(&wrong_iss, current).err(), Some(DENIED));

        // Mismatched key/ckey rejected.
        let mismatched = sign_passport(
            &pair,
            &json!({
                "iss": "https://hub.example",
                "sub": "user-42",
                "key": "Space Captain",
                "ckey": "otherplayer",
                "email": null,
                "email_verified": false,
                "iat": current - 10,
                "exp": current + 300,
            }),
        );
        assert_eq!(verifier.verify(&mismatched, current).err(), Some(DENIED));

        // Unconstrained issuer accepts any non-empty issuer.
        let any_iss = HubPassport::new(pubkey, None);
        assert!(any_iss.verify(&wrong_iss, current).is_ok());

        // Unicode display key and optional namespace/byond claims verified.
        let unicode_token = sign_passport(
            &pair,
            &json!({
                "iss": "https://hub.example",
                "sub": "user-zh-1",
                "key": "测试玩家",
                "ckey": "测试玩家",
                "namespace": "dmrun",
                "byond_verified": true,
                "byond_ckey": "lanhongqiu",
                "iat": current - 10,
                "exp": current + 300,
            }),
        );
        let verified_zh = verifier.verify(&unicode_token, current).unwrap();
        assert_eq!(verified_zh.display_key, "测试玩家");
        assert_eq!(verified_zh.ckey, "测试玩家");
        assert_eq!(verified_zh.namespace.as_deref(), Some("dmrun"));
        assert!(verified_zh.byond_verified);
        assert_eq!(verified_zh.byond_ckey.as_deref(), Some("lanhongqiu"));

        // byond_verified=true rejects missing, guest, Unicode, or @-bearing byond_ckey.
        for bad_byond in [None, Some(""), Some("guest42"), Some("alice@dmrun"), Some("测试")] {
            let bad = sign_passport(
                &pair,
                &json!({
                    "iss": "https://hub.example",
                    "sub": "user-bad-byond",
                    "key": "ValidName",
                    "ckey": "validname",
                    "byond_verified": true,
                    "byond_ckey": bad_byond,
                    "iat": current - 10,
                    "exp": current + 300,
                }),
            );
            assert_eq!(verifier.verify(&bad, current).err(), Some(DENIED));
        }

        // Unverified byond_ckey is ignored.
        let unverified_byond = sign_passport(
            &pair,
            &json!({
                "iss": "https://hub.example",
                "sub": "user-unverified-byond",
                "key": "ValidName",
                "ckey": "validname",
                "byond_verified": false,
                "byond_ckey": "lanhongqiu",
                "iat": current - 10,
                "exp": current + 300,
            }),
        );
        let v_unverified = verifier.verify(&unverified_byond, current).unwrap();
        assert!(!v_unverified.byond_verified);
        assert!(v_unverified.byond_ckey.is_none());
    }

    fn test_auth(verify_email: bool) -> (tempfile::TempDir, Auth) {
        let dir = tempfile::tempdir().unwrap();
        let mut auth = Auth::open(dir.path(), false, Some(8382)).unwrap();
        auth.verify_email = verify_email;
        auth.mail = Mailer::Dev;
        auth.offline_link = false;
        (dir, auth)
    }

    #[test]
    fn passport_ckey_policy_parsing_and_config_exposure() {
        let (_, pubkey) = gen_keypair();
        let pub_hex = hex(&pubkey);

        // Default (unset) -> Namespace.
        let default_p = HubPassport::configured_from_lookup(|k| match k {
            "DMRUN_HUB_PUBLIC_KEY" => Some(pub_hex.clone()),
            "DMRUN_HUB_ISSUER" => Some("https://dmrun.org".into()),
            _ => None,
        })
        .unwrap()
        .unwrap();
        assert_eq!(default_p.ckey_policy, PassportCkeyPolicy::Namespace);
        let cfg = default_p.config();
        assert_eq!(cfg["enabled"], true);
        assert_eq!(cfg["issuer"], "https://dmrun.org");
        assert_eq!(cfg["ckey_policy"], "namespace");
        assert_eq!(cfg["ckey_suffix"], "@dmrun");

        for val in ["namespace", "dmrun", "hybrid", " HYBRID "] {
            let p = HubPassport::configured_from_lookup(|k| match k {
                "DMRUN_HUB_PUBLIC_KEY" => Some(pub_hex.clone()),
                "DMRUN_PASSPORT_CKEY_POLICY" => Some(val.into()),
                _ => None,
            })
            .unwrap()
            .unwrap();
            assert_eq!(p.ckey_policy, PassportCkeyPolicy::Namespace);
        }

        for val in ["plain", "bare", " Plain "] {
            let p = HubPassport::configured_from_lookup(|k| match k {
                "DMRUN_HUB_PUBLIC_KEY" => Some(pub_hex.clone()),
                "DMRUN_PASSPORT_CKEY_POLICY" => Some(val.into()),
                _ => None,
            })
            .unwrap()
            .unwrap();
            assert_eq!(p.ckey_policy, PassportCkeyPolicy::Plain);
            let pcfg = p.config();
            assert_eq!(pcfg["ckey_policy"], "plain");
            assert!(pcfg["ckey_suffix"].is_null());
        }

        let err = HubPassport::configured_from_lookup(|k| match k {
            "DMRUN_HUB_PUBLIC_KEY" => Some(pub_hex.clone()),
            "DMRUN_PASSPORT_CKEY_POLICY" => Some("invalid-mode".into()),
            _ => None,
        });
        assert!(err.is_err());
    }

    #[test]
    fn passport_key_accepts_unicode_and_rejects_invalid_keys() {
        assert_eq!(passport_key("Lanhongqiu").unwrap(), ("Lanhongqiu", "lanhongqiu".into()));
        assert_eq!(passport_key(" 测试 玩家_01 ").unwrap(), ("测试 玩家_01", "测试玩家01".into()));
        let max24 = "测".repeat(24);
        assert_eq!(passport_key(&max24).unwrap(), (max24.as_str(), max24.clone()));

        for invalid in [
            "",
            "   ",
            "___",
            "Alice@dmrun",
            "guest123",
            "Guest_User",
            "Alice\nBob",
            "Alice!",
            &"测".repeat(25),
        ] {
            assert!(passport_key(invalid).is_err(), "expected {invalid:?} to fail");
        }
    }

    #[test]
    fn passport_namespace_default_isolates_from_reserved_and_byond_users() {
        let (dir, mut auth) = test_auth(true);
        let (hub_pair, hub_pub) = gen_keypair();
        auth.passport = Some(HubPassport::new(hub_pub, Some("https://dmrun.org".into())));

        // Reserve "lanhongqiu" in both file and SQLite, and create a real BYOND user owning it.
        let reserved_path = dir.path().join("reserved-ckeys.txt");
        std::fs::write(&reserved_path, "Lanhongqiu\n").unwrap();
        auth.reserved = Some(reserved::ReservedKeys::open(reserved_path).unwrap());
        auth.connect()
            .unwrap()
            .execute("INSERT INTO reserved_keys VALUES ('lanhongqiu')", [])
            .unwrap();
        let peer: std::net::IpAddr = "127.0.0.1".parse().unwrap();
        let mut native = dmrun_protocol::byond_auth::ParsedAuth::anonymous_guest();
        native.is_guest = false;
        native.key = "Lanhongqiu".into();
        native.ckey = "lanhongqiu".into();
        let weblogin = auth.native_command(".weblogin", &native, true, peer).unwrap();
        let code = weblogin.split_whitespace().nth(3).unwrap();
        let byond_sess = auth
            .request("byond/redeem", "", &json!({"code": code}), "127.0.0.1")
            .unwrap();
        assert_eq!(byond_sess["ckey"], "lanhongqiu");

        // Default Namespace policy maps Lanhongqiu -> Lanhongqiu@dmrun / lanhongqiu@dmrun with zero collision.
        let t = now();
        let passport = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-lan-1",
                "key": "Lanhongqiu",
                "ckey": "lanhongqiu",
                "email": "lan@example.com",
                "email_verified": true,
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let sess = auth
            .request("passport/exchange", "", &json!({"passport": passport}), "127.0.0.1")
            .unwrap();
        assert_eq!(sess["ckey"], "lanhongqiu@dmrun");
        assert_eq!(sess["key"], "Lanhongqiu@dmrun");
        assert!(sess["byond_ckey"].is_null());
        assert_eq!(
            auth.game_key(sess["session_token"].as_str().unwrap()).unwrap(),
            "Lanhongqiu@dmrun"
        );
        assert!(auth.native_world_access("lanhongqiu").unwrap());

        // Returning login reuses the same user row cleanly.
        let sess2 = auth
            .request("passport/exchange", "", &json!({"passport": passport}), "127.0.0.1")
            .unwrap();
        assert_eq!(sess2["ckey"], "lanhongqiu@dmrun");

        // Another subject claiming the same dmrun.org ckey gets 409 ckey_conflict.
        let hijack = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-attacker",
                "key": "Lanhongqiu",
                "ckey": "lanhongqiu",
                "email": "attacker@example.com",
                "email_verified": true,
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        assert_eq!(
            auth.request("passport/exchange", "", &json!({"passport": hijack}), "127.0.0.1"),
            Err(CONFLICT)
        );

        // Local email account with matching email stays isolated in Namespace mode (no auto-merge into bare ckey).
        {
            let db = auth.connect().unwrap();
            db.execute(
                "INSERT INTO users(email,ckey,display_key,password_hash,email_verified,created_at)
                 VALUES ('same@example.com','sameemail','SameEmail',?1,1,?2)",
                params![DUMMY_HASH, t],
            )
            .unwrap();
        }
        let same_email_passport = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-same-email",
                "key": "SameEmail",
                "ckey": "sameemail",
                "email": "same@example.com",
                "email_verified": true,
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let same_email_sess = auth
            .request(
                "passport/exchange",
                "",
                &json!({"passport": same_email_passport}),
                "127.0.0.1",
            )
            .unwrap();
        assert_eq!(same_email_sess["ckey"], "sameemail@dmrun");
        assert!(same_email_sess["email"].is_null());

        // Pre-migration plain passport row still logs in seamlessly under Namespace policy.
        {
            let db = auth.connect().unwrap();
            db.execute(
                "INSERT INTO users(ckey,display_key,email_verified,created_at) VALUES ('preupgrade','PreUpgrade',1,?1)",
                [t],
            )
            .unwrap();
            let uid = db.last_insert_rowid();
            db.execute(
                "INSERT INTO sso_links(provider,subject,user_id,created_at) VALUES ('dmrun-passport','https://dmrun.org:u-legacy',?1,?2)",
                params![uid, t],
            )
            .unwrap();
        }
        let legacy_passport = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-legacy",
                "key": "PreUpgrade",
                "ckey": "preupgrade",
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let legacy_sess = auth
            .request("passport/exchange", "", &json!({"passport": legacy_passport}), "127.0.0.1")
            .unwrap();
        assert_eq!(legacy_sess["ckey"], "preupgrade");
        assert_eq!(legacy_sess["key"], "PreUpgrade");
    }

    #[test]
    fn passport_unicode_key_maps_cleanly_in_namespace_mode() {
        let (_dir, mut auth) = test_auth(true);
        let (hub_pair, hub_pub) = gen_keypair();
        auth.passport = Some(HubPassport::new(hub_pub, Some("https://dmrun.org".into())));
        let t = now();

        let passport = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-zh-1",
                "key": "测试玩家",
                "ckey": "测试玩家",
                "email": "zh@example.com",
                "email_verified": true,
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let sess = auth
            .request("passport/exchange", "", &json!({"passport": passport}), "127.0.0.1")
            .unwrap();
        assert_eq!(sess["ckey"], "测试玩家@dmrun");
        assert_eq!(sess["key"], "测试玩家@dmrun");
        assert_eq!(
            auth.game_key(sess["session_token"].as_str().unwrap()).unwrap(),
            "测试玩家@dmrun"
        );
    }

    #[test]
    fn passport_user_can_link_verified_byond_and_relogin_seamlessly() {
        let (_dir, mut auth) = test_auth(true);
        let (hub_pair, hub_pub) = gen_keypair();
        auth.passport = Some(HubPassport::new(hub_pub, Some("https://dmrun.org".into())));
        let t = now();
        let ip = "198.51.100.42";
        let peer: std::net::IpAddr = ip.parse().unwrap();

        // 1. Passport user links BYOND via .byondlink code.
        let p1 = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-link-1",
                "key": "Alice",
                "ckey": "alice",
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let s1 = auth
            .request("passport/exchange", "", &json!({"passport": p1}), ip)
            .unwrap();
        assert_eq!(s1["ckey"], "alice@dmrun");
        let tok1 = s1["session_token"].as_str().unwrap();

        let link = auth
            .request("byond/link-start", tok1, &Value::Null, ip)
            .unwrap();
        let mut native = dmrun_protocol::byond_auth::ParsedAuth::anonymous_guest();
        native.is_guest = false;
        native.key = "Lanhongqiu".into();
        native.ckey = "lanhongqiu".into();
        let cmd = format!(".byondlink {}", link["code"].as_str().unwrap());
        assert!(auth
            .native_command(&cmd, &native, true, peer)
            .unwrap()
            .starts_with("Linked."));

        // Subsequent Passport login returns the linked verified BYOND ckey!
        let s1_after = auth
            .request("passport/exchange", "", &json!({"passport": p1}), ip)
            .unwrap();
        assert_eq!(s1_after["ckey"], "lanhongqiu");
        assert_eq!(s1_after["key"], "Lanhongqiu");
        assert_eq!(s1_after["byond_ckey"], "lanhongqiu");
        assert_eq!(
            auth.game_key(s1_after["session_token"].as_str().unwrap()).unwrap(),
            "Lanhongqiu"
        );

        // 2. Passport user links BYOND via one-click web session (byond_web_start/complete/poll).
        let p2 = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-link-2",
                "key": "测试玩家",
                "ckey": "测试玩家",
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let s2 = auth
            .request("passport/exchange", "", &json!({"passport": p2}), ip)
            .unwrap();
        assert_eq!(s2["ckey"], "测试玩家@dmrun");
        let tok2 = s2["session_token"].as_str().unwrap();

        let started = auth.byond_web_start("link", Some(tok2), ip).unwrap();
        let sid = started["session_id"].as_str().unwrap();
        let mut native2 = dmrun_protocol::byond_auth::ParsedAuth::anonymous_guest();
        native2.is_guest = false;
        native2.key = "VeteranTwo".into();
        native2.ckey = "veterantwo".into();
        let msg = auth.byond_web_complete_native(&native2, true, peer).unwrap();
        assert!(msg.contains("veterantwo"));
        let polled = auth.byond_web_poll(sid, ip).unwrap();
        assert_eq!(polled["status"], "ok");
        assert_eq!(polled["byond_ckey"], "veterantwo");

        let s2_after = auth
            .request("passport/exchange", "", &json!({"passport": p2}), ip)
            .unwrap();
        assert_eq!(s2_after["ckey"], "veterantwo");
        assert_eq!(s2_after["key"], "VeteranTwo");
        assert_eq!(s2_after["byond_ckey"], "veterantwo");

        // 3. Non-passport SSO account (community-sso) remains locked to its SSO ckey.
        let sso_token = {
            let db = auth.connect().unwrap();
            db.execute(
                "INSERT INTO users(ckey,display_key,created_at) VALUES ('ssolocked','ssolocked',?1)",
                [t],
            )
            .unwrap();
            let uid = db.last_insert_rowid();
            db.execute(
                "INSERT INTO sso_links(provider,subject,user_id,created_at) VALUES ('community-sso','fb-1',?1,?2)",
                params![uid, t],
            )
            .unwrap();
            auth.issue(&db, uid, ip, false).unwrap()["session_token"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let sso_link = auth
            .request("byond/link-start", &sso_token, &Value::Null, ip)
            .unwrap();
        let mut native3 = dmrun_protocol::byond_auth::ParsedAuth::anonymous_guest();
        native3.is_guest = false;
        native3.key = "DifferentByond".into();
        native3.ckey = "differentbyond".into();
        assert!(auth
            .native_command(
                &format!(".byondlink {}", sso_link["code"].as_str().unwrap()),
                &native3,
                true,
                peer
            )
            .unwrap()
            .contains("already claimed"));

        let sso_web = auth.byond_web_start("link", Some(&sso_token), ip).unwrap();
        let sso_sid = sso_web["session_id"].as_str().unwrap();
        let _ = auth.byond_web_complete_native(&native3, true, peer);
        assert_eq!(auth.byond_web_poll(sso_sid, ip).unwrap()["status"], "error");
    }

    #[test]
    fn passport_with_verified_byond_claim_binds_and_enforces_ownership() {
        let (dir, mut auth) = test_auth(true);
        let (hub_pair, hub_pub) = gen_keypair();
        auth.passport = Some(HubPassport::new(hub_pub, Some("https://dmrun.org".into())));
        let t = now();

        // Reserve "lanhongqiu" — verified BYOND passport still binds cleanly.
        let reserved_path = dir.path().join("reserved-ckeys.txt");
        std::fs::write(&reserved_path, "Lanhongqiu\n").unwrap();
        auth.reserved = Some(reserved::ReservedKeys::open(reserved_path).unwrap());
        auth.connect()
            .unwrap()
            .execute("INSERT INTO reserved_keys VALUES ('lanhongqiu')", [])
            .unwrap();

        let p_byond = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-byond-1",
                "key": "Lanhongqiu",
                "ckey": "lanhongqiu",
                "byond_verified": true,
                "byond_ckey": "lanhongqiu",
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let sess = auth
            .request("passport/exchange", "", &json!({"passport": p_byond}), "127.0.0.1")
            .unwrap();
        assert_eq!(sess["ckey"], "lanhongqiu");
        assert_eq!(sess["key"], "Lanhongqiu");
        assert_eq!(sess["byond_ckey"], "lanhongqiu");
        let verified_at: Option<i64> = auth
            .connect()
            .unwrap()
            .query_row(
                "SELECT byond_verified_at FROM users WHERE byond_ckey='lanhongqiu'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(verified_at.is_some());

        // Different subject claiming the same verified BYOND ckey fails with 409 ckey_conflict.
        let p_other = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-byond-2",
                "key": "OtherName",
                "ckey": "othername",
                "byond_verified": true,
                "byond_ckey": "lanhongqiu",
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        assert_eq!(
            auth.request("passport/exchange", "", &json!({"passport": p_other}), "127.0.0.1"),
            Err(CONFLICT)
        );

        // Existing unlinked passport user later presenting verified BYOND claim upgrades seamlessly.
        let p_initial = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-upgrade-1",
                "key": "SpacePilot",
                "ckey": "spacepilot",
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let s_initial = auth
            .request("passport/exchange", "", &json!({"passport": p_initial}), "127.0.0.1")
            .unwrap();
        assert_eq!(s_initial["ckey"], "spacepilot@dmrun");

        let p_upgraded = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-upgrade-1",
                "key": "SpacePilot",
                "ckey": "spacepilot",
                "byond_verified": true,
                "byond_ckey": "realpilot",
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let s_upgraded = auth
            .request("passport/exchange", "", &json!({"passport": p_upgraded}), "127.0.0.1")
            .unwrap();
        assert_eq!(s_upgraded["ckey"], "realpilot");
        assert_eq!(s_upgraded["byond_ckey"], "realpilot");

        // Conflicting verified BYOND claim for same subject after binding is rejected.
        let p_changed = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-upgrade-1",
                "key": "SpacePilot",
                "ckey": "spacepilot",
                "byond_verified": true,
                "byond_ckey": "otherpilot",
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        assert_eq!(
            auth.request("passport/exchange", "", &json!({"passport": p_changed}), "127.0.0.1"),
            Err(CONFLICT)
        );

        // Verified BYOND passport cannot silently take over an unrelated local email account holding the bare ckey.
        {
            let db = auth.connect().unwrap();
            db.execute(
                "INSERT INTO users(email,ckey,display_key,password_hash,email_verified,created_at)
                 VALUES ('local@example.com','localowner','LocalOwner',?1,1,?2)",
                params![DUMMY_HASH, t],
            )
            .unwrap();
        }
        let p_hijack_local = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-byond-hijack-local",
                "key": "LocalOwner",
                "ckey": "localowner",
                "email": "other@example.com",
                "email_verified": true,
                "byond_verified": true,
                "byond_ckey": "localowner",
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        assert_eq!(
            auth.request("passport/exchange", "", &json!({"passport": p_hijack_local}), "127.0.0.1"),
            Err(CONFLICT)
        );

        // Verified BYOND passport cleanly links to an existing local verified BYOND-only account with the same byond_ckey.
        let peer: std::net::IpAddr = "127.0.0.1".parse().unwrap();
        let mut native = dmrun_protocol::byond_auth::ParsedAuth::anonymous_guest();
        native.is_guest = false;
        native.key = "ExistingByond".into();
        native.ckey = "existingbyond".into();
        let weblogin = auth.native_command(".weblogin", &native, true, peer).unwrap();
        let code = weblogin.split_whitespace().nth(3).unwrap();
        auth.request("byond/redeem", "", &json!({"code": code}), "127.0.0.1")
            .unwrap();
        let p_existing_byond = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-existing-byond",
                "key": "测试玩家",
                "ckey": "测试玩家",
                "byond_verified": true,
                "byond_ckey": "existingbyond",
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let s_existing = auth
            .request(
                "passport/exchange",
                "",
                &json!({"passport": p_existing_byond}),
                "127.0.0.1",
            )
            .unwrap();
        assert_eq!(s_existing["ckey"], "existingbyond");
        assert_eq!(s_existing["key"], "ExistingByond");
        assert_eq!(s_existing["byond_ckey"], "existingbyond");

        // Verified BYOND passport safely merges into an existing passwordless external-SSO row
        // (e.g. a Community SSO provider that verified ss13_ckey_verified without storing email/byond_ckey),
        // keeping one unified user row while still rejecting a second distinct Hub subject.
        let sso_uid = {
            let db = auth.connect().unwrap();
            db.execute(
                "INSERT INTO users(ckey,display_key,created_at) VALUES ('confront','confront',?1)",
                [t - 100],
            )
            .unwrap();
            let uid = db.last_insert_rowid();
            db.execute(
                "INSERT INTO sso_links(provider,subject,user_id,created_at) VALUES ('community-sso','fb-sub-1',?1,?2)",
                params![uid, t - 100],
            )
            .unwrap();
            uid
        };
        let p_byond_merge = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "hub-confront-1",
                "key": "Confront",
                "ckey": "confront",
                "byond_verified": true,
                "byond_ckey": "confront",
                "byond_display_key": "Confront",
                "has_dmrun_account": false,
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let s_merged = auth
            .request("passport/exchange", "", &json!({"passport": p_byond_merge}), "127.0.0.1")
            .unwrap();
        assert_eq!(s_merged["ckey"], "confront");
        assert_eq!(s_merged["byond_ckey"], "confront");
        {
            let db = auth.connect().unwrap();
            let linked_uid: i64 = db
                .query_row(
                    "SELECT user_id FROM sso_links WHERE provider=?1 AND subject='https://dmrun.org:hub-confront-1'",
                    [PASSPORT_PROVIDER],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(linked_uid, sso_uid);
        }
        // Upgrading the same Hub subject after binding a DMRun email account stays on the merged row.
        let p_bound_dmrun = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "hub-confront-1",
                "key": "ConfrontHub",
                "ckey": "confronthub",
                "email": "confront@example.com",
                "email_verified": true,
                "byond_verified": true,
                "byond_ckey": "confront",
                "byond_display_key": "Confront",
                "has_dmrun_account": true,
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let s_bound = auth
            .request("passport/exchange", "", &json!({"passport": p_bound_dmrun}), "127.0.0.1")
            .unwrap();
        assert_eq!(s_bound["ckey"], "confront");
        assert_eq!(s_bound["byond_ckey"], "confront");

        // A DIFFERENT Hub subject attempting to claim the merged account still fails with 409 ckey_conflict.
        let p_other_hub = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "hub-impostor-2",
                "key": "Confront",
                "ckey": "confront",
                "byond_verified": true,
                "byond_ckey": "confront",
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        assert_eq!(
            auth.request("passport/exchange", "", &json!({"passport": p_other_hub}), "127.0.0.1"),
            Err(CONFLICT)
        );
    }

    #[test]
    fn passport_plain_policy_preserves_bare_ckey_and_reserved_conflicts() {
        let (dir, mut auth) = test_auth(true);
        let (hub_pair, hub_pub) = gen_keypair();
        auth.passport = Some(HubPassport::new_with_policy(
            hub_pub,
            Some("https://dmrun.org".into()),
            PassportCkeyPolicy::Plain,
        ));
        let reserved_path = dir.path().join("reserved-ckeys.txt");
        std::fs::write(&reserved_path, "ReservedVeteran\n").unwrap();
        auth.reserved = Some(reserved::ReservedKeys::open(reserved_path).unwrap());
        auth.connect()
            .unwrap()
            .execute("INSERT INTO reserved_keys VALUES ('sqltablekey')", [])
            .unwrap();
        let t = now();

        let p_ok = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-plain-1",
                "key": "Plain Captain",
                "ckey": "plaincaptain",
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let sess = auth
            .request("passport/exchange", "", &json!({"passport": p_ok}), "127.0.0.1")
            .unwrap();
        assert_eq!(sess["ckey"], "plaincaptain");
        assert_eq!(sess["key"], "Plain Captain");

        for (sub, key, ckey) in [
            ("u-plain-res1", "ReservedVeteran", "reservedveteran"),
            ("u-plain-res2", "SqlTableKey", "sqltablekey"),
        ] {
            let p_res = sign_passport(
                &hub_pair,
                &json!({
                    "iss": "https://dmrun.org",
                    "sub": sub,
                    "key": key,
                    "ckey": ckey,
                    "iat": t - 5,
                    "exp": t + 300,
                }),
            );
            assert_eq!(
                auth.request("passport/exchange", "", &json!({"passport": p_res}), "127.0.0.1"),
                Err(CONFLICT)
            );
        }
    }

    #[test]
    fn passport_preserves_byond_display_key_when_dmrun_handle_differs() {
        let (_dir, mut auth) = test_auth(true);
        let (hub_pair, hub_pub) = gen_keypair();
        let verifier = HubPassport::new(hub_pub, Some("https://dmrun.org".into()));
        let t = now();

        // 1. Fresh user with DMRun handle "AliceCN" and verified BYOND key "Alice".
        let p_alice = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-alice-cn",
                "key": "AliceCN",
                "ckey": "alicecn",
                "byond_verified": true,
                "byond_ckey": "alice",
                "byond_display_key": "Alice",
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let verified = verifier.verify(&p_alice, t).unwrap();
        assert_eq!(verified.byond_ckey.as_deref(), Some("alice"));
        assert_eq!(verified.byond_display_key.as_deref(), Some("Alice"));

        auth.passport = Some(verifier);
        let sess = auth
            .request("passport/exchange", "", &json!({"passport": p_alice}), "127.0.0.1")
            .unwrap();
        assert_eq!(sess["ckey"], "alice");
        assert_eq!(sess["key"], "Alice");
        assert_eq!(sess["byond_ckey"], "alice");
        assert_eq!(
            auth.game_key(sess["session_token"].as_str().unwrap()).unwrap(),
            "Alice"
        );

        // 2. Existing unlinked @dmrun user upgrades with distinct DMRun handle + verified byond_display_key.
        let p_bob_initial = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-bob-cn",
                "key": "BobCN",
                "ckey": "bobcn",
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let s_bob_initial = auth
            .request("passport/exchange", "", &json!({"passport": p_bob_initial}), "127.0.0.1")
            .unwrap();
        assert_eq!(s_bob_initial["ckey"], "bobcn@dmrun");
        assert_eq!(s_bob_initial["key"], "BobCN@dmrun");

        let p_bob_linked = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-bob-cn",
                "key": "BobCN",
                "ckey": "bobcn",
                "byond_verified": true,
                "byond_ckey": "bobbyond",
                "byond_display_key": "Bob_BYOND",
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let s_bob_linked = auth
            .request("passport/exchange", "", &json!({"passport": p_bob_linked}), "127.0.0.1")
            .unwrap();
        assert_eq!(s_bob_linked["ckey"], "bobbyond");
        assert_eq!(s_bob_linked["key"], "Bob_BYOND");
        assert_eq!(s_bob_linked["byond_ckey"], "bobbyond");
        assert_eq!(
            auth.game_key(s_bob_linked["session_token"].as_str().unwrap()).unwrap(),
            "Bob_BYOND"
        );

        // 3. Mismatched or invalid byond_display_key is rejected.
        for bad_display in ["Mallory", "Alice@dmrun", "", "测试"] {
            let p_bad = sign_passport(
                &hub_pair,
                &json!({
                    "iss": "https://dmrun.org",
                    "sub": "u-bad-display",
                    "key": "AliceCN",
                    "ckey": "alicecn",
                    "byond_verified": true,
                    "byond_ckey": "alice",
                    "byond_display_key": bad_display,
                    "iat": t - 5,
                    "exp": t + 300,
                }),
            );
            assert_eq!(
                auth.request("passport/exchange", "", &json!({"passport": p_bad}), "127.0.0.1"),
                Err(DENIED),
                "expected byond_display_key {bad_display:?} to be rejected"
            );
        }

        // 4. Fallback when byond_display_key is omitted: matches verified.display_key if ckey matches, else byond_ckey.
        let p_fallback_match = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-delta",
                "key": "Delta_One",
                "ckey": "deltaone",
                "byond_verified": true,
                "byond_ckey": "deltaone",
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let s_delta = auth
            .request("passport/exchange", "", &json!({"passport": p_fallback_match}), "127.0.0.1")
            .unwrap();
        assert_eq!(s_delta["ckey"], "deltaone");
        assert_eq!(s_delta["key"], "Delta_One");

        let p_fallback_diff = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "u-charlie",
                "key": "CharlieCN",
                "ckey": "charliecn",
                "byond_verified": true,
                "byond_ckey": "charlie",
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let s_charlie = auth
            .request("passport/exchange", "", &json!({"passport": p_fallback_diff}), "127.0.0.1")
            .unwrap();
        assert_eq!(s_charlie["ckey"], "charlie");
        assert_eq!(s_charlie["key"], "charlie");
    }

    #[test]
    fn disabled_pubkey_endpoints_return_403_pubkey_disabled() {
        let (_dir, auth) = test_auth(true);
        assert!(!auth.pubkey_enabled());
        let (_pair, pubkey) = gen_keypair();
        let pub_hex = hex(&pubkey);
        assert_eq!(
            auth.request(
                "pubkey/challenge",
                "",
                &json!({"key": "DisabledUser", "pubkey": pub_hex}),
                "127.0.0.1",
            ),
            Err(Error(403, "pubkey_disabled"))
        );
        assert_eq!(
            auth.request(
                "pubkey/verify",
                "",
                &json!({"key": "DisabledUser", "pubkey": pub_hex, "nonce": "00", "signature": "00"}),
                "127.0.0.1",
            ),
            Err(Error(403, "pubkey_disabled"))
        );
    }

    #[test]
    fn passport_byond_user_can_also_sign_in_via_trusted_community_sso_without_conflict() {
        let (_dir, mut auth) = test_auth(false);
        let (hub_pair, hub_pubkey) = gen_keypair();
        let pub_hex = hex(&hub_pubkey);
        let passport_cfg = HubPassport::configured_from_lookup(|k| match k {
            "DMRUN_HUB_PUBLIC_KEY" => Some(pub_hex.clone()),
            "DMRUN_HUB_ISSUER" => Some("https://dmrun.org".into()),
            "DMRUN_HUB_URL" => Some("https://mirror.example.org/".into()),
            _ => None,
        })
        .unwrap()
        .unwrap();
        assert_eq!(passport_cfg.config()["url"], "https://mirror.example.org");
        auth.passport = Some(passport_cfg);

        // Start a mock Community SSO `/me` endpoint serving two subjects for testing.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = std::thread::spawn(move || {
            use std::io::{Read, Write};
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let subject = if req.contains("sso_cookie=second-sub") {
                    "sso-user-2"
                } else {
                    "sso-user-1"
                };
                let body = json!({
                    "user": {
                        "id": subject,
                        "email": null,
                        "ss13_ckey": "BridgePilot",
                        "ss13_ckey_verified": true,
                        "is_banned": false
                    }
                })
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let fb = sso::Feedback::new_with_config(
            &format!("http://{addr}/api/auth/me"),
            "auth/sso/feedback".into(),
            "https://sso.community.example/login".into(),
            "/".into(),
            Some("社区通行证".into()),
            Some("Community SSO".into()),
            Some("community-portal".into()),
            Some("sso_cookie".into()),
            None,
            None,
        )
        .unwrap();
        assert_eq!(fb.config()["domain"], "https://sso.community.example");
        auth.feedback = Some(fb);

        // 1. Player signs in FIRST via BYOND-verified DMRun Passport (no email).
        let t = now();
        let p = sign_passport(
            &hub_pair,
            &json!({
                "iss": "https://dmrun.org",
                "sub": "hub-u-900",
                "key": "BridgePilot",
                "ckey": "bridgepilot",
                "byond_verified": true,
                "byond_ckey": "bridgepilot",
                "byond_display_key": "BridgePilot",
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let p_session = auth
            .request("passport/exchange", "", &json!({"passport": p}), "127.0.0.1")
            .unwrap();
        assert_eq!(p_session["ckey"], "bridgepilot");

        // 2. Same player later signs in via Community SSO verifying the same ckey -> succeeds and shares local user!
        let redirect1 = auth
            .feedback_redirect(["sso_cookie=first-sub"].into_iter())
            .unwrap();
        let code1 = redirect1
            .strip_prefix("/#sso-code=")
            .expect("expected first community SSO login to link onto existing verified byond user");
        let sso_session = auth
            .request("sso/exchange", "", &json!({"code": code1}), "127.0.0.1")
            .unwrap();
        assert_eq!(sso_session["ckey"], "bridgepilot");

        // 3. A SECOND distinct Community SSO subject claiming the same ckey is still blocked with ckey_conflict!
        let redirect2 = auth
            .feedback_redirect(["sso_cookie=second-sub"].into_iter())
            .unwrap();
        assert_eq!(redirect2, "/#sso-error=ckey_conflict");

        let _ = srv.join();
    }
}
