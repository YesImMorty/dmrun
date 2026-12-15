use super::*;
use serde::Deserialize;
use std::{
    collections::HashMap,
    io::Read,
    sync::Mutex,
    time::{Duration, Instant},
};

const DEFAULT_PROVIDER: &str = "community-sso";
const DEFAULT_LABEL_ZH: &str = "社区账号";
const DEFAULT_LABEL_EN: &str = "Community SSO";
const HUB_PROVIDER: &str = "dmrun-hub";
const DEFAULT_COOKIE: &str = "tg_feedback_session";
const CODE_LIFETIME: Duration = Duration::from_secs(60);
const HUB_CODE_TTL: i64 = 60;
const MAX_PENDING_CODES: usize = 1024;
const CONFLICT: Error = Error(409, "ckey_conflict");
const UPSTREAM: &str = "upstream_error";

pub(super) struct HubSso {
    public_url: String,
    exchange_url: String,
    secret: String,
    server_id: Option<String>,
    http: ureq::Agent,
}

#[derive(Deserialize)]
struct HubExchangeReply {
    hub_user_id: i64,
    ckey: String,
    key: String,
    byond_ckey: Option<String>,
    email: Option<String>,
    email_verified: bool,
}

impl HubSso {
    pub(super) fn configured() -> anyhow::Result<Option<Self>> {
        Self::configured_from_lookup(|key| {
            dmrun_core::settings::env_var(key)
                .ok()
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        })
    }

    fn configured_from_lookup(mut env: impl FnMut(&str) -> Option<String>) -> anyhow::Result<Option<Self>> {
        // Only enable legacy Hub SSO code exchange when `DMRUN_HUB_SECRET` is explicitly set.
        // Setting `DMRUN_HUB_URL` alone (or with `DMRUN_HUB_HEARTBEAT_SECRET`) is used for
        // Serverless CF Hub directory heartbeats and must not fail server boot.
        let Some(secret) = env("DMRUN_HUB_SECRET") else {
            return Ok(None);
        };
        let public_url = env("DMRUN_HUB_URL")
            .ok_or_else(|| anyhow::anyhow!("DMRUN_HUB_URL is required with DMRUN_HUB_SECRET"))?;
        let public = http_url(&public_url)
            .ok_or_else(|| anyhow::anyhow!("invalid DMRUN_HUB_URL"))?;
        let exchange_url = match env("DMRUN_HUB_EXCHANGE_URL") {
            Some(url) => http_url(&url)
                .ok_or_else(|| anyhow::anyhow!("invalid DMRUN_HUB_EXCHANGE_URL"))?
                .to_string(),
            None => format!("{}/api/sso/exchange", public.as_str().trim_end_matches('/')),
        };
        let timeout = Duration::from_secs(5);
        Ok(Some(Self {
            public_url: public.as_str().trim_end_matches('/').to_owned(),
            exchange_url,
            secret,
            server_id: env("DMRUN_HUB_SERVER_ID"),
            http: ureq::AgentBuilder::new()
                .try_proxy_from_env(false)
                .redirects(0)
                .timeout_connect(timeout)
                .timeout(timeout)
                .build(),
        }))
    }

    pub(super) fn config(&self) -> Value {
        json!({
            "enabled": true,
            "url": self.public_url,
            "server_id": self.server_id,
        })
    }

    fn exchange(&self, code: &str) -> Result<HubExchangeReply> {
        let code = code.trim();
        if code.len() < 16 || code.len() > 128 || !code.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(DENIED);
        }
        let response = self
            .http
            .post(&self.exchange_url)
            .set("Authorization", &format!("Bearer {}", self.secret))
            .set("Content-Type", "application/json")
            .set("Accept", "application/json")
            .send_string(&json!({ "code": code }).to_string())
            .map_err(|err| match err {
                ureq::Error::Status(401 | 403 | 404, _) => DENIED,
                _ => Error(503, "unavailable"),
            })?;
        const MAX: usize = 64 * 1024;
        let mut body = Vec::new();
        response
            .into_reader()
            .take(MAX as u64 + 1)
            .read_to_end(&mut body)
            .map_err(|_| Error(503, "unavailable"))?;
        if body.len() > MAX {
            return Err(Error(503, "unavailable"));
        }
        serde_json::from_slice(&body).map_err(|_| Error(503, "unavailable"))
    }
}

