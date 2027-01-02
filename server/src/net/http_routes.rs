//! HTTP routing and client bundle responses.
use super::*;

#[allow(clippy::too_many_arguments)]
pub fn spawn_http(
    bind: std::net::SocketAddr,
    client_dir: PathBuf,
    rsc_root: PathBuf,
    cache: CacheFiles,
    skin: String,
    status: ServerStatus,
    events: Sender<NetEvent>,
    next_conn: Arc<AtomicU64>,
    topic_enabled: bool,
    cdn: Option<AssetCdn>,
    admin: Option<Arc<crate::hot_reload::Admin>>,
) -> anyhow::Result<()> {
    spawn_http_with_branding(
        bind,
        client_dir,
        rsc_root,
        cache,
        skin,
        status,
        events,
        next_conn,
        topic_enabled,
        cdn,
        admin,
        Arc::new(std::sync::RwLock::new(ServerBranding::from_env())),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_http_with_branding(
    bind: std::net::SocketAddr,
    client_dir: PathBuf,
    rsc_root: PathBuf,
    cache: CacheFiles,
    skin: String,
    status: ServerStatus,
    events: Sender<NetEvent>,
    next_conn: Arc<AtomicU64>,
    topic_enabled: bool,
    cdn: Option<AssetCdn>,
    admin: Option<Arc<crate::hot_reload::Admin>>,
    branding: LiveServerBranding,
) -> anyhow::Result<()> {
    let server = tiny_http::Server::from_listener(http_listener(bind)?, None).map_err(|e| anyhow::anyhow!("{e}"))?;
    #[cfg(feature = "view-quic")]
    if matches!(&cache, CacheFiles::World(..)) {
        if let Err(error) = view_rescue_quic::start() {
            eprintln!("[net] WebTransport unavailable: {error}");
        }
    }
    // Keep password derivation and slow mail transports off the asset-serving thread.
    let (auth_tx,auth_rx) = std::sync::mpsc::sync_channel(256);
    let auth_rx = Arc::new(std::sync::Mutex::new(auth_rx));
    if crate::auth::http_service().is_some() {
        for _ in 0..12 {
            let rx = auth_rx.clone();
            thread::spawn(move || loop {
                let request = rx.lock().unwrap().recv();
                match request {
                    Ok((req, _handshake)) => auth_request(req, crate::auth::http_service()),
                    Err(_) => break,
                }
            });
        }
    }
    let trace_cache = crate::settings::env_var_os("DMRUN_TRACE_HTTP_CACHE").is_some();
    let frames = icon_frame::worker(trace_cache);
    let assets = http_asset::Workers::new();
    let rsc_root = Arc::new(rsc_root);
    let admin_workers = std::sync::OnceLock::new();
    let movement_workers = std::sync::OnceLock::new();
    let movement = (matches!(cache, CacheFiles::World(..)) && movement_trace::Store::is_enabled())
        .then(|| Arc::new(movement_trace::Store::new(&rsc_root)));
    let active_http_topics = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let client = Arc::new(ClientAssets { client_dir, skin, status, cdn, admin: admin.clone(),
        tile_dir: std::env::var_os("DMRUN_TILE_ATLAS_DIR").filter(|v| !v.is_empty()).map(PathBuf::from),
        branding: branding.clone() });
    thread::spawn(move || {
        let mut pending: Vec<PendingCacheRequest> = Vec::new();
        let mut next_poll = Instant::now();
        loop {
            let now = Instant::now();
            if !pending.is_empty() && now >= next_poll {
                let mut i = 0;
                while i < pending.len() {
                    let result = cache.open(&rsc_root, &pending[i].path);
                    if matches!(result, Ok(CacheLookup::Unpublished)) && now < pending[i].deadline {
                        i += 1;
                        continue;
                    }
                    let item = pending.swap_remove(i);
                    respond_cache(item.request, &item.path, result, &frames, &assets, trace_cache);
                }
                next_poll = now + CACHE_POLL;
            }
            let req = if pending.is_empty() {
                match server.recv() {
                    Ok(req) => req,
                    Err(_) => break,
                }
            } else {
                match server.recv_timeout(next_poll.saturating_duration_since(Instant::now())) {
                    Ok(Some(req)) => req,
                    Ok(None) => continue,
                    Err(_) => break,
                }
            };
            crate::metrics::global().inc_http_requests();
            let req_path = req.url().split('?').next().unwrap_or("");
            if matches!(req_path, "/healthz" | "/readyz") {
                serve_probe(req, probe(), crate::shutdown::requested());
                continue;
            }
            if req_path=="/api/replays" || req_path.starts_with("/api/replays/"){assets.submit(req,replays::serve);continue;}
            if req_path == "/metrics" {
                assets.submit(req, |req| crate::metrics::serve_http(req, admission::behind_proxy()));
                continue;
            }
            if req_path == movement_trace::PATH {
                if let Some(store) = movement.as_ref() {
                    let workers = movement_workers.get_or_init(http_asset::Workers::new);
                    let store = store.clone();
                    if let Some(req) = workers.try_submit(req, move |req| store.serve(req)) {
                        movement_trace::respond(req, 503);
                    }
                } else {
                    movement_trace::respond(req, 404);
                }
                continue;
            }
            if req.url().starts_with("/admin/") {
                let workers = admin_workers.get_or_init(http_asset::Workers::new);
                let admin = admin.clone();
                let mapping_tx = matches!(&cache, CacheFiles::World(..)).then(|| events.clone());
                let branding = branding.clone();
                workers.submit(req, move |req| admin::serve(req, admin, mapping_tx, branding));
                continue;
            }
            if req.url().starts_with("/auth/") {
                let http_auth = crate::auth::http_service();
                if http_auth.is_none() || req_path == "/auth/config" {
                    auth_request(req, http_auth);
                } else if let Some(handshake) = admission::handshake() {
                    if let Err(error) = auth_tx.try_send((req, handshake)) {
                        use std::sync::mpsc::TrySendError::{Disconnected, Full};
                        let (Disconnected((req, _)) | Full((req, _))) = error;
                        auth_response(req,503,serde_json::json!({"error":"busy"}));
                    }
                } else {
                    auth_response(req,503,serde_json::json!({"error":"busy"}));
                }
                continue;
            }
            if req_path == "/api/prompt-upload" {
                let root = rsc_root.clone();
                assets.submit(req, move |req| serve_prompt_upload(req, &root));
                continue;
            }
            if req.body_length().is_some_and(|len| len > 0)
                || req.headers().iter().any(|h| h.field.equiv("Transfer-Encoding"))
            {
                let _ = req.respond(tiny_http::Response::empty(400));
                continue;
            }
            if req.headers().iter().any(|h| h.field.equiv("Upgrade") && h.value.as_str().eq_ignore_ascii_case("websocket")) {
                let events = events.clone();
                let conn = next_conn.fetch_add(1, Ordering::Relaxed);
                if let Some(handshake) = admission::handshake() {
                    if thread::Builder::new()
                        .name("dmrun-ws-upgrade".into())
                        .spawn(move || upgrade_ws(req, events, conn, handshake))
                        .is_err()
                    {
                        eprintln!("[http] failed to spawn websocket upgrade thread");
                    }
                } else {
                    let _ = req.respond(tiny_http::Response::empty(503));
                }
                continue;
            }
            if topic_enabled && req.url().split('?').next() == Some("/byond-topic") {
                if let Some(slot) = try_acquire_topic_slot(&active_http_topics) {
                    let events = events.clone();
                    let _ = thread::Builder::new()
                        .name("dmrun-http-topic".into())
                        .spawn(move || {
                            let _slot = slot;
                            respond_http_topic(req, events);
                        });
                } else {
                    let _ = req.respond(tiny_http::Response::empty(503));
                }
                continue;
            }
            let url = req.url().split('?').next().unwrap_or("/").to_string();
            if url == "/dmrun-storage-iframe" {
                match req.method() {
                    tiny_http::Method::Options => {
                        let response = empty_cors(204)
                            .with_header(http_asset::header("Allow", "GET, HEAD, OPTIONS"))
                            .with_header(http_asset::header("Access-Control-Allow-Methods", "GET, HEAD, OPTIONS"))
                            .with_header(http_asset::header("Cache-Control", "no-cache"));
                        let _ = req.respond(response);
                    }
                    tiny_http::Method::Head => {
                        let bytes = dmrun_protocol::byond_ui::TGUI_STORAGE_IFRAME_HTML.as_bytes();
                        let response = tiny_http::Response::empty(200)
                            .with_header(http_asset::header("Content-Type", "text/html; charset=utf-8"))
                            .with_header(http_asset::header("Content-Length", &bytes.len().to_string()))
                            .with_header(http_asset::header("Cache-Control", "no-cache"))
                            .with_header(http_asset::header("Access-Control-Allow-Origin", "*"));
                        let _ = req.respond(response);
                    }
                    tiny_http::Method::Get => {
                        let response = tiny_http::Response::from_string(
                            dmrun_protocol::byond_ui::TGUI_STORAGE_IFRAME_HTML,
                        )
                        .with_status_code(200)
                        .with_header(http_asset::header("Content-Type", "text/html; charset=utf-8"))
                        .with_header(http_asset::header("Cache-Control", "no-cache"))
                        .with_header(http_asset::header("Access-Control-Allow-Origin", "*"));
                        let _ = req.respond(response);
                    }
                    _ => {
                        let _ = req.respond(tiny_http::Response::empty(405));
                    }
                }
                continue;
            }
            if let Some(rest) = url.strip_prefix("/cache/") {
                let result = cache.open(&rsc_root, rest);
                if matches!(result, Ok(CacheLookup::Unpublished)) && waits_for_browser_resource(&req)
                    && pending.len() < MAX_PENDING_CACHE_REQUESTS {
                    pending.push(PendingCacheRequest {
                        request: req, path: rest.to_owned(), deadline: Instant::now() + CACHE_WAIT,
                    });
                } else {
                    respond_cache(req, rest, result, &frames, &assets, trace_cache);
                }
                continue;
            }
            if url == "/favicon.ico" {
                let _ = req.respond(tiny_http::Response::empty(204));
                continue;
            }
            let client = client.clone();
            let root = rsc_root.clone();
            assets.submit(req, move |req| client.respond(req, &url, &root));
        }
    });
    Ok(())
}

fn prompt_upload_json(
    req: tiny_http::Request,
    status: u16,
    body: serde_json::Value,
    allow_header: Option<&str>,
) {
    let mut response = tiny_http::Response::from_string(body.to_string())
        .with_status_code(status)
        .with_header(http_asset::header("Content-Type", "application/json"))
        .with_header(http_asset::header("Cache-Control", "no-store"))
        .with_header(http_asset::header("X-Content-Type-Options", "nosniff"))
        .with_header(http_asset::header("Access-Control-Allow-Origin", "*"));
    if let Some(allow) = allow_header {
        response = response.with_header(http_asset::header("Allow", allow));
    }
    let _ = req.respond(response);
}

fn serve_prompt_upload(mut req: tiny_http::Request, rsc_root: &Path) {
    match req.method() {
        tiny_http::Method::Options => {
            let response = empty_cors(204)
                .with_header(http_asset::header("Allow", "POST, OPTIONS"))
                .with_header(http_asset::header("Access-Control-Allow-Methods", "POST, OPTIONS"))
                .with_header(http_asset::header(
                    "Access-Control-Allow-Headers",
                    "Content-Type, X-DMRun-Token",
                ))
                .with_header(http_asset::header("Cache-Control", "no-store"));
            let _ = req.respond(response);
        }
        tiny_http::Method::Post => {
            let query = req.url().split_once('?').map(|(_, q)| q).unwrap_or("");
            let Ok(prompt_id) = query_param(query, "id").parse::<u64>() else {
                prompt_upload_json(
                    req,
                    400,
                    serde_json::json!({"ok": false, "error": "invalid prompt id"}),
                    None,
                );
                return;
            };
            let token = query_param(query, "token");
            let raw_name = query_param(query, "name");

            let max_bytes = match crate::prompt_upload::preflight_upload(prompt_id, &token) {
                Ok(limit) => limit,
                Err(crate::prompt_upload::UploadError::Unauthorized) => {
                    prompt_upload_json(
                        req,
                        403,
                        serde_json::json!({"ok": false, "error": "invalid or expired upload token"}),
                        None,
                    );
                    return;
                }
                Err(crate::prompt_upload::UploadError::Conflict) => {
                    prompt_upload_json(
                        req,
                        409,
                        serde_json::json!({"ok": false, "error": "upload already completed"}),
                        None,
                    );
                    return;
                }
                Err(_) => {
                    prompt_upload_json(
                        req,
                        400,
                        serde_json::json!({"ok": false, "error": "invalid upload request"}),
                        None,
                    );
                    return;
                }
            };

            if let Some(len) = req.body_length() {
                if len == 0 {
                    prompt_upload_json(
                        req,
                        400,
                        serde_json::json!({"ok": false, "error": "empty upload"}),
                        None,
                    );
                    return;
                }
                if len > max_bytes {
                    prompt_upload_json(
                        req,
                        413,
                        serde_json::json!({
                            "ok": false,
                            "error": "file exceeds maximum allowed size",
                            "max_bytes": max_bytes,
                        }),
                        None,
                    );
                    return;
                }
            }

            let initial_cap = req
                .body_length()
                .map(|n| n.min(max_bytes))
                .unwrap_or(0)
                .min(1024 * 1024);
            let mut body = Vec::with_capacity(initial_cap);
            if let Err(err) = req
                .as_reader()
                .take(max_bytes as u64 + 1)
                .read_to_end(&mut body)
            {
                prompt_upload_json(
                    req,
                    400,
                    serde_json::json!({"ok": false, "error": format!("failed to read upload body: {err}")}),
                    None,
                );
                return;
            }
            if body.is_empty() {
                prompt_upload_json(
                    req,
                    400,
                    serde_json::json!({"ok": false, "error": "empty upload"}),
                    None,
                );
                return;
            }
            if body.len() > max_bytes {
                prompt_upload_json(
                    req,
                    413,
                    serde_json::json!({
                        "ok": false,
                        "error": "file exceeds maximum allowed size",
                        "max_bytes": max_bytes,
                    }),
                    None,
                );
                return;
            }

            match crate::prompt_upload::store_upload(rsc_root, prompt_id, &token, &raw_name, &body) {
                Ok(meta) => prompt_upload_json(
                    req,
                    200,
                    serde_json::json!({"ok": true, "name": meta.name, "size": meta.size}),
                    None,
                ),
                Err(crate::prompt_upload::UploadError::Unauthorized) => prompt_upload_json(
                    req,
                    403,
                    serde_json::json!({"ok": false, "error": "invalid or expired upload token"}),
                    None,
                ),
                Err(crate::prompt_upload::UploadError::Conflict) => prompt_upload_json(
                    req,
                    409,
                    serde_json::json!({"ok": false, "error": "upload already completed"}),
                    None,
                ),
                Err(crate::prompt_upload::UploadError::Empty) => prompt_upload_json(
                    req,
                    400,
                    serde_json::json!({"ok": false, "error": "empty upload"}),
                    None,
                ),
                Err(crate::prompt_upload::UploadError::TooLarge(limit)) => prompt_upload_json(
                    req,
                    413,
                    serde_json::json!({
                        "ok": false,
                        "error": "file exceeds maximum allowed size",
                        "max_bytes": limit,
                    }),
                    None,
                ),
                Err(crate::prompt_upload::UploadError::Io(err)) => prompt_upload_json(
                    req,
                    500,
                    serde_json::json!({"ok": false, "error": format!("failed to save upload: {err}")}),
                    None,
                ),
            }
        }
        _ => {
            prompt_upload_json(
                req,
                405,
                serde_json::json!({"ok": false, "error": "method not allowed"}),
                Some("POST, OPTIONS"),
            );
        }
    }
}

fn cdn_game_resource(rel: &str) -> bool {
    if rel.contains(['\\', ':'])
        || !rel.split('/').all(|part| !matches!(part, "" | "." | "..") && !part.chars().any(char::is_control))
    {
        return false;
    }
    let mut parts = rel.split('/');
    let top = parts.next().unwrap_or("");
    let second = parts.next();
    if top.eq_ignore_ascii_case("config") {
        return second.is_some_and(|dir| {
            dir.eq_ignore_ascii_case("title_music") || dir.eq_ignore_ascii_case("jukebox_music")
        }) && parts.next().is_some();
    }
    !matches!(top.to_ascii_lowercase().as_str(), "data" | "tmp")
}

struct ClientAssets {
    tile_dir: Option<PathBuf>,
    client_dir: PathBuf,
    skin: String,
    status: ServerStatus,
    cdn: Option<AssetCdn>,
    admin: Option<Arc<crate::hot_reload::Admin>>,
    branding: LiveServerBranding,
}

impl ClientAssets {
    fn respond(&self, req: tiny_http::Request, url: &str, rsc_root: &Path) {
        let Self { client_dir, skin, status, cdn, admin, tile_dir, branding } = self;
        let tile_dir = tile_dir.as_deref().filter(|_| tile_atlas::requested(&req));
        if matches!(url, "/meta-batch" | "/rsc-batch") {
            respond_batch(req, rsc_root, url == "/meta-batch", tile_dir);
            return;
        }
        if url == "/rsc-manifest" {
            respond_rsc_manifest(req, rsc_root);
            return;
        }
        if let Some(rest) = url.strip_prefix("/rsc/") {
            let rel = path_decode(rest);
            let resource = game_resource(rsc_root, &rel);
            if let Some(cdn) = cdn.as_ref().filter(|_| !req.url().contains("?v=") && resource.is_some() && cdn_game_resource(&rel)) {
                cdn.redirect(req, &format!("rsc/{rel}"));
                return;
            }
            let mut opened = resource.and_then(|path| open_regular(&path).ok().flatten());
            if let Some((file, len)) = opened.as_mut() {
                if *len <= tile_atlas::MAX_SOURCE as u64 && is_atlas(Path::new(&rel)) {
                    if let Some(directory) = tile_dir {
                        use std::io::Seek;
                        let mut source = Vec::with_capacity(*len as usize);
                        if (&mut *file).take(*len).read_to_end(&mut source).is_ok() {
                            if let Some(wire) = tile_atlas::single(directory, &source) {
                                http_asset::respond_gzip(req, wire, tile_atlas::MIME);
                                return;
                            }
                        }
                        if file.rewind().is_err() { let _ = req.respond(empty_cors(500)); return; }
                    }
                }
                if is_atlas(Path::new(&rel)) && media_opt::accepts_webp(&req) {
                    let is_dmi = Path::new(&rel)
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("dmi"));
                    if let Some(webp) = media_opt::optimize_atlas_file(rsc_root, file, *len, is_dmi) {
                        let base_version = http_asset::file_version(file, 0, *len)
                            .unwrap_or_else(|_| http_asset::digest(&webp));
                        let version = format!("{base_version}-webp");
                        let wlen = webp.len();
                        let body = tiny_http::Response::new(
                            200.into(),
                            vec![http_asset::header("X-Content-Type-Options", "nosniff")],
                            io::Cursor::new(webp),
                            Some(wlen),
                            None,
                        )
                        .boxed();
                        http_asset::respond(req, body, "image/webp", &version);
                        return;
                    }
                }
                if media_opt::is_optimizable_audio(Path::new(&rel)) {
                    if let Some(target) = media_opt::negotiate_audio(&req) {
                        let ext = Path::new(&rel).extension().and_then(|e| e.to_str()).unwrap_or("");
                        if let Some(audio) = media_opt::optimize_audio_file(rsc_root, file, *len, ext, target) {
                            let base_version = http_asset::file_version(file, 0, *len)
                                .unwrap_or_else(|_| http_asset::digest(&audio));
                            let version = format!("{base_version}-{}", target.suffix());
                            let alen = audio.len();
                            let body = tiny_http::Response::new(
                                200.into(),
                                vec![http_asset::header("X-Content-Type-Options", "nosniff")],
                                io::Cursor::new(audio),
                                Some(alen),
                                None,
                            )
                            .boxed();
                            http_asset::respond(req, body, target.mime(), &version);
                            return;
                        }
                    }
                }
            }
            let response = opened.and_then(|(file, len)| {
                    let len = usize::try_from(len).ok()?;
                    let version = http_asset::file_version(&file, 0, len as u64).ok()?;
                    let body = tiny_http::Response::new(200.into(), vec![http_asset::header("X-Content-Type-Options", "nosniff")],
                        file.take(len as u64), Some(len), None).boxed();
                    Some((body, version))
                });
            match response {
                Some((body, version)) => http_asset::respond(req, body, content_type(&path_decode(rest)), &version),
                None => { let _ = req.respond(empty_cors(404)); }
            }
            return;
        }
        if (url.starts_with("/rgba/") || url.starts_with("/meta/")) && selects_icon_frame(req.url()) {
            let _ = req.respond(empty_cors(400));
            return;
        }
        if url == "/" {
            let branding_snap = branding.read().unwrap().clone();
            match http_asset::load_rendered_index(client_dir, cdn.is_some(), branding_snap.active_banner_url()) {
                Some(entry) => http_asset::respond_static(req, &entry, "text/html; charset=utf-8"),
                None => { let _ = req.respond(tiny_http::Response::from_string("not found").with_status_code(404)); }
            }
            return;
        }
        if matches!(url, "/brand/dmrun-mark.png" | "/brand/dmrun-icon.png") {
            let file = safe_join(client_dir, &url[1..], false).filter(|path| path.is_file());
            if let Some(cdn) = cdn.as_ref().filter(|_| file.is_some()) {
                cdn.redirect(req, &url[1..]);
                return;
            }
            match file.and_then(|p| http_asset::load_static_file(&p)) {
                Some(entry) => http_asset::respond_static(req, &entry, "image/png"),
                None => { let _ = req.respond(tiny_http::Response::from_string("not found").with_status_code(404)); }
            }
            return;
        }
        if let Some(rest) = url.strip_prefix("/tracker/") {
            let rest = path_decode(rest);
            match code_asset(&client_dir.join("tracker"), &rest).and_then(|p| http_asset::load_static_file(&p)) {
                Some(entry) => http_asset::respond_static(req, &entry, content_type(&rest)),
                None => { let _ = req.respond(tiny_http::Response::from_string("not found").with_status_code(404)); }
            }
            return;
        }
        if let Some(rest) = url.strip_prefix("/vendor/tracker/") {
            let rest = path_decode(rest);
            match code_asset(&client_dir.join("node_modules/chiptune3"), &rest).and_then(|p| http_asset::load_static_file(&p)) {
                Some(entry) => http_asset::respond_static(req, &entry, content_type(&rest)),
                None => { let _ = req.respond(tiny_http::Response::from_string("not found").with_status_code(404)); }
            }
            return;
        }
        if let Some(rest) = url.strip_prefix("/dist/") {
            let rest = path_decode(rest);
            let file = safe_join(&client_dir.join("dist"), &rest, false).filter(|p| p.is_file());
            if let Some(cdn) = cdn.as_ref().filter(|_| !admin.as_ref().is_some_and(|a| a.client_updated()) && file.is_some() && content_type(&rest) == "text/javascript") {
                cdn.redirect(req, &format!("dist/{rest}"));
                return;
            }
            match file.and_then(|p| http_asset::load_static_file(&p)) {
                Some(entry) => http_asset::respond_static(req, &entry, content_type(&rest)),
                None => { let _ = req.respond(tiny_http::Response::from_string("not found").with_status_code(404)); }
            }
            return;
        }
        let (body, ctype): (Option<Vec<u8>>, &str) = if url == "/skin" {
            (Some(admin.as_ref().map_or_else(|| skin.as_bytes().to_vec(), |a| a.skin.read().unwrap().as_bytes().to_vec())), "application/json")
        } else if url == "/status" {
            let mut body = status.lock().unwrap().clone();
            // The cached world snapshot can predate admission or a drain. Preserve
            // the legacy payload while open and sample the live gate on this request.
            let closed_phase = admission::closed_phase();
            let branding_snap = branding.read().unwrap().clone();
            if closed_phase.is_some() || admin.is_some() || !branding_snap.is_empty() {
                let mut data = serde_json::from_str(&body).unwrap_or_else(|_| serde_json::json!({}));
                if let Some(admin) = admin {
                    admin.status(&mut data);
                }
                branding_snap.apply(&mut data);
                if let Some(phase) = closed_phase {
                    data["admission_open"] = serde_json::Value::Bool(false);
                    data["admission_phase"] = serde_json::Value::from(phase);
                }
                body = data.to_string();
            }
            (Some(body.into_bytes()), "application/json")
        } else if let Some(rest) = url.strip_prefix("/rgba/") {
            let rest = &path_decode(rest);
            (game_resource(rsc_root, rest).and_then(|p| raw_rgba(&p).ok()), "application/octet-stream")
        } else if let Some(rest) = url.strip_prefix("/meta/") {
            let rest = &path_decode(rest);
            (game_resource(rsc_root, rest).and_then(|p| dmi_meta(&p).ok()).map(String::into_bytes), "application/json")
        } else {
            (None, "text/plain")
        };
        match body {
            Some(b) => http_asset::bytes(req, b, ctype),
            None => { let _ = req.respond(tiny_http::Response::from_string("not found").with_status_code(404)); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn asset_batches_validate_paths_and_preserve_individual_resources() {
        let root = tempfile::tempdir().unwrap();
        use std::os::unix::fs::symlink;
        let bytes = include_bytes!("../../../tests/native/equipment.dmi");
        let atlas = root.path().join("name+#.DMI");
        std::fs::write(&atlas, bytes).unwrap();
        let outside = tempfile::tempdir().unwrap();
        let secret = outside.path().join("secret.txt");
        std::fs::write(&secret, b"private file").unwrap();
        symlink(&secret, root.path().join("outside.dmi")).unwrap();
        std::fs::write(root.path().join("local.txt"), b"private content").unwrap();
        symlink(root.path().join("local.txt"), root.path().join("inside.dmi")).unwrap();

        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let worker = thread::spawn(move || {
            let client = ClientAssets { client_dir: root.path().into(), skin: "{}".into(),
                status: Default::default(), cdn: None, admin: None, tile_dir: None,
                branding: Default::default() };
            for req in listener.incoming_requests().take(10) {
                let path = req.url().split('?').next().unwrap().to_owned();
                client.respond(req, &path, root.path());
            }
        });
        let get = |url: &str, coding: &str| {
            let response = ureq::get(&format!("http://{addr}{url}")).set("Accept-Encoding", coding).call();
            let response = match response {
                Ok(response) | Err(ureq::Error::Status(_, response)) => response,
                Err(err) => panic!("{err}"),
            };
            let status = response.status();
            let encoding = response.header("Content-Encoding").map(str::to_owned);
            let mut bytes = Vec::new();
            response.into_reader().read_to_end(&mut bytes).unwrap();
            (status, encoding, bytes)
        };
        let (status, encoding, encoded) = get(
            "/meta-batch?path=name%2B%23.DMI&path=absent.png&path=outside.dmi&path=inside.dmi", "br");
        assert_eq!((status, encoding.as_deref()), (200, Some("br")));
        let decoded: serde_json::Value = serde_json::from_reader(
            brotli::Decompressor::new(&encoded[..], 4096)).unwrap();
        let (status, _, solo) = get("/meta/name%2B%23.DMI", "identity");
        assert_eq!(status, 200);
        let solo: serde_json::Value = serde_json::from_slice(&solo).unwrap();
        assert_eq!(decoded, serde_json::json!({"name+#.DMI": solo}));
        let (status, _, pack) = get("/rsc-batch?path=outside.dmi&path=name%2B%23.DMI&path=inside.dmi", "identity");
        assert_eq!(status, 200);
        assert_eq!(pack[..4], [0; 4]);
        assert_eq!(pack[4..8], (bytes.len() as u32).to_le_bytes());
        assert_eq!(&pack[8..8+bytes.len()], bytes);
        assert_eq!(pack[8+bytes.len()..], [0; 4]);
        for path in ["config/file.json", "%2e%2e/a.dmi", "foo%5c..%5ca.png", "%2fa.png", "a%00.png"] {
            assert_eq!(get(&format!("/meta-batch?path={path}"), "identity").0, 400);
        }
        let query = vec!["path=x.png"; MAX_META_PATHS + 1].join("&");
        assert_eq!(get(&format!("/meta-batch?{query}"), "identity").0, 413);
        let query = format!("/rsc-batch?path={}.png", "x".repeat(MAX_BATCH_QUERY));
        assert_eq!(get(&query, "identity").0, 413);
        worker.join().unwrap();
    }

    #[test]
    fn cdn_game_resource_allows_config_music_and_blocks_other_config_data_tmp() {
        assert!(cdn_game_resource("icons/mob/human.dmi"));
        assert!(cdn_game_resource("config/title_music/lobby.ogg"));
        assert!(cdn_game_resource("config/jukebox_music/track01.mp3"));
        assert!(cdn_game_resource("CONFIG/Title_Music/sub/theme.ogg"));
        assert!(!cdn_game_resource("config/title_music"));
        assert!(!cdn_game_resource("config/admins.txt"));
        assert!(!cdn_game_resource("config/dbconfig.txt"));
        assert!(!cdn_game_resource("data/saves/player.sav"));
        assert!(!cdn_game_resource("tmp/icon.png"));
        assert!(!cdn_game_resource("config/title_music/../admins.txt"));
        assert!(!cdn_game_resource("config\\title_music\\lobby.ogg"));
    }

    #[test]
    fn status_endpoint_merges_optional_server_branding_and_omits_unset_fields() {
        let empty = ServerBranding::from_lookup(|_| None);
        assert!(empty.is_empty());
        let mut base = serde_json::json!({"name": "Hello Station", "players": 3, "boot": 42});
        empty.apply(&mut base);
        assert_eq!(base, serde_json::json!({"name": "Hello Station", "players": 3, "boot": 42}));

        let full = ServerBranding::from_lookup(|name| match name {
            "DMRUN_SERVER_TAGLINE" => Some("  Heavy RP Space Station  ".into()),
            "DMRUN_SERVER_BANNER_URL" => Some("https://cdn.example/banner.png".into()),
            "DMRUN_SERVER_CODEBASE" => Some("tg".into()),
            "DMRUN_SERVER_LANGUAGE" => Some("zh-Hans".into()),
            "DMRUN_SERVER_TAGS" => Some(" HRP , zh , , tgstation ".into()),
            _ => None,
        });
        assert!(!full.is_empty());
        assert_eq!(full.tagline.as_deref(), Some("Heavy RP Space Station"));
        assert_eq!(full.banner_url.as_deref(), Some("https://cdn.example/banner.png"));
        assert_eq!(full.codebase.as_deref(), Some("tg"));
        assert_eq!(full.language.as_deref(), Some("zh-Hans"));
        assert_eq!(full.tags, vec!["HRP", "zh", "tgstation"]);

        // Live HTTP check over /status both without and with branding.
        let root = tempfile::tempdir().unwrap();
        let status_json = Arc::new(std::sync::Mutex::new(
            serde_json::json!({"name": "OrbitStation", "players": 12, "boot": 999}).to_string(),
        ));
        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let root_path = root.path().to_path_buf();
        let status_clone = status_json.clone();
        let branding_for_server = full.clone();
        let worker = thread::spawn(move || {
            let plain = ClientAssets {
                client_dir: root_path.clone(),
                skin: "{}".into(),
                status: status_clone.clone(),
                cdn: None,
                admin: None,
                tile_dir: None,
                branding: Arc::new(std::sync::RwLock::new(ServerBranding::default())),
            };
            let branded = ClientAssets {
                client_dir: root_path.clone(),
                skin: "{}".into(),
                status: status_clone,
                cdn: None,
                admin: None,
                tile_dir: None,
                branding: Arc::new(std::sync::RwLock::new(branding_for_server)),
            };
            let mut reqs = listener.incoming_requests();
            plain.respond(reqs.next().unwrap(), "/status", &root_path);
            branded.respond(reqs.next().unwrap(), "/status", &root_path);
        });
        let agent = ureq::AgentBuilder::new().try_proxy_from_env(false).build();
        let plain_resp: serde_json::Value = serde_json::from_reader(
            agent.get(&format!("http://{addr}/status")).call().unwrap().into_reader(),
        )
        .unwrap();
        assert_eq!(plain_resp, serde_json::json!({"name": "OrbitStation", "players": 12, "boot": 999}));
        assert!(plain_resp.get("tagline").is_none());
        assert!(plain_resp.get("tags").is_none());

        let branded_resp: serde_json::Value = serde_json::from_reader(
            agent.get(&format!("http://{addr}/status")).call().unwrap().into_reader(),
        )
        .unwrap();
        assert_eq!(branded_resp["name"], "OrbitStation");
        assert_eq!(branded_resp["players"], 12);
        assert_eq!(branded_resp["boot"], 999);
        assert_eq!(branded_resp["tagline"], "Heavy RP Space Station");
        assert_eq!(branded_resp["banner_url"], "https://cdn.example/banner.png");
        assert!(branded_resp.get("banner_urls").is_none());
        assert_eq!(branded_resp["codebase"], "tg");
        assert_eq!(branded_resp["language"], "zh-Hans");
        assert_eq!(branded_resp["tags"], serde_json::json!(["HRP", "zh", "tgstation"]));
        worker.join().unwrap();
    }

    #[test]
    fn server_branding_multi_banner_normalization_fallback_and_rotation() {
        // Multi-banner list populates banner_url from first entry and deduplicates in order.
        let multi = ServerBranding::from_lookup(|name| match name {
            "DMRUN_SERVER_BANNER_URLS" => Some(
                " https://cdn.example/a.webp , https://cdn.example/b.webp , https://cdn.example/a.webp , https://cdn.example/c.webp "
                    .into(),
            ),
            "DMRUN_SERVER_BANNER_ROTATE_SECS" => Some("300".into()),
            _ => None,
        });
        assert_eq!(multi.banner_url.as_deref(), Some("https://cdn.example/a.webp"));
        assert_eq!(
            multi.banner_urls,
            vec![
                "https://cdn.example/a.webp",
                "https://cdn.example/b.webp",
                "https://cdn.example/c.webp",
            ]
        );
        assert_eq!(multi.banner_rotate_secs, Some(300));

        // Server-side banner_url rotates deterministically across slots while preserving full banner_urls.
        let mut s0 = serde_json::json!({"name": "Orbit", "players": 5, "boot": 1});
        multi.apply_at(&mut s0, 0);
        assert_eq!(s0["banner_url"], "https://cdn.example/a.webp");
        assert_eq!(s0["banner_urls"], serde_json::json!(multi.banner_urls));

        let mut s1 = serde_json::json!({"name": "Orbit", "players": 5, "boot": 1});
        multi.apply_at(&mut s1, 300);
        assert_eq!(s1["banner_url"], "https://cdn.example/b.webp");

        let mut s2 = serde_json::json!({"name": "Orbit", "players": 5, "boot": 1});
        multi.apply_at(&mut s2, 600);
        assert_eq!(s2["banner_url"], "https://cdn.example/c.webp");

        // Primary banner_url merges ahead of banner_urls without duplicates.
        let merged = ServerBranding::from_lookup(|name| match name {
            "DMRUN_SERVER_BANNER_URL" => Some("https://cdn.example/lead.webp".into()),
            "DMRUN_SERVER_BANNER_URLS" => Some("https://cdn.example/b.webp,https://cdn.example/lead.webp".into()),
            _ => None,
        });
        assert_eq!(merged.banner_url.as_deref(), Some("https://cdn.example/lead.webp"));
        assert_eq!(
            merged.banner_urls,
            vec!["https://cdn.example/lead.webp", "https://cdn.example/b.webp"]
        );

        // Env single-banner overrides TOML multi-banner cleanly instead of mixing stale TOML entries.
        let mut env_single = ServerBranding::from_lookup(|name| match name {
            "DMRUN_SERVER_BANNER_URL" => Some("https://cdn.example/override.webp".into()),
            _ => None,
        });
        env_single.merge_fallback(&multi);
        assert_eq!(env_single.banner_url.as_deref(), Some("https://cdn.example/override.webp"));
        assert!(env_single.banner_urls.is_empty());

        // Empty env inherits TOML multi-banner and rotate interval cleanly.
        let mut env_empty = ServerBranding::from_lookup(|_| None);
        env_empty.merge_fallback(&multi);
        assert_eq!(env_empty.banner_url.as_deref(), Some("https://cdn.example/a.webp"));
        assert_eq!(env_empty.banner_urls, multi.banner_urls);
        assert_eq!(env_empty.banner_rotate_secs, Some(300));

        // Server-rendered index.html preloads and unhides #server-banner-wrap so /play/ never flashes default art.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("index.html"),
            "<!doctype html><html><head><title>DMRun</title></head><body>\
             <div id=\"server-banner-wrap\" class=\"server-banner\" hidden>\
             <img id=\"server-banner\" alt=\"\" decoding=\"async\" referrerpolicy=\"no-referrer\">\
             </div></body></html>",
        )
        .unwrap();
        let plain = http_asset::load_rendered_index(dir.path(), false, None).unwrap();
        let plain_html = std::str::from_utf8(&plain.raw).unwrap();
        assert!(plain_html.contains("class=\"server-banner\" hidden>"));

        let ssr = http_asset::load_rendered_index(
            dir.path(),
            false,
            Some("https://cdn.example/cover.webp"),
        )
        .unwrap();
        let ssr_html = std::str::from_utf8(&ssr.raw).unwrap();
        assert!(ssr_html.contains("<link rel=\"preload\" as=\"image\" href=\"https://cdn.example/cover.webp\" referrerpolicy=\"no-referrer\">"));
        assert!(ssr_html.contains("<div id=\"server-banner-wrap\" class=\"server-banner\">"));
        assert!(ssr_html.contains("src=\"https://cdn.example/cover.webp\" data-banner-src=\"https://cdn.example/cover.webp\""));

        // Unsafe URL schemes must never be injected into index.html.
        let unsafe_ssr = http_asset::load_rendered_index(
            dir.path(),
            false,
            Some("javascript:alert(1)"),
        )
        .unwrap();
        let unsafe_html = std::str::from_utf8(&unsafe_ssr.raw).unwrap();
        assert!(unsafe_html.contains("class=\"server-banner\" hidden>"));
        assert!(!unsafe_html.contains("javascript:"));
    }

    #[test]
    fn dist_assets_return_304_on_exact_etag_and_immutable_on_matching_index_query() {
        use std::io::Write;
        use std::net::TcpStream;

        let root = tempfile::tempdir().unwrap();
        let dist = root.path().join("dist");
        std::fs::create_dir_all(&dist).unwrap();
        let entry_v1 = "export const version = 1;\n".repeat(64);
        let hero_bytes = b"RIFF\x10\x00\x00\x00WEBPVP8Lfixture".to_vec();
        std::fs::write(dist.join("entry.js"), &entry_v1).unwrap();
        std::fs::write(dist.join("hero-station.webp"), &hero_bytes).unwrap();
        std::fs::write(
            root.path().join("index.html"),
            "<!doctype html><html><head><link rel=\"modulepreload\" href=\"./dist/entry.js\"></head><body><img src=\"./dist/hero-station.webp\"><script>entry.src = './dist/entry.js';</script></body></html>",
        )
        .unwrap();

        let entry_sha1 = http_asset::digest(entry_v1.as_bytes());
        let entry_short1 = &entry_sha1[..8];
        let hero_sha = http_asset::digest(&hero_bytes);
        let hero_short = &hero_sha[..8];

        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let root_path = root.path().to_path_buf();
        let worker = thread::spawn(move || {
            let client = ClientAssets {
                client_dir: root_path.clone(),
                skin: "{}".into(),
                status: Default::default(),
                cdn: None,
                admin: None,
                tile_dir: None,
                branding: Default::default(),
            };
            for req in listener.incoming_requests().take(11) {
                let path = req.url().split('?').next().unwrap_or("/").to_owned();
                client.respond(req, &path, &root_path);
            }
        });

        let raw_get = |target: &str, accept_encoding: &str, inm: Option<&str>| {
            let mut socket = TcpStream::connect(addr).unwrap();
            let inm_line = inm.map(|v| format!("If-None-Match: {v}\r\n")).unwrap_or_default();
            write!(
                socket,
                "GET {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nAccept-Encoding: {accept_encoding}\r\n{inm_line}\r\n"
            )
            .unwrap();
            let mut all = Vec::new();
            socket.read_to_end(&mut all).unwrap();
            let split = all.windows(4).position(|s| s == b"\r\n\r\n").unwrap() + 4;
            (
                String::from_utf8(all[..split].to_vec()).unwrap(),
                all[split..].to_vec(),
            )
        };
        let header_value = |headers: &str, name: &str| -> Option<String> {
            headers.lines().find_map(|line| {
                let (k, v) = line.split_once(':')?;
                k.eq_ignore_ascii_case(name).then(|| v.trim().to_owned())
            })
        };

        // 1. GET / injects matching ?v=<sha8> into modulepreload, script src, and hero image.
        let (h_idx, b_idx) = raw_get("/", "gzip, deflate, br, zstd", None);
        assert!(h_idx.contains("200 OK"), "{h_idx}");
        assert_eq!(header_value(&h_idx, "Content-Encoding").as_deref(), Some("br"));
        assert_eq!(header_value(&h_idx, "Cache-Control").as_deref(), Some("no-cache"));
        let idx_etag = header_value(&h_idx, "ETag").expect("index ETag");
        assert!(idx_etag.ends_with("-br6\""), "{idx_etag}");
        let mut idx_html = String::new();
        brotli::Decompressor::new(&b_idx[..], 4096)
            .read_to_string(&mut idx_html)
            .unwrap();
        assert!(idx_html.contains(&format!("href=\"./dist/entry.js?v={entry_short1}\"")), "{idx_html}");
        assert!(idx_html.contains(&format!("entry.src = './dist/entry.js?v={entry_short1}'")), "{idx_html}");
        assert!(idx_html.contains(&format!("src=\"./dist/hero-station.webp?v={hero_short}\"")), "{idx_html}");

        // 2. Conditional GET / with exact -br6 ETag returns 304 Not Modified.
        let (h_idx_304, b_idx_304) = raw_get("/", "gzip, deflate, br, zstd", Some(&idx_etag));
        assert!(h_idx_304.contains("304 Not Modified"), "{h_idx_304}");
        assert!(b_idx_304.is_empty());

        // 3. Unversioned /dist/entry.js stays no-cache with exact -br6 ETag.
        let (h_js, b_js) = raw_get("/dist/entry.js", "gzip, deflate, br, zstd", None);
        assert!(h_js.contains("200 OK"), "{h_js}");
        assert_eq!(header_value(&h_js, "Content-Encoding").as_deref(), Some("br"));
        assert_eq!(header_value(&h_js, "Cache-Control").as_deref(), Some("no-cache"));
        let js_etag = header_value(&h_js, "ETag").expect("entry.js ETag");
        assert_eq!(js_etag, format!("\"{entry_sha1}-br6\""));
        let mut decoded_js = String::new();
        brotli::Decompressor::new(&b_js[..], 4096)
            .read_to_string(&mut decoded_js)
            .unwrap();
        assert_eq!(decoded_js, entry_v1);

        // 4. Conditional GET /dist/entry.js with exact returned -br6 ETag returns 304.
        let (h_js_304, b_js_304) =
            raw_get("/dist/entry.js", "gzip, deflate, br, zstd", Some(&js_etag));
        assert!(h_js_304.contains("304 Not Modified"), "{h_js_304}");
        assert_eq!(header_value(&h_js_304, "ETag").as_deref(), Some(js_etag.as_str()));
        assert!(b_js_304.is_empty());

        // 5. Versioned /dist/entry.js?v=<matching_sha8> gets immutable 1-year Cache-Control.
        let (h_js_imm, _) = raw_get(
            &format!("/dist/entry.js?v={entry_short1}"),
            "gzip, deflate, br, zstd",
            None,
        );
        assert!(h_js_imm.contains("200 OK"), "{h_js_imm}");
        assert_eq!(
            header_value(&h_js_imm, "Cache-Control").as_deref(),
            Some("public, max-age=31536000, immutable")
        );

        // 6. Mismatched ?v= stays no-cache so stale URLs cannot poison caches.
        let (h_js_stale, _) = raw_get("/dist/entry.js?v=00000000", "gzip, deflate, br, zstd", None);
        assert!(h_js_stale.contains("200 OK"), "{h_js_stale}");
        assert_eq!(header_value(&h_js_stale, "Cache-Control").as_deref(), Some("no-cache"));

        // 7. Unversioned /dist/hero-station.webp returns identity ETag and 304 on exact match.
        let (h_hero, b_hero) = raw_get("/dist/hero-station.webp", "gzip, deflate, br, zstd", None);
        assert!(h_hero.contains("200 OK"), "{h_hero}");
        assert_eq!(header_value(&h_hero, "Content-Encoding"), None);
        assert_eq!(header_value(&h_hero, "Cache-Control").as_deref(), Some("no-cache"));
        let hero_etag = header_value(&h_hero, "ETag").expect("hero ETag");
        assert_eq!(hero_etag, format!("\"{hero_sha}\""));
        assert_eq!(b_hero, hero_bytes);

        // 8. Conditional GET /dist/hero-station.webp with exact ETag returns 304.
        let (h_hero_304, b_hero_304) =
            raw_get("/dist/hero-station.webp", "gzip, deflate, br, zstd", Some(&hero_etag));
        assert!(h_hero_304.contains("304 Not Modified"), "{h_hero_304}");
        assert!(b_hero_304.is_empty());

        // 9. Versioned /dist/hero-station.webp?v=<matching_sha8> gets immutable Cache-Control.
        let (h_hero_imm, _) = raw_get(
            &format!("/dist/hero-station.webp?v={hero_short}"),
            "gzip, deflate, br, zstd",
            None,
        );
        assert!(h_hero_imm.contains("200 OK"), "{h_hero_imm}");
        assert_eq!(
            header_value(&h_hero_imm, "Cache-Control").as_deref(),
            Some("public, max-age=31536000, immutable")
        );

        // 10 & 11. Updating entry.js invalidates both /dist/entry.js and rendered /?v=...
        let entry_v2 = "export const version = 2; // refreshed\n".repeat(72);
        let entry_sha2 = http_asset::digest(entry_v2.as_bytes());
        let entry_short2 = &entry_sha2[..8];
        std::fs::write(dist.join("entry.js"), &entry_v2).unwrap();
        http_asset::invalidate();

        let (h_idx2, b_idx2) = raw_get("/", "identity", None);
        assert!(h_idx2.contains("200 OK"), "{h_idx2}");
        let idx_html2 = String::from_utf8(b_idx2).unwrap();
        assert!(idx_html2.contains(&format!("href=\"./dist/entry.js?v={entry_short2}\"")), "{idx_html2}");

        let (h_js2, b_js2) = raw_get("/dist/entry.js", "identity", Some(&js_etag));
        assert!(h_js2.contains("200 OK"), "{h_js2}");
        assert_eq!(String::from_utf8(b_js2).unwrap(), entry_v2);

        worker.join().unwrap();
    }

    #[test]
    fn prompt_upload_http_route_enforces_security_limits_and_serves_uploaded_media() {
        let root = tempfile::tempdir().unwrap();
        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let root_path = root.path().to_path_buf();

        let worker = thread::spawn(move || {
            let client = ClientAssets {
                client_dir: root_path.clone(),
                skin: "{}".into(),
                status: Default::default(),
                cdn: None,
                admin: None,
                tile_dir: None,
                branding: Arc::new(std::sync::RwLock::new(ServerBranding::default())),
            };
            for req in listener.incoming_requests().take(10) {
                let req_path = req.url().split('?').next().unwrap_or("/").to_owned();
                if req_path == "/api/prompt-upload" {
                    serve_prompt_upload(req, &root_path);
                    continue;
                }
                client.respond(req, &req_path, &root_path);
            }
        });

        let base = format!("http://{addr}");
        let agent = ureq::Agent::new();

        // 1. OPTIONS preflight returns 204 with CORS and Allow headers.
        let opt = agent.request("OPTIONS", &format!("{base}/api/prompt-upload")).call().unwrap();
        assert_eq!(opt.status(), 204);
        assert_eq!(opt.header("Access-Control-Allow-Origin"), Some("*"));
        assert_eq!(opt.header("Allow"), Some("POST, OPTIONS"));
        assert_eq!(opt.header("Access-Control-Allow-Methods"), Some("POST, OPTIONS"));

        // 2. Disallowed method (GET) returns 405 with Allow header.
        let Err(ureq::Error::Status(405, get_resp)) = agent.get(&format!("{base}/api/prompt-upload")).call() else {
            panic!("expected 405");
        };
        assert_eq!(get_resp.header("Allow"), Some("POST, OPTIONS"));

        // Register a sound slot with minimum size cap (64 KiB) for testing.
        let prompt_id = 777_001u64;
        let tok = crate::prompt_upload::register(prompt_id, "sound", crate::prompt_upload::MIN_MAX_BYTES);

        // 3. Wrong token is rejected with 403.
        let Err(ureq::Error::Status(403, _)) = agent
            .post(&format!("{base}/api/prompt-upload?id={prompt_id}&token=badtoken&name=a.flac"))
            .send_bytes(b"fLaC-data")
        else {
            panic!("expected 403 for wrong token");
        };

        // 4. Empty body is rejected with 400.
        let Err(ureq::Error::Status(400, _)) = agent
            .post(&format!("{base}/api/prompt-upload?id={prompt_id}&token={tok}&name=a.flac"))
            .send_bytes(&[])
        else {
            panic!("expected 400 for empty upload");
        };

        // 5. Oversized body (> max_bytes) is rejected with 413 (including max_bytes) without consuming the slot.
        let oversized = vec![0x55u8; crate::prompt_upload::MIN_MAX_BYTES + 1];
        let Err(ureq::Error::Status(413, oversized_resp)) = agent
            .post(&format!("{base}/api/prompt-upload?id={prompt_id}&token={tok}&name=big.flac"))
            .send_bytes(&oversized)
        else {
            panic!("expected 413 for oversized upload");
        };
        let oversized_json: serde_json::Value = serde_json::from_reader(oversized_resp.into_reader()).unwrap();
        assert_eq!(oversized_json["ok"], false);
        assert_eq!(oversized_json["max_bytes"], crate::prompt_upload::MIN_MAX_BYTES);

        // 6. Valid FLAC upload returns 200 JSON with sanitized name and size.
        let flac_bytes = b"fLaC\x00\x00\x00\x22test-flac-audio";
        let ok = agent
            .post(&format!(
                "{base}/api/prompt-upload?id={prompt_id}&token={tok}&name=..%2Fmusic%2FTrack%201.FLAC"
            ))
            .send_bytes(flac_bytes)
            .unwrap();
        assert_eq!(ok.status(), 200);
        assert_eq!(ok.header("Access-Control-Allow-Origin"), Some("*"));
        let json: serde_json::Value = serde_json::from_reader(ok.into_reader()).unwrap();
        assert_eq!(json, serde_json::json!({"ok": true, "name": "Track 1.flac", "size": flac_bytes.len()}));

        // 7. Re-uploading to the same slot returns 409 Conflict.
        let Err(ureq::Error::Status(409, _)) = agent
            .post(&format!("{base}/api/prompt-upload?id={prompt_id}&token={tok}&name=again.flac"))
            .send_bytes(flac_bytes)
        else {
            panic!("expected 409 for duplicate upload");
        };

        // 8. Claimed path is excluded from CDN redirect and served over /rsc/ with audio/flac MIME.
        let rel = crate::prompt_upload::take_uploaded(prompt_id, &tok).expect("uploaded rel path");
        assert!(!cdn_game_resource(&rel));
        let encoded_rel = rel.replace(' ', "%20");
        let rsc = agent.get(&format!("{base}/rsc/{encoded_rel}")).call().unwrap();
        assert_eq!(rsc.status(), 200);
        assert_eq!(rsc.header("Content-Type"), Some("audio/flac"));
        let mut fetched = Vec::new();
        rsc.into_reader().read_to_end(&mut fetched).unwrap();
        assert_eq!(fetched, flac_bytes);
        crate::prompt_upload::unregister_token(prompt_id, &tok);

        // 9 & 10. Non-media text file upload succeeds via API, but /rsc/ refuses to serve .txt!
        let txt_id = 777_002u64;
        let txt_tok = crate::prompt_upload::register(txt_id, "file", crate::prompt_upload::MIN_MAX_BYTES);
        let txt_ok = agent
            .post(&format!("{base}/api/prompt-upload?id={txt_id}&token={txt_tok}&name=secret.txt"))
            .send_bytes(b"hello text")
            .unwrap();
        assert_eq!(txt_ok.status(), 200);
        let txt_rel = crate::prompt_upload::take_uploaded(txt_id, &txt_tok).unwrap();
        let Err(ureq::Error::Status(404, _)) = agent.get(&format!("{base}/rsc/{txt_rel}")).call() else {
            panic!("expected 404 when requesting non-media .txt over /rsc/");
        };
        crate::prompt_upload::unregister_token(txt_id, &txt_tok);

        worker.join().unwrap();
    }

    #[test]
    fn rsc_manifest_tracks_media_versions_supports_304_and_invalidates_on_reload() {
        let dir = tempfile::tempdir().unwrap();
        let client_dir = dir.path().join("client");
        let rsc_root = dir.path().join("game");
        std::fs::create_dir_all(&client_dir).unwrap();
        std::fs::create_dir_all(rsc_root.join("icons/obj")).unwrap();
        std::fs::create_dir_all(rsc_root.join("sound")).unwrap();
        std::fs::create_dir_all(rsc_root.join("data/logs")).unwrap();

        let stamp_path = rsc_root.join("icons/obj/bureaucracy.dmi");
        let sound_path = rsc_root.join("sound/stamp.ogg");
        let secret_path = rsc_root.join("config.txt");
        let log_png = rsc_root.join("data/logs/ignored.png");
        std::fs::write(&stamp_path, b"v1-dmi-bytes").unwrap();
        std::fs::write(&sound_path, b"v1-ogg-bytes").unwrap();
        std::fs::write(&secret_path, b"db_password=123").unwrap();
        std::fs::write(&log_png, b"runtime-log-image").unwrap();

        let assets = ClientAssets {
            tile_dir: None,
            client_dir,
            skin: String::new(),
            status: ServerStatus::default(),
            cdn: None,
            admin: None,
            branding: Arc::new(std::sync::RwLock::new(ServerBranding::default())),
        };
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = server.server_addr().to_ip().unwrap();
        let root_for_srv = rsc_root.clone();
        let worker = thread::spawn(move || {
            for _ in 0..4 {
                let req = server.recv().unwrap();
                let url = req.url().split('?').next().unwrap_or("").to_string();
                assets.respond(req, &url, &root_for_srv);
            }
        });

        let parse_manifest = |bytes: &[u8]| -> std::collections::HashMap<u64, u64> {
            assert!(bytes.len() >= 12);
            assert_eq!(&bytes[0..4], b"DMRM");
            assert_eq!(u16::from_le_bytes(bytes[4..6].try_into().unwrap()), 1);
            let count = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
            assert_eq!(bytes.len(), 12 + count * 16);
            let mut map = std::collections::HashMap::with_capacity(count);
            for i in 0..count {
                let off = 12 + i * 16;
                let ph = u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());
                let vh = u64::from_le_bytes(bytes[off + 8..off + 16].try_into().unwrap());
                map.insert(ph, vh);
            }
            map
        };

        let base = format!("http://{addr}");
        let agent = ureq::AgentBuilder::new().build();

        // 1. Initial GET returns 200 with ETag, no-cache, and only media files outside data/.
        let r1 = agent.get(&format!("{base}/rsc-manifest")).call().unwrap();
        assert_eq!(r1.status(), 200);
        assert_eq!(r1.header("Content-Type"), Some("application/vnd.dmrun.rsc-manifest"));
        assert_eq!(r1.header("Cache-Control"), Some("no-cache"));
        let etag1 = r1.header("ETag").expect("manifest ETag").to_string();
        let mut body1 = Vec::new();
        r1.into_reader().read_to_end(&mut body1).unwrap();
        let map1 = parse_manifest(&body1);
        let stamp_hash = rsc_manifest_path_hash("icons/obj/bureaucracy.dmi");
        let sound_hash = rsc_manifest_path_hash("sound/stamp.ogg");
        assert_eq!(map1.len(), 2);
        assert!(map1.contains_key(&stamp_hash));
        assert!(map1.contains_key(&sound_hash));
        assert!(!map1.contains_key(&rsc_manifest_path_hash("config.txt")));
        assert!(!map1.contains_key(&rsc_manifest_path_hash("data/logs/ignored.png")));

        // 2. Conditional GET with matching ETag returns 304 Not Modified.
        let r2 = agent
            .get(&format!("{base}/rsc-manifest"))
            .set("If-None-Match", &etag1)
            .call()
            .unwrap();
        assert_eq!(r2.status(), 304);

        // 3. Modifying the DMI + calling invalidate_assets() changes ONLY its version hash & ETag.
        std::fs::write(&stamp_path, b"v2-updated-dmi-with-stamp-ntc").unwrap();
        invalidate_assets();
        let r3 = agent
            .get(&format!("{base}/rsc-manifest"))
            .set("If-None-Match", &etag1)
            .call()
            .unwrap();
        assert_eq!(r3.status(), 200);
        let etag3 = r3.header("ETag").expect("updated ETag").to_string();
        assert_ne!(etag3, etag1);
        let mut body3 = Vec::new();
        r3.into_reader().read_to_end(&mut body3).unwrap();
        let map3 = parse_manifest(&body3);
        assert_ne!(map3[&stamp_hash], map1[&stamp_hash]);
        assert_eq!(map3[&sound_hash], map1[&sound_hash]);

        // 4. POST is rejected with 405 Method Not Allowed.
        let Err(ureq::Error::Status(405, _)) = agent.post(&format!("{base}/rsc-manifest")).call() else {
            panic!("expected 405 for POST /rsc-manifest");
        };

        worker.join().unwrap();
    }

    #[test]
    fn server_branding_cli_server_name_priority_matches_hub_config() {
        let toml_cfg: crate::DmrunTomlConfig = toml::from_str(
            r#"
[server]
name = "TOML Station"
tagline = "TOML tagline"
codebase = "nova"
language = "zh-Hans"
tags = ["HRP"]

[hub]
enabled = true
url = "https://dmrun.org"
"#,
        )
        .unwrap();
        let toml_branding = crate::toml_server_branding(&toml_cfg.server);
        let auth_cfg = serde_json::json!({ "mode": "legacy", "pubkey_auth": false });

        // 1. CLI --server-name overrides both DMRUN_SERVER_NAME and TOML, matching HubHeartbeatConfig.
        let env_lookup = |k: &str| match k {
            "DMRUN_SERVER_NAME" => Some("Env Station".into()),
            "DMRUN_SERVER_TAGLINE" => Some("Env tagline".into()),
            _ => None,
        };
        let mut from_cli =
            ServerBranding::from_lookup_with_cli(Some("  CLI Station  "), env_lookup);
        from_cli.merge_fallback(&toml_branding);

        let hub_cli = HubHeartbeatConfig::from_sources_with_toml(
            &[
                "dmrun".into(),
                "run".into(),
                "--server-name".into(),
                "  CLI Station  ".into(),
            ],
            env_lookup,
            8380,
            Path::new("."),
            "world",
            &auth_cfg,
            &toml_cfg,
        )
        .unwrap()
        .unwrap();
        assert_eq!(from_cli.name.as_deref(), Some("CLI Station"));
        assert_eq!(from_cli.name, hub_cli.server_name);
        assert_eq!(from_cli.tagline.as_deref(), Some("Env tagline"));
        assert_eq!(from_cli.codebase.as_deref(), Some("nova"));
        assert_eq!(from_cli.language.as_deref(), Some("zh-Hans"));
        assert_eq!(from_cli.tags, vec!["HRP"]);

        // 2. Empty/whitespace CLI falls back to DMRUN_SERVER_NAME, then TOML.
        let mut from_env = ServerBranding::from_lookup_with_cli(Some("   "), env_lookup);
        from_env.merge_fallback(&toml_branding);
        assert_eq!(from_env.name.as_deref(), Some("Env Station"));

        let mut from_toml = ServerBranding::from_lookup_with_cli(None, |_| None);
        from_toml.merge_fallback(&toml_branding);
        assert_eq!(from_toml.name.as_deref(), Some("TOML Station"));
    }

    #[test]
    fn admin_branding_hot_updates_status_preserves_omitted_fields_and_rejects_invalid_patches() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join("index.html"),
            "<!doctype html><html><head><title>DMRun</title></head><body>\
             <div id=\"server-banner-wrap\" class=\"server-banner\" hidden>\
             <img id=\"server-banner\" alt=\"\">\
             </div></body></html>",
        )
        .unwrap();
        let status_json: ServerStatus = Arc::new(std::sync::Mutex::new(
            serde_json::json!({"name": "World Default Name", "players": 9, "boot": 101})
                .to_string(),
        ));
        let initial_branding = ServerBranding {
            name: Some("Initial Station".into()),
            tagline: Some("Initial tagline".into()),
            banner_url: Some("https://cdn.example/a.webp".into()),
            banner_urls: vec![
                "https://cdn.example/a.webp".into(),
                "https://cdn.example/b.webp".into(),
            ],
            banner_rotate_secs: Some(120),
            codebase: Some("tg".into()),
            language: Some("zh-Hans".into()),
            tags: vec!["HRP".into(), "CN".into()],
        };
        let live_branding: LiveServerBranding =
            Arc::new(std::sync::RwLock::new(initial_branding.clone()));

        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let root_path = root.path().to_path_buf();
        let status_clone = status_json.clone();
        let branding_for_srv = live_branding.clone();
        let worker = thread::spawn(move || {
            let client = ClientAssets {
                client_dir: root_path.clone(),
                skin: "{}".into(),
                status: status_clone,
                cdn: None,
                admin: None,
                tile_dir: None,
                branding: branding_for_srv.clone(),
            };
            for req in listener.incoming_requests().take(16) {
                let path = req.url().split('?').next().unwrap_or("/").to_owned();
                if path.starts_with("/admin/") {
                    admin::serve(req, None, None, branding_for_srv.clone());
                } else {
                    client.respond(req, &path, &root_path);
                }
            }
        });

        let agent = ureq::AgentBuilder::new().try_proxy_from_env(false).build();
        let bearer = crate::settings::env_var("DMRUN_ADMIN_TOKEN")
            .ok()
            .filter(|s| !s.is_empty())
            .map(|t| format!("Bearer {t}"));
        let call = |method: &str, path: &str, body: Option<&str>| {
            let mut req = agent.request(method, &format!("http://{addr}{path}"));
            if path.starts_with("/admin/") {
                if let Some(auth) = bearer.as_deref() {
                    req = req.set("Authorization", auth);
                }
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
            (status, text)
        };

        // 1. GET /admin/branding returns current branding.
        let (st, text) = call("GET", "/admin/branding", None);
        assert_eq!(st, 200, "{text}");
        let got: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(got["ok"], true);
        assert_eq!(got["branding"]["name"], "Initial Station");
        assert_eq!(got["branding"]["language"], "zh-Hans");
        assert_eq!(
            got["branding"]["banner_urls"],
            serde_json::json!(["https://cdn.example/a.webp", "https://cdn.example/b.webp"])
        );

        // 2. Method guard rejects DELETE with 405.
        let (st, _) = call("DELETE", "/admin/branding", None);
        assert_eq!(st, 405);

        // 3. Partial POST updates name + tagline + tags while preserving omitted banners/codebase/language.
        let (st, text) = call(
            "POST",
            "/admin/branding",
            Some(
                r#"{"name":"  Live Updated Station  ","tagline":"New hot tagline","tags":[" MRP ","CN","MRP",""]}"#,
            ),
        );
        assert_eq!(st, 200, "{text}");
        let post_resp: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(post_resp["ok"], true);
        assert!(post_resp["hub_notified"].is_boolean());
        assert_eq!(post_resp["branding"]["name"], "Live Updated Station");
        assert_eq!(post_resp["branding"]["tagline"], "New hot tagline");
        assert_eq!(post_resp["branding"]["codebase"], "tg");
        assert_eq!(post_resp["branding"]["language"], "zh-Hans");
        assert_eq!(post_resp["branding"]["tags"], serde_json::json!(["MRP", "CN"]));
        assert_eq!(
            post_resp["branding"]["banner_urls"],
            serde_json::json!(["https://cdn.example/a.webp", "https://cdn.example/b.webp"])
        );

        // 4. GET /status immediately reflects updated branding and preserved fields.
        let (st, text) = call("GET", "/status", None);
        assert_eq!(st, 200);
        let st_json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(st_json["name"], "Live Updated Station");
        assert_eq!(st_json["tagline"], "New hot tagline");
        assert_eq!(st_json["codebase"], "tg");
        assert_eq!(st_json["language"], "zh-Hans");
        assert_eq!(st_json["tags"], serde_json::json!(["MRP", "CN"]));
        assert_eq!(
            st_json["banner_urls"],
            serde_json::json!(["https://cdn.example/a.webp", "https://cdn.example/b.webp"])
        );

        // 5. Setting single banner_url clears banner_urls and updates SSR index.html banner immediately.
        let (st, text) = call(
            "POST",
            "/admin/branding",
            Some(r#"{"banner_url":"https://cdn.example/solo.webp","banner_rotate_secs":0}"#),
        );
        assert_eq!(st, 200, "{text}");
        let solo_resp: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(solo_resp["branding"]["banner_url"], "https://cdn.example/solo.webp");
        assert!(solo_resp["branding"].get("banner_urls").is_none());
        assert_eq!(live_branding.read().unwrap().banner_rotate_secs, None);

        let (st, html) = call("GET", "/", None);
        assert_eq!(st, 200);
        assert!(html.contains("https://cdn.example/solo.webp"), "{html}");

        // 6. Invalid patches (bad URL, control chars, oversized field, >12 tags, bad JSON, >16KiB)
        //    are rejected without mutating live branding.
        let snapshot_before_errors = live_branding.read().unwrap().clone();

        let (st, _) = call(
            "POST",
            "/admin/branding",
            Some(r#"{"name":"Mutated","banner_url":"javascript:alert(1)"}"#),
        );
        assert_eq!(st, 400);

        let (st, _) = call(
            "POST",
            "/admin/branding",
            Some(r#"{"name":"Bad\nName"}"#),
        );
        assert_eq!(st, 400);

        let too_long_name = format!(r#"{{"name":"{}"}}"#, "a".repeat(129));
        let (st, _) = call("POST", "/admin/branding", Some(&too_long_name));
        assert_eq!(st, 400);

        let thirteen_tags: Vec<String> = (0..13).map(|i| format!("tag{i}")).collect();
        let tags_body = serde_json::json!({ "tags": thirteen_tags }).to_string();
        let (st, _) = call("POST", "/admin/branding", Some(&tags_body));
        assert_eq!(st, 400);

        let (st, _) = call("POST", "/admin/branding", Some("{not valid json"));
        assert_eq!(st, 400);

        let huge_body = format!(r#"{{"tagline":"{}"}}"#, "x".repeat(17 * 1024));
        let (st, _) = call("POST", "/admin/branding", Some(&huge_body));
        assert_eq!(st, 413);

        assert_eq!(*live_branding.read().unwrap(), snapshot_before_errors);

        // 7. Clearing fields via "" and [] removes branding overrides so /status falls back to world name.
        let (st, text) = call(
            "POST",
            "/admin/branding",
            Some(r#"{"name":"","tagline":"","banner_url":"","codebase":"","language":"","tags":[]}"#),
        );
        assert_eq!(st, 200, "{text}");
        let cleared: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(cleared["branding"], serde_json::json!({}));

        let (st, text) = call("GET", "/status", None);
        assert_eq!(st, 200);
        let st_after_clear: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(st_after_clear["name"], "World Default Name");
        assert!(st_after_clear.get("tagline").is_none());
        assert!(st_after_clear.get("banner_url").is_none());
        assert!(st_after_clear.get("banner_urls").is_none());
        assert!(st_after_clear.get("codebase").is_none());
        assert!(st_after_clear.get("language").is_none());
        assert!(st_after_clear.get("tags").is_none());

        // 8. Setting banner_urls normalizes primary banner_url and deduplicates preserving order.
        let (st, text) = call(
            "POST",
            "/admin/branding",
            Some(
                r#"{"banner_urls":["https://cdn.example/one.webp","https://cdn.example/two.webp","https://cdn.example/one.webp"],"banner_rotate_secs":45}"#,
            ),
        );
        assert_eq!(st, 200, "{text}");
        let multi_resp: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(multi_resp["branding"]["banner_url"], "https://cdn.example/one.webp");
        assert_eq!(
            multi_resp["branding"]["banner_urls"],
            serde_json::json!([
                "https://cdn.example/one.webp",
                "https://cdn.example/two.webp"
            ])
        );
        assert_eq!(live_branding.read().unwrap().banner_rotate_secs, Some(45));

        let (st, _) = call("GET", "/status", None);
        assert_eq!(st, 200);

        worker.join().unwrap();
    }
}
