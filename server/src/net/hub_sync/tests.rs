use super::*;

#[test]
fn hub_diagnostics_truncate_multibyte_errors_between_characters() {
    let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.server_addr().to_ip().unwrap());
    let mock = thread::spawn(move || {
        for code in [409, 503, 503] {
            let request = listener.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            request.respond(tiny_http::Response::from_string("重".repeat(90)).with_status_code(code)).unwrap();
        }
    });
    let agent = build_hub_agent(&url, Duration::from_secs(5));
    let body = serde_json::json!({});
    let brief = "重".repeat(53);
    let Err(ClaimError::AlreadyClaimed(message)) = post_hub_claim(&agent, &url, &body) else { panic!("expected a conflict"); };
    assert_eq!(message, format!("HTTP 409: {brief}"));
    let Err(ClaimError::Transient(message)) = post_hub_claim(&agent, &url, &body) else { panic!("expected a retryable error"); };
    assert_eq!(message, format!("HTTP 503: {brief}"));
    assert_eq!(post_hub_heartbeat(&agent, &url, None, &body).unwrap_err(), message);
    mock.join().unwrap();
}

#[test]
fn stopped_hub_worker_never_advertises_a_retiring_world() {
    // A reboot can seal the world before a new worker first runs. With
    // an existing token its only request should be the offline notice.
    let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let addr = listener.server_addr().to_ip().unwrap();
    let args = vec![
        "dmrun".into(), "run".into(), "station.dme".into(),
        "--hub".into(), format!("http://{addr}"),
        "--hub-token".into(), "local-test-token".into(),
        "--server-id".into(), "retired-world".into(),
        "--public-url".into(), "https://play.example.org/".into(),
    ];
    let cfg = HubHeartbeatConfig::from_sources(
        &args, |_| None, 8380, "station", &serde_json::json!({}),
    ).unwrap().unwrap();
    let stop = Arc::new(HubStop::default());
    HubHeartbeatHandle::request_stop(&stop);
    let status: ServerStatus = Arc::new(std::sync::Mutex::new("{}".to_string()));
    let worker = thread::spawn(move || run_hub_heartbeat_loop(cfg, status, stop, None));
    let mut online = Vec::new();
    loop {
        let mut req = listener.recv_timeout(Duration::from_secs(5)).unwrap().expect("offline notice");
        assert_eq!(req.url(), "/api/v1/servers/heartbeat");
        let mut body = String::new();
        req.as_reader().read_to_string(&mut body).unwrap();
        let message: serde_json::Value = serde_json::from_str(&body).unwrap();
        let advertised = message["online"].as_bool().unwrap();
        online.push(advertised);
        req.respond(tiny_http::Response::from_string("{}")).unwrap();
        if !advertised { break; }
        assert_eq!(online.len(), 1, "no ongoing heartbeats after shutdown");
    }
    worker.join().unwrap();
    assert_eq!(online, [false]);
}

#[test]
fn hub_heartbeat_normalizes_urls_and_posts_online_and_offline_payloads() {
    assert_eq!(
        normalize_hub_heartbeat_url("https://hub.dmrun.org").unwrap(),
        "https://hub.dmrun.org/api/v1/servers/heartbeat"
    );
    assert_eq!(
        normalize_hub_heartbeat_url("https://station.example.org/hub/").unwrap(),
        "https://station.example.org/hub/api/v1/servers/heartbeat"
    );
    assert_eq!(
        normalize_hub_heartbeat_url("https://hub.dmrun.org/api/v1/servers").unwrap(),
        "https://hub.dmrun.org/api/v1/servers/heartbeat"
    );
    assert_eq!(
        normalize_hub_heartbeat_url("https://hub.dmrun.org/api/v1/servers/heartbeat").unwrap(),
        "https://hub.dmrun.org/api/v1/servers/heartbeat"
    );
    assert!(normalize_hub_heartbeat_url("ftp://hub.dmrun.org").is_err());

    let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let addr = listener.server_addr().to_ip().unwrap();
    let captured = Arc::new(std::sync::Mutex::new(Vec::<(String, Option<String>, serde_json::Value)>::new()));
    let cap_clone = Arc::clone(&captured);
    let mock_hub = thread::spawn(move || {
        for _ in 0..2 {
            let mut req = listener
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .expect("expected heartbeat request");
            let url = req.url().to_owned();
            let auth = req
                .headers()
                .iter()
                .find(|h| h.field.equiv("Authorization"))
                .map(|h| h.value.as_str().to_owned());
            let mut body = String::new();
            req.as_reader().read_to_string(&mut body).unwrap();
            let json: serde_json::Value = serde_json::from_str(&body).unwrap();
            cap_clone.lock().unwrap().push((url, auth, json));
            let _ = req.respond(
                tiny_http::Response::from_string(r#"{"ok":true}"#).with_status_code(200),
            );
        }
    });

    let args = vec![
        "dmrun".into(),
        "run".into(),
        "station.dme".into(),
        "--hub".into(),
        format!("http://{addr}"),
        "--hub-token".into(),
        "hb-secret-123".into(),
        "--server-id".into(),
        "test-station".into(),
        "--server-name".into(),
        "Test Station CN".into(),
        "--public-url".into(),
        "https://play.example.org/".into(),
        "--max-players".into(),
        "80".into(),
    ];
    let auth_cfg = serde_json::json!({
        "mode": "email-verify",
        "pubkey_auth": true,
        "sso": { "enabled": true, "label": "Community SSO" }
    });
    let mut cfg = HubHeartbeatConfig::from_sources(
        &args,
        |k| match k {
            "DMRUN_SERVER_TAGLINE" => Some("Fast Rust SS13".into()),
            "DMRUN_SERVER_CODEBASE" => Some("tg".into()),
            "DMRUN_SERVER_LANGUAGE" => Some("zh-Hans".into()),
            "DMRUN_SERVER_TAGS" => Some("MRP,CN".into()),
            _ => None,
        },
        8380,
        "station",
        &auth_cfg,
    )
    .unwrap()
    .expect("hub config should be present");
    cfg.interval = Duration::from_secs(60);

    let status: ServerStatus = Arc::new(std::sync::Mutex::new(
        serde_json::json!({"name": "World Live Name", "players": 17}).to_string(),
    ));
    let mut handle = spawn_hub_heartbeat(cfg, status);

    // Wait briefly for initial online heartbeat, then trigger clean shutdown for offline heartbeat.
    let deadline = Instant::now() + Duration::from_secs(3);
    while captured.lock().unwrap().is_empty() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    handle.shutdown();
    mock_hub.join().unwrap();

    let events = captured.lock().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].0, "/api/v1/servers/heartbeat");
    assert_eq!(events[0].1.as_deref(), Some("Bearer hb-secret-123"));
    assert_eq!(events[0].2["id"], "test-station");
    assert_eq!(events[0].2["name"], "Test Station CN");
    assert_eq!(events[0].2["address"], "https://play.example.org/");
    assert_eq!(events[0].2["players"], 17);
    assert_eq!(events[0].2["max_players"], 80);
    assert_eq!(events[0].2["auth_mode"], "email-verify");
    assert_eq!(events[0].2["pubkey_auth"], true);
    assert_eq!(events[0].2["sso_label"], "Community SSO");
    assert_eq!(events[0].2["online"], true);
    assert_eq!(events[0].2["ttl_ms"], 180_000);

    assert_eq!(events[1].0, "/api/v1/servers/heartbeat");
    assert_eq!(events[1].2["online"], false);
    assert_eq!(events[1].2["players"], 0);
}

