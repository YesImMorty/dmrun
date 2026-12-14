//! Email accounts and Hub-backed browser sessions. Each operation owns its SQLite
//! connection. Password hashing and mail delivery run outside write transactions.
mod byond;
mod ed25519;
mod email;
mod mail;
mod reserved;
mod sso;
#[cfg(test)]
mod tests;
use mail::Mailer;
use rand::Rng;
use ring::pbkdf2;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    num::NonZeroU32,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};

static SERVICE: OnceLock<Auth> = OnceLock::new();
static OPTIONAL_SERVICE: OnceLock<Auth> = OnceLock::new();
static NATIVE_PORT: OnceLock<Option<u16>> = OnceLock::new();
const CODE_TTL: i64 = 600;
const EMAIL_CODE_TTL: i64 = 900;
const SESSION_TTL: i64 = 30 * 86400;
const ROUNDS: NonZeroU32 = NonZeroU32::new(210_000).unwrap();
const DUMMY_HASH: &str = "pbkdf2-sha256$210000$00000000000000000000000000000000$0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AuthMode {
    Legacy,
    Email,
    EmailVerify,
    Pubkey,
}

impl AuthMode {
    fn parse(mode: &str) -> anyhow::Result<Self> {
        match mode {
            "legacy" => Ok(Self::Legacy),
            "email" => Ok(Self::Email),
            "email-verify" => Ok(Self::EmailVerify),
            "pubkey" => Ok(Self::Pubkey),
            _ => anyhow::bail!("auth mode must be legacy, email, email-verify or pubkey"),
        }
    }
}

pub struct Auth {
    db: PathBuf,
    mode: AuthMode,
    verify_email: bool,
    allow_pubkey: bool,
    byond_port: Option<u16>,
    mail: Mailer,
    offline_link: bool,
    reserved: Option<reserved::ReservedKeys>,
    feedback: Option<sso::Feedback>,
    hub: Option<sso::HubSso>,
    tofu_challenges: ed25519::TofuChallenges,
    passport: Option<ed25519::HubPassport>,
    byond_webhook: Option<byond::ByondWebhook>,
    no_hub_cidrs: byond::CidrList,
    byond_guard: Option<byond::ByondGuard>,
}

#[derive(serde::Serialize)]
struct Account {
    #[serde(skip)]
    id: i64,
    email: Option<String>,
    ckey: String,
    key: String,
    byond_ckey: Option<String>,
    expires_at: i64,
    email_verified: bool,
    #[serde(skip)]
    hub_login: bool,
}

#[derive(Debug, PartialEq)]
pub struct Error(pub u16, pub &'static str);
type Result<T> = std::result::Result<T, Error>;
const INVALID: Error = Error(400, "invalid_input");
const DENIED: Error = Error(401, "invalid_credentials");
const CODE: Error = Error(400, "invalid_code");
const TAKEN: Error = Error(409, "account_unavailable");
const LIMITED: Error = Error(429, "rate_limited");

impl From<rusqlite::Error> for Error {
    fn from(err: rusqlite::Error) -> Self {
        if err.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation) {
            return TAKEN;
        }
        eprintln!("[auth] SQLite error: {err}");
        Error(503, "storage_unavailable")
    }
}

pub fn get() -> Option<&'static Auth> {
    SERVICE.get()
}

/// Returns the active auth service for HTTP `/auth/*` handling, including when
/// `--auth-mode legacy` enables optional Ed25519 TOFU (`DMRUN_AUTH_ALLOW_PUBKEY=1`)
/// or offline Hub Passports (`DMRUN_HUB_PUBLIC_KEY`).
pub fn http_service() -> Option<&'static Auth> {
    SERVICE.get().or_else(|| OPTIONAL_SERVICE.get())
}