pub(super) struct Feedback {
    provider_id: String,
    cookie_name: String,
    unlink_secret: Option<String>,
    domain: Option<String>,
    me_url: url::Url,
    entry_url: String,
    login_url: String,
    return_url: String,
    label: Option<String>,
    label_en: Option<String>,
    http: ureq::Agent,
    pending: Mutex<HashMap<[u8; 32], PendingSession>>,
}

struct PendingSession {
    id: i64,
    ckey: String,
    token: String,
    expiry: Instant,
}

#[derive(Deserialize)]
struct Me {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    user: Option<FeedbackUser>,
}

#[derive(Deserialize)]
struct FeedbackUser {
    id: String,
    email: Option<String>,
    ss13_ckey: Option<String>,
    ss13_ckey_verified: bool,
    is_banned: bool,
}

fn local_path(path: &str) -> bool {
    !path.is_empty()
        && path.bytes().all(|b| b.is_ascii_graphic())
        && !path.contains(['\\', '#', ':'])
        && !path.contains("//")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_codes_are_rejected_and_pending_codes_stay_bounded() {
        let feedback = Feedback::new(
            "http://127.0.0.1:8791/feedback/api/auth/me",
            "auth/sso/feedback".into(),
            "/feedback/".into(),
            "/play/".into(),
            None,
        )
        .unwrap();
        assert!(matches!(feedback.consume(&"0".repeat(64)), Err(DENIED)));
        let code = feedback.mint(1, "player".into()).unwrap();
        let hash: [u8; 32] = Sha256::digest(code.as_bytes()).into();
        feedback
            .pending
            .lock()
            .unwrap()
            .get_mut(&hash)
            .unwrap()
            .expiry = Instant::now();
        assert!(matches!(feedback.consume(&code), Err(DENIED)));
        for _ in 0..MAX_PENDING_CODES {
            feedback.mint(1, "player".into()).unwrap();
        }
        assert_eq!(feedback.mint(1, "player".into()), Err(UPSTREAM));
    }
    #[test]
    fn hub_sso_ignores_hub_url_without_legacy_secret() {
        let res = HubSso::configured_from_lookup(|k| match k {
            "DMRUN_HUB_URL" => Some("https://hub.dmrun.org".into()),
            "DMRUN_HUB_HEARTBEAT_SECRET" => Some("hb-secret".into()),
            _ => None,
        })
        .unwrap();
        assert!(res.is_none());

        let legacy = HubSso::configured_from_lookup(|k| match k {
            "DMRUN_HUB_URL" => Some("https://hub.dmrun.org".into()),
            "DMRUN_HUB_SECRET" => Some("legacy-secret".into()),
            _ => None,
        })
        .unwrap();
        assert!(legacy.is_some());
    }

    #[test]
    fn feedback_defaults_are_generic_and_overridable() {
        let default_fb = Feedback::new(
            "http://127.0.0.1:8791/api/auth/me",
            "auth/sso/feedback".into(),
            "/login/".into(),
            "/".into(),
            None,
        )
        .unwrap();
        assert_eq!(default_fb.provider_id, "community-sso");
        assert_eq!(default_fb.config()["label"], "社区账号");
        assert_eq!(default_fb.config()["label_en"], "Community SSO");

        let custom_fb = Feedback::new_with_options(
            "http://127.0.0.1:8791/api/auth/me",
            "auth/sso/feedback".into(),
            "/login/".into(),
            "/".into(),
            Some("星际通行证".into()),
            Some("Station Passport".into()),
            Some("station-sso".into()),
        )
        .unwrap();
        assert_eq!(custom_fb.provider_id, "station-sso");
        assert_eq!(custom_fb.config()["label"], "星际通行证");
        assert_eq!(custom_fb.config()["label_en"], "Station Passport");
    }
}

