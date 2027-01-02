//! Administrative HTTP requests use the socket peer, never the player address.
use super::diagnostics::{
    DEFAULT_MEMPROFILE_TOP, DEFAULT_REFSCAN_MAX_DEPTH, DEFAULT_REFSCAN_MAX_PATHS,
    MAX_MEMPROFILE_TOP, MAX_REFSCAN_MAX_DEPTH, MAX_REFSCAN_MAX_PATHS,
};
use super::{
    admission, auth_response, http_asset, query_param, replays, LiveServerBranding, NetEvent,
    ServerBrandingPatch,
};
use crate::hot_reload::{Action, Admin, HotReloadConfigPatch};
use crate::profiler::{self, ExportFormat, ProfileConfig};
use crate::world::mapping_mode::{LiveTilePatch, LiveVar, MappingCmd};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    sync::{
        mpsc::{channel, RecvTimeoutError, Sender},
        Arc,
    },
    time::Duration,
};
use subtle::ConstantTimeEq;
use tiny_http::{Method, Request, Response};

const MAPPING_TIMEOUT: Duration = Duration::from_secs(15);
const DIAGNOSTICS_TIMEOUT: Duration = Duration::from_secs(30);
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_PATCH_BODY_BYTES: usize = 4 * 1024 * 1024;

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

fn dispatch_mapping(
    req: Request,
    mapping_tx: Option<Sender<NetEvent>>,
    cmd: MappingCmd,
    timeout: Duration,
) {
    let Some(mapping_tx) = mapping_tx else {
        auth_response(
            req,
            503,
            json!({"ok": false, "error": "mapping bridge unavailable"}),
        );
        return;
    };
    let (reply, rx) = channel();
    if mapping_tx.send(NetEvent::Mapping { cmd, reply }).is_err() {
        auth_response(req, 503, json!({"ok": false, "error": "world stopped"}));
        return;
    }
    match rx.recv_timeout(timeout) {
        Ok((status, body)) => auth_response(req, status, body),
        Err(RecvTimeoutError::Timeout) => auth_response(
            req,
            503,
            json!({"ok": false, "error": "mapping command timed out"}),
        ),
        Err(RecvTimeoutError::Disconnected) => {
            auth_response(req, 503, json!({"ok": false, "error": "world stopped"}))
        }
    }
}

fn parse_bounded_usize_param(
    query: &str,
    name: &str,
    default: usize,
    max: usize,
) -> Result<usize, String> {
    let raw = query_param(query, name);
    if raw.is_empty() {
        return Ok(default);
    }
    match raw.parse::<usize>() {
        Ok(v) if v >= 1 => Ok(v.min(max)),
        _ => Err(format!("invalid {name} query param (must be integer >= 1)")),
    }
}

fn dispatch_mapping_text(
    req: Request,
    mapping_tx: Option<Sender<NetEvent>>,
    cmd: MappingCmd,
    timeout: Duration,
) {
    let Some(mapping_tx) = mapping_tx else {
        auth_response(
            req,
            503,
            json!({"ok": false, "error": "mapping bridge unavailable"}),
        );
        return;
    };
    let (reply, rx) = channel();
    if mapping_tx.send(NetEvent::Mapping { cmd, reply }).is_err() {
        auth_response(req, 503, json!({"ok": false, "error": "world stopped"}));
        return;
    }
    match rx.recv_timeout(timeout) {
        Ok((200, body)) => {
            if let Some(text) = body.get("text").and_then(serde_json::Value::as_str) {
                text_response(req, 200, "text/plain; charset=utf-8", text.to_owned());
            } else {
                auth_response(req, 200, body);
            }
        }
        Ok((status, body)) => auth_response(req, status, body),
        Err(RecvTimeoutError::Timeout) => auth_response(
            req,
            503,
            json!({"ok": false, "error": "mapping command timed out"}),
        ),
        Err(RecvTimeoutError::Disconnected) => {
            auth_response(req, 503, json!({"ok": false, "error": "world stopped"}))
        }
    }
}

