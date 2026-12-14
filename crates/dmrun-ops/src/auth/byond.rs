use super::*;
use std::{
    io::Write,
    process::{Command, Stdio},
};

const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const WEBHOOK_UNREACHABLE_MSG: &str =
    "BYOND verification verified locally, but could not reach DMRun Hub webhook. Please retry in a moment.";

#[derive(Debug, Clone)]
pub(super) struct ByondWebhook {
    url: String,
    secret: String,
}

#[derive(Debug, serde::Deserialize)]
struct WebhookReply {
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    fallback_code: Option<String>,
    #[serde(default)]
    matched: Option<bool>,
}

fn curl_option(name: &str, value: &str) -> String {
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\r', "\\r")
        .replace('\n', "\\n");
    format!("{name} = \"{escaped}\"\n")
}

impl ByondWebhook {
    pub(super) fn configured() -> anyhow::Result<Option<Self>> {
        Self::configured_from_lookup(|key| dmrun_core::settings::env_var(key).ok())
    }

    fn configured_from_lookup(
        mut env: impl FnMut(&str) -> Option<String>,
    ) -> anyhow::Result<Option<Self>> {
        let Some(raw_url) = env("DMRUN_AUTH_WEBHOOK_URL").filter(|v| !v.is_empty()) else {
            return Ok(None);
        };
        let url = http_url(&raw_url)
            .ok_or_else(|| anyhow::anyhow!("invalid DMRUN_AUTH_WEBHOOK_URL"))?;
        let secret = match env("DMRUN_AUTH_WEBHOOK_SECRET").filter(|v| !v.is_empty()) {
            Some(secret) => secret,
            None => match env("DMRUN_AUTH_WEBHOOK_SECRET_FILE").filter(|v| !v.trim().is_empty()) {
                Some(path) => std::fs::read_to_string(path.trim())
                    .map_err(|err| {
                        anyhow::anyhow!(
                            "failed to read DMRUN_AUTH_WEBHOOK_SECRET_FILE ({}): {err}",
                            path.trim()
                        )
                    })?
                    .trim()
                    .to_owned(),
                None => anyhow::bail!(
                    "DMRUN_AUTH_WEBHOOK_URL requires DMRUN_AUTH_WEBHOOK_SECRET or DMRUN_AUTH_WEBHOOK_SECRET_FILE"
                ),
            },
        };
        if secret.is_empty()
            || secret
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
        {
            anyhow::bail!("invalid DMRUN_AUTH_WEBHOOK_SECRET");
        }
        Ok(Some(Self {
            url: url.into(),
            secret,
        }))
    }

    fn post(
        &self,
        identity: &dmrun_protocol::byond_auth::ParsedAuth,
        peer: std::net::IpAddr,
    ) -> anyhow::Result<WebhookReply> {
        let payload = json!({
            "byond_key": identity.key,
            "byond_ckey": identity.ckey,
            "peer_ip": norm_ip(&peer.to_string()),
            "hub_verified": true,
        });
        let config = curl_option("header", &format!("Authorization: Bearer {}", self.secret))
            + &curl_option("data-raw", &payload.to_string());
        let mut cmd = Command::new("curl");
        // Curl accepts only lowercase http_proxy for HTTP URLs; mirror HTTP_PROXY if unset.
        if dmrun_core::settings::env_var_os("http_proxy").is_none() {
            if let Some(proxy) = dmrun_core::settings::env_var_os("HTTP_PROXY") {
                cmd.env("http_proxy", proxy);
            }
        }
        let mut child = cmd
            .args([
                "-q",
                "--silent",
                "--show-error",
                "--fail-with-body",
                "--max-time",
                "10",
                "--globoff",
                "--request",
                "POST",
                "--url",
                &self.url,
                "--header",
                "Content-Type: application/json",
                "--header",
                "Accept: application/json",
                "-K",
                "-",
                "--write-out",
                "\n%{http_code}",
            ])
            .env_remove("DMRUN_AUTH_WEBHOOK_SECRET")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let write = child
            .stdin
            .take()
            .expect("stdin piped")
            .write_all(config.as_bytes());
        let output = child.wait_with_output()?;
        write?;
        let stdout = String::from_utf8(output.stdout)?;
        let (body, code) = stdout
            .rsplit_once('\n')
            .ok_or_else(|| anyhow::anyhow!("malformed curl response"))?;
        anyhow::ensure!(
            output.status.success() && code.len() == 3 && code.starts_with('2'),
            "webhook returned HTTP {code}"
        );
        let reply: WebhookReply = serde_json::from_str(body)?;
        Ok(reply)
    }