#[test]
fn hub_bare_flag_auto_and_toml_precedence() {
    let auth_cfg = serde_json::json!({ "mode": "legacy", "pubkey_auth": false });
    let default_toml = crate::DmrunTomlConfig::default();

    // Bare `--hub` (with no value) defaults to https://dmrun.org
    let bare = HubHeartbeatConfig::from_sources_with_toml(
        &["dmrun".into(), "run".into(), "world.dme".into(), "--hub".into()],
        |_| None,
        8380,
        Path::new("."),
        "world",
        &auth_cfg,
        &default_toml,
    )
    .unwrap()
    .expect("bare --hub should enable hub");
    assert_eq!(bare.hub_base_url, "https://dmrun.org");
    assert_eq!(bare.claim_url, "https://dmrun.org/api/v1/servers/claim");
    assert_eq!(bare.heartbeat_url, "https://dmrun.org/api/v1/servers/heartbeat");
    assert_eq!(bare.token, None);
    assert_eq!(bare.token_file_display, "data/dmrun-hub-token.json");
    assert_eq!(bare.interval, Duration::from_secs(45));

    // `--hub=auto` defaults to https://dmrun.org
    let auto = HubHeartbeatConfig::from_sources_with_toml(
        &["dmrun".into(), "run".into(), "--hub=auto".into(), "world.dme".into()],
        |_| None,
        8380,
        Path::new("."),
        "world",
        &auth_cfg,
        &default_toml,
    )
    .unwrap()
    .expect("--hub=auto should enable hub");
    assert_eq!(auto.hub_base_url, "https://dmrun.org");

    // `[hub] enabled = true` in TOML defaults to https://dmrun.org and populates metadata
    let toml_cfg: crate::DmrunTomlConfig = toml::from_str(
        r#"
[server]
id = "toml-station"
name = "TOML Station"
public_url = "https://play.toml.example/"
tagline = "Declarative config"
codebase = "nova"
language = "zh-Hans"
tags = ["HRP", "CN"]
max_players = 90

[hub]
enabled = true
heartbeat_secs = 30
token_file = "data/my-token.json"

[sso]
label = "TOML SSO"
"#,
    )
    .unwrap();

    let from_toml = HubHeartbeatConfig::from_sources_with_toml(
        &["dmrun".into(), "run".into()],
        |_| None,
        8380,
        Path::new("/srv/game"),
        "world",
        &auth_cfg,
        &toml_cfg,
    )
    .unwrap()
    .expect("toml hub.enabled=true should enable hub");
    assert_eq!(from_toml.hub_base_url, "https://dmrun.org");
    assert_eq!(from_toml.server_id, "toml-station");
    assert_eq!(from_toml.server_name.as_deref(), Some("TOML Station"));
    assert_eq!(from_toml.public_url, "https://play.toml.example/");
    assert_eq!(from_toml.tagline, "Declarative config");
    assert_eq!(from_toml.codebase, "nova");
    assert_eq!(from_toml.language, "zh-Hans");
    assert_eq!(from_toml.tags, vec!["HRP", "CN"]);
    assert_eq!(from_toml.max_players, 90);
    assert_eq!(from_toml.sso_label.as_deref(), Some("TOML SSO"));
    assert_eq!(from_toml.interval, Duration::from_secs(30));
    assert_eq!(from_toml.token_file, PathBuf::from("/srv/game/data/my-token.json"));

    // Env overrides TOML, CLI overrides Env
    let overridden = HubHeartbeatConfig::from_sources_with_toml(
        &[
            "dmrun".into(),
            "run".into(),
            "--server-name".into(),
            "CLI Station".into(),
        ],
        |k| match k {
            "DMRUN_SERVER_NAME" => Some("Env Station".into()),
            "DMRUN_SERVER_CODEBASE" => Some("splurt".into()),
            _ => None,
        },
        8380,
        Path::new("/srv/game"),
        "world",
        &auth_cfg,
        &toml_cfg,
    )
    .unwrap()
    .unwrap();
    assert_eq!(overridden.server_name.as_deref(), Some("CLI Station"));
    assert_eq!(overridden.codebase, "splurt");
    assert_eq!(overridden.language, "zh-Hans");
}