pub fn mode(args: &[String], configured: Option<String>) -> anyhow::Result<String> {
    let mut args = args.iter();
    let mut selected = None;
    while let Some(arg) = args.next() {
        if arg == "--auth-mode" {
            selected = Some(
                args.next()
                    .ok_or_else(|| anyhow::anyhow!("--auth-mode requires a value"))?
                    .clone(),
            );
        } else if let Some(value) = arg.strip_prefix("--auth-mode=") {
            selected = Some(value.to_owned());
        }
    }
    let mode = match selected {
        Some(value) => value,
        None => match dmrun_core::settings::env_var("DMRUN_AUTH_MODE") {
            Ok(value) => value,
            Err(std::env::VarError::NotPresent) => configured.unwrap_or_else(|| "legacy".into()),
            Err(err) => return Err(err.into()),
        },
    };
    AuthMode::parse(&mode)?;
    Ok(mode)
}

pub fn configure(dir: &Path, mode: &str, port: Option<u16>) -> anyhow::Result<()> {
    let auth_mode = AuthMode::parse(mode)?;
    if auth_mode != AuthMode::Legacy {
        let auth = Auth::open_with_mode(dir, auth_mode, port)?;
        SERVICE
            .set(auth)
            .map_err(|_| anyhow::anyhow!("accounts already configured"))?;
    } else if ed25519::allow_pubkey_env() || ed25519::passport_key_env_present() {
        let auth = Auth::open_with_mode(dir, AuthMode::Legacy, port)?;
        OPTIONAL_SERVICE
            .set(auth)
            .map_err(|_| anyhow::anyhow!("accounts already configured"))?;
    }
    let _ = NATIVE_PORT.set(port);
    Ok(())
}

pub fn config(auth: Option<&Auth>) -> Value {
    let port = NATIVE_PORT.get().copied().flatten();
    let mode = match auth {
        None => "legacy",
        Some(a) if a.mode == AuthMode::Legacy => "legacy",
        Some(a) if a.mode == AuthMode::Pubkey => "pubkey",
        Some(a) if a.verify_email => "email-verify",
        Some(_) => "email",
    };
    let allow_guest = auth.is_none_or(|a| a.mode == AuthMode::Legacy);
    let mut config = json!({
        "mode": mode,
        "byond_native_enabled": port.is_some(),
        "byond_port": port,
        "allow_guest": allow_guest,
        "smtp_enabled": auth.is_some_and(|a| matches!(a.mail, Mailer::Smtp { .. })),
        "mail_enabled": auth.is_some_and(|a| a.mail.available()),
        "pubkey_auth": auth.is_some_and(Auth::pubkey_enabled),
    });
    if let Some(feedback) = auth.and_then(|auth| auth.feedback.as_ref()) {
        config["sso"] = feedback.config();
    }
    if let Some(hub) = auth.and_then(|auth| auth.hub.as_ref()) {
        config["hub"] = hub.config();
    }
    if let Some(passport) = auth.and_then(|auth| auth.passport.as_ref()) {
        config["passport_hub"] = passport.config();
    }
    config
}

fn http_url(value: &str) -> Option<url::Url> {
    if value.chars().any(|c| c.is_control() || c.is_whitespace())
        || !(value.starts_with("http://") || value.starts_with("https://"))
    {
        return None;
    }
    let url = url::Url::parse(value).ok()?;
    (url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none())
    .then_some(url)
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if !text.is_ascii() || text.len() != 2 * N {
        return None;
    }
    let mut out = [0; N];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}
fn digest(s: &str) -> Vec<u8> {
    Sha256::digest(s.as_bytes()).to_vec()
}

