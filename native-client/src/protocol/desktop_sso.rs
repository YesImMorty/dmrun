//! Single-use, state-bound browser callback for native station & community SSO sign-in.
use crate::config::{SsoProviderConfig, SsoProviderKind};
use ring::rand::{SecureRandom, SystemRandom};
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    runtime::Handle,
    sync::Notify,
};

pub struct DesktopSsoCallback {
    pub server_address: String,
    pub token: String,
    pub key: String,
    pub ckey: String,
    pub passport: Option<String>,
    pub kind: Option<String>,
    pub provider: Option<String>,
}

pub struct DesktopSsoListener {
    pub port: u16,
    pub state: String,
    pub receiver: mpsc::Receiver<DesktopSsoCallback>,
    cancelled: Arc<AtomicBool>,
    cancel_notify: Arc<Notify>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for DesktopSsoListener {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl DesktopSsoListener {
    /// Immediately cancel the pending browser SSO callback listener, wake the
    /// accept loop, release the loopback port, and reject any late callbacks.
    pub fn cancel(&mut self) {
        if !self.cancelled.swap(true, Ordering::SeqCst) {
            self.cancel_notify.notify_waiters();
        }
        self.task.abort();
    }

    /// Returns `true` after [`Self::cancel`] has been invoked.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
    /// Start a single-use loopback SSO callback listener validating a single expected origin.
    pub fn start(
        rt: &Handle,
        server_address: &str,
        expected_origin_label: &str,
    ) -> Result<Self, String> {
        let origins = if expected_origin_label.trim().is_empty() {
            Vec::new()
        } else {
            vec![expected_origin_label.to_owned()]
        };
        Self::start_with_origins(rt, server_address, &origins)
    }

    /// Start a single-use loopback SSO callback listener allowing callbacks from any
    /// parsed HTTP(S) origin in `allowed_origins`.
    pub fn start_with_origins(
        rt: &Handle,
        server_address: &str,
        allowed_origins: &[String],
    ) -> Result<Self, String> {
        let _guard = rt.enter();
        let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
        socket.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = socket.local_addr().map_err(|e| e.to_string())?.port();
        let listener = TcpListener::from_std(socket).map_err(|e| e.to_string())?;
        let mut nonce = [0u8; 16];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| "Random state unavailable")?;
        let state = super::encode_hex(&nonce);
        let expected = state.clone();
        let address = server_address.to_owned();
        let origins: Vec<String> = allowed_origins
            .iter()
            .filter_map(|raw| url::Url::parse(raw.trim()).ok())
            .map(|u| u.origin().ascii_serialization())
            .collect();
        let (sender, receiver) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel_notify = Arc::new(Notify::new());
        let task_cancelled = Arc::clone(&cancelled);
        let task_notify = Arc::clone(&cancel_notify);
        let task = rt.spawn(async move {
            let serve = async {
                loop {
                    if task_cancelled.load(Ordering::SeqCst) {
                        break;
                    }
                    let accepted = tokio::select! {
                        biased;
                        _ = task_notify.notified() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut stream, _)) = accepted else {
                        break;
                    };
                    if task_cancelled.load(Ordering::SeqCst) {
                        let body = "SSO sign-in cancelled";
                        let reply = format!(
                            "HTTP/1.1 410 Gone\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(reply.as_bytes()).await;
                        break;
                    }
                    let request = async {
                        let (status, body, callback) = match read_request(&mut stream, &expected, &origins).await {
                            Ok(_fields) if task_cancelled.load(Ordering::SeqCst) => {
                                ("410 Gone", "SSO sign-in cancelled", None)
                            }
                            Ok(fields) => (
                                "200 OK",
                                "<!doctype html><meta charset=utf-8><title>DMRun</title><main style='font:18px system-ui;max-width:40em;margin:15vh auto'><h1>DMRun</h1>登录成功！已自动返回 DMRun 原生客户端，您可以关闭此标签页。<p>Signed in to DMRun Native Client — you may close this tab.</main>",
                                Some(fields),
                            ),
                            Err(status) => (status, "Callback rejected", None),
                        };
                        let reply = format!(
                            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(reply.as_bytes()).await;
                        if let Some(Fields {
                            token,
                            key,
                            ckey,
                            passport,
                            kind,
                            provider,
                            ..
                        }) = callback
                        {
                            if !task_cancelled.load(Ordering::SeqCst) {
                                let passport_opt = (!passport.trim().is_empty()).then_some(passport);
                                let kind_opt = (!kind.trim().is_empty()).then_some(kind);
                                let provider_opt = (!provider.trim().is_empty()).then_some(provider);
                                let _ = sender.send(DesktopSsoCallback {
                                    server_address: address.clone(),
                                    token,
                                    key,
                                    ckey,
                                    passport: passport_opt,
                                    kind: kind_opt,
                                    provider: provider_opt,
                                });
                            }
                            return true;
                        }
                        false
                    };
                    if tokio::time::timeout(Duration::from_secs(3), request)
                        .await
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            };
            let _ = tokio::time::timeout(Duration::from_secs(300), serve).await;
        });
        Ok(Self {
            port,
            state,
            receiver,
            cancelled,
            cancel_notify,
            task,
        })
    }

    pub fn callback_url(&self) -> String {
        format!("http://127.0.0.1:{}/sso-callback", self.port)
    }

    pub fn build_browser_url(&self, server_http_base: &str, action: &str) -> String {
        format!(
            "{}/?desktop_sso_port={}&desktop_sso_state={}&desktop_sso_action={}",
            server_http_base.trim_end_matches('/'),
            self.port,
            self.state,
            action
        )
    }

    /// Build the browser sign-in URL for a configurable [`SsoProviderConfig`].
    ///
    /// Supports both template substitution (`{callback_url}`, `{port}`, `{state}`, `{action}`,
    /// `{server_url}`) and standard DMRun `server_handoff` query parameters.
    pub fn build_provider_url(
        &self,
        provider: &SsoProviderConfig,
        server_http_base: &str,
        action: &str,
    ) -> String {
        let chosen = if action == "login" {
            provider
                .login_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty() && provider.kind != SsoProviderKind::ServerHandoff)
                .unwrap_or_else(|| provider.entry_url.trim())
        } else {
            provider.entry_url.trim()
        };

        if chosen.is_empty() {
            return self.build_browser_url(server_http_base, action);
        }

        let cb_encoded: String =
            url::form_urlencoded::byte_serialize(self.callback_url().as_bytes()).collect();
        let server_encoded: String =
            url::form_urlencoded::byte_serialize(server_http_base.trim_end_matches('/').as_bytes())
                .collect();
        let action_encoded: String =
            url::form_urlencoded::byte_serialize(action.as_bytes()).collect();

        if chosen.contains("{callback_url}")
            || chosen.contains("{port}")
            || chosen.contains("{state}")
            || chosen.contains("{action}")
            || chosen.contains("{server_url}")
        {
            return chosen
                .replace("{callback_url}", &cb_encoded)
                .replace("{port}", &self.port.to_string())
                .replace("{state}", &self.state)
                .replace("{action}", &action_encoded)
                .replace("{server_url}", &server_encoded);
        }

        if provider.kind == SsoProviderKind::ServerHandoff {
            return self.build_browser_url(server_http_base, action);
        }

        let sep = if chosen.contains('?') { '&' } else { '?' };
        format!(
            "{chosen}{sep}desktop_sso_port={}&desktop_sso_state={}&desktop_sso_action={action_encoded}&callback_url={cb_encoded}",
            self.port, self.state
        )
    }
}

#[derive(Deserialize)]
struct Fields {
    state: String,
    #[serde(default)]
    token: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    ckey: String,
    #[serde(default)]
    passport: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    provider: String,
}

async fn read_request(
    stream: &mut TcpStream,
    expected: &str,
    allowed_origins: &[String],
) -> Result<Fields, &'static str> {
    const BAD: &str = "400 Bad Request";
    let mut data = Vec::new();
    let mut buf = [0; 2048];
    let end = loop {
        let n = stream.read(&mut buf).await.map_err(|_| BAD)?;
        if n == 0 || data.len() > 32768 {
            return Err(BAD);
        }
        data.extend_from_slice(&buf[..n]);
        if let Some(i) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
    };
    let mut lines = std::str::from_utf8(&data[..end]).map_err(|_| BAD)?.lines();
    let mut first = lines.next().ok_or(BAD)?.split_whitespace();
    let method = first.next().ok_or(BAD)?;
    let target = first.next().ok_or(BAD)?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != "/sso-callback" {
        return Err("404 Not Found");
    }
    let mut length = 0usize;
    let mut json = false;
    for (name, value) in lines.filter_map(|s| s.split_once(':')) {
        if name.eq_ignore_ascii_case("Content-Length") {
            length = value.trim().parse().map_err(|_| BAD)?;
        }
        if name.eq_ignore_ascii_case("Content-Type") {
            json = value.trim().starts_with("application/json");
        }
        if name.eq_ignore_ascii_case("Origin") && !allowed_origins.is_empty() {
            let hdr_origin = value.trim();
            if !allowed_origins.iter().any(|o| o == hdr_origin) {
                return Err("403 Forbidden");
            }
        }
    }
    let form = |bytes: &[u8]| -> Result<Fields, &'static str> {
        let mut m: HashMap<String, String> =
            url::form_urlencoded::parse(bytes).into_owned().collect();
        Ok(Fields {
            state: m.remove("state").ok_or("403 Forbidden")?,
            token: m.remove("token").unwrap_or_default(),
            key: m.remove("key").unwrap_or_default(),
            ckey: m.remove("ckey").unwrap_or_default(),
            passport: m.remove("passport").unwrap_or_default(),
            kind: m.remove("kind").unwrap_or_default(),
            provider: m.remove("provider").unwrap_or_default(),
        })
    };
    let f = match method {
        "GET" => form(query.as_bytes())?,
        "POST" if length <= 32768 => {
            let mut body = data[end..].to_vec();
            let have = body.len().min(length);
            body.resize(length, 0);
            stream
                .read_exact(&mut body[have..])
                .await
                .map_err(|_| BAD)?;
            if json {
                serde_json::from_slice(&body).map_err(|_| BAD)?
            } else {
                form(&body)?
            }
        }
        _ => return Err(BAD),
    };
    // ring's constant-time byte comparison is suitable for equal-length hex nonces.
    #[allow(deprecated)]
    ring::constant_time::verify_slices_are_equal(expected.as_bytes(), f.state.as_bytes())
        .map_err(|_| "403 Forbidden")?;
    if f.token.trim().is_empty() && f.passport.trim().is_empty() {
        return Err(BAD);
    }
    Ok(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_url_supports_templates_and_server_handoff() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let listener = DesktopSsoListener::start_with_origins(
            rt.handle(),
            "https://play.example.org/play/",
            &[
                "https://play.example.org".into(),
                "https://auth.example.org".into(),
            ],
        )
        .unwrap();

        let handoff = SsoProviderConfig {
            id: "community".into(),
            label: "Community".into(),
            kind: SsoProviderKind::ServerHandoff,
            ..Default::default()
        };
        let url_handoff = listener.build_provider_url(&handoff, "https://play.example.org/play/", "entry");
        assert!(url_handoff.starts_with("https://play.example.org/play/?desktop_sso_port="));
        assert!(url_handoff.contains(&listener.state));

        let templated = SsoProviderConfig {
            id: "oidc".into(),
            label: "OIDC".into(),
            kind: SsoProviderKind::Oauth2Pkce,
            entry_url: "https://auth.example.org/authorize?redirect_uri={callback_url}&state={state}&port={port}".into(),
            ..Default::default()
        };
        let url_tpl = listener.build_provider_url(&templated, "https://play.example.org/play/", "entry");
        assert!(url_tpl.starts_with("https://auth.example.org/authorize?redirect_uri=http%3A%2F%2F127.0.0.1%3A"));
        assert!(url_tpl.contains(&format!("&state={}&port={}", listener.state, listener.port)));
    }

    #[test]
    fn cancel_immediately_stops_listener_and_disconnects_channel() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let mut listener = DesktopSsoListener::start(
            rt.handle(),
            "https://station.example.org/play/",
            "https://station.example.org",
        )
        .unwrap();
        let port = listener.port;
        assert!(!listener.is_cancelled());
        listener.cancel();
        assert!(listener.is_cancelled());

        // Give the background runtime a moment to exit the select! loop and drop sender/socket.
        let mut disconnected = false;
        for _ in 0..40 {
            if matches!(
                listener.receiver.try_recv(),
                Err(mpsc::TryRecvError::Disconnected)
            ) {
                disconnected = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(disconnected, "cancelled listener must close its callback channel");
        // Connecting after cancel must fail (listener socket closed) or never deliver a callback.
        assert!(
            std::net::TcpStream::connect(("127.0.0.1", port)).is_err(),
            "cancelled listener must release loopback port promptly"
        );
    }
}