fn valid_provider_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn constant_time_secret_eq(a: &str, b: &str) -> bool {
    let da: [u8; 32] = Sha256::digest(a.as_bytes()).into();
    let db: [u8; 32] = Sha256::digest(b.as_bytes()).into();
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= da[i] ^ db[i];
    }
    diff == 0 && a.len() == b.len()
}

fn valid_cookie_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+' | b'-' | b'.' | b'^'
                        | b'_' | b'`' | b'|' | b'~'
                )
        })
}

impl Feedback {
    pub(super) fn configured() -> anyhow::Result<Option<Self>> {
        let env = |key| {
            dmrun_core::settings::env_var(key)
                .ok()
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        let Some(me_url) = env("DMRUN_SSO_ME_URL").or_else(|| env("DMRUN_SSO_FEEDBACK_ME_URL"))
        else {
            return Ok(None);
        };
        Self::new_with_config(
            &me_url,
            env("DMRUN_SSO_ENTRY_URL")
                .or_else(|| env("DMRUN_SSO_FEEDBACK_ENTRY_URL"))
                .unwrap_or_else(|| "auth/sso/feedback".into()),
            env("DMRUN_SSO_LOGIN_URL")
                .or_else(|| env("DMRUN_SSO_FEEDBACK_LOGIN_URL"))
                .unwrap_or_else(|| "/feedback/".into()),
            env("DMRUN_SSO_RETURN_URL")
                .or_else(|| env("DMRUN_SSO_FEEDBACK_RETURN_URL"))
                .unwrap_or_else(|| "/".into()),
            env("DMRUN_SSO_FEEDBACK_LABEL").or_else(|| env("DMRUN_SSO_LABEL")),
            env("DMRUN_SSO_FEEDBACK_LABEL_EN").or_else(|| env("DMRUN_SSO_LABEL_EN")),
            env("DMRUN_SSO_PROVIDER_ID"),
            env("DMRUN_SSO_COOKIE_NAME"),
            env("DMRUN_SSO_UNLINK_SECRET"),
            env("DMRUN_SSO_DOMAIN"),
        )
        .map(Some)
    }

    #[cfg(test)]
    pub(super) fn new(
        me_url: &str,
        entry_url: String,
        login_url: String,
        return_url: String,
        label: Option<String>,
    ) -> anyhow::Result<Self> {
        Self::new_with_config(
            me_url,
            entry_url,
            login_url,
            return_url,
            label,
            None,
            None,
            None,
            None,
            None,
        )
    }

    #[cfg(test)]
    pub(super) fn with_unlink_secret(mut self, secret: impl Into<String>) -> Self {
        self.unlink_secret = Some(secret.into());
        self
    }

    #[cfg(test)]
    pub(super) fn with_cookie_name(mut self, name: impl Into<String>) -> Self {
        self.cookie_name = name.into();
        self
    }

    #[cfg(test)]
    pub(super) fn new_with_options(
        me_url: &str,
        entry_url: String,
        login_url: String,
        return_url: String,
        label: Option<String>,
        label_en: Option<String>,
        provider_id: Option<String>,
    ) -> anyhow::Result<Self> {
        Self::new_with_config(
            me_url,
            entry_url,
            login_url,
            return_url,
            label,
            label_en,
            provider_id,
            None,
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn new_with_config(
        me_url: &str,
        entry_url: String,
        login_url: String,
        return_url: String,
        label: Option<String>,
        label_en: Option<String>,
        provider_id: Option<String>,
        cookie_name: Option<String>,
        unlink_secret: Option<String>,
        domain: Option<String>,
    ) -> anyhow::Result<Self> {
        let me_url =
            http_url(me_url).ok_or_else(|| anyhow::anyhow!("invalid DMRUN_SSO_FEEDBACK_ME_URL"))?;
        anyhow::ensure!(
            local_path(&entry_url),
            "invalid DMRUN_SSO_FEEDBACK_ENTRY_URL"
        );
        anyhow::ensure!(
            local_path(&login_url) || http_url(&login_url).is_some(),
            "invalid DMRUN_SSO_FEEDBACK_LOGIN_URL"
        );
        anyhow::ensure!(
            return_url.starts_with('/') && local_path(&return_url),
            "invalid DMRUN_SSO_FEEDBACK_RETURN_URL"
        );
        let provider_id = provider_id.unwrap_or_else(|| DEFAULT_PROVIDER.to_owned());
        anyhow::ensure!(
            valid_provider_id(&provider_id),
            "invalid DMRUN_SSO_PROVIDER_ID"
        );
        let cookie_name = cookie_name.unwrap_or_else(|| DEFAULT_COOKIE.to_owned());
        anyhow::ensure!(
            valid_cookie_name(&cookie_name),
            "invalid DMRUN_SSO_COOKIE_NAME"
        );
        let resolved_domain = domain
            .map(|d| d.trim().to_ascii_lowercase())
            .filter(|d| !d.is_empty() && d.len() <= 253 && !d.chars().any(char::is_control))
            .or_else(|| {
                http_url(&login_url)
                    .map(|u| u.origin().ascii_serialization().to_ascii_lowercase())
            });
        let timeout = Duration::from_secs(5);
        Ok(Self {
            provider_id,
            cookie_name,
            unlink_secret,
            domain: resolved_domain,
            me_url,
            entry_url,
            login_url,
            return_url,
            label,
            label_en,
            http: ureq::AgentBuilder::new()
                .try_proxy_from_env(false)
                .redirects(0)
                .timeout_connect(timeout)
                .timeout(timeout)
                .build(),
            pending: Mutex::new(HashMap::new()),
        })
    }

    pub(super) fn config(&self) -> Value {
        let mut obj = json!({
            "enabled": true,
            "provider_id": self.provider_id,
            "entry_url": self.entry_url,
            "login_url": self.login_url,
            "label": self.label.as_deref().unwrap_or(DEFAULT_LABEL_ZH),
            "label_en": self
                .label_en
                .as_deref()
                .or(self.label.as_deref())
                .unwrap_or(DEFAULT_LABEL_EN),
        });
        if let Some(domain) = self.domain.as_deref() {
            obj["domain"] = json!(domain);
        }
        obj
    }

    fn current_user(
        &self,
        cookie: &str,
    ) -> std::result::Result<Option<FeedbackUser>, &'static str> {
        let response = self
            .http
            .get(self.me_url.as_str())
            .set("Cookie", &format!("{}={cookie}", self.cookie_name))
            .set("Accept", "application/json")
            .call()
            .map_err(|_| UPSTREAM)?;
        if response.status() != 200 {
            return Err(UPSTREAM);
        }
        const MAX: usize = 64 * 1024;
        let mut body = Vec::new();
        response
            .into_reader()
            .take(MAX as u64 + 1)
            .read_to_end(&mut body)
            .map_err(|_| UPSTREAM)?;
        if body.len() > MAX {
            return Err(UPSTREAM);
        }
        let me: Me = serde_json::from_slice(&body).map_err(|_| UPSTREAM)?;
        Ok(me.user)
    }

    fn mint(&self, id: i64, ckey: String) -> std::result::Result<String, &'static str> {
        let mut pending = self.pending.lock().unwrap();
        let time = Instant::now();
        pending.retain(|_, ticket| ticket.expiry > time);
        if pending.len() >= MAX_PENDING_CODES {
            return Err(UPSTREAM);
        }
        let code = hex(&rand::random::<[u8; 32]>());
        pending.insert(
            Sha256::digest(code.as_bytes()).into(),
            PendingSession {
                id,
                ckey,
                token: hex(&rand::random::<[u8; 32]>()),
                expiry: time + CODE_LIFETIME,
            },
        );
        Ok(code)
    }

    fn consume(&self, code: &str) -> Result<PendingSession> {
        if unhex::<32>(code).is_none() {
            return Err(DENIED);
        }
        let hash: [u8; 32] = Sha256::digest(code.as_bytes()).into();
        self.pending
            .lock()
            .unwrap()
            .remove(&hash)
            .filter(|ticket| ticket.expiry > Instant::now())
            .ok_or(DENIED)
    }
    fn revoke_pending_user(&self, user_id: i64) {
        self.pending
            .lock()
            .unwrap()
            .retain(|_, ticket| ticket.id != user_id);
    }
}

fn session_cookie<'a>(
    cookie_name: &str,
    headers: impl Iterator<Item = &'a str>,
) -> Option<&'a str> {
    let mut cookies = headers
        .flat_map(|header| header.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .filter_map(|(name, value)| (name == cookie_name).then_some(value));
    let value = cookies.next()?;
    // Reject ambiguous cookies and characters outside RFC 6265 cookie-octet.
    if cookies.next().is_some()
        || value.is_empty()
        || value.len() > 4096
        || !value
            .bytes()
            .all(|b| matches!(b, 0x21 | 0x23..=0x2b | 0x2d..=0x3a | 0x3c..=0x5b | 0x5d..=0x7e))
    {
        return None;
    }
    Some(value)
}

