//! Administrative HTTP requests use the socket peer, never the player address.
use super::{admission, auth_response, http_asset, query_param};
use crate::hot_reload::{Action, Admin};
use crate::profiler::{self, ExportFormat, ProfileConfig};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{io::Read, sync::Arc};
use subtle::ConstantTimeEq;
use tiny_http::{Method, Request, Response};

fn authorize_parts(
    configured_token: Option<&str>,
    peer_is_loopback: bool,
    host: Option<&str>,
    authorization: Option<&str>,
    origin: Option<&str>,
    has_forwarded_for: bool,
    behind_proxy: bool,
) -> bool {
    if let Some(expected) = configured_token {
        if expected.is_empty() {
            return false;
        }
        let Some(token) = authorization.and_then(|v| v.strip_prefix("Bearer ")) else {
            return false;
        };
        return Sha256::digest(expected)
            .ct_eq(&Sha256::digest(token))
            .into();
    }
    // Reject cross-origin form POSTs and DNS rebinding against localhost.
    let local_host = host
        .and_then(|h| h.parse::<tungstenite::http::uri::Authority>().ok())
        .is_some_and(|h| {
            h.host().eq_ignore_ascii_case("localhost")
                || h.host()
                    .trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        });
    let _ = behind_proxy;
    peer_is_loopback && local_host && origin.is_none() && !has_forwarded_for
}

fn authorized(req: &Request) -> bool {
    let header = |key: &str| {
        req.headers()
            .iter()
            .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(key))
            .map(|h| h.value.as_str())
    };
    let secret = crate::settings::env_var_os("DMRUN_ADMIN_TOKEN");
    let token_str = secret.as_ref().map(|s| s.to_str().unwrap_or(""));
    let peer_is_loopback = req
        .remote_addr()
        .is_some_and(|a| a.ip().to_canonical().is_loopback());
    let has_proxy_header = header("X-Forwarded-For").is_some()
        || header("X-Real-IP").is_some()
        || header("Forwarded").is_some()
        || header("CF-Connecting-IP").is_some();
    authorize_parts(
        token_str,
        peer_is_loopback,
        header("Host"),
        header("Authorization"),
        header("Origin"),
        has_proxy_header,
        admission::behind_proxy(),
    )
}

fn text_response(req: Request, status: u16, content_type: &str, body: String) {
    let response = Response::from_string(body)
        .with_status_code(status)
        .with_header(http_asset::header("Content-Type", content_type))
        .with_header(http_asset::header("Cache-Control", "no-store"))
        .with_header(http_asset::header("X-Content-Type-Options", "nosniff"));
    let _ = req.respond(response);
}

fn read_limited_body(req: &mut Request, limit: usize) -> Result<Vec<u8>, ()> {
    let mut body = Vec::new();
    if req
        .as_reader()
        .take(limit as u64 + 1)
        .read_to_end(&mut body)
        .is_err()
        || body.len() > limit
    {
        return Err(());
    }
    Ok(body)
}