fn password_hash(password: &str) -> String {
    let salt = rand::random::<[u8; 16]>();
    let mut hash = [0u8; 32];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        ROUNDS,
        &salt,
        password.as_bytes(),
        &mut hash,
    );
    format!("pbkdf2-sha256${}${}${}", ROUNDS, hex(&salt), hex(&hash))
}
fn verifies(password: &str, stored: &str) -> bool {
    let mut parts = stored.split('$');
    if parts.next() != Some("pbkdf2-sha256") {
        return false;
    }
    let rounds = parts.next().and_then(|s| s.parse::<NonZeroU32>().ok());
    let Some(rounds) = rounds.filter(|n| (200_000..=2_000_000).contains(&n.get())) else {
        return false;
    };
    let (Some(salt), Some(hash), None) = (
        parts.next().and_then(unhex::<16>),
        parts.next().and_then(unhex::<32>),
        parts.next(),
    ) else {
        return false;
    };
    pbkdf2::verify(
        pbkdf2::PBKDF2_HMAC_SHA256,
        rounds,
        &salt,
        password.as_bytes(),
        &hash,
    )
    .is_ok()
}
fn field<'a>(body: &'a Value, name: &str) -> Result<&'a str> {
    body[name].as_str().ok_or(INVALID)
}
fn new_password(s: &str) -> Result<&str> {
    if s.len() <= 1024 && s.chars().count() >= 8 {
        Ok(s)
    } else {
        Err(Error(400, "weak_password"))
    }
}
fn email(s: &str) -> Result<String> {
    let s = s.trim();
    let (user, domain) = s.split_once('@').ok_or(INVALID)?;
    if s.len() > 254
        || user.is_empty()
        || user.len() > 64
        || user.starts_with('.')
        || user.ends_with('.')
        || user.contains("..")
        || !user
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".!#$%&'*+-/=?^_`{|}~".contains(&c))
        || !domain.contains('.')
        || !domain.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        return Err(INVALID);
    }
    Ok(s.to_ascii_lowercase())
}
fn registered_key(s: &str) -> Result<(&str, String)> {
    let key = s.trim();
    let ckey = dmrun_core::keys::ckey(key);
    if key.len() > 24
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" _-".contains(&b))
        || ckey.is_empty()
        || ckey.starts_with("guest")
    {
        return Err(Error(400, "invalid_key"));
    }
    Ok((key, ckey))
}

// Reserve attempts before doing expensive work, including concurrent requests.
fn limit(
    db: &mut Connection,
    action: &str,
    caps: &[(&str, i64, i64)],
    cooldown: i64,
) -> Result<Vec<i64>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let time = now();
    tx.execute("DELETE FROM attempts WHERE at <= ?1", [time - 3600])?;
    let mut rows = Vec::new();
    for (index, (identity, max, window)) in caps.iter().enumerate() {
        let bucket = format!("{action}:{index}:{identity}");
        let (count, last): (i64, Option<i64>) = tx.query_row(
            "SELECT count(*),max(at) FROM attempts WHERE bucket=?1 AND at>?2",
            params![bucket, time - window],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if count >= *max || last.is_some_and(|t| time - t < cooldown) {
            return Err(LIMITED);
        }
        tx.execute("INSERT INTO attempts VALUES (?1,?2)", params![bucket, time])?;
        rows.push(tx.last_insert_rowid());
    }
    tx.commit()?;
    Ok(rows)
}

impl Auth {
    #[cfg(test)]
    fn open(dir: &Path, verify_email: bool, byond_port: Option<u16>) -> anyhow::Result<Self> {
        let mode = if verify_email {
            AuthMode::EmailVerify
        } else {
            AuthMode::Email
        };
        Self::open_with_mode(dir, mode, byond_port)
    }

