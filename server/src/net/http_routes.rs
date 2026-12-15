//! HTTP routing and client bundle responses.
use super::*;

pub fn spawn_http(bind: std::net::SocketAddr, client_dir: PathBuf, rsc_root: PathBuf, cache: CacheFiles, skin: String, status: ServerStatus, events: Sender<NetEvent>, next_conn: Arc<AtomicU64>, topic_enabled: bool, cdn: Option<AssetCdn>, admin: Option<Arc<crate::hot_reload::Admin>>) -> anyhow::Result<()> {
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
        branding: ServerBranding::from_env() });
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
                workers.submit(req, move |req| admin::serve(req, admin, mapping_tx));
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
    branding: ServerBranding,
}

impl ClientAssets {
    fn respond(&self, req: tiny_http::Request, url: &str, rsc_root: &Path) {
        let Self { client_dir, skin, status, cdn, admin, tile_dir, branding } = self;
        let tile_dir = tile_dir.as_deref().filter(|_| tile_atlas::requested(&req));
        if matches!(url, "/meta-batch" | "/rsc-batch") {
            respond_batch(req, rsc_root, url == "/meta-batch", tile_dir);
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
        let (body, ctype): (Option<Vec<u8>>, &str) = if url == "/" {
            let page = std::fs::read(client_dir.join("index.html")).ok().map(|mut page| {
                if let Some(head) = cdn.as_ref().and_then(|_| page.windows(6).position(|tag| tag == b"<head>")) {
                    page.splice(head + 6..head + 6, b"<meta name=dmrun-asset-cdn>".iter().copied());
                }
                page
            });
            (page, "text/html; charset=utf-8")
        } else if matches!(url, "/brand/dmrun-mark.png" | "/brand/dmrun-icon.png") {
            let file = safe_join(client_dir, &url[1..], false).filter(|path| path.is_file());
            if let Some(cdn) = cdn.as_ref().filter(|_| file.is_some()) {
                cdn.redirect(req, &url[1..]);
                return;
            }
            (file.and_then(|p| std::fs::read(p).ok()), "image/png")
        } else if url == "/skin" {
            (Some(admin.as_ref().map_or_else(|| skin.as_bytes().to_vec(), |a| a.skin.read().unwrap().as_bytes().to_vec())), "application/json")
        } else if url == "/status" {
            let mut body = status.lock().unwrap().clone();
            // The cached world snapshot can predate admission or a drain. Preserve
            // the legacy payload while open and sample the live gate on this request.
            let closed_phase = admission::closed_phase();
            if closed_phase.is_some() || admin.is_some() || !branding.is_empty() {
                let mut data = serde_json::from_str(&body).unwrap_or_else(|_| serde_json::json!({}));
                if let Some(admin) = admin {
                    admin.status(&mut data);
                }
                branding.apply(&mut data);
                if let Some(phase) = closed_phase {
                    data["admission_open"] = serde_json::Value::Bool(false);
                    data["admission_phase"] = serde_json::Value::from(phase);
                }
                body = data.to_string();
            }
            (Some(body.into_bytes()), "application/json")
        } else if let Some(rest) = url.strip_prefix("/tracker/") {
            let rest = path_decode(rest);
            (code_asset(&client_dir.join("tracker"), &rest).and_then(|p| std::fs::read(p).ok()), content_type(&rest))
        } else if let Some(rest) = url.strip_prefix("/vendor/tracker/") {
            let rest = path_decode(rest);
            (code_asset(&client_dir.join("node_modules/chiptune3"), &rest).and_then(|p| std::fs::read(p).ok()), content_type(&rest))
        } else if let Some(rest) = url.strip_prefix("/dist/") {
            let rest = path_decode(rest);
            let file = safe_join(&client_dir.join("dist"), &rest, false).filter(|p| p.is_file());
            if let Some(cdn) = cdn.as_ref().filter(|_| !admin.as_ref().is_some_and(|a| a.client_updated()) && file.is_some() && content_type(&rest) == "text/javascript") {
                cdn.redirect(req, &format!("dist/{rest}"));
                return;
            }
            (file.and_then(|p| std::fs::read(p).ok()), content_type(&rest))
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
                branding: ServerBranding::default(),
            };
            let branded = ClientAssets {
                client_dir: root_path.clone(),
                skin: "{}".into(),
                status: status_clone,
                cdn: None,
                admin: None,
                tile_dir: None,
                branding: branding_for_server,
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
        assert_eq!(branded_resp["codebase"], "tg");
        assert_eq!(branded_resp["language"], "zh-Hans");
        assert_eq!(branded_resp["tags"], serde_json::json!(["HRP", "zh", "tgstation"]));
        worker.join().unwrap();
    }
}