pub(super) fn serve(mut req: Request, admin: Option<Arc<Admin>>) {
    if !authorized(&req) {
        auth_response(req, 403, json!({"ok":false,"error":"forbidden"}));
        return;
    }
    let (path, query) = {
        let url = req.url();
        match url.split_once('?') {
            Some((p, q)) => (p.to_owned(), q.to_owned()),
            None => (url.to_owned(), String::new()),
        }
    };

    match path.as_str() {
        "/admin/profile/status" => {
            if req.method() != &Method::Get {
                auth_response(req, 405, json!({"ok":false,"error":"GET required"}));
                return;
            }
            auth_response(req, 200, profiler::status_json());
            return;
        }
        "/admin/profile/start" => {
            if req.method() != &Method::Post {
                auth_response(req, 405, json!({"ok":false,"error":"POST required"}));
                return;
            }
            #[derive(serde::Deserialize, Default)]
            #[serde(deny_unknown_fields)]
            struct StartBody {
                max_ticks: Option<u64>,
                max_seconds: Option<f64>,
            }
            let Ok(body) = read_limited_body(&mut req, 65536) else {
                auth_response(req, 413, json!({"ok":false,"error":"invalid request size"}));
                return;
            };
            let parsed_body: StartBody = if body.is_empty() {
                StartBody::default()
            } else {
                match serde_json::from_slice(&body) {
                    Ok(v) => v,
                    Err(e) => {
                        auth_response(req, 400, json!({"ok":false,"error":e.to_string()}));
                        return;
                    }
                }
            };
            let raw_ticks = query_param(&query, "max_ticks");
            let max_ticks = if !raw_ticks.is_empty() {
                match raw_ticks.parse::<u64>() {
                    Ok(v) => Some(v),
                    Err(_) => {
                        auth_response(req, 400, json!({"ok":false,"error":"invalid max_ticks"}));
                        return;
                    }
                }
            } else {
                parsed_body.max_ticks
            };
            let raw_secs = query_param(&query, "max_seconds");
            let max_seconds = if !raw_secs.is_empty() {
                match raw_secs.parse::<f64>() {
                    Ok(v) if v.is_finite() && v >= 0.0 => Some(v),
                    _ => {
                        auth_response(req, 400, json!({"ok":false,"error":"invalid max_seconds"}));
                        return;
                    }
                }
            } else if let Some(v) = parsed_body.max_seconds {
                if !v.is_finite() || v < 0.0 {
                    auth_response(req, 400, json!({"ok":false,"error":"invalid max_seconds"}));
                    return;
                }
                Some(v)
            } else {
                None
            };
            let reply = profiler::start(ProfileConfig {
                max_ticks,
                max_seconds,
            });
            auth_response(req, 200, reply);
            return;
        }
        "/admin/profile/stop" => {
            if req.method() != &Method::Post {
                auth_response(req, 405, json!({"ok":false,"error":"POST required"}));
                return;
            }
            let fmt_raw = query_param(&query, "format");
            let Some(format) = ExportFormat::parse(&fmt_raw) else {
                auth_response(
                    req,
                    400,
                    json!({"ok":false,"error":"unsupported format; use json, folded, or chrome"}),
                );
                return;
            };
            let payload = profiler::stop_and_export(format);
            text_response(req, 200, format.content_type(), payload);
            return;
        }
        "/admin/hot-reload/status" => {
            if req.method() != &Method::Get {
                auth_response(req, 405, json!({"ok":false,"error":"GET required"}));
                return;
            }
            match admin {
                Some(admin) => auth_response(req, 200, admin.hot_reload_status()),
                None => auth_response(
                    req,
                    200,
                    json!({
                        "ok": true,
                        "enabled": false,
                        "watch": false,
                        "interval_ms": null,
                        "watched_files": 0,
                        "reload_count": 0,
                        "failed_reload_count": 0,
                        "last_reload_ms": null,
                        "last_reload_at_ms": null,
                        "last_changed_files": [],
                        "recompiled_procs": [],
                        "total_procs_reloaded": 0,
                        "total_assets_reloaded": 0,
                        "rsc_rev": 0,
                        "skin_rev": 0,
                        "client_rev": 0,
                        "errors": [],
                    }),
                ),
            }
            return;
        }
        _ => {}
    }

    if req.method() != &Method::Post {
        auth_response(req, 405, json!({"ok":false,"error":"POST required"}));
        return;
    }
    let Some(admin) = admin else {
        auth_response(req, 404, json!({"ok":false,"error":"hot reload unavailable"}));
        return;
    };
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Selection {
        paths: Option<Vec<String>>,
    }
    let action = match path.as_str() {
        "/admin/reload" | "/admin/hot-reload" => {
            let Ok(body) = read_limited_body(&mut req, 65536) else {
                auth_response(req, 413, json!({"ok":false,"error":"invalid request size"}));
                return;
            };
            let selection = if body.is_empty() {
                Selection { paths: None }
            } else {
                match serde_json::from_slice(&body) {
                    Ok(v) => v,
                    Err(e) => {
                        auth_response(req, 400, json!({"ok":false,"error":e.to_string()}));
                        return;
                    }
                }
            };
            Action::Scan(selection.paths)
        }
        "/admin/reload-client" => Action::Client,
        "/admin/arm-upgrade" => Action::Arm,
        "/admin/reboot" => Action::Reboot,
        _ => {
            auth_response(req, 404, json!({"ok":false,"error":"unknown operation"}));
            return;
        }
    };
    match admin.request(action) {
        Ok(reply) => match reply.recv() {
            Ok(body) => auth_response(req, 200, body),
            Err(_) => auth_response(req, 503, json!({"ok":false,"error":"world stopped"})),
        },
        Err(e) => auth_response(req, 503, json!({"ok":false,"error":e.to_string()})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn authorization_enforces_token_and_loopback_guards() {
        // Bearer token mode: constant-time check, non-loopback permitted with valid token.
        assert!(authorize_parts(
            Some("secret-token"),
            false,
            Some("game.example.com"),
            Some("Bearer secret-token"),
            None,
            true,
            true
        ));
        assert!(!authorize_parts(
            Some("secret-token"),
            true,
            Some("127.0.0.1:8380"),
            Some("Bearer wrong"),
            None,
            false,
            false
        ));
        assert!(!authorize_parts(
            Some("secret-token"),
            true,
            Some("127.0.0.1:8380"),
            None,
            None,
            false,
            false
        ));
        // Loopback mode: rejects Origin, non-loopback peer, DNS-rebound Host, and proxied XFF.
        assert!(authorize_parts(None, true, Some("127.0.0.1:8380"), None, None, false, true));
        assert!(authorize_parts(None, true, Some("localhost:8380"), None, None, false, false));
        assert!(!authorize_parts(None, false, Some("127.0.0.1:8380"), None, None, false, false));
        assert!(!authorize_parts(None, true, Some("evil.example"), None, None, false, false));
        assert!(!authorize_parts(None, true, Some("127.0.0.1:8380"), None, Some("http://evil.example"), false, false));
        assert!(!authorize_parts(None, true, Some("127.0.0.1:8380"), None, None, true, true));
    }

    #[test]
    fn admin_http_endpoints_serve_profiler_and_hot_reload_status_and_reject_origin() {
        let _lock = crate::profiler::TEST_LOCK.lock().unwrap();
        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let worker = thread::spawn(move || {
            for req in listener.incoming_requests().take(8) {
                serve(req, None);
            }
        });
        let bearer = crate::settings::env_var("DMRUN_ADMIN_TOKEN")
            .ok()
            .filter(|s| !s.is_empty())
            .map(|t| format!("Bearer {t}"));
        let call = |method: &str, path: &str, extra_header: Option<(&str, &str)>, use_auth: bool| {
            let mut req = ureq::request(method, &format!("http://{addr}{path}"));
            if use_auth {
                if let Some(auth) = bearer.as_deref() {
                    req = req.set("Authorization", auth);
                }
            }
            if let Some((k, v)) = extra_header {
                req = req.set(k, v);
            }
            let resp = match req.call() {
                Ok(r) | Err(ureq::Error::Status(_, r)) => r,
                Err(e) => panic!("{e}"),
            };
            let status = resp.status();
            let ctype = resp.header("Content-Type").unwrap_or("").to_owned();
            let body = resp.into_string().unwrap();
            (status, ctype, body)
        };

        // 1. Unauthorized request (Origin in loopback mode, or missing Bearer in token mode) -> 403.
        let (st, _, _) = call(
            "GET",
            "/admin/profile/status",
            Some(("Origin", "https://evil.example")),
            false,
        );
        assert_eq!(st, 403);

        // 2. Start profiling with max_ticks.
        let (st, _, body) = call("POST", "/admin/profile/start?max_ticks=50&max_seconds=10", None, true);
        assert_eq!(st, 200, "{body}");
        let started: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(started["ok"], true);
        assert_eq!(started["active"], true);

        // Record a sample tick & proc so all export formats have rich content.
        crate::profiler::record_tick_phases(crate::profiler::TickPhaseSample {
            tick: 1,
            total_us: 1200,
            budget_us: 50_000,
            hot_reload_us: 10,
            input_us: 90,
            vm_us: 800,
            gc_us: 50,
            view_us: 250,
            clients: 2,
        });
        crate::profiler::record_proc_duration("/mob/Life", std::time::Duration::from_micros(300));

        // 3. Status endpoint reports active capture.
        let (st, _, body) = call("GET", "/admin/profile/status", None, true);
        assert_eq!(st, 200, "{body}");
        let status: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(status["active"], true);
        assert!(status["captured_ticks"].as_u64().unwrap() >= 1);

        // 4. Invalid format rejected with 400.
        let (st, _, _) = call("POST", "/admin/profile/stop?format=bogus", None, true);
        assert_eq!(st, 400);

        // 5. Stop and export Chrome trace JSON.
        let (st, ctype, body) = call("POST", "/admin/profile/stop?format=chrome", None, true);
        assert_eq!(st, 200, "{body}");
        assert!(ctype.contains("application/json"));
        let chrome: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(chrome["traceEvents"].is_array());

        // 6. Re-export folded text format from the stopped session.
        let (st, ctype, body) = call("POST", "/admin/profile/stop?format=folded", None, true);
        assert_eq!(st, 200, "{body}");
        assert!(ctype.contains("text/plain"));
        assert!(body.contains("tick;view "), "expected folded stack output, got: {body}");

        // 7. Hot-reload status works with GET, rejects POST with 405.
        let (st, _, body) = call("GET", "/admin/hot-reload/status", None, true);
        assert_eq!(st, 200, "{body}");
        let hr: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(hr["ok"], true);
        assert_eq!(hr["enabled"], false);
        let (st, _, _) = call("POST", "/admin/hot-reload/status", None, true);
        assert_eq!(st, 405);

        worker.join().unwrap();
    }
}