#[test]
fn hub_auto_claim_saves_token_0600_and_reuses_it_on_restart() {
    let dir = tempfile::tempdir().unwrap();
    let token_file = dir.path().join("data/dmrun-hub-token.json");
    let issued_token = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let addr = listener.server_addr().to_ip().unwrap();
    let captured = Arc::new(std::sync::Mutex::new(Vec::<(String, Option<String>, serde_json::Value)>::new()));
    let cap_clone = Arc::clone(&captured);
    let tok_copy = issued_token.to_owned();

    // Expect 4 requests across 2 server lifetimes:
    //   Run 1: POST /api/v1/servers/claim (no auth) -> 201 { server_token }
    //   Run 1 shutdown: POST /api/v1/servers/heartbeat (Bearer <token>, online=false)
    //   Run 2: POST /api/v1/servers/heartbeat (Bearer <token>, online=true) -- reuses saved token!
    //   Run 2 shutdown: POST /api/v1/servers/heartbeat (Bearer <token>, online=false)
    let mock_hub = thread::spawn(move || {
        for _ in 0..4 {
            let mut req = listener
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .expect("expected hub request");
            let url = req.url().to_owned();
            let auth = req
                .headers()
                .iter()
                .find(|h| h.field.equiv("Authorization"))
                .map(|h| h.value.as_str().to_owned());
            let mut body = String::new();
            req.as_reader().read_to_string(&mut body).unwrap();
            let json: serde_json::Value = serde_json::from_str(&body).unwrap();
            cap_clone.lock().unwrap().push((url.clone(), auth, json));
            if url == "/api/v1/servers/claim" {
                let resp = serde_json::json!({
                    "ok": true,
                    "server_id": "auto-claim-srv",
                    "server_token": tok_copy,
                    "expires_at_ms": 1_800_000_000_000u64,
                });
                let _ = req.respond(
                    tiny_http::Response::from_string(resp.to_string()).with_status_code(201),
                );
            } else {
                let _ = req.respond(
                    tiny_http::Response::from_string(r#"{"ok":true}"#).with_status_code(200),
                );
            }
        }
    });

    let toml_cfg: crate::DmrunTomlConfig = toml::from_str(&format!(
        r#"
[server]
id = "auto-claim-srv"
name = "Auto Claim Station"
public_url = "https://auto.example.org/"
tagline = "Zero manual hbsecret"
codebase = "tg"
language = "zh-Hans"
tags = ["CN", "DMRun"]
max_players = 100

[hub]
enabled = true
url = "http://{addr}"
token_file = "data/dmrun-hub-token.json"
heartbeat_secs = 60
"#
    ))
    .unwrap();
    let auth_cfg = serde_json::json!({ "mode": "legacy", "pubkey_auth": false });
    let status: ServerStatus = Arc::new(std::sync::Mutex::new(
        serde_json::json!({"name": "Live Name", "players": 5}).to_string(),
    ));

    // Run 1: auto-claim + offline heartbeat on shutdown
    let cfg1 = HubHeartbeatConfig::from_sources_with_toml(
        &["dmrun".into(), "run".into()],
        |_| None,
        8380,
        dir.path(),
        "station",
        &auth_cfg,
        &toml_cfg,
    )
    .unwrap()
    .unwrap();
    assert_eq!(cfg1.token, None);

    let mut handle1 = spawn_hub_heartbeat(cfg1.clone(), status.clone());
    let deadline = Instant::now() + Duration::from_secs(3);
    while captured.lock().unwrap().is_empty() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    // Wait briefly for token file to finish atomic rename before shutdown.
    let deadline2 = Instant::now() + Duration::from_secs(3);
    while !token_file.is_file() && Instant::now() < deadline2 {
        thread::sleep(Duration::from_millis(20));
    }
    handle1.shutdown();

    assert!(token_file.is_file(), "token file should be persisted");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&token_file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "token file must be mode 0600");
    }

    // Run 2: restarts with cached token file -> skips /claim, sends heartbeat with Bearer token!
    let mut handle2 = spawn_hub_heartbeat(cfg1, status);
    let deadline3 = Instant::now() + Duration::from_secs(3);
    while captured.lock().unwrap().len() < 3 && Instant::now() < deadline3 {
        thread::sleep(Duration::from_millis(20));
    }
    handle2.shutdown();
    mock_hub.join().unwrap();

    let events = captured.lock().unwrap();
    assert_eq!(events.len(), 4);
    assert_eq!(events[0].0, "/api/v1/servers/claim");
    assert_eq!(events[0].1, None);
    assert_eq!(events[0].2["id"], "auto-claim-srv");
    assert_eq!(events[0].2["name"], "Auto Claim Station");
    assert_eq!(events[0].2["address"], "https://auto.example.org/");
    assert_eq!(events[0].2["max_players"], 100);

    let expected_auth = format!("Bearer {issued_token}");
    assert_eq!(events[1].0, "/api/v1/servers/heartbeat");
    assert_eq!(events[1].1.as_deref(), Some(expected_auth.as_str()));
    assert_eq!(events[1].2["online"], false);

    assert_eq!(events[2].0, "/api/v1/servers/heartbeat");
    assert_eq!(events[2].1.as_deref(), Some(expected_auth.as_str()));
    assert_eq!(events[2].2["online"], true);
    assert_eq!(events[2].2["players"], 5);

    assert_eq!(events[3].0, "/api/v1/servers/heartbeat");
    assert_eq!(events[3].1.as_deref(), Some(expected_auth.as_str()));
    assert_eq!(events[3].2["online"], false);
}