    fn open_with_mode(
        dir: &Path,
        mode: AuthMode,
        byond_port: Option<u16>,
    ) -> anyhow::Result<Self> {
        let verify_email = mode == AuthMode::EmailVerify;
        let override_db = dmrun_core::settings::env_var("DMRUN_AUTH_DB").ok().filter(|v| !v.is_empty());
        let db = match &override_db {
            Some(path) => {
                let path = PathBuf::from(path);
                if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent)?;
                }
                path
            }
            None => {
                std::fs::create_dir_all(dir)?;
                dir.join("dmrun-auth.sqlite")
            }
        };
        let mail = if matches!(mode, AuthMode::Email | AuthMode::EmailVerify) {
            Mailer::configured()?
        } else {
            Mailer::Disabled
        };
        let (no_hub_cidrs, byond_guard) = byond::configure_hub_bypass()?;
        let service = Self {
            db,
            mode,
            verify_email,
            allow_pubkey: mode == AuthMode::Pubkey || ed25519::allow_pubkey_env(),
            byond_port,
            mail,
            offline_link: dmrun_core::settings::env_var("DMRUN_BYOND_LINK_ALLOW_UNVERIFIED").as_deref()
                == Ok("1"),
            reserved: dmrun_core::settings::env_var_os("DMRUN_AUTH_RESERVED_KEYS")
                .map(|path| reserved::ReservedKeys::open(path.into()))
                .transpose()?,
            feedback: sso::Feedback::configured()?,
            hub: sso::HubSso::configured()?,
            tofu_challenges: ed25519::TofuChallenges::default(),
            passport: ed25519::HubPassport::configured()?,
            byond_webhook: byond::ByondWebhook::configured()?,
            no_hub_cidrs,
            byond_guard,
        };
        if verify_email && !service.mail.available() {
            anyhow::bail!("email-verify requires mail delivery or DMRUN_AUTH_DEV_CODES=1");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .open(&service.db)?;
        }
        let mut db = Connection::open(&service.db)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        Self::init_schema(&mut db)?;
        if override_db.is_none() {
            let tx = db.transaction()?;
            let legacy = crate::accounts::Accounts::open(dir)?;
            for key in legacy.keys() {
                tx.execute("INSERT OR IGNORE INTO reserved_keys VALUES (?)", [key])?;
            }
            let conflict: Option<String> = tx
                .query_row(
                    "SELECT ckey FROM reserved_keys JOIN users USING(ckey) WHERE byond_ckey IS NULL
                 AND NOT EXISTS(SELECT 1 FROM sso_links WHERE user_id=users.id) LIMIT 1",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(key) = conflict {
                anyhow::bail!("reserved ckey {key} already belongs to an unverified email account");
            }
            tx.commit()?;
        }
        Ok(service)
    }

    pub fn open_hub(db_path: &Path, byond_port: Option<u16>) -> anyhow::Result<Self> {
        if let Some(parent) = db_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let (no_hub_cidrs, byond_guard) = byond::configure_hub_bypass()?;
        let service = Self {
            db: db_path.to_path_buf(),
            mode: AuthMode::Email,
            verify_email: false,
            allow_pubkey: false,
            byond_port,
            mail: Mailer::configured()?,
            offline_link: dmrun_core::settings::env_var("DMRUN_BYOND_LINK_ALLOW_UNVERIFIED").as_deref()
                == Ok("1"),
            reserved: dmrun_core::settings::env_var_os("DMRUN_AUTH_RESERVED_KEYS")
                .map(|path| reserved::ReservedKeys::open(path.into()))
                .transpose()?,
            feedback: None,
            hub: None,
            tofu_challenges: ed25519::TofuChallenges::default(),
            passport: None,
            byond_webhook: byond::ByondWebhook::configured()?,
            no_hub_cidrs,
            byond_guard,
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .open(&service.db)?;
        }
        let mut db = Connection::open(&service.db)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        Self::init_schema(&mut db)?;
        Ok(service)
    }

    fn init_schema(db: &mut Connection) -> rusqlite::Result<()> {
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=OFF;")?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version == 0 {
            let existing: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='users')",
                [],
                |r| r.get(0),
            )?;
            if existing {
                tx.execute_batch(include_str!("sso-migration.sql"))?;
            }
        }
        tx.execute_batch(include_str!("schema.sql"))?;
        if version == 0 {
            tx.pragma_update(None, "user_version", 1)?;
        }
        tx.commit()?;
        db.pragma_update(None, "foreign_keys", true)
    }

    fn connect(&self) -> Result<Connection> {
        let db = Connection::open(&self.db)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.pragma_update(None, "foreign_keys", true)?;
        Ok(db)
    }

    fn session(&self, db: &Connection, token: &str) -> Result<Account> {
        if unhex::<32>(token).is_none() {
            return Err(DENIED);
        }
        db.query_row(
            "SELECT u.id,u.email,coalesce(u.byond_ckey,u.ckey),coalesce(u.byond_display_key,u.display_key),
                    u.byond_ckey,s.expires_at,u.email_verified,s.hub_login
             FROM sessions s JOIN users u ON u.id=s.user_id WHERE s.token_hash=?1 AND s.expires_at>?2
             AND (?3=0 OR u.email_verified OR s.hub_login OR
                  (u.password_hash IS NULL AND EXISTS(SELECT 1 FROM sso_links WHERE user_id=u.id)))",
            params![digest(token),now(),self.verify_email],
            |r| Ok(Account { id:r.get(0)?, email:r.get(1)?, ckey:r.get(2)?, key:r.get(3)?,
                byond_ckey:r.get(4)?, expires_at:r.get(5)?, email_verified:r.get(6)?, hub_login:r.get(7)? })
        ).optional()?.ok_or(DENIED)
    }
    pub fn game_key(&self, token: &str) -> Result<String> {
        Ok(self.session(&self.connect()?, token)?.key)
    }

    pub fn owns_ckey(&self, ckey: &str) -> bool {
        let Ok(db) = self.connect() else {
            return false;
        };
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM users WHERE ckey=?1 OR byond_ckey=?1)",
            [ckey],
            |r| r.get::<_, bool>(0),
        )
        .unwrap_or(false)
    }

    pub(super) fn pubkey_enabled(&self) -> bool {
        self.mode == AuthMode::Pubkey || self.allow_pubkey
    }

    fn email_auth_enabled(&self) -> bool {
        matches!(self.mode, AuthMode::Email | AuthMode::EmailVerify)
    }

    fn issue(&self, db: &Connection, id: i64, ip: &str, hub_login: bool) -> Result<Value> {
        self.issue_token(db, id, ip, hub_login, &hex(&rand::random::<[u8; 32]>()))
    }

    fn issue_token(
        &self,
        db: &Connection,
        id: i64,
        ip: &str,
        hub_login: bool,
        token: &str,
    ) -> Result<Value> {
        let time = now();
        db.execute("DELETE FROM sessions WHERE expires_at<=?", [time])?;
        db.execute(
            "INSERT INTO sessions VALUES (?1,?2,?3,?4,?5,?6)",
            params![digest(token), id, time + SESSION_TTL, time, ip, hub_login],
        )?;
        db.execute(
            "UPDATE users SET last_login_at=? WHERE id=?",
            params![time, id],
        )?;
        let mut info = json!(self.session(db, token)?);
        info["session_token"] = json!(token);
        Ok(info)
    }

    pub fn request(&self, path: &str, token: &str, body: &Value, ip: &str) -> Result<Value> {
        if path == "sso/exchange" {
            return self.exchange_feedback(body, ip);
        }
        if path == "sso/unlink" {
            return self.unlink_feedback(token, body, ip);
        }
        if path == "hub/exchange" {
            return self.exchange_hub(body, ip);
        }
        if path == "passport/exchange" {
            return self.exchange_passport(body, ip);
        }
        let mut db = self.connect()?;
        match path {
            "pubkey/challenge" => self.pubkey_challenge(&mut db, body, ip),
            "pubkey/verify" => self.pubkey_verify(&mut db, body, ip),
            "register" if self.email_auth_enabled() => self.register(&mut db, body, ip),
            "login" if self.email_auth_enabled() => self.login(&mut db, body, ip),
            "send-code" if self.email_auth_enabled() => self.send_code(
                &mut db,
                &email(field(body, "email")?)?,
                field(body, "purpose")?,
                ip,
                token,
            ),
            "reset-password" if self.email_auth_enabled() => self.reset_password(&mut db, body, ip),
            "attach-email" if self.email_auth_enabled() => {
                self.attach_email(&mut db, body, ip, token)
            }
            "change-password" if self.email_auth_enabled() => {
                self.change_password(&mut db, body, ip, token)
            }
            "me" => Ok(json!(self.session(&db, token)?)),
            "logout" => {
                let tx = db.transaction()?;
                self.session(&tx, token)?;
                tx.execute("DELETE FROM sessions WHERE token_hash=?", [digest(token)])?;
                tx.commit()?;
                Ok(json!({"ok":true}))
            }
            "byond/link-start" | "byond/redeem"
                if self.byond_port.is_some() && self.mode != AuthMode::Legacy =>
            {
                self.browser_ticket(&mut db, path, token, body, ip)
            }
            _ => Err(Error(404, "not_found")),
        }
    }
}