impl Auth {
    pub fn feedback_redirect<'a>(&self, cookies: impl Iterator<Item = &'a str>) -> Result<String> {
        let feedback = self.feedback.as_ref().ok_or(Error(404, "not_found"))?;
        let code = self.feedback_login(feedback, session_cookie(&feedback.cookie_name, cookies));
        let fragment = match code {
            Ok(code) => format!("sso-code={code}"),
            Err(error) => format!("sso-error={error}"),
        };
        Ok(format!("{}#{fragment}", feedback.return_url))
    }

    fn feedback_login(
        &self,
        feedback: &Feedback,
        cookie: Option<&str>,
    ) -> std::result::Result<String, &'static str> {
        let cookie = cookie.ok_or("not_logged_in")?;
        let user = feedback.current_user(cookie)?.ok_or("not_logged_in")?;
        if user.is_banned {
            return Err("banned");
        }
        let ckey = user
            .ss13_ckey
            .as_deref()
            .filter(|_| user.ss13_ckey_verified)
            .map(dmrun_core::keys::ckey)
            .filter(|key| !key.is_empty() && !key.starts_with("guest"))
            .ok_or("ckey_unverified")?;
        if user.id.trim().is_empty() {
            return Err(UPSTREAM);
        }
        let id = self.link_feedback(&feedback.provider_id, &user, &ckey).map_err(|err| {
            if err == CONFLICT || err == TAKEN {
                CONFLICT.1
            } else {
                UPSTREAM
            }
        })?;
        feedback.mint(id, ckey)
    }

    fn link_feedback(&self, provider: &str, user: &FeedbackUser, ckey: &str) -> Result<i64> {
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let linked = tx.query_row(
            "SELECT u.id,coalesce(u.byond_ckey,u.ckey) FROM sso_links l JOIN users u ON l.user_id=u.id
             WHERE l.provider=? AND l.subject=?",
            params![provider, user.id],
            |r| Ok((r.get(0)?, r.get::<_, String>(1)?)),
        ).optional()?;
        if let Some((id, owned_ckey)) = linked {
            return if owned_ckey == ckey {
                Ok(id)
            } else {
                Err(CONFLICT)
            };
        }

        let owner = tx
            .query_row(
                "SELECT id,coalesce(byond_ckey,ckey),CASE WHEN email_verified THEN email END,
                        (password_hash IS NULL AND email IS NULL AND byond_ckey=?1
                         AND EXISTS(SELECT 1 FROM sso_links WHERE user_id=users.id AND provider='dmrun-passport'))
             FROM users WHERE ckey=?1 OR byond_ckey=?1",
                params![ckey],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, bool>(3)?,
                    ))
                },
            )
            .optional()?;
        let id = if let Some((id, owned_ckey, verified_email, is_passport_byond_user)) = owner {
            // The IdP's primary email is its login address; secondary notification
            // addresses are excluded. A user previously unlinked by the same trusted
            // SSO provider via `/auth/sso/unlink` may re-link once without email match.
            // Likewise, when the local account was provisioned via a BYOND-verified
            // DMRun Passport (no local password/email), allow this server's trusted
            // Community SSO provider to link onto the same local user while still
            // protecting native `.weblogin` / local email accounts and enforcing
            // `UNIQUE(user_id, provider)`.
            let upstream_email = user
                .email
                .as_deref()
                .and_then(|address| email(address).ok());
            let relink_allowed: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM sso_relinks WHERE user_id=?1 AND provider=?2)",
                params![id, provider],
                |r| r.get(0),
            )?;
            let email_matches = verified_email.is_some() && verified_email == upstream_email;
            if owned_ckey != ckey || !(email_matches || relink_allowed || is_passport_byond_user) {
                return Err(CONFLICT);
            }
            if relink_allowed {
                tx.execute(
                    "DELETE FROM sso_relinks WHERE user_id=?1 AND provider=?2",
                    params![id, provider],
                )?;
            }
            id
        } else {
            tx.execute(
                "INSERT INTO users(ckey,display_key,created_at) VALUES (?1,?1,?2)",
                params![ckey, now()],
            )?;
            tx.last_insert_rowid()
        };
        // The unique (user_id, provider) constraint rules out another
        // subject from the same provider even if the supplied email matches.
        tx.execute(
            "INSERT INTO sso_links VALUES (?,?,?,?)",
            params![provider, user.id, id, now()],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Server-to-server unlink hook for an external Community SSO provider.
    ///
    /// Removes the provider's `sso_links` mapping(s), revokes active sessions and
    /// pending SSO tickets for the affected local user(s), deletes orphaned
    /// SSO-only `users` rows, and records a one-time re-link allowance for shared
    /// accounts (e.g. accounts also linked to BYOND / DMRun Passport) so a newly
    /// verified subject from the same provider can cleanly take over without
    /// hitting `ckey_conflict`.
    pub(super) fn unlink_feedback(&self, bearer: &str, body: &Value, ip: &str) -> Result<Value> {
        let feedback = self.feedback.as_ref().ok_or(Error(404, "not_found"))?;
        let secret = feedback
            .unlink_secret
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or(Error(404, "not_found"))?;
        let mut db = self.connect()?;
        if !constant_time_secret_eq(bearer, secret) {
            limit(&mut db, "sso-unlink-fail", &[(ip, 20, 600)], 0)?;
            return Err(DENIED);
        }
        if let Some(provider_val) = body.get("provider").filter(|v| !v.is_null()) {
            let requested = provider_val.as_str().map(str::trim).ok_or(INVALID)?;
            if requested != feedback.provider_id {
                return Err(INVALID);
            }
        }
        let subject = match body.get("subject").filter(|v| !v.is_null()) {
            Some(v) => {
                let s = v.as_str().map(str::trim).ok_or(INVALID)?;
                if s.is_empty() || s.len() > 256 {
                    return Err(INVALID);
                }
                Some(s.to_owned())
            }
            None => None,
        };
        let ckey = match body.get("ckey").filter(|v| !v.is_null()) {
            Some(v) => {
                let raw = v.as_str().ok_or(INVALID)?;
                let norm = dmrun_core::keys::ckey(raw);
                if norm.is_empty() || norm.len() > 64 {
                    return Err(INVALID);
                }
                Some(norm)
            }
            None => None,
        };
        if subject.is_none() && ckey.is_none() {
            return Err(INVALID);
        }

        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let time = now();
        let targets: Vec<(i64, String)> = {
            let mut stmt = tx.prepare(
                "SELECT l.user_id, l.subject
                 FROM sso_links l JOIN users u ON u.id = l.user_id
                 WHERE l.provider = ?1
                   AND ((?2 IS NOT NULL AND l.subject = ?2)
                        OR (?3 IS NOT NULL AND (u.ckey = ?3 OR u.byond_ckey = ?3)))",
            )?;
            let rows = stmt.query_map(
                params![&feedback.provider_id, subject.as_deref(), ckey.as_deref()],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            out
        };

        let mut unlinked = 0usize;
        let mut sessions_revoked = 0usize;
        let mut deleted_users = 0usize;
        let mut seen_users = std::collections::HashSet::new();

        for (user_id, linked_subject) in targets {
            unlinked += tx.execute(
                "DELETE FROM sso_links WHERE provider=?1 AND subject=?2",
                params![&feedback.provider_id, &linked_subject],
            )?;
            if !seen_users.insert(user_id) {
                continue;
            }
            sessions_revoked +=
                tx.execute("DELETE FROM sessions WHERE user_id=?1", [user_id])?;
            feedback.revoke_pending_user(user_id);

            let is_orphan: bool = tx.query_row(
                "SELECT email IS NULL AND password_hash IS NULL AND byond_ckey IS NULL
                     AND NOT EXISTS(SELECT 1 FROM sso_links WHERE user_id=?1)
                     AND NOT EXISTS(SELECT 1 FROM tofu_keys WHERE user_id=?1)
                 FROM users WHERE id=?1",
                [user_id],
                |r| r.get(0),
            )?;
            if is_orphan {
                tx.execute("DELETE FROM byond_link_codes WHERE user_id=?1", [user_id])?;
                tx.execute("DELETE FROM byond_web_sessions WHERE user_id=?1", [user_id])?;
                tx.execute("DELETE FROM hub_sso_codes WHERE user_id=?1", [user_id])?;
                tx.execute("DELETE FROM sso_relinks WHERE user_id=?1", [user_id])?;
                deleted_users += tx.execute("DELETE FROM users WHERE id=?1", [user_id])?;
            } else {
                tx.execute(
                    "INSERT OR REPLACE INTO sso_relinks(user_id, provider, created_at)
                     VALUES (?1, ?2, ?3)",
                    params![user_id, &feedback.provider_id, time],
                )?;
            }
        }

        tx.commit()?;
        Ok(json!({
            "ok": true,
            "unlinked": unlinked,
            "deleted_users": deleted_users,
            "sessions_revoked": sessions_revoked,
        }))
    }

    pub(super) fn exchange_feedback(&self, body: &Value, ip: &str) -> Result<Value> {
        let feedback = self.feedback.as_ref().ok_or(Error(404, "not_found"))?;
        let ticket = feedback.consume(body["code"].as_str().ok_or(DENIED)?)?;
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let session = self.issue_token(&tx, ticket.id, ip, false, &ticket.token)?;
        if session["ckey"] != ticket.ckey {
            return Err(DENIED);
        }
        tx.commit()?;
        Ok(session)
    }

    pub fn hub_mint_sso(&self, token: &str, server_id: &str) -> Result<String> {
        let server_id = server_id.trim();
        if server_id.is_empty() || server_id.len() > 64 {
            return Err(INVALID);
        }
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let time = now();
        tx.execute("DELETE FROM hub_sso_codes WHERE expires_at<=?", [time])?;
        let user = self.session(&tx, token)?;
        let code = hex(&rand::random::<[u8; 24]>());
        tx.execute(
            "INSERT INTO hub_sso_codes(code_hash,user_id,server_id,ckey,display_key,byond_ckey,expires_at,used)
             VALUES (?1,?2,?3,?4,?5,?6,?7,0)",
            params![digest(&code), user.id, server_id, user.ckey, user.key, user.byond_ckey, time + HUB_CODE_TTL],
        )?;
        tx.commit()?;
        Ok(code)
    }

    pub fn hub_exchange_sso(&self, server_id: &str, code: &str) -> Result<Value> {
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let time = now();
        tx.execute("DELETE FROM hub_sso_codes WHERE expires_at<=?", [time])?;
        let row: Option<(i64, String, String, Option<String>, Option<String>, bool)> = tx
            .query_row(
                "UPDATE hub_sso_codes SET used=1
                 WHERE code_hash=?1 AND server_id=?2 AND used=0 AND expires_at>?3
                 RETURNING user_id,ckey,display_key,byond_ckey,
                           (SELECT email FROM users WHERE id=user_id),
                           coalesce((SELECT email_verified FROM users WHERE id=user_id), 0)",
                params![digest(code.trim()), server_id, time],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .optional()?;
        let Some((hub_user_id, ckey, key, byond_ckey, email, email_verified)) = row else {
            return Err(DENIED);
        };
        tx.commit()?;
        Ok(json!({
            "hub_user_id": hub_user_id,
            "ckey": ckey,
            "key": key,
            "byond_ckey": byond_ckey,
            "email": email,
            "email_verified": email_verified,
        }))
    }

    pub(super) fn exchange_hub(&self, body: &Value, ip: &str) -> Result<Value> {
        let hub = self.hub.as_ref().ok_or(Error(404, "not_found"))?;
        let reply = hub.exchange(field(body, "code")?)?;
        let ckey = dmrun_core::keys::ckey(&reply.ckey);
        if ckey.is_empty() || ckey.starts_with("guest") {
            return Err(DENIED);
        }
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let time = now();
        let subject = reply.hub_user_id.to_string();
        let linked = tx
            .query_row(
                "SELECT u.id,coalesce(u.byond_ckey,u.ckey) FROM sso_links l JOIN users u ON l.user_id=u.id
                 WHERE l.provider=? AND l.subject=?",
                params![HUB_PROVIDER, subject],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?;
        let id = if let Some((id, owned_ckey)) = linked {
            if owned_ckey != ckey {
                return Err(CONFLICT);
            }
            id
        } else {
            let owner = tx
                .query_row(
                    "SELECT id,coalesce(byond_ckey,ckey),byond_ckey,CASE WHEN email_verified THEN email END
                     FROM users WHERE ckey=? OR byond_ckey=?",
                    params![ckey, ckey],
                    |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, Option<String>>(2)?,
                            r.get::<_, Option<String>>(3)?,
                        ))
                    },
                )
                .optional()?;
            let id = if let Some((id, owned_ckey, local_byond, local_verified_email)) = owner {
                let byond_match = reply.byond_ckey.as_deref() == Some(ckey.as_str())
                    && local_byond.as_deref() == Some(ckey.as_str());
                let email_match = reply.email_verified
                    && reply.email.is_some()
                    && local_verified_email.as_deref().zip(reply.email.as_deref()).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
                if owned_ckey != ckey || !(byond_match || email_match) {
                    return Err(CONFLICT);
                }
                id
            } else {
                let reserved = self.reserved.as_ref().is_some_and(|r| r.contains(&ckey))
                    || tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM reserved_keys WHERE ckey=?)",
                        [&ckey],
                        |r| r.get::<_, bool>(0),
                    )?;
                if reserved && reply.byond_ckey.as_deref() != Some(ckey.as_str()) {
                    return Err(CONFLICT);
                }
                let byond = reply.byond_ckey.as_deref().filter(|b| *b == ckey.as_str());
                let key = if reply.key.trim().is_empty() { ckey.as_str() } else { reply.key.trim() };
                tx.execute(
                    "INSERT INTO users(display_key,ckey,byond_ckey,byond_display_key,byond_verified_at,created_at)
                     VALUES (?1,?2,?3,CASE WHEN ?3 IS NOT NULL THEN ?1 END,CASE WHEN ?3 IS NOT NULL THEN ?4 END,?4)",
                    params![key, ckey, byond, time],
                )?;
                tx.last_insert_rowid()
            };
            tx.execute(
                "INSERT INTO sso_links VALUES (?,?,?,?)",
                params![HUB_PROVIDER, subject, id, time],
            )?;
            id
        };
        let session = self.issue(&tx, id, ip, reply.byond_ckey.is_some())?;
        tx.commit()?;
        Ok(session)
    }
}