#[test]
fn hub_web_url_precedence_and_payload_declaration() {
    let auth_cfg = serde_json::json!({ "mode": "legacy", "pubkey_auth": false });
    let toml_cfg: crate::DmrunTomlConfig = toml::from_str(
        r#"
[server]
id = "web-station"
name = "Web Station"
public_url = "https://game.example.org/play/"
web_url = "https://toml-web.example.org/play/"

[hub]
enabled = true
url = "https://dmrun.org"
"#,
    )
    .unwrap();

    // 1. TOML web_url is used and included in claim + heartbeat payloads
    let from_toml = HubHeartbeatConfig::from_sources_with_toml(
        &["dmrun".into(), "run".into()],
        |_| None,
        8380,
        Path::new("."),
        "world",
        &auth_cfg,
        &toml_cfg,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        from_toml.web_url.as_deref(),
        Some("https://toml-web.example.org/play/")
    );
    assert_eq!(
        from_toml.build_claim_payload(None, 3)["web_url"],
        "https://toml-web.example.org/play/"
    );
    assert_eq!(
        from_toml.build_payload(None, 3, true)["web_url"],
        "https://toml-web.example.org/play/"
    );

    // 2. DMRUN_WEB_URL overrides TOML; --web-url overrides DMRUN_WEB_URL
    let from_env = HubHeartbeatConfig::from_sources_with_toml(
        &["dmrun".into(), "run".into()],
        |k| (k == "DMRUN_WEB_URL").then(|| "https://env-web.example.org/".into()),
        8380,
        Path::new("."),
        "world",
        &auth_cfg,
        &toml_cfg,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        from_env.web_url.as_deref(),
        Some("https://env-web.example.org/")
    );

    let from_cli = HubHeartbeatConfig::from_sources_with_toml(
        &[
            "dmrun".into(),
            "run".into(),
            "--web-url".into(),
            "https://cli-web.example.org/play/".into(),
        ],
        |k| (k == "DMRUN_WEB_URL").then(|| "https://env-web.example.org/".into()),
        8380,
        Path::new("."),
        "world",
        &auth_cfg,
        &toml_cfg,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        from_cli.web_url.as_deref(),
        Some("https://cli-web.example.org/play/")
    );
    assert_eq!(
        from_cli.build_claim_payload(None, 0)["web_url"],
        "https://cli-web.example.org/play/"
    );

    // 3. Invalid --web-url is rejected
    let bad = HubHeartbeatConfig::from_sources_with_toml(
        &[
            "dmrun".into(),
            "run".into(),
            "--hub".into(),
            "--web-url".into(),
            "byond://not-http.example.org:8382".into(),
        ],
        |_| None,
        8380,
        Path::new("."),
        "world",
        &auth_cfg,
        &crate::DmrunTomlConfig::default(),
    );
    assert!(bad.is_err());

    // 4. Without explicit web_url, non-fallback HTTP(S) public_url is advertised as web_url,
    // while loopback fallback advertises null.
    let inferred = HubHeartbeatConfig::from_sources_with_toml(
        &[
            "dmrun".into(),
            "run".into(),
            "--hub".into(),
            "--public-url".into(),
            "https://station.example.org/play/".into(),
        ],
        |_| None,
        8380,
        Path::new("."),
        "world",
        &auth_cfg,
        &crate::DmrunTomlConfig::default(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(inferred.web_url, None);
    assert_eq!(
        inferred.build_payload(None, 1, true)["web_url"],
        "https://station.example.org/play/"
    );

    let fallback = HubHeartbeatConfig::from_sources_with_toml(
        &["dmrun".into(), "run".into(), "--hub".into()],
        |_| None,
        8380,
        Path::new("."),
        "world",
        &auth_cfg,
        &crate::DmrunTomlConfig::default(),
    )
    .unwrap()
    .unwrap();
    assert!(fallback.build_payload(None, 0, true)["web_url"].is_null());
}

#[test]
fn federated_multi_hub_parses_urls_and_claims_independent_per_hub_tokens() {
    let dir = tempfile::tempdir().unwrap();
    let token_file = dir.path().join("data/dmrun-hub-token.json");
    let auth_cfg = serde_json::json!({ "mode": "legacy", "pubkey_auth": false });

    // 1. Repeatable `--hub` CLI flags & deduplication
    let cli_cfgs = HubHeartbeatConfig::from_sources_with_toml_all(
        &[
            "dmrun".into(),
            "run".into(),
            "station.dme".into(),
            "--hub".into(),
            "https://dmrun.org".into(),
            "--hub".into(),
            "https://hub.example.org/".into(),
            "--hub".into(),
            "https://dmrun.org/api/v1/servers".into(), // duplicate of first after normalization
        ],
        |_| None,
        8380,
        dir.path(),
        "station",
        &auth_cfg,
        &crate::DmrunTomlConfig::default(),
    )
    .unwrap();
    assert_eq!(cli_cfgs.len(), 2);
    assert_eq!(cli_cfgs[0].hub_base_url, "https://dmrun.org");
    assert_eq!(cli_cfgs[1].hub_base_url, "https://hub.example.org");

    // 2. Concurrent independent claim/heartbeat loops against TWO live mock Hubs
    //    configured via `[hub] urls = [...]`, sharing one `data/dmrun-hub-token.json`.
    fn spawn_mock_hub(
        issued_token: &'static str,
    ) -> (
        std::net::SocketAddr,
        Arc<std::sync::Mutex<Vec<(String, Option<String>, serde_json::Value)>>>,
        thread::JoinHandle<()>,
    ) {
        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = listener.server_addr().to_ip().unwrap();
        let captured = Arc::new(std::sync::Mutex::new(Vec::new()));
        let cap_clone = Arc::clone(&captured);
        let handle = thread::spawn(move || {
            for _ in 0..4 {
                let mut req = listener
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap()
                    .expect("expected federated hub request");
                let url = req.url().to_owned();
                let auth = req
                    .headers()
                    .iter()
                    .find(|h| h.field.equiv("Authorization"))
                    .map(|h| h.value.as_str().to_owned());
                let mut body = String::new();
                req.as_reader().read_to_string(&mut body).unwrap();
                let json: serde_json::Value = serde_json::from_str(&body).unwrap();
                cap_clone.lock().unwrap().push((url.clone(), auth, json));
                if url == "/api/v1/servers/claim" {
                    let resp = serde_json::json!({
                        "ok": true,
                        "server_id": "fed-station",
                        "server_token": issued_token,
                        "expires_at_ms": 1_800_000_000_000u64,
                    });
                    let _ = req.respond(
                        tiny_http::Response::from_string(resp.to_string()).with_status_code(201),
                    );
                } else {
                    let _ = req.respond(
                        tiny_http::Response::from_string(r#"{"ok":true}"#).with_status_code(200),
                    );
                }
            }
        });
        (addr, captured, handle)
    }

    const TOK_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const TOK_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let (addr_a, cap_a, hub_a) = spawn_mock_hub(TOK_A);
    let (addr_b, cap_b, hub_b) = spawn_mock_hub(TOK_B);

    let toml_cfg: crate::DmrunTomlConfig = toml::from_str(&format!(
        r#"
[server]
id = "fed-station"
name = "Federated Station"
public_url = "https://fed.example.org/play/"
web_url = "https://web.fed.example.org/play/"
max_players = 120

[hub]
enabled = true
urls = ["http://{addr_a}", "http://{addr_b}"]
token_file = "data/dmrun-hub-token.json"
heartbeat_secs = 60
"#
    ))
    .unwrap();

    let cfgs = HubHeartbeatConfig::from_sources_with_toml_all(
        &["dmrun".into(), "run".into()],
        |_| None,
        8380,
        dir.path(),
        "station",
        &auth_cfg,
        &toml_cfg,
    )
    .unwrap();
    assert_eq!(cfgs.len(), 2);

    let status: ServerStatus = Arc::new(std::sync::Mutex::new(
        serde_json::json!({"name": "Fed Live", "players": 14}).to_string(),
    ));

    // Run 1: both Hubs claim concurrently and persist BOTH per-Hub tokens without racing.
    let mut h1 = spawn_hub_heartbeats(cfgs.clone(), status.clone());
    let deadline = Instant::now() + Duration::from_secs(4);
    while (load_cached_hub_token(&token_file, &format!("http://{addr_a}"), "fed-station").is_none()
        || load_cached_hub_token(&token_file, &format!("http://{addr_b}"), "fed-station").is_none())
        && Instant::now() < deadline
    {
        thread::sleep(Duration::from_millis(20));
    }
    h1.shutdown();

    assert_eq!(
        load_cached_hub_token(&token_file, &format!("http://{addr_a}"), "fed-station").as_deref(),
        Some(TOK_A)
    );
    assert_eq!(
        load_cached_hub_token(&token_file, &format!("http://{addr_b}"), "fed-station").as_deref(),
        Some(TOK_B)
    );

    // Run 2: restart skips /claim on BOTH Hubs and authenticates each with its own token!
    let mut h2 = spawn_hub_heartbeats(cfgs, status);
    let deadline2 = Instant::now() + Duration::from_secs(4);
    while (cap_a.lock().unwrap().len() < 3 || cap_b.lock().unwrap().len() < 3)
        && Instant::now() < deadline2
    {
        thread::sleep(Duration::from_millis(20));
    }
    h2.shutdown();
    hub_a.join().unwrap();
    hub_b.join().unwrap();

    for (events, expected_tok) in [
        (cap_a.lock().unwrap(), TOK_A),
        (cap_b.lock().unwrap(), TOK_B),
    ] {
        let expected_auth = format!("Bearer {expected_tok}");
        assert_eq!(events.len(), 4);
        assert_eq!(events[0].0, "/api/v1/servers/claim");
        assert_eq!(events[0].2["web_url"], "https://web.fed.example.org/play/");
        assert_eq!(events[1].0, "/api/v1/servers/heartbeat");
        assert_eq!(events[1].1.as_deref(), Some(expected_auth.as_str()));
        assert_eq!(events[1].2["online"], false);
        assert_eq!(events[2].0, "/api/v1/servers/heartbeat");
        assert_eq!(events[2].1.as_deref(), Some(expected_auth.as_str()));
        assert_eq!(events[2].2["online"], true);
        assert_eq!(events[2].2["web_url"], "https://web.fed.example.org/play/");
        assert_eq!(events[3].0, "/api/v1/servers/heartbeat");
        assert_eq!(events[3].1.as_deref(), Some(expected_auth.as_str()));
        assert_eq!(events[3].2["online"], false);
    }
}

#[test]
fn hub_heartbeat_sends_connection_close_drains_body_and_retries_once_on_transport_error() {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;

    fn read_http_request(stream: &mut std::net::TcpStream) -> String {
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            let n = stream.read(&mut chunk).unwrap();
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&buf[..pos]).to_string();
                let content_len = headers
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                let body_start = pos + 4;
                while buf.len() < body_start + content_len {
                    let m = stream.read(&mut chunk).unwrap();
                    if m == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..m]);
                }
                break;
            }
        }
        String::from_utf8_lossy(&buf).into_owned()
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");
    let hb_url = format!("{base_url}/api/v1/servers/heartbeat");
    let claim_url = format!("{base_url}/api/v1/servers/claim");

    let seen_headers = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen_clone = Arc::clone(&seen_headers);
    let server = thread::spawn(move || {
        // 1. Heartbeat attempt 1: abruptly close socket -> ureq::Error::Transport.
        let (mut s1, _) = listener.accept().unwrap();
        seen_clone.lock().unwrap().push(read_http_request(&mut s1));
        drop(s1);

        // 2. Heartbeat retry attempt 2: respond 200 OK with body so client drains cleanly.
        let (mut s2, _) = listener.accept().unwrap();
        seen_clone.lock().unwrap().push(read_http_request(&mut s2));
        let body = r#"{"ok":true,"drained":"yes"}"#;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        s2.write_all(resp.as_bytes()).unwrap();
        s2.flush().unwrap();
        drop(s2);

        // 3. HTTP 503 status error -> must NOT be retried (only 1 connection).
        let (mut s3, _) = listener.accept().unwrap();
        seen_clone.lock().unwrap().push(read_http_request(&mut s3));
        let err_body = "temporarily unavailable";
        let resp3 = format!(
            "HTTP/1.1 503 Service Unavailable\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            err_body.len(),
            err_body
        );
        s3.write_all(resp3.as_bytes()).unwrap();
        s3.flush().unwrap();
        drop(s3);

        // 4-5. Persistent transport failure -> retries exactly once (2 connections), then returns Err.
        for _ in 0..2 {
            let (mut s, _) = listener.accept().unwrap();
            seen_clone.lock().unwrap().push(read_http_request(&mut s));
            drop(s);
        }

        // 6. Claim request -> also sends Connection: close.
        let (mut s6, _) = listener.accept().unwrap();
        seen_clone.lock().unwrap().push(read_http_request(&mut s6));
        let claim_body = r#"{"server_token":"tok-close-test"}"#;
        let resp6 = format!(
            "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            claim_body.len(),
            claim_body
        );
        s6.write_all(resp6.as_bytes()).unwrap();
        s6.flush().unwrap();
        drop(s6);
    });

    let agent = build_hub_agent(&hb_url, Duration::from_secs(3));
    let payload = serde_json::json!({"id": "hb-test", "online": true});

    // Transport drop on attempt 1 recovers on retry attempt 2.
    let status = post_hub_heartbeat(&agent, &hb_url, Some("tok"), &payload).unwrap();
    assert_eq!(status, 200);

    // HTTP status error is NOT retried.
    let err_503 = post_hub_heartbeat(&agent, &hb_url, Some("tok"), &payload).unwrap_err();
    assert!(err_503.starts_with("HTTP 503"), "unexpected error: {err_503}");

    // Two consecutive transport drops fail after single retry.
    let err_transport = post_hub_heartbeat(&agent, &hb_url, Some("tok"), &payload).unwrap_err();
    assert!(
        err_transport.starts_with("transport error:"),
        "unexpected error: {err_transport}"
    );

    // Claim also sends Connection: close and parses server_token cleanly.
    let claimed = post_hub_claim(&agent, &claim_url, &payload)
        .ok()
        .expect("claim should succeed");
    assert_eq!(claimed, "tok-close-test");

    server.join().unwrap();

    let requests = seen_headers.lock().unwrap();
    assert_eq!(requests.len(), 6, "expected 2 (retry) + 1 (503) + 2 (fail) + 1 (claim) requests");
    for (idx, req) in requests.iter().enumerate() {
        let lower = req.to_ascii_lowercase();
        assert!(
            lower.contains("\r\nconnection: close\r\n"),
            "request #{idx} missing Connection: close header:\n{req}"
        );
    }
}