    fn notify_and_format(
        &self,
        identity: &dmrun_protocol::byond_auth::ParsedAuth,
        peer: std::net::IpAddr,
    ) -> String {
        match self.post(identity, peer) {
            Ok(reply) => {
                if let Some(message) = reply.message.filter(|m| !m.trim().is_empty()) {
                    return message;
                }
                let key = &identity.key;
                let fallback = reply
                    .fallback_code
                    .as_deref()
                    .map(str::trim)
                    .filter(|c| !c.is_empty());
                match (reply.matched, fallback) {
                    (Some(true), Some(code)) => format!(
                        "BYOND 已验证：{key}。请返回浏览器继续；如未自动跳转，请输入备用码：{code} / BYOND verified as {key}. Return to your browser, or enter fallback code: {code}."
                    ),
                    (_, Some(code)) => format!(
                        "BYOND 已验证：{key}。请在浏览器输入备用登录码：{code} / BYOND verified as {key}. Enter fallback login code in your browser: {code}."
                    ),
                    _ => format!(
                        "BYOND 已验证：{key}，请返回浏览器继续。 / BYOND verified as {key}. You can return to your browser now."
                    ),
                }
            }
            Err(err) => {
                eprintln!("[auth] BYOND webhook request failed: {err}");
                WEBHOOK_UNREACHABLE_MSG.into()
            }
        }
    }
}

pub(super) fn ticket() -> String {
    let mut rng = rand::rng();
    let mut code = String::new();
    for i in 0..8 {
        if i == 4 {
            code.push('-');
        }
        code.push(ALPHABET[rng.random_range(0..ALPHABET.len())] as char);
    }
    code
}
pub(super) fn ticket_hash(raw: &str) -> Result<Vec<u8>> {
    let raw = raw.trim().to_ascii_uppercase();
    let code = raw.replace('-', "");
    if code.len() != 8 || !code.bytes().all(|b| ALPHABET.contains(&b)) {
        return Err(CODE);
    }
    Ok(digest(&code))
}
fn web_name_in_use(db: &Connection, ckey: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM users WHERE ckey=? AND byond_ckey IS NOT ckey)",
        [ckey],
        |r| r.get(0),
    )?)
}

fn norm_ip(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(ip) = trimmed.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
                Some(v4) => v4.to_string(),
                None => v6.to_string(),
            },
            std::net::IpAddr::V4(v4) => v4.to_string(),
        };
    }
    trimmed.to_owned()
}