fn default_one_i32() -> i32 {
    1
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum SpawnVarsInput {
    List(Vec<LiveVar>),
    Pairs(Vec<(String, String)>),
    Map(std::collections::BTreeMap<String, String>),
}

impl Default for SpawnVarsInput {
    fn default() -> Self {
        Self::Pairs(Vec::new())
    }
}

impl SpawnVarsInput {
    fn into_pairs(self) -> Vec<(String, String)> {
        match self {
            Self::List(items) => items.into_iter().map(|v| (v.key, v.value)).collect(),
            Self::Pairs(pairs) => pairs,
            Self::Map(map) => map.into_iter().collect(),
        }
    }
}

pub(super) fn serve(
    mut req: Request,
    admin: Option<Arc<Admin>>,
    mapping_tx: Option<Sender<NetEvent>>,
    branding: LiveServerBranding,
) {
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
        "/admin/incidents/capture" => {
            if req.method() != &Method::Post {
                return auth_response(req, 405, json!({"error":"POST required"}));
            }
            let ok = crate::flight_recorder::request();
            return auth_response(req, if ok { 202 } else { 503 }, json!({"ok":ok}));
        }
        "/admin/incidents" => {
            if req.method() != &Method::Get {
                return auth_response(req, 405, json!({"error":"GET required"}));
            }
            return auth_response(req, 200, json!(crate::flight_recorder::list()));
        }
        p if p.starts_with("/admin/incidents/") => {
            if req.method() != &Method::Get {
                return auth_response(req, 405, json!({"error":"GET required"}));
            }
            return match crate::flight_recorder::detail(&p["/admin/incidents/".len()..]) {
                Some(body) => auth_response(req, 200, body),
                None => auth_response(req, 404, json!({"error":"incident not found"})),
            };
        }
        "/admin/replay/status" if req.method()==&Method::Get=>return auth_response(req,200,crate::replay_visual::status()),
        "/admin/replay/config" => {
            if req.method() == &Method::Get {
                return auth_response(req, 200, crate::replay_visual::status());
            }
            if req.method() != &Method::Post {
                return auth_response(req, 405, json!({"error":"GET or POST required"}));
            }
            let Ok(body) = read_limited_body(&mut req, 16 * 1024) else {
                return auth_response(req, 413, json!({"error":"invalid request size"}));
            };
            let patch: crate::replay_visual::ConfigPatch = match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(e) => return auth_response(req, 400, json!({"error":e.to_string()})),
            };
            return match crate::replay_visual::update_config(patch) {
                Ok(_) => auth_response(req, 200, crate::replay_visual::status()),
                Err(e) => auth_response(req, 400, json!({"error":e.to_string()})),
            };
        }
        "/admin/replay/archives" => {
            if req.method() != &Method::Get {
                return auth_response(req, 405, json!({"error":"GET required"}));
            }
            let cfg = crate::replay_visual::current_config();
            return auth_response(
                req,
                200,
                json!({
                    "ok": true,
                    "items": crate::replay_visual::list_archives(true),
                    "storage": cfg.as_ref().map(crate::replay_visual::storage_stats),
                    "config": cfg,
                }),
            );
        }
        p if p.starts_with("/admin/replay/archives/") => {
            if req.method() != &Method::Get {
                return auth_response(req, 405, json!({"error":"GET required"}));
            }
            let rest = &p["/admin/replay/archives/".len()..];
            let Some((id, action)) = rest.split_once('/') else {
                return auth_response(req, 404, json!({"error":"not found"}));
            };
            let Some(reader) = replays::open_admin_archive(id) else {
                return auth_response(req, 404, json!({"error":"archive not found"}));
            };
            if action == "index" {
                return auth_response(
                    req,
                    200,
                    json!({"header":reader.header,"index":reader.index,"flags":reader.flags}),
                );
            }
            if action == "file" {
                replays::serve_file_with_reader(req, reader);
                return;
            }
            return auth_response(req, 404, json!({"error":"not found"}));
        }
        "/admin/replay/delete" => {
            if req.method() != &Method::Post && req.method() != &Method::Delete {
                return auth_response(req, 405, json!({"error":"POST or DELETE required"}));
            }
            let Ok(body) = read_limited_body(&mut req, 8192) else {
                return auth_response(req, 413, json!({"error":"invalid request size"}));
            };
            let id = if !body.is_empty() {
                serde_json::from_slice::<serde_json::Value>(&body)
                    .ok()
                    .and_then(|v| v["id"].as_str().map(str::to_owned))
            } else {
                None
            }
            .or_else(|| {
                let q = query_param(&query, "id");
                (!q.is_empty()).then_some(q)
            });
            let Some(id) = id else {
                return auth_response(req, 400, json!({"error":"missing archive id"}));
            };
            return match crate::replay_visual::delete_archive(&id) {
                Ok(deleted) => {
                    let cfg = crate::replay_visual::current_config();
                    auth_response(
                        req,
                        if deleted { 200 } else { 404 },
                        json!({
                            "ok": deleted,
                            "deleted": deleted,
                            "id": id,
                            "storage": cfg.as_ref().map(crate::replay_visual::storage_stats),
                        }),
                    )
                }
                Err(e) => auth_response(req, 400, json!({"error":e.to_string()})),
            };
        }
        "/admin/replay/recover" => {
            if req.method() != &Method::Post {
                return auth_response(req, 405, json!({"error":"POST required"}));
            }
            return match crate::replay_visual::recover_pending() {
                Ok(report) => auth_response(req, 200, report),
                Err(e) => auth_response(req, 500, json!({"error":e.to_string()})),
            };
        }
        "/admin/replay/start"|"/admin/replay/stop"|"/admin/replay/bookmark"=>{
            use crate::replay_visual::{Command,enqueue};
            if req.method()!=&Method::Post{return auth_response(req,405,json!({"error":"POST required"}))}
            let command=match path.as_str(){
                "/admin/replay/start"=>Command::Start,
                "/admin/replay/stop"=>Command::Stop,
                _=>{
                    let label=read_limited_body(&mut req,4096).ok().and_then(|bytes|serde_json::from_slice::<serde_json::Value>(&bytes).ok())
                        .and_then(|v|v["label"].as_str().map(str::to_owned));
                    let Some(label)=label.filter(|l|!l.is_empty()&&l.len()<=512) else{return auth_response(req,400,json!({"error":"missing or invalid label"}))};
                    Command::Bookmark(label)
                }
            };
            let ok=enqueue(command);
            return auth_response(req,if ok{202}else{503},json!({"ok":ok}))
        }
        "/admin/prewarm-next-round" | "/admin/standby/arm" => {
            if req.method()!=&Method::Post {auth_response(req,405,json!({"error":"POST required"}));return;}
            if !crate::standby::enabled(){auth_response(req,409,json!({"error":"warm standby disabled"}));return;}
            crate::standby::arm();
            return auth_response(req,202,json!({"ok":true,"warm_standby":crate::standby::status_json()}));
        }
        "/admin/standby/status" => {
            if req.method()!=&Method::Get {auth_response(req,405,json!({"error":"GET required"}));return;}
            return auth_response(req,200,json!({"ok":true,"warm_standby":crate::standby::status_json()}));
        }
        "/admin/status" => {
            if req.method() != &Method::Get {
                auth_response(req, 405, json!({"ok": false, "error": "GET required"}));
                return;
            }
            return auth_response(
                req,
                200,
                json!({
                    "ok": true,
                    "boot": crate::BOOT_TIME.load(std::sync::atomic::Ordering::Acquire),
                    "warm_standby": crate::standby::status_json(),
                    "byond_hub": crate::byond::hub::status().to_json(),
                }),
            );
        }
        "/admin/branding" => {
            if req.method() == &Method::Get {
                let current_branding = branding.read().unwrap().clone();
                auth_response(req, 200, json!({ "ok": true, "branding": current_branding }));
                return;
            }
            if req.method() != &Method::Post {
                auth_response(req, 405, json!({"error": "GET or POST required"}));
                return;
            }
            let Ok(body) = read_limited_body(&mut req, 16 * 1024) else {
                auth_response(req, 413, json!({"error": "invalid request size"}));
                return;
            };
            let patch: ServerBrandingPatch = match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(e) => {
                    auth_response(req, 400, json!({"error": e.to_string()}));
                    return;
                }
            };
            let updated = {
                let mut guard = branding.write().unwrap();
                let mut candidate = guard.clone();
                if let Err(err) = candidate.apply_patch(patch) {
                    drop(guard);
                    auth_response(req, 400, json!({"error": err}));
                    return;
                }
                *guard = candidate.clone();
                candidate
            };
            let hub_notified = crate::net::probe().notify_hub_refresh();
            auth_response(
                req,
                200,
                json!({
                    "ok": true,
                    "branding": updated,
                    "hub_notified": hub_notified,
                }),
            );
            return;
        }
        "/admin/standby/cancel" => {
            if req.method()!=&Method::Post {auth_response(req,405,json!({"error":"POST required"}));return;}
            if !crate::standby::enabled(){auth_response(req,409,json!({"error":"warm standby disabled"}));return;}
            crate::standby::cancel();
            return auth_response(req,202,json!({"ok":true,"warm_standby":crate::standby::status_json()}));
        }
        "/admin/standby/swap" => {
            if req.method()!=&Method::Post {auth_response(req,405,json!({"error":"POST required"}));return;}
            if !crate::standby::enabled(){auth_response(req,409,json!({"error":"warm standby disabled"}));return;}
            let allow_cold = read_limited_body(&mut req, 4096)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
                .and_then(|v| v["allow_cold"].as_bool())
                .unwrap_or(false)
                || query_param(&query, "allow_cold") == "1";
            let ready = crate::standby::is_ready();
            if !ready && !allow_cold {
                auth_response(
                    req,
                    409,
                    json!({"ok":false,"error":"warm standby not ready","warm_standby":crate::standby::status_json()}),
                );
                return;
            }
            crate::standby::request_swap();
            return auth_response(
                req,
                202,
                json!({"ok":true,"warm":ready,"warm_standby":crate::standby::status_json()}),
            );
        }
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
        "/admin/hot-reload/config" => {
            if req.method() == &Method::Get {
                match admin {
                    Some(admin) => auth_response(req, 200, admin.hot_reload_status()),
                    None => auth_response(req, 404, json!({"ok":false,"error":"hot reload unavailable"})),
                }
                return;
            }
            if req.method() != &Method::Post {
                auth_response(req, 405, json!({"ok":false,"error":"GET or POST required"}));
                return;
            }
            let Some(admin) = admin else {
                auth_response(req, 404, json!({"ok":false,"error":"hot reload unavailable"}));
                return;
            };
            let Ok(body) = read_limited_body(&mut req, 16 * 1024) else {
                auth_response(req, 413, json!({"ok":false,"error":"invalid request size"}));
                return;
            };
            let patch: HotReloadConfigPatch = match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(e) => {
                    auth_response(req, 400, json!({"ok":false,"error":e.to_string()}));
                    return;
                }
            };
            match admin.configure(patch) {
                Ok(status) => auth_response(req, 200, status),
                Err(e) => auth_response(req, 500, json!({"ok":false,"error":e.to_string()})),
            }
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
                        "reboot_on_new_vars_in": [],
                        "reboot_on_structural_vars": false,
                        "post_reload_proc": null,
                        "rollback_window_ms": 0,
                        "rollback_error_threshold": 0,
                        "rollback_burst_ms": 0,
                        "needs_reboot_pending": false,
                        "rollback_guard_active": false,
                        "rollback_count": 0,
                        "last_rollback": null,
                        "last_post_reload_hook_error": null,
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
        "/admin/map/status" => {
            if req.method() != &Method::Get {
                auth_response(req, 405, json!({"ok":false,"error":"GET required"}));
                return;
            }
            dispatch_mapping(req, mapping_tx, MappingCmd::Status, MAPPING_TIMEOUT);
            return;
        }
        "/admin/map/pause" => {
            if req.method() != &Method::Post {
                auth_response(req, 405, json!({"ok":false,"error":"POST required"}));
                return;
            }
            dispatch_mapping(req, mapping_tx, MappingCmd::Pause, MAPPING_TIMEOUT);
            return;
        }
        "/admin/map/resume" => {
            if req.method() != &Method::Post {
                auth_response(req, 405, json!({"ok":false,"error":"POST required"}));
                return;
            }
            dispatch_mapping(req, mapping_tx, MappingCmd::Resume, MAPPING_TIMEOUT);
            return;
        }
        "/admin/map/step" => {
            if req.method() != &Method::Post {
                auth_response(req, 405, json!({"ok":false,"error":"POST required"}));
                return;
            }
            #[derive(serde::Deserialize, Default)]
            #[serde(deny_unknown_fields)]
            struct StepBody {
                ticks: Option<u32>,
            }
            let Ok(body) = read_limited_body(&mut req, 65536) else {
                auth_response(req, 413, json!({"ok":false,"error":"invalid request size"}));
                return;
            };
            let parsed: StepBody = if body.is_empty() {
                StepBody::default()
            } else {
                match serde_json::from_slice(&body) {
                    Ok(v) => v,
                    Err(e) => {
                        auth_response(req, 400, json!({"ok":false,"error":e.to_string()}));
                        return;
                    }
                }
            };
            let raw_ticks = query_param(&query, "ticks");
            let ticks = if !raw_ticks.is_empty() {
                match raw_ticks.parse::<u32>() {
                    Ok(v) => v,
                    Err(_) => {
                        auth_response(req, 400, json!({"ok":false,"error":"invalid ticks"}));
                        return;
                    }
                }
            } else {
                parsed.ticks.unwrap_or(1)
            };
            dispatch_mapping(req, mapping_tx, MappingCmd::Step { ticks }, MAPPING_TIMEOUT);
            return;
        }
        "/admin/map/snapshot/save" | "/admin/map/snapshot/restore" => {
            if req.method() != &Method::Post {
                auth_response(req, 405, json!({"ok":false,"error":"POST required"}));
                return;
            }
            #[derive(serde::Deserialize, Default)]
            #[serde(deny_unknown_fields)]
            struct SnapBody {
                name: Option<String>,
            }
            let Ok(body) = read_limited_body(&mut req, 65536) else {
                auth_response(req, 413, json!({"ok":false,"error":"invalid request size"}));
                return;
            };
            let parsed: SnapBody = if body.is_empty() {
                SnapBody::default()
            } else {
                match serde_json::from_slice(&body) {
                    Ok(v) => v,
                    Err(e) => {
                        auth_response(req, 400, json!({"ok":false,"error":e.to_string()}));
                        return;
                    }
                }
            };
            let raw_name = query_param(&query, "name");
            let name = if !raw_name.is_empty() {
                raw_name
            } else {
                parsed.name.unwrap_or_default()
            };
            let cmd = if path == "/admin/map/snapshot/save" {
                MappingCmd::SnapshotSave { name }
            } else {
                MappingCmd::SnapshotRestore { name }
            };
            dispatch_mapping(req, mapping_tx, cmd, SNAPSHOT_TIMEOUT);
            return;
        }
        "/admin/map/patch" => {
            if req.method() != &Method::Post {
                auth_response(req, 405, json!({"ok":false,"error":"POST required"}));
                return;
            }
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct PatchBody {
                edits: Vec<LiveTilePatch>,
            }
            let Ok(body) = read_limited_body(&mut req, MAX_PATCH_BODY_BYTES) else {
                auth_response(
                    req,
                    413,
                    json!({"ok":false,"error":"patch body exceeds 4 MiB limit"}),
                );
                return;
            };
            let parsed: PatchBody = match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(e) => {
                    auth_response(req, 400, json!({"ok":false,"error":e.to_string()}));
                    return;
                }
            };
            dispatch_mapping(
                req,
                mapping_tx,
                MappingCmd::PatchTiles {
                    edits: parsed.edits,
                },
                MAPPING_TIMEOUT,
            );
            return;
        }
        "/admin/map/capture" => {
            if req.method() != &Method::Post {
                auth_response(req, 405, json!({"ok":false,"error":"POST required"}));
                return;
            }
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct CaptureBody {
                x: i32,
                y: i32,
                #[serde(default = "default_one_i32")]
                z: i32,
                #[serde(default = "default_one_i32")]
                width: i32,
                #[serde(default = "default_one_i32")]
                height: i32,
                #[serde(default)]
                strip_runtime_noise: bool,
            }
            let Ok(body) = read_limited_body(&mut req, 65536) else {
                auth_response(req, 413, json!({"ok":false,"error":"invalid request size"}));
                return;
            };
            let parsed: CaptureBody = match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(e) => {
                    auth_response(req, 400, json!({"ok":false,"error":e.to_string()}));
                    return;
                }
            };
            dispatch_mapping(
                req,
                mapping_tx,
                MappingCmd::CaptureTiles {
                    x: parsed.x,
                    y: parsed.y,
                    z: parsed.z,
                    width: parsed.width,
                    height: parsed.height,
                    strip_runtime_noise: parsed.strip_runtime_noise,
                },
                MAPPING_TIMEOUT,
            );
            return;
        }
        "/admin/map/areas" => {
            if req.method() != &Method::Get {
                auth_response(req, 405, json!({"ok":false,"error":"GET required"}));
                return;
            }
            let raw_z = query_param(&query, "z");
            let z = if raw_z.is_empty() {
                1
            } else {
                match raw_z.parse::<i32>() {
                    Ok(v) => v,
                    Err(_) => {
                        auth_response(req, 400, json!({"ok":false,"error":"invalid z query param"}));
                        return;
                    }
                }
            };
            dispatch_mapping(req, mapping_tx, MappingCmd::MapAreas { z }, MAPPING_TIMEOUT);
            return;
        }
        "/admin/map/clients" => {
            if req.method() != &Method::Get {
                auth_response(req, 405, json!({"ok":false,"error":"GET required"}));
                return;
            }
            dispatch_mapping(req, mapping_tx, MappingCmd::MapClients, MAPPING_TIMEOUT);
            return;
        }
        "/admin/map/control" => {
            if req.method() != &Method::Post {
                auth_response(req, 405, json!({"ok":false,"error":"POST required"}));
                return;
            }
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct MapControlBody {
                action: String,
                #[serde(default)]
                ckey: Option<String>,
                #[serde(default)]
                x: Option<i32>,
                #[serde(default)]
                y: Option<i32>,
                #[serde(default)]
                z: Option<i32>,
                #[serde(default)]
                relative_z: bool,
                #[serde(default)]
                type_path: Option<String>,
                #[serde(default)]
                mob_id: Option<u32>,
                #[serde(default)]
                resume: bool,
            }
            let Ok(body) = read_limited_body(&mut req, 65536) else {
                auth_response(req, 413, json!({"ok":false,"error":"invalid request size"}));
                return;
            };
            let parsed: MapControlBody = match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(e) => {
                    auth_response(req, 400, json!({"ok":false,"error":e.to_string()}));
                    return;
                }
            };
            dispatch_mapping(
                req,
                mapping_tx,
                MappingCmd::MapControl {
                    action: parsed.action,
                    ckey: parsed.ckey,
                    x: parsed.x,
                    y: parsed.y,
                    z: parsed.z,
                    relative_z: parsed.relative_z,
                    type_path: parsed.type_path,
                    mob_id: parsed.mob_id,
                    resume: parsed.resume,
                },
                MAPPING_TIMEOUT,
            );
            return;
        }
        "/admin/vv/tile" => {
            if req.method() != &Method::Get {
                auth_response(req, 405, json!({"ok":false,"error":"GET required"}));
                return;
            }
            let Ok(x) = query_param(&query, "x").parse::<i32>() else {
                auth_response(req, 400, json!({"ok":false,"error":"valid x query param required"}));
                return;
            };
            let Ok(y) = query_param(&query, "y").parse::<i32>() else {
                auth_response(req, 400, json!({"ok":false,"error":"valid y query param required"}));
                return;
            };
            let raw_z = query_param(&query, "z");
            let z = if raw_z.is_empty() {
                1
            } else {
                match raw_z.parse::<i32>() {
                    Ok(v) => v,
                    Err(_) => {
                        auth_response(req, 400, json!({"ok":false,"error":"invalid z query param"}));
                        return;
                    }
                }
            };
            dispatch_mapping(req, mapping_tx, MappingCmd::VvTile { x, y, z }, MAPPING_TIMEOUT);
            return;
        }
        "/admin/vv/obj" => {
            if req.method() != &Method::Get {
                auth_response(req, 405, json!({"ok":false,"error":"GET required"}));
                return;
            }
            let Ok(id) = query_param(&query, "id").parse::<u32>() else {
                auth_response(req, 400, json!({"ok":false,"error":"valid id query param required"}));
                return;
            };
            dispatch_mapping(req, mapping_tx, MappingCmd::VvObj { id }, MAPPING_TIMEOUT);
            return;
        }
        "/admin/vv/set" => {
            if req.method() != &Method::Post {
                auth_response(req, 405, json!({"ok":false,"error":"POST required"}));
                return;
            }
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct SetBody {
                id: u32,
                #[serde(alias = "name", alias = "var")]
                key: String,
                value: String,
            }
            let Ok(body) = read_limited_body(&mut req, 262_144) else {
                auth_response(req, 413, json!({"ok":false,"error":"invalid request size"}));
                return;
            };
            let parsed: SetBody = match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(e) => {
                    auth_response(req, 400, json!({"ok":false,"error":e.to_string()}));
                    return;
                }
            };
            dispatch_mapping(
                req,
                mapping_tx,
                MappingCmd::VvSet {
                    id: parsed.id,
                    key: parsed.key,
                    value: parsed.value,
                },
                MAPPING_TIMEOUT,
            );
            return;
        }
        "/admin/vv/spawn" => {
            if req.method() != &Method::Post {
                auth_response(req, 405, json!({"ok":false,"error":"POST required"}));
                return;
            }
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct SpawnBody {
                path: String,
                x: i32,
                y: i32,
                #[serde(default = "default_one_i32")]
                z: i32,
                #[serde(default)]
                vars: SpawnVarsInput,
                #[serde(default)]
                skip_new: bool,
            }
            let Ok(body) = read_limited_body(&mut req, 262_144) else {
                auth_response(req, 413, json!({"ok":false,"error":"invalid request size"}));
                return;
            };
            let parsed: SpawnBody = match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(e) => {
                    auth_response(req, 400, json!({"ok":false,"error":e.to_string()}));
                    return;
                }
            };
            dispatch_mapping(
                req,
                mapping_tx,
                MappingCmd::VvSpawn {
                    path: parsed.path,
                    x: parsed.x,
                    y: parsed.y,
                    z: parsed.z,
                    vars: parsed.vars.into_pairs(),
                    skip_new: parsed.skip_new,
                },
                MAPPING_TIMEOUT,
            );
            return;
        }
        "/admin/vv/delete" => {
            if req.method() != &Method::Post {
                auth_response(req, 405, json!({"ok":false,"error":"POST required"}));
                return;
            }
            #[derive(serde::Deserialize, Default)]
            #[serde(deny_unknown_fields)]
            struct DeleteBody {
                id: Option<u32>,
            }
            let Ok(body) = read_limited_body(&mut req, 65536) else {
                auth_response(req, 413, json!({"ok":false,"error":"invalid request size"}));
                return;
            };
            let parsed: DeleteBody = if body.is_empty() {
                DeleteBody::default()
            } else {
                match serde_json::from_slice(&body) {
                    Ok(v) => v,
                    Err(e) => {
                        auth_response(req, 400, json!({"ok":false,"error":e.to_string()}));
                        return;
                    }
                }
            };
            let raw_id = query_param(&query, "id");
            let id = if !raw_id.is_empty() {
                match raw_id.parse::<u32>() {
                    Ok(v) => v,
                    Err(_) => {
                        auth_response(req, 400, json!({"ok":false,"error":"invalid id"}));
                        return;
                    }
                }
            } else if let Some(id) = parsed.id {
                id
            } else {
                auth_response(req, 400, json!({"ok":false,"error":"id required"}));
                return;
            };
            dispatch_mapping(req, mapping_tx, MappingCmd::VvDelete { id }, MAPPING_TIMEOUT);
            return;
        }
        "/admin/refscan" => {
            if req.method() != &Method::Get {
                auth_response(req, 405, json!({"ok":false,"error":"GET required"}));
                return;
            }
            let Ok(id) = query_param(&query, "id").parse::<u32>() else {
                auth_response(req, 400, json!({"ok":false,"error":"valid id query param required"}));
                return;
            };
            let max_depth = match parse_bounded_usize_param(
                &query,
                "max_depth",
                DEFAULT_REFSCAN_MAX_DEPTH,
                MAX_REFSCAN_MAX_DEPTH,
            ) {
                Ok(v) => v,
                Err(msg) => {
                    auth_response(req, 400, json!({"ok":false,"error":msg}));
                    return;
                }
            };
            let max_paths = match parse_bounded_usize_param(
                &query,
                "max_paths",
                DEFAULT_REFSCAN_MAX_PATHS,
                MAX_REFSCAN_MAX_PATHS,
            ) {
                Ok(v) => v,
                Err(msg) => {
                    auth_response(req, 400, json!({"ok":false,"error":msg}));
                    return;
                }
            };
            dispatch_mapping(
                req,
                mapping_tx,
                MappingCmd::RefScan {
                    id,
                    max_depth,
                    max_paths,
                },
                DIAGNOSTICS_TIMEOUT,
            );
            return;
        }
        "/admin/memprofile" => {
            if req.method() != &Method::Get {
                auth_response(req, 405, json!({"ok":false,"error":"GET required"}));
                return;
            }
            let top = match parse_bounded_usize_param(
                &query,
                "top",
                DEFAULT_MEMPROFILE_TOP,
                MAX_MEMPROFILE_TOP,
            ) {
                Ok(v) => v,
                Err(msg) => {
                    auth_response(req, 400, json!({"ok":false,"error":msg}));
                    return;
                }
            };
            let fmt = query_param(&query, "format");
            let text = match fmt.as_str() {
                "" | "json" => false,
                "text" => true,
                _ => {
                    auth_response(
                        req,
                        400,
                        json!({"ok":false,"error":"unsupported format; use json or text"}),
                    );
                    return;
                }
            };
            let cmd = MappingCmd::MemProfile { top, text };
            if text {
                dispatch_mapping_text(req, mapping_tx, cmd, DIAGNOSTICS_TIMEOUT);
            } else {
                dispatch_mapping(req, mapping_tx, cmd, DIAGNOSTICS_TIMEOUT);
            }
            return;
        }
        "/admin/memprofile/snapshot" => {
            if req.method() != &Method::Post {
                auth_response(req, 405, json!({"ok":false,"error":"POST required"}));
                return;
            }
            #[derive(serde::Deserialize, Default)]
            #[serde(deny_unknown_fields)]
            struct MemSnapBody {
                label: Option<String>,
            }
            let Ok(body) = read_limited_body(&mut req, 16 * 1024) else {
                auth_response(req, 413, json!({"ok":false,"error":"invalid request size"}));
                return;
            };
            let parsed: MemSnapBody = if body.is_empty() {
                MemSnapBody::default()
            } else {
                match serde_json::from_slice(&body) {
                    Ok(v) => v,
                    Err(e) => {
                        auth_response(req, 400, json!({"ok":false,"error":e.to_string()}));
                        return;
                    }
                }
            };
            let raw_label = query_param(&query, "label");
            let label = if !raw_label.is_empty() {
                Some(raw_label)
            } else {
                parsed.label
            };
            dispatch_mapping(
                req,
                mapping_tx,
                MappingCmd::MemProfileSnapshot { label },
                DIAGNOSTICS_TIMEOUT,
            );
            return;
        }
        "/admin/memprofile/diff" => {
            if req.method() != &Method::Get {
                auth_response(req, 405, json!({"ok":false,"error":"GET required"}));
                return;
            }
            let top = match parse_bounded_usize_param(
                &query,
                "top",
                DEFAULT_MEMPROFILE_TOP,
                MAX_MEMPROFILE_TOP,
            ) {
                Ok(v) => v,
                Err(msg) => {
                    auth_response(req, 400, json!({"ok":false,"error":msg}));
                    return;
                }
            };
            let raw_from = query_param(&query, "from");
            let raw_to = query_param(&query, "to");
            let from = (!raw_from.is_empty()).then_some(raw_from);
            let to = (!raw_to.is_empty()).then_some(raw_to);
            dispatch_mapping(
                req,
                mapping_tx,
                MappingCmd::MemProfileDiff { from, to, top },
                DIAGNOSTICS_TIMEOUT,
            );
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
            for req in listener.incoming_requests().take(10) {
                serve(req, None, None, LiveServerBranding::default());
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

        // 8. Admin status includes warm_standby and byond_hub and rejects POST with 405.
        let (st, _, body) = call("GET", "/admin/status", None, true);
        assert_eq!(st, 200, "{body}");
        let admin_st: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(admin_st["ok"], true);
        assert!(admin_st["warm_standby"].is_object());
        assert!(admin_st["byond_hub"].is_object());
        assert!(admin_st["byond_hub"].get("enabled").is_some());
        assert!(admin_st["byond_hub"].get("password_configured").is_some());
        assert!(admin_st["byond_hub"].get("password").is_none());
        let (st, _, _) = call("POST", "/admin/status", None, true);
        assert_eq!(st, 405);

        worker.join().unwrap();
    }

    #[test]
    fn admin_mapping_and_vv_routes_enforce_auth_methods_limits_and_forward_commands() {
        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let (tx, rx) = channel::<NetEvent>();
        let tx_clone = tx.clone();

        // Spawn a mock VM handler verifying each MappingCmd received over NetEvent.
        let vm_mock = thread::spawn(move || {
            for ev in rx {
                let NetEvent::Mapping { cmd, reply } = ev else {
                    continue;
                };
                let resp = match cmd {
                    MappingCmd::Status => (200, json!({"ok": true, "cmd": "status"})),
                    MappingCmd::Pause => (200, json!({"ok": true, "cmd": "pause"})),
                    MappingCmd::Resume => (200, json!({"ok": true, "cmd": "resume"})),
                    MappingCmd::Step { ticks } => (200, json!({"ok": true, "cmd": "step", "ticks": ticks})),
                    MappingCmd::SnapshotSave { name } => (200, json!({"ok": true, "cmd": "snap_save", "name": name})),
                    MappingCmd::SnapshotRestore { name } => (200, json!({"ok": true, "cmd": "snap_restore", "name": name})),
                    MappingCmd::PatchTiles { edits } => (200, json!({"ok": true, "cmd": "patch", "count": edits.len()})),
                    MappingCmd::CaptureTiles {
                        x,
                        y,
                        z,
                        width,
                        height,
                        strip_runtime_noise,
                    } => (
                        200,
                        json!({"ok": true, "cmd": "capture", "rect": [x, y, z, width, height], "strip_runtime_noise": strip_runtime_noise}),
                    ),
                    MappingCmd::MapAreas { z } => {
                        (200, json!({"ok": true, "cmd": "map_areas", "z": z, "areas": []}))
                    }
                    MappingCmd::VvTile { x, y, z } => (200, json!({"ok": true, "cmd": "vv_tile", "xyz": [x, y, z]})),
                    MappingCmd::VvObj { id } => (200, json!({"ok": true, "cmd": "vv_obj", "id": id})),
                    MappingCmd::VvSet { id, key, value } => {
                        (200, json!({"ok": true, "cmd": "vv_set", "id": id, "key": key, "value": value}))
                    }
                    MappingCmd::VvSpawn { path, x, y, z, vars, skip_new } => {
                        (200, json!({"ok": true, "cmd": "vv_spawn", "path": path, "xyz": [x, y, z], "vars": vars.len(), "skip_new": skip_new}))
                    }
                    MappingCmd::VvDelete { id } => (200, json!({"ok": true, "cmd": "vv_delete", "id": id})),
                    MappingCmd::MapClients => (200, json!({"ok": true, "cmd": "map_clients", "clients": []})),
                    MappingCmd::MapControl {
                        action,
                        ckey,
                        x,
                        y,
                        z,
                        relative_z,
                        type_path,
                        mob_id,
                        resume,
                    } => (
                        200,
                        json!({
                            "ok": true,
                            "cmd": "map_control",
                            "action": action,
                            "ckey": ckey,
                            "xyz": [x, y, z],
                            "relative_z": relative_z,
                            "type_path": type_path,
                            "mob_id": mob_id,
                            "resume": resume,
                        }),
                    ),
                    MappingCmd::RefScan {
                        id,
                        max_depth,
                        max_paths,
                    } => (
                        200,
                        json!({
                            "ok": true,
                            "cmd": "refscan",
                            "id": id,
                            "max_depth": max_depth,
                            "max_paths": max_paths,
                        }),
                    ),
                    MappingCmd::MemProfile { top, text } => (
                        200,
                        if text {
                            json!({"ok": true, "format": "text", "text": format!("profile top={top}")})
                        } else {
                            json!({"ok": true, "cmd": "memprofile", "top": top})
                        },
                    ),
                    MappingCmd::MemProfileSnapshot { label } => (
                        200,
                        json!({"ok": true, "cmd": "memprofile_snapshot", "label": label}),
                    ),
                    MappingCmd::MemProfileDiff { from, to, top } => (
                        200,
                        json!({
                            "ok": true,
                            "cmd": "memprofile_diff",
                            "from": from,
                            "to": to,
                            "top": top,
                        }),
                    ),
                };
                let _ = reply.send(resp);
            }
        });

        // Serve 24 requests: first 23 with mapping_tx=Some, last 1 with mapping_tx=None (503).
        let worker = thread::spawn(move || {
            for (idx, req) in listener.incoming_requests().take(24).enumerate() {
                let m = if idx < 23 { Some(tx_clone.clone()) } else { None };
                serve(req, None, m, LiveServerBranding::default());
            }
        });

        let bearer = crate::settings::env_var("DMRUN_ADMIN_TOKEN")
            .ok()
            .filter(|s| !s.is_empty())
            .map(|t| format!("Bearer {t}"));
        let call_json = |method: &str, path: &str, body: Option<&str>, extra: Option<(&str, &str)>, use_auth: bool| {
            let mut req = ureq::request(method, &format!("http://{addr}{path}"));
            if use_auth {
                if let Some(auth) = bearer.as_deref() {
                    req = req.set("Authorization", auth);
                }
            }
            if let Some((k, v)) = extra {
                req = req.set(k, v);
            }
            let res = if let Some(b) = body {
                req.set("Content-Type", "application/json").send_string(b)
            } else {
                req.call()
            };
            let resp = match res {
                Ok(r) | Err(ureq::Error::Status(_, r)) => r,
                Err(e) => panic!("{e}"),
            };
            let status = resp.status();
            let text = resp.into_string().unwrap();
            let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
            (status, parsed)
        };

        // 1. Auth guard blocks cross-origin mapping requests with 403.
        let (st, _) = call_json("GET", "/admin/map/status", None, Some(("Origin", "https://evil.example")), false);
        assert_eq!(st, 403);

        // 2. Method guard rejects GET on POST route with 405.
        let (st, _) = call_json("GET", "/admin/map/pause", None, None, true);
        assert_eq!(st, 405);

        // 3..15. Exercise all 13 mapping & VV endpoints.
        let (st, v) = call_json("GET", "/admin/map/status", None, None, true);
        assert_eq!((st, v["cmd"].as_str()), (200, Some("status")));

        let (st, v) = call_json("POST", "/admin/map/pause", None, None, true);
        assert_eq!((st, v["cmd"].as_str()), (200, Some("pause")));

        let (st, v) = call_json("POST", "/admin/map/resume", None, None, true);
        assert_eq!((st, v["cmd"].as_str()), (200, Some("resume")));

        let (st, v) = call_json("POST", "/admin/map/step", Some(r#"{"ticks":5}"#), None, true);
        assert_eq!((st, v["ticks"].as_u64()), (200, Some(5)));

        let (st, v) = call_json("POST", "/admin/map/snapshot/save", Some(r#"{"name":"cp_1"}"#), None, true);
        assert_eq!((st, v["name"].as_str()), (200, Some("cp_1")));

        let (st, v) = call_json("POST", "/admin/map/snapshot/restore", Some(r#"{"name":"cp_1"}"#), None, true);
        assert_eq!((st, v["name"].as_str()), (200, Some("cp_1")));

        let (st, v) = call_json(
            "POST",
            "/admin/map/patch",
            Some(r#"{"edits":[{"x":1,"y":2,"z":1,"stack":[{"kind":"turf","path":"/turf/floor","vars":[]}]}]}"#),
            None,
            true,
        );
        assert_eq!((st, v["count"].as_u64()), (200, Some(1)));

        let (st, v) = call_json(
            "POST",
            "/admin/map/capture",
            Some(r#"{"x":1,"y":2,"z":1,"width":4,"height":3,"strip_runtime_noise":true}"#),
            None,
            true,
        );
        assert_eq!(
            (st, v["rect"].clone(), v["strip_runtime_noise"].as_bool()),
            (200, json!([1, 2, 1, 4, 3]), Some(true))
        );

        let (st, v) = call_json("GET", "/admin/map/areas?z=3", None, None, true);
        assert_eq!((st, v["cmd"].as_str(), v["z"].as_i64()), (200, Some("map_areas"), Some(3)));

        let (st, _) = call_json("POST", "/admin/map/areas?z=3", None, None, true);
        assert_eq!(st, 405);

        let (st, v) = call_json("GET", "/admin/vv/tile?x=3&y=4&z=2", None, None, true);
        assert_eq!((st, v["xyz"].clone()), (200, json!([3, 4, 2])));

        let (st, v) = call_json("GET", "/admin/vv/obj?id=77", None, None, true);
        assert_eq!((st, v["id"].as_u64()), (200, Some(77)));

        let (st, v) = call_json(
            "POST",
            "/admin/vv/set",
            Some(r#"{"id":77,"var":"name","value":"\"Box\""}"#),
            None,
            true,
        );
        assert_eq!((st, v["key"].as_str()), (200, Some("name")));

        let (st, v) = call_json(
            "POST",
            "/admin/vv/spawn",
            Some(r#"{"path":"/obj/crate","x":2,"y":3,"z":1,"vars":[{"key":"dir","value":"4"}],"skip_new":true}"#),
            None,
            true,
        );
        assert_eq!((st, v["vars"].as_u64(), v["skip_new"].as_bool()), (200, Some(1), Some(true)));

        let (st, v) = call_json("POST", "/admin/vv/delete", Some(r#"{"id":77}"#), None, true);
        assert_eq!((st, v["id"].as_u64()), (200, Some(77)));

        // 16..19. MapClients (GET + 405 on POST) and MapControl (POST + 405 on GET).
        let (st, v) = call_json("GET", "/admin/map/clients", None, None, true);
        assert_eq!((st, v["cmd"].as_str()), (200, Some("map_clients")));

        let (st, _) = call_json("POST", "/admin/map/clients", None, None, true);
        assert_eq!(st, 405);

        let (st, v) = call_json(
            "POST",
            "/admin/map/control",
            Some(r#"{"action":"human","ckey":"mapper","x":10,"y":12,"z":1,"type_path":"/mob/living/carbon/human","resume":true}"#),
            None,
            true,
        );
        assert_eq!((st, v["cmd"].as_str(), v["action"].as_str(), v["resume"].as_bool()), (200, Some("map_control"), Some("human"), Some(true)));
        assert_eq!(v["xyz"], json!([10, 12, 1]));
        assert_eq!(v["relative_z"], json!(false));

        let (st, v) = call_json(
            "POST",
            "/admin/map/control",
            Some(r#"{"action":"teleport","x":20,"y":25,"z":1,"relative_z":true}"#),
            None,
            true,
        );
        assert_eq!((st, v["cmd"].as_str(), v["action"].as_str(), v["relative_z"].as_bool()), (200, Some("map_control"), Some("teleport"), Some(true)));
        assert_eq!(v["xyz"], json!([20, 25, 1]));

        let (st, _) = call_json("GET", "/admin/map/control", None, None, true);
        assert_eq!(st, 405);

        // 20. Missing query params -> 400.
        let (st, _) = call_json("GET", "/admin/vv/tile?x=1", None, None, true);
        assert_eq!(st, 400);

        // 21. Unavailable mapping bridge (`mapping_tx = None`) -> 503.
        let (st, _) = call_json("GET", "/admin/map/status", None, None, true);
        assert_eq!(st, 503);

        worker.join().unwrap();
        drop(tx);
        vm_mock.join().unwrap();
    }

    #[test]
    fn admin_diagnostics_routes_refscan_and_memprofile_work_end_to_end() {
        const DIAG_HTTP_DM: &str = r##"
/datum/probe
    var/list/items

/datum/probe/New()
    ..()
    items = list(1, 2, 3)

var/global/datum/probe/root_probe
var/global/list/extra_probes = list()

/world/New()
    ..()
    root_probe = new /datum/probe()
"##;

        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("admin_diag.dme");
        std::fs::write(&dme, DIAG_HTTP_DM).unwrap();

        let (tx, rx) = channel::<NetEvent>();
        let (ready_tx, ready_rx) = channel::<u32>();
        let tx_clone = tx.clone();
        let dme_clone = dme.clone();
        let dir_path = dir.path().to_path_buf();
        let vm_worker = thread::spawn(move || {
            let (ctx, tree, _) = crate::load(&dme_clone, false, None).unwrap();
            let mut vm = crate::interp::Vm::new(ctx, tree, dir_path.clone(), Default::default());
            vm.headless = true;
            vm.boot(&[]).unwrap();
            let probe_sym = vm.sym_opt("root_probe").unwrap();
            let probe_id = vm
                .globals
                .get(&probe_sym)
                .and_then(crate::value::Value::as_ref)
                .unwrap()
                .0;
            let _ = ready_tx.send(probe_id);

            let mut mapping = crate::world::mapping_mode::MappingState::default();
            let mut conns = crate::fast::HashMap::default();
            for ev in rx {
                let NetEvent::Mapping { cmd, reply } = ev else {
                    continue;
                };
                let mctx = crate::world::mapping_mode::MappingContext {
                    dme_path: &dme_clone,
                    dme_dir: &dir_path,
                    maps: &[],
                    defines: &[],
                    world_fingerprint: [0u8; 32],
                };
                let resp = crate::world::mapping_mode::handle_mapping_cmd(
                    &mut vm,
                    &mut mapping,
                    &mut conns,
                    &mctx,
                    cmd,
                );
                let _ = reply.send(resp);
            }
        });
        let probe_id = ready_rx.recv().unwrap();

        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let http_worker = thread::spawn(move || {
            for req in listener.incoming_requests().take(14) {
                serve(req, None, Some(tx_clone.clone()), LiveServerBranding::default());
            }
        });

        let bearer = crate::settings::env_var("DMRUN_ADMIN_TOKEN")
            .ok()
            .filter(|s| !s.is_empty())
            .map(|t| format!("Bearer {t}"));
        let call = |method: &str, path: &str, body: Option<&str>| {
            let mut req = ureq::request(method, &format!("http://{addr}{path}"));
            if let Some(auth) = bearer.as_deref() {
                req = req.set("Authorization", auth);
            }
            let res = if let Some(b) = body {
                req.set("Content-Type", "application/json").send_string(b)
            } else {
                req.call()
            };
            let resp = match res {
                Ok(r) | Err(ureq::Error::Status(_, r)) => r,
                Err(e) => panic!("{e}"),
            };
            let status = resp.status();
            let ctype = resp.header("Content-Type").unwrap_or("").to_owned();
            let text = resp.into_string().unwrap();
            (status, ctype, text)
        };

        // 1. Method guards & bad params.
        let (st, _, _) = call("POST", "/admin/refscan?id=1", None);
        assert_eq!(st, 405);
        let (st, _, _) = call("GET", "/admin/refscan", None);
        assert_eq!(st, 400);
        let (st, _, _) = call("GET", "/admin/memprofile?format=xml", None);
        assert_eq!(st, 400);
        let (st, _, _) = call("GET", "/admin/memprofile/snapshot", None);
        assert_eq!(st, 405);

        // 2. Diff with no snapshots stored yet -> 404.
        let (st, _, _) = call("GET", "/admin/memprofile/diff", None);
        assert_eq!(st, 404);

        // 3. GET /admin/refscan finds GLOB.root_probe -> /datum/probe#<id>.
        let (st, ctype, body) = call(
            "GET",
            &format!("/admin/refscan?id={probe_id}&max_depth=6&max_paths=64"),
            None,
        );
        assert_eq!(st, 200, "{body}");
        assert!(ctype.contains("application/json"));
        let rs: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(rs["ok"], true);
        assert_eq!(rs["alive"], true);
        assert_eq!(rs["type_path"], "/datum/probe");
        assert!(rs["paths"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["path"]
                .as_str()
                .unwrap()
                .starts_with("GLOB.root_probe -> /datum/probe#")));

        // 4. GET /admin/memprofile JSON.
        let (st, ctype, body) = call("GET", "/admin/memprofile?top=20", None);
        assert_eq!(st, 200, "{body}");
        assert!(ctype.contains("application/json"));
        let mp: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(mp["ok"], true);
        assert!(mp["lists_by_owner"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["owner_key"] == "/datum/probe::items"));

        // 5. GET /admin/memprofile?top=10&format=text returns text/plain.
        let (st, ctype, body) = call("GET", "/admin/memprofile?top=10&format=text", None);
        assert_eq!(st, 200, "{body}");
        assert!(ctype.contains("text/plain"), "ctype={ctype}");
        assert!(body.contains("/datum/probe::items"), "body={body}");

        // 6. POST /admin/memprofile/snapshot with ?label=start.
        let (st, _, body) = call("POST", "/admin/memprofile/snapshot?label=start", None);
        assert_eq!(st, 200, "{body}");
        let snap1: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(snap1["ok"], true);
        assert_eq!(snap1["snapshot_id"], 1);
        assert_eq!(snap1["label"], "start");

        // 7. POST /admin/memprofile/snapshot with JSON body label.
        let (st, _, body) = call(
            "POST",
            "/admin/memprofile/snapshot",
            Some(r#"{"label":"second"}"#),
        );
        assert_eq!(st, 200, "{body}");
        let snap2: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(snap2["snapshot_id"], 2);
        assert_eq!(snap2["label"], "second");

        // 8. GET /admin/memprofile/diff?from=1&to=2&top=20 and by label.
        let (st, _, body) = call("GET", "/admin/memprofile/diff?from=1&to=2&top=20", None);
        assert_eq!(st, 200, "{body}");
        let diff12: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(diff12["ok"], true);
        assert_eq!(diff12["from_snapshot_id"], 1);
        assert_eq!(diff12["to_snapshot_id"], 2);
        assert_eq!(diff12["delta_total_instances"], 0);

        let (st, _, body) = call("GET", "/admin/memprofile/diff?from=start&to=second", None);
        assert_eq!(st, 200, "{body}");
        let diff_lbl: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(diff_lbl["from_label"], "start");
        assert_eq!(diff_lbl["to_label"], "second");

        // 9. GET /admin/memprofile/diff (default: latest stored vs live state).
        let (st, _, body) = call("GET", "/admin/memprofile/diff?top=20", None);
        assert_eq!(st, 200, "{body}");
        let diff_live: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(diff_live["ok"], true);
        assert_eq!(diff_live["from_snapshot_id"], 2);
        assert!(diff_live["to_snapshot_id"].is_null());

        // 10. Clamping max_depth/max_paths on /admin/refscan respects caps (16 / 512).
        let (st, _, body) = call(
            "GET",
            &format!("/admin/refscan?id={probe_id}&max_depth=99&max_paths=9999"),
            None,
        );
        assert_eq!(st, 200, "{body}");
        let rs_cap: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(rs_cap["max_depth"], 16);
        assert_eq!(rs_cap["max_paths"], 512);

        http_worker.join().unwrap();
        drop(tx);
        vm_worker.join().unwrap();
    }
}