#[test]
fn hub_banner_urls_precedence_validation_and_rotation() {
    let auth_cfg = serde_json::json!({ "mode": "legacy", "pubkey_auth": false });
    let toml_cfg: crate::DmrunTomlConfig = toml::from_str(
        r#"
[server]
id = "banner-station"
name = "Banner Station"
public_url = "https://banner.example.org/play/"
banner_urls = [
  "https://cdn.example.org/toml-1.webp",
  "https://cdn.example.org/toml-2.webp"
]
banner_rotate_secs = 120

[hub]
enabled = true
url = "https://dmrun.org"
"#,
    )
    .unwrap();

    // 1. TOML banner_urls and banner_rotate_secs populate claim/heartbeat payloads.
    let from_toml = HubHeartbeatConfig::from_sources_with_toml(
        &["dmrun".into(), "run".into()],
        |_| None,
        8380,
        Path::new("."),
        "world",
        &auth_cfg,
        &toml_cfg,
    )
    .unwrap()
    .unwrap();
    assert_eq!(from_toml.banner_url.as_deref(), Some("https://cdn.example.org/toml-1.webp"));
    assert_eq!(
        from_toml.banner_urls,
        vec![
            "https://cdn.example.org/toml-1.webp",
            "https://cdn.example.org/toml-2.webp",
        ]
    );
    assert_eq!(from_toml.active_banner_url_at(0), Some("https://cdn.example.org/toml-1.webp"));
    assert_eq!(from_toml.active_banner_url_at(120), Some("https://cdn.example.org/toml-2.webp"));
    assert_eq!(
        from_toml.build_claim_payload(None, 2)["banner_urls"],
        serde_json::json!(from_toml.banner_urls)
    );
    assert_eq!(
        from_toml.build_payload(None, 2, true)["banner_urls"],
        serde_json::json!(from_toml.banner_urls)
    );

    // 2. Env DMRUN_SERVER_BANNER_URLS overrides TOML and deduplicates cleanly.
    let from_env = HubHeartbeatConfig::from_sources_with_toml(
        &["dmrun".into(), "run".into()],
        |k| match k {
            "DMRUN_SERVER_BANNER_URL" => Some("https://cdn.example.org/env-a.webp".into()),
            "DMRUN_SERVER_BANNER_URLS" => Some(
                "https://cdn.example.org/env-b.webp,https://cdn.example.org/env-a.webp,https://cdn.example.org/env-c.webp"
                    .into(),
            ),
            _ => None,
        },
        8380,
        Path::new("."),
        "world",
        &auth_cfg,
        &toml_cfg,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        from_env.banner_urls,
        vec![
            "https://cdn.example.org/env-a.webp",
            "https://cdn.example.org/env-b.webp",
            "https://cdn.example.org/env-c.webp",
        ]
    );

    // 3. Single env banner overrides TOML multi-banner and omits banner_urls from payload.
    let single_env = HubHeartbeatConfig::from_sources_with_toml(
        &["dmrun".into(), "run".into()],
        |k| (k == "DMRUN_SERVER_BANNER_URL").then(|| "https://cdn.example.org/single.webp".into()),
        8380,
        Path::new("."),
        "world",
        &auth_cfg,
        &toml_cfg,
    )
    .unwrap()
    .unwrap();
    assert_eq!(single_env.banner_url.as_deref(), Some("https://cdn.example.org/single.webp"));
    assert!(single_env.banner_urls.is_empty());
    assert!(single_env.build_payload(None, 1, true).get("banner_urls").is_none());

    // 4. Invalid URL inside DMRUN_SERVER_BANNER_URLS is rejected.
    let bad = HubHeartbeatConfig::from_sources_with_toml(
        &["dmrun".into(), "run".into()],
        |k| {
            (k == "DMRUN_SERVER_BANNER_URLS")
                .then(|| "https://cdn.example.org/ok.webp,ftp://bad.example.org/x.webp".into())
        },
        8380,
        Path::new("."),
        "world",
        &auth_cfg,
        &toml_cfg,
    );
    assert!(bad.is_err());
}