impl Auth {
    pub(super) fn browser_ticket(
        &self,
        db: &mut Connection,
        path: &str,
        token: &str,
        body: &Value,
        ip: &str,
    ) -> Result<Value> {
        limit(db, "tickets", &[(ip, 30, 600)], 0)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let time = now();
        tx.execute("DELETE FROM byond_link_codes WHERE expires_at<=?", [time])?;
        let result = if path == "byond/link-start" {
            let user = self.session(&tx, token)?;
            let id = user.id;
            if user.byond_ckey.is_some() {
                return Err(TAKEN);
            }
            let code = ticket();
            tx.execute(
                "DELETE FROM byond_link_codes WHERE user_id=? AND direction='link'",
                [id],
            )?;
            tx.execute("INSERT INTO byond_link_codes(code_hash,user_id,direction,expires_at) VALUES (?,?,'link',?)",
                params![ticket_hash(&code)?,id,time+CODE_TTL])?;
            json!({"code":code,"expires_at":time+CODE_TTL})
        } else {
            let hash = ticket_hash(field(body, "code")?)?;
            let (key,ckey): (String,String) = tx.query_row("UPDATE byond_link_codes SET used=1
                WHERE code_hash=? AND direction='login' AND used=0 AND expires_at>? RETURNING display_key,byond_ckey",
                params![hash,time],|r| Ok((r.get(0)?,r.get(1)?))).optional()?.ok_or(CODE)?;
            let id = tx
                .query_row("SELECT id FROM users WHERE byond_ckey=?", [&ckey], |r| {
                    r.get::<_, i64>(0)
                })
                .optional()?;
            let id = match id {
                Some(id) => id,
                None => {
                    tx.execute("INSERT INTO users(display_key,ckey,byond_ckey,byond_display_key,byond_verified_at,created_at)
                        VALUES (?1,?2,?2,?1,?3,?3)",params![key,ckey,time])?;
                    tx.last_insert_rowid()
                }
            };
            self.issue(&tx, id, ip, true)?
        };
        tx.commit()?;
        Ok(result)
    }

    /// Reserve newly seen BYOND names before world entry. If this name is
    /// already a browser registration, only a link to its owner can admit it.
    pub fn native_world_access(&self, ckey: &str) -> Result<bool> {
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let collision = web_name_in_use(&tx, ckey)?;
        if !collision {
            tx.execute("INSERT OR IGNORE INTO reserved_keys VALUES (?)", [ckey])?;
        }
        tx.commit()?;
        Ok(!collision)
    }

    // Only the native packet reader calls this. Browser command/Topic input
    // never has access to the socket's Hub decision.
    pub fn native_command(
        &self,
        line: &str,
        identity: &dmrun_protocol::byond_auth::ParsedAuth,
        hub_verified: bool,
        peer: std::net::IpAddr,
    ) -> Option<String> {
        let mut words = line.split_ascii_whitespace();
        let command = words.next()?.to_ascii_lowercase();
        if !matches!(command.as_str(), ".byondlink" | ".weblogin") {
            return None;
        }
        if identity.is_guest || !(hub_verified || self.offline_link && peer.is_loopback()) {
            return Some("A named BYOND account verified by the Hub is required.".into());
        }
        let result = match (command.as_str(), words.next(), words.next()) {
            (".byondlink", Some(code), None) => self.native_ticket(identity, Some(code)),
            (".weblogin", None, None) => {
                if let Some(webhook) = &self.byond_webhook {
                    return Some(webhook.notify_and_format(identity, peer));
                }
                self.native_ticket(identity, None)
            }
            _ => return Some("Usage: .byondlink XXXX-XXXX or .weblogin".into()),
        };
        Some(match result {
            Ok(message) => message,
            Err(TAKEN) => "That ckey is already claimed.".into(),
            Err(CODE) => "Invalid or expired link code.".into(),
            Err(LIMITED) => "Too many attempts. Try again later.".into(),
            Err(_) => "Account service unavailable.".into(),
        })
    }
    pub fn require_hub(&self, peer: std::net::IpAddr) -> bool {
        !(self.offline_link && peer.is_loopback())
    }
    fn native_ticket(
        &self,
        identity: &dmrun_protocol::byond_auth::ParsedAuth,
        code: Option<&str>,
    ) -> Result<String> {
        let (key, ckey) = (&identity.key, &identity.ckey);
        let mut db = self.connect()?;
        limit(&mut db, "native-ticket", &[(ckey, 10, 600)], 0)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let time = now();
        tx.execute("DELETE FROM byond_link_codes WHERE expires_at<=?", [time])?;
        let message = if let Some(code) = code {
            let id: i64 = tx
                .query_row(
                    "UPDATE byond_link_codes SET used=1 WHERE code_hash=? AND direction='link'
                AND used=0 AND expires_at>? RETURNING user_id",
                    params![ticket_hash(code)?, time],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or(CODE)?;
            if tx.execute(
                "UPDATE users SET byond_ckey=?1,byond_display_key=?2,byond_verified_at=?3
                WHERE id=?4 AND byond_ckey IS NULL
                  AND (ckey=?1 OR NOT EXISTS(SELECT 1 FROM sso_links WHERE user_id=?4 AND provider<>'dmrun-passport'))",
                params![ckey, key, time, id],
            )? != 1
            {
                return Err(TAKEN);
            }
            "Linked. Reconnect in your browser to use your BYOND ckey.".into()
        } else {
            if web_name_in_use(&tx, ckey)? {
                return Err(TAKEN);
            }
            let code = ticket();
            tx.execute(
                "DELETE FROM byond_link_codes WHERE byond_ckey=? AND direction='login'",
                [ckey],
            )?;
            tx.execute("INSERT INTO byond_link_codes(code_hash,byond_ckey,display_key,direction,expires_at)
                VALUES (?,?,?,'login',?)",params![ticket_hash(&code)?,ckey,key,time+CODE_TTL])?;
            format!("Browser login code: {code} (valid for 10 minutes).")
        };
        tx.commit()?;
        Ok(message)
    }

    pub fn byond_web_start(&self, mode: &str, token: Option<&str>, ip: &str) -> Result<Value> {
        if !matches!(mode, "login" | "link") {
            return Err(INVALID);
        }
        let mut db = self.connect()?;
        let peer_ip = norm_ip(ip);
        limit(&mut db, "byond-web-start", &[(&peer_ip, 30, 600)], 0)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let time = now();
        tx.execute("DELETE FROM byond_web_sessions WHERE expires_at<=?", [time])?;
        let user_id = if mode == "link" {
            let token = token.filter(|t| !t.is_empty()).ok_or(DENIED)?;
            let user = self.session(&tx, token)?;
            if user.byond_ckey.is_some() {
                return Err(TAKEN);
            }
            Some(user.id)
        } else {
            None
        };
        let session_id = hex(&rand::random::<[u8; 16]>());
        let expires_at = time + 300;
        tx.execute(
            "DELETE FROM byond_web_sessions WHERE peer_ip=? AND mode=? AND status='pending' AND coalesce(user_id,0)=?",
            params![peer_ip, mode, user_id.unwrap_or(0)],
        )?;
        tx.execute(
            "INSERT INTO byond_web_sessions(session_id,mode,user_id,peer_ip,status,expires_at) VALUES (?1,?2,?3,?4,'pending',?5)",
            params![session_id, mode, user_id, peer_ip, expires_at],
        )?;
        tx.commit()?;
        Ok(json!({ "session_id": session_id, "expires_at": expires_at }))
    }

    pub fn byond_web_complete_native(
        &self,
        identity: &dmrun_protocol::byond_auth::ParsedAuth,
        hub_verified: bool,
        peer: std::net::IpAddr,
    ) -> Option<String> {
        if identity.is_guest || !(hub_verified || (self.offline_link && peer.is_loopback())) {
            return Some("BYOND Hub verification is required.".into());
        }
        if let Some(webhook) = &self.byond_webhook {
            return Some(webhook.notify_and_format(identity, peer));
        }
        let peer_ip = norm_ip(&peer.to_string());
        let mut db = self.connect().ok()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).ok()?;
        let time = now();
        let _ = tx.execute("DELETE FROM byond_web_sessions WHERE expires_at<=?", [time]);
        // Guard against shared-IP (CGNAT/NAT/VPN) session hijacking: only auto-match when
        // strictly ONE pending session exists for this peer IP.
        let pending_rows: Vec<(String, String, Option<i64>)> = {
            let mut stmt = tx
                .prepare(
                    "SELECT session_id,mode,user_id FROM byond_web_sessions
                     WHERE peer_ip=? AND status='pending' AND expires_at>?
                     ORDER BY expires_at DESC LIMIT 2",
                )
                .ok()?;
            let rows = stmt
                .query_map(params![peer_ip, time], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .ok()?;
            rows.filter_map(|r| r.ok()).collect()
        };
        let ambiguous = pending_rows.len() > 1;
        let pending = if ambiguous {
            None
        } else {
            pending_rows.into_iter().next()
        };
        let (key, ckey) = (&identity.key, &identity.ckey);
        let mut conflict = false;
        let mut linked_mode = false;
        if let Some((session_id, mode, user_id)) = pending {
            linked_mode = mode == "link";
            let blocked = if mode == "login" {
                web_name_in_use(&tx, ckey).unwrap_or(true)
            } else {
                let uid = user_id.unwrap_or(0);
                let taken_elsewhere: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM users WHERE byond_ckey=?1 OR (id<>?2 AND ckey=?1))",
                        params![ckey, uid],
                        |r| r.get(0),
                    )
                    .unwrap_or(true);
                let user_conflict: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM users WHERE id=?1 AND (byond_ckey IS NOT NULL OR (ckey<>?2 AND EXISTS(SELECT 1 FROM sso_links WHERE user_id=?1 AND provider<>'dmrun-passport'))))",
                        params![uid, ckey],
                        |r| r.get(0),
                    )
                    .unwrap_or(true);
                taken_elsewhere || user_conflict
            };
            if blocked {
                conflict = true;
                let _ = tx.execute(
                    "UPDATE byond_web_sessions SET status='error',error='account_unavailable' WHERE session_id=?",
                    [session_id],
                );
            } else {
                let _ = tx.execute(
                    "UPDATE byond_web_sessions SET status='verified',ckey=?1,display_key=?2 WHERE session_id=?",
                    params![ckey, key, session_id],
                );
            }
        }
        let _ = tx.commit();
        if conflict {
            return Some(format!("BYOND key '{key}' is already claimed by another web account."));
        }
        let code_note = if !linked_mode {
            match self.native_ticket(identity, None) {
                Ok(msg) => format!(" Fallback {msg}"),
                Err(_) => String::new(),
            }
        } else {
            String::new()
        };
        if ambiguous {
            return Some(format!(
                "BYOND verified as {key} ({ckey}), but multiple pending browser sessions share your IP. Use the fallback code instead.{code_note}"
            ));
        }
        Some(format!(
            "BYOND verified as {key} ({ckey}). You can return to your browser now.{code_note}"
        ))
    }

    pub fn byond_web_poll(&self, session_id: &str, ip: &str) -> Result<Value> {
        if unhex::<16>(session_id).is_none() {
            return Err(INVALID);
        }
        let peer_ip = norm_ip(ip);
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let time = now();
        tx.execute("DELETE FROM byond_web_sessions WHERE expires_at<=?", [time])?;
        let row: Option<(String, Option<i64>, String, String, Option<String>, Option<String>, Option<String>, i64)> = tx
            .query_row(
                "SELECT mode,user_id,peer_ip,status,ckey,display_key,error,expires_at
                 FROM byond_web_sessions WHERE session_id=? AND expires_at>?",
                params![session_id, time],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)),
            )
            .optional()?;
        let Some((mode, user_id, row_ip, status, ckey, display_key, error, expires_at)) = row else {
            return Ok(json!({ "status": "expired" }));
        };
        if row_ip != peer_ip {
            return Err(DENIED);
        }
        match status.as_str() {
            "pending" => {
                tx.commit()?;
                Ok(json!({ "status": "pending", "expires_at": expires_at }))
            }
            "error" => {
                tx.execute("DELETE FROM byond_web_sessions WHERE session_id=?", [session_id])?;
                tx.commit()?;
                Ok(json!({ "status": "error", "error": error.unwrap_or_else(|| "account_unavailable".into()) }))
            }
            "verified" => {
                if tx.execute(
                    "UPDATE byond_web_sessions SET status='consumed' WHERE session_id=? AND status='verified'",
                    [session_id],
                )? != 1
                {
                    return Ok(json!({ "status": "expired" }));
                }
                let ckey = ckey.ok_or(DENIED)?;
                let key = display_key.ok_or(DENIED)?;
                let out = if mode == "login" {
                    if web_name_in_use(&tx, &ckey)? {
                        return Err(TAKEN);
                    }
                    let id = tx
                        .query_row("SELECT id FROM users WHERE byond_ckey=?", [&ckey], |r| r.get::<_, i64>(0))
                        .optional()?;
                    let id = match id {
                        Some(id) => id,
                        None => {
                            tx.execute(
                                "INSERT INTO users(display_key,ckey,byond_ckey,byond_display_key,byond_verified_at,created_at)
                                 VALUES (?1,?2,?2,?1,?3,?3)",
                                params![key, ckey, time],
                            )?;
                            tx.last_insert_rowid()
                        }
                    };
                    let session = self.issue(&tx, id, ip, true)?;
                    json!({ "status": "ok", "mode": "login", "session": session })
                } else {
                    let uid = user_id.ok_or(DENIED)?;
                    if tx.execute(
                        "UPDATE users SET byond_ckey=?1,byond_display_key=?2,byond_verified_at=?3
                         WHERE id=?4 AND byond_ckey IS NULL
                           AND (ckey=?1 OR NOT EXISTS(SELECT 1 FROM sso_links WHERE user_id=?4 AND provider<>'dmrun-passport'))",
                        params![ckey, key, time, uid],
                    )? != 1
                    {
                        return Err(TAKEN);
                    }
                    json!({ "status": "ok", "mode": "link", "byond_ckey": ckey, "byond_display_key": key })
                };
                tx.commit()?;
                Ok(out)
            }
            _ => Ok(json!({ "status": "expired" })),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    struct CapturedRequest {
        request_line: String,
        headers: Vec<(String, String)>,
        body: String,
    }

    fn spawn_mock_webhook(
        status: &str,
        response_body: &str,
    ) -> (String, std::thread::JoinHandle<CapturedRequest>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let status = status.to_owned();
        let response_body = response_body.to_owned();
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut request_line = String::new();
            reader.read_line(&mut request_line).unwrap();
            let mut headers = Vec::new();
            let mut content_length = 0usize;
            let mut expect_continue = false;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
                if trimmed.is_empty() {
                    break;
                }
                if let Some((name, value)) = trimmed.split_once(':') {
                    let name_lc = name.trim().to_ascii_lowercase();
                    let val = value.trim().to_owned();
                    if name_lc == "content-length" {
                        content_length = val.parse().unwrap_or(0);
                    } else if name_lc == "expect" && val.eq_ignore_ascii_case("100-continue") {
                        expect_continue = true;
                    }
                    headers.push((name_lc, val));
                }
            }
            if expect_continue {
                let _ = reader
                    .get_mut()
                    .write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
                let _ = reader.get_mut().flush();
            }
            let mut body_bytes = vec![0u8; content_length];
            reader.read_exact(&mut body_bytes).unwrap();
            let body = String::from_utf8(body_bytes).unwrap();
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response_body}",
                response_body.len()
            );
            reader.get_mut().write_all(response.as_bytes()).unwrap();
            reader.get_mut().flush().unwrap();
            CapturedRequest {
                request_line: request_line.trim().to_owned(),
                headers,
                body,
            }
        });
        (format!("http://{addr}/api/v1/byond/complete"), handle)
    }

    #[test]
    fn byond_webhook_config_validates_url_and_secret_sources() {
        assert!(ByondWebhook::configured_from_lookup(|_| None).unwrap().is_none());
        assert!(ByondWebhook::configured_from_lookup(|k| match k {
            "DMRUN_AUTH_WEBHOOK_URL" => Some(String::new()),
            _ => None,
        })
        .unwrap()
        .is_none());

        // Missing secret must fail when URL is configured.
        assert!(ByondWebhook::configured_from_lookup(|k| match k {
            "DMRUN_AUTH_WEBHOOK_URL" => Some("https://dmrun.org/api/v1/byond/complete".into()),
            _ => None,
        })
        .is_err());

        // Invalid URLs (whitespace, control chars, non-http scheme) rejected.
        for bad_url in [
            "file:///tmp/hook",
            "https://dmrun.org/api/v1/byond/complete extra",
            "https://dmrun.org/api/v1/byond/complete\n",
            "https://user:pass@dmrun.org/hook",
        ] {
            assert!(
                ByondWebhook::configured_from_lookup(|k| match k {
                    "DMRUN_AUTH_WEBHOOK_URL" => Some(bad_url.into()),
                    "DMRUN_AUTH_WEBHOOK_SECRET" => Some("tok_123".into()),
                    _ => None,
                })
                .is_err(),
                "expected bad url {bad_url:?} to fail"
            );
        }

        // Inline secret works; control/whitespace chars rejected.
        let ok = ByondWebhook::configured_from_lookup(|k| match k {
            "DMRUN_AUTH_WEBHOOK_URL" => Some("https://dmrun.org/api/v1/byond/complete".into()),
            "DMRUN_AUTH_WEBHOOK_SECRET" => Some("secret_abc_123".into()),
            _ => None,
        })
        .unwrap()
        .unwrap();
        assert_eq!(ok.url, "https://dmrun.org/api/v1/byond/complete");
        assert_eq!(ok.secret, "secret_abc_123");

        assert!(ByondWebhook::configured_from_lookup(|k| match k {
            "DMRUN_AUTH_WEBHOOK_URL" => Some("https://dmrun.org/api/v1/byond/complete".into()),
            "DMRUN_AUTH_WEBHOOK_SECRET" => Some("bad\r\nsecret".into()),
            _ => None,
        })
        .is_err());

        // Secret loaded and trimmed from DMRUN_AUTH_WEBHOOK_SECRET_FILE.
        let dir = tempfile::tempdir().unwrap();
        let secret_file = dir.path().join("webhook.secret");
        std::fs::write(&secret_file, "  file_secret_xyz \n").unwrap();
        let from_file = ByondWebhook::configured_from_lookup(|k| match k {
            "DMRUN_AUTH_WEBHOOK_URL" => Some("https://dmrun.org/api/v1/byond/complete".into()),
            "DMRUN_AUTH_WEBHOOK_SECRET_FILE" => Some(secret_file.to_string_lossy().into_owned()),
            _ => None,
        })
        .unwrap()
        .unwrap();
        assert_eq!(from_file.secret, "file_secret_xyz");
    }

    #[test]
    fn byond_webhook_posts_exact_json_and_handles_weblogin_and_errors() {
        let dir = tempfile::tempdir().unwrap();
        let mut auth = Auth::open(dir.path(), false, Some(8382)).unwrap();
        auth.offline_link = false;

        let mut identity = dmrun_protocol::byond_auth::ParsedAuth::anonymous_guest();
        identity.is_guest = false;
        identity.key = "Space Captain".into();
        identity.ckey = "spacecaptain".into();
        let peer: std::net::IpAddr = "203.0.113.42".parse().unwrap();

        // 1. Happy path: custom message from webhook on byond_web_complete_native.
        let (url, handle) = spawn_mock_webhook(
            "200 OK",
            r#"{"matched":true,"fallback_code":"ABCD-2345","message":"Verified on DMRun Hub! Code: ABCD-2345"}"#,
        );
        auth.byond_webhook = Some(ByondWebhook {
            url,
            secret: "whsec_test_999".into(),
        });
        let reply = auth.byond_web_complete_native(&identity, true, peer).unwrap();
        assert_eq!(reply, "Verified on DMRun Hub! Code: ABCD-2345");
        let captured = handle.join().unwrap();
        assert!(captured.request_line.starts_with("POST /api/v1/byond/complete "));
        assert!(captured
            .headers
            .iter()
            .any(|(k, v)| k == "authorization" && v == "Bearer whsec_test_999"));
        assert!(captured
            .headers
            .iter()
            .any(|(k, v)| k == "content-type" && v == "application/json"));
        let sent: Value = serde_json::from_str(&captured.body).unwrap();
        assert_eq!(
            sent,
            json!({
                "byond_key": "Space Captain",
                "byond_ckey": "spacecaptain",
                "peer_ip": "203.0.113.42",
                "hub_verified": true,
            })
        );

        // 2. .weblogin command delegates to the same webhook and synthesizes bilingual fallback message when "message" is omitted.
        let (url2, handle2) = spawn_mock_webhook(
            "200 OK",
            r#"{"matched":false,"fallback_code":"WXYZ-6789"}"#,
        );
        auth.byond_webhook = Some(ByondWebhook {
            url: url2,
            secret: "whsec_test_999".into(),
        });
        let weblogin_msg = auth
            .native_command(".weblogin", &identity, true, peer)
            .unwrap();
        assert!(weblogin_msg.contains("Space Captain"));
        assert!(weblogin_msg.contains("WXYZ-6789"));
        let captured2 = handle2.join().unwrap();
        let sent2: Value = serde_json::from_str(&captured2.body).unwrap();
        assert_eq!(sent2["byond_ckey"], "spacecaptain");
        assert_eq!(sent2["hub_verified"], true);

        // 3. Security gates still reject unverified and guest connections before contacting webhook.
        assert_eq!(
            auth.byond_web_complete_native(&identity, false, peer)
                .as_deref(),
            Some("BYOND Hub verification is required.")
        );
        let guest = dmrun_protocol::byond_auth::ParsedAuth::anonymous_guest();
        assert_eq!(
            auth.byond_web_complete_native(&guest, true, peer).as_deref(),
            Some("BYOND Hub verification is required.")
        );

        // 4. HTTP 500 error returns graceful retry message without leaking the secret.
        let (url3, handle3) = spawn_mock_webhook("500 Internal Server Error", r#"{"error":"boom"}"#);
        auth.byond_webhook = Some(ByondWebhook {
            url: url3,
            secret: "whsec_never_leak_me".into(),
        });
        let err_msg = auth.byond_web_complete_native(&identity, true, peer).unwrap();
        assert_eq!(err_msg, WEBHOOK_UNREACHABLE_MSG);
        assert!(!err_msg.contains("whsec_never_leak_me"));
        let _ = handle3.join().unwrap();
    }
}