fn revoke(db: &Connection, id: i64) -> Result<()> {
    db.execute("DELETE FROM sessions WHERE user_id=?", [id])?;
    db.execute(
        "DELETE FROM email_codes WHERE email=(SELECT email FROM users WHERE id=?)",
        [id],
    )?;
    db.execute("DELETE FROM byond_link_codes WHERE user_id=? OR byond_ckey=(SELECT byond_ckey FROM users WHERE id=?)",params![id,id])?;
    Ok(())
}

fn http_header(name: &str, value: &str) -> tiny_http::Header {
    tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes()).unwrap()
}

fn http_json_response_with_cors(req: tiny_http::Request, status: u16, body: Value, cors: bool) {
    let mut response = tiny_http::Response::from_string(body.to_string())
        .with_status_code(status)
        .with_header(http_header("Content-Type", "application/json"))
        .with_header(http_header("Cache-Control", "no-store"))
        .with_header(http_header("X-Content-Type-Options", "nosniff"));
    if cors {
        response = response.with_header(http_header("Access-Control-Allow-Origin", "*"));
    }
    let _ = req.respond(response);
}

fn http_json_response(req: tiny_http::Request, status: u16, body: Value) {
    http_json_response_with_cors(req, status, body, false);
}

pub fn handle_http_request(
    mut req: tiny_http::Request,
    auth: Option<&Auth>,
    client_ip: impl FnOnce(&tiny_http::Request) -> String,
) {
    use std::io::Read as _;
    let path = req
        .url()
        .split('?')
        .next()
        .unwrap_or("")
        .trim_start_matches("/auth/")
        .to_owned();
    if path == "sso/feedback" && req.method() == &tiny_http::Method::Get {
        let cookies = req
            .headers()
            .iter()
            .filter(|h| h.field.equiv("Cookie"))
            .map(|h| h.value.as_str());
        match auth
            .ok_or(Error(404, "not_found"))
            .and_then(|auth| auth.feedback_redirect(cookies))
        {
            Ok(location) => {
                let response = tiny_http::Response::empty(302)
                    .with_header(http_header("Location", &location))
                    .with_header(http_header("Cache-Control", "no-store"))
                    .with_header(http_header("Referrer-Policy", "no-referrer"));
                let _ = req.respond(response);
            }
            Err(Error(status, code)) => http_json_response(req, status, json!({"error": code})),
        }
        return;
    }
    let result = (|| {
        let read = matches!(path.as_str(), "me" | "config" | "sso/feedback");
        if req.method()
            != if read {
                &tiny_http::Method::Get
            } else {
                &tiny_http::Method::Post
            }
        {
            return Err(Error(405, "method_not_allowed"));
        }
        if path == "config" {
            return Ok(config(auth));
        }
        let auth = auth.ok_or(Error(404, "not_found"))?;
        let mut body = Value::Null;
        let body_optional = matches!(path.as_str(), "logout" | "byond/link-start");
        let has_body = req.body_length().unwrap_or(0) > 0
            || req
                .headers()
                .iter()
                .any(|h| h.field.equiv("Transfer-Encoding"));
        if !read && (has_body || !body_optional) {
            if !req.headers().iter().any(|h| {
                h.field.equiv("Content-Type")
                    && h.value
                        .as_str()
                        .split(';')
                        .next()
                        .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json"))
            }) {
                return Err(Error(415, "json_required"));
            }
            const MAX: usize = 8192;
            if req.body_length().is_some_and(|n| n > MAX) {
                return Err(Error(413, "body_too_large"));
            }
            let mut bytes = Vec::new();
            req.as_reader()
                .take(MAX as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| Error(400, "invalid_input"))?;
            if bytes.len() > MAX {
                return Err(Error(413, "body_too_large"));
            }
            body = serde_json::from_slice(&bytes).map_err(|_| Error(400, "invalid_input"))?;
        }
        let token = req
            .headers()
            .iter()
            .find(|h| h.field.equiv("Authorization"))
            .and_then(|h| h.value.as_str().strip_prefix("Bearer "))
            .unwrap_or("");
        let ip = client_ip(&req);
        auth.request(&path, token, &body, &ip)
    })();
    let cors = path == "config";
    match result {
        Ok(body) => http_json_response_with_cors(req, 200, body, cors),
        Err(Error(status, code)) => http_json_response_with_cors(req, status, json!({"error": code}), cors),
    }
}