#[test]
fn hub_live_branding_applies_defaults_and_wakes_heartbeat_immediately() {
    let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let addr = listener.server_addr().to_ip().unwrap();
    let captured = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
    let cap_clone = Arc::clone(&captured);

    // Expect 3 heartbeats: initial online, immediate refreshed online, and shutdown offline.
    let mock_hub = thread::spawn(move || {
        for _ in 0..3 {
            let mut req = listener
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .expect("expected hub heartbeat");
            let mut body = String::new();
            req.as_reader().read_to_string(&mut body).unwrap();
            let json: serde_json::Value = serde_json::from_str(&body).unwrap();
            cap_clone.lock().unwrap().push(json);
            let _ = req.respond(
                tiny_http::Response::from_string(r#"{"ok":true}"#).with_status_code(200),
            );
        }
    });

    let args = vec![
        "dmrun".into(),
        "run".into(),
        "station.dme".into(),
        "--hub".into(),
        format!("http://{addr}"),
        "--hub-token".into(),
        "live-branding-tok".into(),
        "--server-id".into(),
        "live-brand-srv".into(),
        "--server-name".into(),
        "Boot Name".into(),
        "--public-url".into(),
        "https://play.example.org/".into(),
    ];
    let mut cfg = HubHeartbeatConfig::from_sources(
        &args,
        |k| match k {
            "DMRUN_SERVER_TAGLINE" => Some("Boot tagline".into()),
            "DMRUN_SERVER_CODEBASE" => Some("tg".into()),
            "DMRUN_SERVER_LANGUAGE" => Some("en".into()),
            "DMRUN_SERVER_TAGS" => Some("LRP".into()),
            _ => None,
        },
        8380,
        "station",
        &serde_json::json!({ "mode": "legacy", "pubkey_auth": false }),
    )
    .unwrap()
    .unwrap();
    // Long interval proves refresh wakes immediately instead of waiting for cfg.interval.
    cfg.interval = Duration::from_secs(60);

    // Unit check: with_live_branding defaults None codebase/language/tagline to Hub schema values.
    let cleared_cfg = cfg.with_live_branding(&ServerBranding::default());
    assert_eq!(cleared_cfg.server_name, None);
    assert_eq!(cleared_cfg.tagline, "");
    assert_eq!(cleared_cfg.codebase, "unknown");
    assert_eq!(cleared_cfg.language, "en");
    assert!(cleared_cfg.tags.is_empty());
    assert_eq!(
        cleared_cfg.build_payload(Some("World Fallback"), 4, true)["name"],
        "World Fallback"
    );

    let live_branding: LiveServerBranding = Arc::new(std::sync::RwLock::new(ServerBranding {
        name: Some("Boot Name".into()),
        tagline: Some("Boot tagline".into()),
        banner_url: None,
        banner_urls: Vec::new(),
        banner_rotate_secs: None,
        codebase: Some("tg".into()),
        language: Some("en".into()),
        tags: vec!["LRP".into()],
    }));
    let status: ServerStatus = Arc::new(std::sync::Mutex::new(
        serde_json::json!({"name": "World Live Name", "players": 6}).to_string(),
    ));

    let mut handle =
        spawn_hub_heartbeats_with_branding(vec![cfg], status, Some(live_branding.clone()));

    // Wait for initial heartbeat.
    let deadline = Instant::now() + Duration::from_secs(3);
    while captured.lock().unwrap().is_empty() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(captured.lock().unwrap().len(), 1);

    // Mutate live branding and immediately wake worker via request_refresh.
    live_branding
        .write()
        .unwrap()
        .apply_patch(ServerBrandingPatch {
            name: Some("Hot Renamed Station".into()),
            tagline: Some("Hot Updated Tagline".into()),
            banner_urls: Some(vec![
                "https://cdn.example.org/h1.webp".into(),
                "https://cdn.example.org/h2.webp".into(),
            ]),
            banner_rotate_secs: Some(60),
            codebase: Some("nova".into()),
            language: Some("zh-Hans".into()),
            tags: Some(vec!["HRP".into(), "CN".into()]),
            ..Default::default()
        })
        .unwrap();

    let refresh_started = Instant::now();
    HubHeartbeatHandle::request_refresh(&handle.stop);

    let deadline2 = Instant::now() + Duration::from_secs(3);
    while captured.lock().unwrap().len() < 2 && Instant::now() < deadline2 {
        thread::sleep(Duration::from_millis(15));
    }
    let elapsed = refresh_started.elapsed();
    assert!(
        elapsed < Duration::from_secs(5),
        "expected immediate refresh heartbeat, took {elapsed:?}"
    );

    handle.shutdown();
    mock_hub.join().unwrap();

    let events = captured.lock().unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[0]["name"], "Boot Name");
    assert_eq!(events[0]["tagline"], "Boot tagline");
    assert_eq!(events[0]["codebase"], "tg");
    assert_eq!(events[0]["tags"], serde_json::json!(["LRP"]));
    assert_eq!(events[0]["online"], true);

    assert_eq!(events[1]["name"], "Hot Renamed Station");
    assert_eq!(events[1]["tagline"], "Hot Updated Tagline");
    assert_eq!(events[1]["codebase"], "nova");
    assert_eq!(events[1]["language"], "zh-Hans");
    assert_eq!(events[1]["tags"], serde_json::json!(["HRP", "CN"]));
    assert_eq!(
        events[1]["banner_urls"],
        serde_json::json!([
            "https://cdn.example.org/h1.webp",
            "https://cdn.example.org/h2.webp"
        ])
    );
    assert_eq!(events[1]["online"], true);

    assert_eq!(events[2]["name"], "Hot Renamed Station");
    assert_eq!(events[2]["online"], false);

    // ProbeState::notify_hub_refresh returns false when unregistered, true when registered.
    let isolated_probe = ProbeState::new();
    assert!(!isolated_probe.notify_hub_refresh());
    let ctrl = Arc::new(HubStop::default());
    *isolated_probe.hub_stop.lock().unwrap() = Some(Arc::downgrade(&ctrl));
    assert!(isolated_probe.notify_hub_refresh());
    assert_eq!(ctrl.0.lock().unwrap().wake_seq, 1);
    drop(ctrl);
    assert!(!isolated_probe.notify_hub_refresh());
}
