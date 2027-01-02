//! End-to-end HTTP, SSE, Git, Config Editor, Process Supervisor, Webhook,
//! Developer Proxy & Repro, Atelier Hook, and SPA integration tests for `dmrun-studio`.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{IpAddr, Ipv4Addr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use dmrun_studio::auth::sign_github_webhook;
use dmrun_studio::{spawn_for_test, StudioConfig, StudioResponse};
use serde_json::{json, Value};

fn http_json(
    method: &str,
    url: &str,
    token: Option<&str>,
    extra_headers: &[(&str, &str)],
    body: Option<&Value>,
) -> (u16, Value) {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(20))
        .build();
    let mut req = agent.request(method, url);
    if let Some(tok) = token {
        req = req.set("Authorization", &format!("Bearer {tok}"));
    }
    for (k, v) in extra_headers {
        req = req.set(k, v);
    }
    let result = if let Some(b) = body {
        req.set("Content-Type", "application/json")
            .send_string(&b.to_string())
    } else {
        req.call()
    };
    let resp = match result {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("HTTP {method} {url} transport error: {e}"),
    };
    let status = resp.status();
    let text = resp.into_string().unwrap_or_default();
    let parsed: Value = serde_json::from_str(&text)
        .unwrap_or_else(|_| json!({ "_raw": text }));
    (status, parsed)
}

fn http_raw(
    method: &str,
    url: &str,
    extra_headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> (u16, String, String) {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(20))
        .build();
    let mut req = agent.request(method, url);
    for (k, v) in extra_headers {
        req = req.set(k, v);
    }
    let result = if let Some(b) = body {
        req.send_bytes(b)
    } else {
        req.call()
    };
    let resp = match result {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("HTTP {method} {url} transport error: {e}"),
    };
    let status = resp.status();
    let ctype = resp.header("Content-Type").unwrap_or("").to_string();
    let text = resp.into_string().unwrap_or_default();
    (status, ctype, text)
}

fn http_raw_bytes(
    method: &str,
    url: &str,
    extra_headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> (u16, String, Vec<u8>) {
    use std::io::Read;
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(20))
        .build();
    let mut req = agent.request(method, url);
    for (k, v) in extra_headers {
        req = req.set(k, v);
    }
    let result = if let Some(b) = body {
        req.send_bytes(b)
    } else {
        req.call()
    };
    let resp = match result {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("HTTP {method} {url} transport error: {e}"),
    };
    let status = resp.status();
    let ctype = resp.header("Content-Type").unwrap_or("").to_string();
    let mut bytes = Vec::new();
    resp.into_reader().read_to_end(&mut bytes).unwrap();
    (status, ctype, bytes)
}

fn git_in(dir: &Path, args: &[&str]) -> String {
    let mut cmd = Command::new("git");
    cmd.args([
        "-c",
        "user.name=Test Author",
        "-c",
        "user.email=test@example.com",
        "-c",
        "commit.gpgSign=false",
        "-c",
        "init.defaultBranch=master",
    ])
    .args(args)
    .current_dir(dir)
    .env("GIT_TERMINAL_PROMPT", "0");
    let out = cmd.output().expect("spawn git");
    assert!(
        out.status.success(),
        "git {:?} failed: stdout={} stderr={}",
        args,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn workspace_root_dir() -> PathBuf {
    // CARGO_MANIFEST_DIR is `<workspace>/crates/dmrun-studio`.
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn auth_modes_bearer_no_auth_origin_rejection_and_github_webhook() {
    let data = tempfile::tempdir().unwrap();

    // 1. Auto-generated 32-hex Bearer token mode.
    let handle = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: data.path().join("bearer"),
        workspace_root: workspace_root_dir(),
        token: None,
        no_auth: false,
        ..Default::default()
    })
    .unwrap();
    let base = handle.base_url();
    let tok = handle.token().expect("auto-generated token").to_string();
    assert_eq!(tok.len(), 32);

    // Health is public.
    let (st, health) = http_json("GET", &format!("{base}/api/v1/health"), None, &[], None);
    assert_eq!(st, 200);
    assert_eq!(health["ok"], true);
    assert_eq!(health["auth_required"], true);

    // Unauthenticated API call rejected 401.
    let (st, _) = http_json("GET", &format!("{base}/api/v1/instances"), None, &[], None);
    assert_eq!(st, 401);

    // Wrong Bearer rejected 401.
    let (st, _) = http_json(
        "GET",
        &format!("{base}/api/v1/instances"),
        Some("wrong-token"),
        &[],
        None,
    );
    assert_eq!(st, 401);

    // Valid Bearer accepted 200.
    let (st, list) = http_json(
        "GET",
        &format!("{base}/api/v1/instances"),
        Some(&tok),
        &[],
        None,
    );
    assert_eq!(st, 200);
    assert_eq!(list["ok"], true);

    // Query ?token= accepted (for EventSource SSE).
    let (st, _) = http_json(
        "GET",
        &format!("{base}/api/v1/instances?token={tok}"),
        None,
        &[],
        None,
    );
    assert_eq!(st, 200);

    // POST /api/v1/auth/verify works with JSON token body & rejects invalid token.
    let (st, v) = http_json(
        "POST",
        &format!("{base}/api/v1/auth/verify"),
        None,
        &[],
        Some(&json!({ "token": tok })),
    );
    assert_eq!(st, 200);
    assert_eq!(v["authenticated"], true);

    let (st, _) = http_json(
        "POST",
        &format!("{base}/api/v1/auth/verify"),
        None,
        &[],
        Some(&json!({ "token": "bad" })),
    );
    assert_eq!(st, 401);

    // Create an instance to test GitHub Webhook HMAC-SHA256 verification.
    let (st, created) = http_json(
        "POST",
        &format!("{base}/api/v1/instances"),
        Some(&tok),
        &[],
        Some(&json!({
            "id": "hook-inst",
            "name": "Webhook Station"
        })),
    );
    assert_eq!(st, 201);
    let secret = created["instance"]["webhook_secret"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(secret.len(), 32);

    let webhook_url = format!("{base}/api/v1/webhooks/github/hook-inst");
    let ping_body = br#"{"zen":"Keep it logically awesome."}"#;
    let valid_sig = sign_github_webhook(&secret, ping_body);

    // Missing signature -> 401.
    let (st, _, _) = http_raw(
        "POST",
        &webhook_url,
        &[("X-GitHub-Event", "ping")],
        Some(ping_body),
    );
    assert_eq!(st, 401);

    // Tampered signature -> 401.
    let (st, _, _) = http_raw(
        "POST",
        &webhook_url,
        &[
            ("X-GitHub-Event", "ping"),
            (
                "X-Hub-Signature-256",
                "sha256=0000000000000000000000000000000000000000000000000000000000000000",
            ),
        ],
        Some(ping_body),
    );
    assert_eq!(st, 401);

    // Valid HMAC-SHA256 signature -> 200 pong!
    let (st, _, body_txt) = http_raw(
        "POST",
        &webhook_url,
        &[
            ("X-GitHub-Event", "ping"),
            ("X-Hub-Signature-256", &valid_sig),
        ],
        Some(ping_body),
    );
    assert_eq!(st, 200, "unexpected webhook reply: {body_txt}");
    let v: Value = serde_json::from_str(&body_txt).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["action"], "pong");

    drop(handle);

    // 2. --no-auth mode refuses non-loopback bind.
    assert!(spawn_for_test(StudioConfig {
        bind: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        http_port: 0,
        data_dir: data.path().join("bad-no-auth"),
        no_auth: true,
        ..Default::default()
    })
    .is_err());

    // 3. --no-auth mode on loopback allows same-origin/no-Origin, rejects cross-origin Origin.
    let noauth = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: data.path().join("no-auth"),
        workspace_root: workspace_root_dir(),
        no_auth: true,
        ..Default::default()
    })
    .unwrap();
    let nb = noauth.base_url();

    let (st, _) = http_json("GET", &format!("{nb}/api/v1/instances"), None, &[], None);
    assert_eq!(st, 200);

    // Same-origin Origin matches Host -> allowed.
    let (st, _) = http_json(
        "GET",
        &format!("{nb}/api/v1/instances"),
        None,
        &[("Origin", &nb)],
        None,
    );
    assert_eq!(st, 200);

    // Cross-origin attacker Origin -> REJECTED 401!
    let (st, _) = http_json(
        "GET",
        &format!("{nb}/api/v1/instances"),
        None,
        &[("Origin", "https://evil.example")],
        None,
    );
    assert_eq!(st, 401);

    // Cross-port localhost Origin -> REJECTED 401!
    let (st, _) = http_json(
        "GET",
        &format!("{nb}/api/v1/instances"),
        None,
        &[("Origin", "http://127.0.0.1:9999")],
        None,
    );
    assert_eq!(st, 401);
}

#[test]
fn operator_e2e_git_test_merge_rollback_config_editor_supervisor_and_sse() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("origin.git");
    let seed = tmp.path().join("seed");
    fs::create_dir_all(&bare).unwrap();
    fs::create_dir_all(&seed).unwrap();

    // Prepare local bare git repo with base commits + clean PR #42 + conflicting PR #99.
    git_in(&bare, &["init", "--bare"]);
    git_in(&seed, &["init"]);
    fs::create_dir_all(seed.join("config")).unwrap();
    fs::write(seed.join("tgstation.dme"), "/world/New()\n\t..()\n").unwrap();
    fs::write(
        seed.join("config/config.txt"),
        "# Station config\nSERVERNAME Alpha\nMAX_POP 60\nALLOW_WEBCLIENT\n",
    )
    .unwrap();
    fs::write(seed.join("shared.dm"), "// base\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "initial"]);
    let c1 = git_in(&seed, &["rev-parse", "HEAD"]);
    let bare_url = format!("file://{}", bare.display());
    git_in(&seed, &["remote", "add", "origin", &bare_url]);
    git_in(&seed, &["push", "origin", "master"]);

    // PR #42: clean addition.
    git_in(&seed, &["checkout", "-b", "pr42", &c1]);
    fs::write(seed.join("pr42.dm"), "// clean feature\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "PR 42"]);
    git_in(&seed, &["push", "origin", "HEAD:refs/pull/42/head"]);

    // PR #99: conflicting edit on shared.dm.
    git_in(&seed, &["checkout", "-b", "pr99", &c1]);
    fs::write(seed.join("shared.dm"), "// pr99 version\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "PR 99"]);
    git_in(&seed, &["push", "origin", "HEAD:refs/pull/99/head"]);

    // Advance master on shared.dm so PR #99 conflicts.
    git_in(&seed, &["checkout", "master"]);
    fs::write(seed.join("shared.dm"), "// master v2\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "master v2"]);
    let c2 = git_in(&seed, &["rev-parse", "HEAD"]);
    git_in(&seed, &["push", "origin", "master"]);

    // Create a fast mock `dmrun` executable script that emits stdout/stderr and traps SIGTERM.
    let mock_dmrun = tmp.path().join("mock-dmrun.sh");
    fs::write(
        &mock_dmrun,
        "#!/usr/bin/env sh\n\
         echo \"[dmrun-mock] boot args: $*\"\n\
         echo \"[dmrun-mock] stderr ready\" >&2\n\
         if [ \"$1\" = prewarm ]; then\n\
           echo \"[dmrun-mock] prewarm done\"\n\
           exit 0\n\
         fi\n\
         trap 'echo \"[dmrun-mock] caught TERM\"; exit 0' TERM INT\n\
         i=0\n\
         while [ \"$i\" -lt 200 ]; do\n\
           i=$((i+1))\n\
           echo \"[dmrun-mock] tick $i\"\n\
           sleep 0.1\n\
         done\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&mock_dmrun, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let handle = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: tmp.path().join("studio-data"),
        workspace_root: workspace_root_dir(),
        token: Some("e2e-secret-token".into()),
        dmrun_bin: Some(mock_dmrun),
        ..Default::default()
    })
    .unwrap();
    let base = handle.base_url();
    let tok = Some("e2e-secret-token");

    // 1. Create instance via HTTP.
    let (st, created) = http_json(
        "POST",
        &format!("{base}/api/v1/instances"),
        tok,
        &[],
        Some(&json!({
            "id": "ss13-alpha",
            "name": "SS13 Alpha",
            "repo_url": bare_url,
            "branch": "master",
            "dme_path": "tgstation.dme",
            "http_port": 18390,
            "defines": ["CBT"]
        })),
    );
    assert_eq!(st, 201, "{created}");
    let worktree = PathBuf::from(
        created["instance"]["resolved_worktree_dir"]
            .as_str()
            .unwrap(),
    );

    // 2. Sync Git (clone -> c2).
    let (st, sync1) = http_json(
        "POST",
        &format!("{base}/api/v1/instances/ss13-alpha/git/sync"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200, "{sync1}");
    assert_eq!(sync1["commit"], c2);
    assert_eq!(sync1["has_conflicts"], false);
    // Only the throwaway clone used by this test should opt out of signing.
    git_in(&worktree, &["config", "--local", "commit.gpgSign", "false"]);

    // 3. Add PR #42 (clean) and PR #99 (conflict) test-merges & sync again.
    let (st, _) = http_json(
        "POST",
        &format!("{base}/api/v1/instances/ss13-alpha/test-merges"),
        tok,
        &[],
        Some(&json!({ "pr_number": 42, "title": "Clean PR", "enabled": true })),
    );
    assert_eq!(st, 200);
    let (st, _) = http_json(
        "POST",
        &format!("{base}/api/v1/instances/ss13-alpha/test-merges"),
        tok,
        &[],
        Some(&json!({ "pr_number": 99, "title": "Conflict PR", "enabled": true })),
    );
    assert_eq!(st, 200);

    let (st, sync2) = http_json(
        "POST",
        &format!("{base}/api/v1/instances/ss13-alpha/git/sync"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200, "{sync2}");
    assert_eq!(sync2["has_conflicts"], true);
    let merges = sync2["merge_results"].as_array().unwrap();
    assert_eq!(merges[0]["status"], "merged");
    assert_eq!(merges[1]["status"], "conflict");
    assert!(worktree.join("pr42.dm").is_file());

    // 4. Rollback to c1 via HTTP!
    let (st, rb) = http_json(
        "POST",
        &format!("{base}/api/v1/instances/ss13-alpha/git/rollback"),
        tok,
        &[],
        Some(&json!({ "commit": c1 })),
    );
    assert_eq!(st, 200, "{rb}");
    assert_eq!(rb["commit"], c1);
    assert!(!worktree.join("pr42.dm").exists());

    // 5. Sandboxed Config Editor: traversal rejected, read parsed entries, atomic save + backup + diff!
    let (st, _) = http_json(
        "GET",
        &format!("{base}/api/v1/instances/ss13-alpha/configs/file?path=../../etc/passwd"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 400);

    let (st, cfg_list) = http_json(
        "GET",
        &format!("{base}/api/v1/instances/ss13-alpha/configs"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200);
    assert!(cfg_list["files"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["path"] == "config/config.txt" && f["exists"] == true));

    let (st, cfg_file) = http_json(
        "GET",
        &format!("{base}/api/v1/instances/ss13-alpha/configs/file?path=config/config.txt"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200, "{cfg_file}");
    assert_eq!(cfg_file["entries"].as_array().unwrap().len(), 4);

    let (st, saved) = http_json(
        "PUT",
        &format!("{base}/api/v1/instances/ss13-alpha/configs/file"),
        tok,
        &[],
        Some(&json!({
            "path": "config/config.txt",
            "raw": "# Station config\nSERVERNAME Beta Station\nMAX_POP 120\nALLOW_WEBCLIENT\n"
        })),
    );
    assert_eq!(st, 200, "{saved}");
    assert_eq!(saved["ok"], true);
    assert!(saved["backup_path"].as_str().is_some());
    assert!(saved["diff"].as_str().unwrap().contains("+SERVERNAME Beta Station"));

    let (st, backups) = http_json(
        "GET",
        &format!("{base}/api/v1/instances/ss13-alpha/configs/backups"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200);
    assert_eq!(backups["backups"].as_array().unwrap().len(), 1);

    // 6. Prewarm + Start + Live SSE log stream + Runtime log read + Stop!
    let (st, prewarm) = http_json(
        "POST",
        &format!("{base}/api/v1/instances/ss13-alpha/prewarm"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200, "{prewarm}");
    assert_eq!(prewarm["ok"], true);

    // Write a sample runtime.log to verify `?source=runtime`.
    fs::create_dir_all(worktree.join("data/logs")).unwrap();
    fs::write(
        worktree.join("data/logs/runtime.log"),
        "Runtime in /mob/Life: null dereference\n",
    )
    .unwrap();

    let (st, started) = http_json(
        "POST",
        &format!("{base}/api/v1/instances/ss13-alpha/start"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200, "{started}");
    assert!(started["pid"].as_u64().unwrap() > 0);

    // Wait briefly so mock script prints lines.
    thread::sleep(Duration::from_millis(250));

    // Read buffered process logs.
    let (st, proc_logs) = http_json(
        "GET",
        &format!("{base}/api/v1/instances/ss13-alpha/logs?tail=50"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200);
    let lines = proc_logs["lines"].as_array().unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l["text"].as_str().unwrap_or("").contains("[dmrun-mock] boot args:")),
        "expected mock stdout in process logs: {proc_logs}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l["stream"] == "stderr" && l["text"].as_str().unwrap_or("").contains("stderr ready")),
        "expected mock stderr in process logs: {proc_logs}"
    );

    // Read runtime.log via `?source=runtime`.
    let (st, rt_logs) = http_json(
        "GET",
        &format!("{base}/api/v1/instances/ss13-alpha/logs?source=runtime"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200);
    assert!(rt_logs["lines"][0]["text"]
        .as_str()
        .unwrap()
        .contains("null dereference"));

    // Connect directly to SSE stream using `?token=` and verify `event: log` AND `event: telemetry`!
    let mut stream = TcpStream::connect(handle.addr()).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let req_raw = format!(
        "GET /api/v1/instances/ss13-alpha/logs/stream?tail=10&token=e2e-secret-token HTTP/1.1\r\nHost: {}\r\nAccept: text/event-stream\r\n\r\n",
        handle.addr()
    );
    stream.write_all(req_raw.as_bytes()).unwrap();
    stream.flush().unwrap();

    let mut reader = BufReader::new(stream);
    let mut header_line = String::new();
    reader.read_line(&mut header_line).unwrap();
    assert!(
        header_line.contains("200 OK"),
        "expected SSE 200 OK, got: {header_line}"
    );

    let mut saw_sse_ctype = false;
    loop {
        let mut h = String::new();
        reader.read_line(&mut h).unwrap();
        if h.to_ascii_lowercase().contains("text/event-stream") {
            saw_sse_ctype = true;
        }
        if h == "\r\n" || h == "\n" || h.is_empty() {
            break;
        }
    }
    assert!(saw_sse_ctype, "missing text/event-stream header");

    let mut saw_log_event = false;
    let mut saw_telemetry_event = false;
    for _ in 0..80 {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        if line.trim() == "event: log" {
            saw_log_event = true;
        }
        if line.trim() == "event: telemetry" {
            saw_telemetry_event = true;
        }
        if saw_log_event && saw_telemetry_event {
            break;
        }
    }
    assert!(saw_log_event, "expected SSE event: log");
    assert!(saw_telemetry_event, "expected SSE event: telemetry");
    drop(reader);

    // Stop instance cleanly.
    let (st, stopped) = http_json(
        "POST",
        &format!("{base}/api/v1/instances/ss13-alpha/stop"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200, "{stopped}");
    assert_eq!(stopped["was_running"], true);
    assert_eq!(stopped["instance"]["runtime"]["state"], "stopped");
}

#[test]
fn developer_toolchain_repro_admin_proxy_atelier_hook_and_spa_hosting() {
    let tmp = tempfile::tempdir().unwrap();

    // 1. Create a mini SPA dist directory to test static file hosting & SPA fallback.
    let web_dir = tmp.path().join("web-dist");
    fs::create_dir_all(web_dir.join("assets")).unwrap();
    fs::write(web_dir.join("index.html"), "<!doctype html><div id=\"app\">Studio</div>").unwrap();
    fs::write(web_dir.join("assets/app.js"), "console.log('studio');").unwrap();

    // 2. Spin up a tiny mock DMRun `/admin/*` server to verify proxy + Bearer admin_token forwarding!
    let mock_admin = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let mock_admin_addr = mock_admin.server_addr().to_ip().unwrap();
    let admin_thread = thread::spawn(move || {
        for req in mock_admin.incoming_requests().take(5) {
            let auth_hdr = req
                .headers()
                .iter()
                .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case("Authorization"))
                .map(|h| h.value.as_str().to_string());
            let url = req.url().to_string();
            if auth_hdr.as_deref() != Some("Bearer inst-admin-999") {
                let _ = req.respond(
                    tiny_http::Response::from_string(r#"{"ok":false,"error":"forbidden"}"#)
                        .with_status_code(403),
                );
                continue;
            }
            if url == "/admin/hot-reload/status" {
                let _ = req.respond(
                    tiny_http::Response::from_string(r#"{"ok":true,"enabled":true,"reload_count":3}"#)
                        .with_status_code(200),
                );
            } else if url == "/admin/reload" {
                let _ = req.respond(
                    tiny_http::Response::from_string(r#"{"ok":true,"reloaded":2}"#)
                        .with_status_code(200),
                );
            } else if url == "/admin/profile/status" {
                let _ = req.respond(
                    tiny_http::Response::from_string(r#"{"ok":true,"active":false}"#)
                        .with_status_code(200),
                );
            } else if url == "/admin/profile/start" {
                let _ = req.respond(
                    tiny_http::Response::from_string(r#"{"ok":true,"active":true}"#)
                        .with_status_code(200),
                );
            } else if url.starts_with("/admin/profile/stop") {
                let _ = req.respond(
                    tiny_http::Response::from_string("tick;vm 420\n")
                        .with_status_code(200)
                        .with_header(
                            tiny_http::Header::from_bytes("Content-Type", "text/plain; charset=utf-8")
                                .unwrap(),
                        ),
                );
            }
        }
    });

    // 3. Test pluggable Atelier hook (first with handler wired!).
    let atelier_hook = Arc::new(
        |method: &str, path: &str, _query: &str, _body: &[u8], _root: &Path| {
            if method == "GET" && path == "/api/v1/atelier/ping" {
                Some(StudioResponse::json(200, json!({ "ok": true, "atelier": "wired" })))
            } else {
                None
            }
        },
    );

    let handle = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: tmp.path().join("studio-dev-data"),
        workspace_root: workspace_root_dir(),
        web_dir,
        token: Some("dev-tok".into()),
        atelier_handler: Some(atelier_hook),
        ..Default::default()
    })
    .unwrap();
    let base = handle.base_url();
    let tok = Some("dev-tok");

    // Static SPA hosting checks.
    let (st, ctype, html) = http_raw("GET", &format!("{base}/"), &[], None);
    assert_eq!(st, 200);
    assert!(ctype.contains("text/html"));
    assert!(html.contains("Studio"));

    let (st, ctype, js) = http_raw("GET", &format!("{base}/assets/app.js"), &[], None);
    assert_eq!(st, 200);
    assert!(ctype.contains("javascript"));
    assert!(js.contains("studio"));

    // Client-side SPA route falls back to index.html.
    let (st, ctype, spa) = http_raw("GET", &format!("{base}/instances/tg-main"), &[], None);
    assert_eq!(st, 200);
    assert!(ctype.contains("text/html"));
    assert!(spa.contains("Studio"));

    // Missing static file with extension returns 404.
    let (st, _, _) = http_raw("GET", &format!("{base}/assets/missing.js"), &[], None);
    assert_eq!(st, 404);

    // Wired Atelier hook responds cleanly.
    let (st, at) = http_json("GET", &format!("{base}/api/v1/atelier/ping"), tok, &[], None);
    assert_eq!(st, 200);
    assert_eq!(at["atelier"], "wired");

    // Register instance pointing to our mock admin server with its admin_token.
    let (st, _) = http_json(
        "POST",
        &format!("{base}/api/v1/instances"),
        tok,
        &[],
        Some(&json!({
            "id": "dev-target",
            "name": "Dev Target",
            "http_port": mock_admin_addr.port(),
            "bind_addr": "127.0.0.1",
            "admin_token": "inst-admin-999"
        })),
    );
    assert_eq!(st, 201);

    // Proxy hot-reload status + trigger + profiler status/start/stop!
    let (st, hr) = http_json(
        "GET",
        &format!("{base}/api/v1/dev/hot-reload?target=dev-target"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200, "{hr}");
    assert_eq!(hr["reload_count"], 3);

    let (st, hr_post) = http_json(
        "POST",
        &format!("{base}/api/v1/dev/hot-reload"),
        tok,
        &[],
        Some(&json!({ "target": "dev-target", "paths": ["code/foo.dm"] })),
    );
    assert_eq!(st, 200, "{hr_post}");
    assert_eq!(hr_post["reloaded"], 2);

    let (st, ps) = http_json(
        "GET",
        &format!("{base}/api/v1/dev/profile/status?target=dev-target"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200, "{ps}");
    assert_eq!(ps["active"], false);

    let (st, pstart) = http_json(
        "POST",
        &format!("{base}/api/v1/dev/profile/start"),
        tok,
        &[],
        Some(&json!({ "target": "dev-target", "max_ticks": 50 })),
    );
    assert_eq!(st, 200, "{pstart}");
    assert_eq!(pstart["active"], true);

    let (st, ctype, folded) = http_raw(
        "POST",
        &format!("{base}/api/v1/dev/profile/stop?format=folded"),
        &[
            ("Authorization", "Bearer dev-tok"),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{"target":"dev-target","format":"folded"}"#),
    );
    assert_eq!(st, 200, "{folded}");
    assert!(ctype.contains("text/plain"));
    assert!(folded.contains("tick;vm 420"));

    admin_thread.join().unwrap();

    // 4. Developer toolchain detection.
    let (st, tc) = http_json("GET", &format!("{base}/api/v1/dev/toolchain"), tok, &[], None);
    assert_eq!(st, 200, "{tc}");
    assert_eq!(tc["ok"], true);
    assert!(tc["dme_files"].is_array());

    // 5. Real inline DM repro (runs against real `dmrun` binary if built in workspace, and BYOND if installed).
    if tc["dmrun"]["available"] == true {
        let (st, repro) = http_json(
            "POST",
            &format!("{base}/api/v1/dev/repro"),
            tok,
            &[],
            Some(&json!({
                "code": "world.log << 1 + 2",
                "vs_byond": true,
                "ticks": 2
            })),
        );
        assert_eq!(st, 200, "{repro}");
        assert_eq!(repro["ok"], true, "{repro}");
        assert_eq!(repro["dmrun_log"], "3\n");
        if repro["byond_available"] == true {
            assert_eq!(repro["byond_log"], "3\n");
            assert_eq!(repro["match"], true);
        }
    }

    drop(handle);

    // 6. Built-in `dmrun-atelier` + real Codex-built `studio/dist/` full-stack E2E check!
    let repo_root = workspace_root_dir();
    let built_in = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: tmp.path().join("builtin-atelier"),
        workspace_root: repo_root.clone(),
        web_dir: repo_root.join("studio/dist"),
        no_auth: true,
        atelier_handler: None,
        ..Default::default()
    })
    .unwrap();
    let abase = built_in.base_url();

    // Real Codex-built SPA & artwork served directly over HTTP 200.
    let (st, ctype, idx) = http_raw("GET", &format!("{abase}/"), &[], None);
    assert_eq!(st, 200);
    assert!(ctype.contains("text/html"));
    assert!(idx.contains("app.js"));
    let (st, ctype, _) = http_raw("GET", &format!("{abase}/app.js"), &[], None);
    assert_eq!(st, 200);
    assert!(ctype.contains("javascript"));
    let (st, ctype, _) = http_raw("GET", &format!("{abase}/assets/dmrun-studio-mark.svg"), &[], None);
    assert_eq!(st, 200);
    assert!(ctype.contains("image/svg+xml"));
    // Unversioned favicon/assets must not be marked immutable; versioned `?v=` requests may be immutable.
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(10)).build();
    let unversioned_resp = agent
        .get(&format!("{abase}/assets/dmrun-studio-mark.svg"))
        .call()
        .unwrap();
    assert_eq!(unversioned_resp.header("Cache-Control"), Some("no-cache"));
    let versioned_resp = agent
        .get(&format!("{abase}/assets/dmrun-studio-mark.svg?v=64b5b8f4e4"))
        .call()
        .unwrap();
    assert_eq!(
        versioned_resp.header("Cache-Control"),
        Some("public, max-age=31536000, immutable")
    );

    // Real DMI inspection over HTTP against repo's `tests/native/live_qa_world/sprites.dmi`.
    let (st, tree) = http_json(
        "GET",
        &format!("{abase}/api/v1/atelier/dmi/tree?q=sprites.dmi"),
        None,
        &[],
        None,
    );
    assert_eq!(st, 200, "{tree}");
    assert!(tree["files"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["path"] == "tests/native/live_qa_world/sprites.dmi"));

    let (st, meta) = http_json(
        "GET",
        &format!("{abase}/api/v1/atelier/dmi/meta?path=tests/native/live_qa_world/sprites.dmi"),
        None,
        &[],
        None,
    );
    assert_eq!(st, 200, "{meta}");
    assert_eq!(meta["width"], 32);
    assert_eq!(meta["height"], 32);
    assert!(meta["states"].as_array().unwrap().len() >= 5);

    // Real DMM map inspection over HTTP against repo's `tests/diff/map_startup.dmm`.
    let (st, dmm) = http_json(
        "GET",
        &format!("{abase}/api/v1/atelier/dmm/summary?path=tests/diff/map_startup.dmm&z=1"),
        None,
        &[],
        None,
    );
    assert_eq!(st, 200, "{dmm}");
    assert!(dmm["width"].as_u64().unwrap() >= 1);
    assert!(!dmm["minimap_png_base64"].as_str().unwrap_or("").is_empty());

    // Path traversal strictly blocked with 403.
    let (st, _) = http_json(
        "GET",
        &format!("{abase}/api/v1/atelier/dmi/meta?path=../../etc/passwd"),
        None,
        &[],
        None,
    );
    assert_eq!(st, 403);
}

#[test]
fn webhook_push_triggers_round_end_deploy_and_structured_config_entries_save() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("origin.git");
    let seed = tmp.path().join("seed");
    fs::create_dir_all(&bare).unwrap();
    fs::create_dir_all(&seed).unwrap();

    git_in(&bare, &["init", "--bare"]);
    git_in(&seed, &["init"]);
    fs::create_dir_all(seed.join("config")).unwrap();
    fs::write(seed.join("tgstation.dme"), "/world/New()\n\t..()\n").unwrap();
    fs::write(
        seed.join("config/game_options.txt"),
        "# Options\nROUND_DURATION 90\nDYNAMIC_MODE true\n",
    )
    .unwrap();
    fs::write(seed.join("dmrun.json"), "{\"defines\":[\"CBT\"]}\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "v1"]);
    let bare_url = format!("file://{}", bare.display());
    git_in(&seed, &["remote", "add", "origin", &bare_url]);
    git_in(&seed, &["push", "origin", "master"]);

    // Mock `dmrun` that succeeds immediately on prewarm and stays alive on normal run.
    let mock_dmrun = tmp.path().join("mock-dmrun-deploy.sh");
    fs::write(
        &mock_dmrun,
        "#!/usr/bin/env sh\n\
         if [ \"$1\" = prewarm ]; then\n\
           if [ -f \"$0.fail\" ]; then exit 42; fi\n\
           echo \"prewarm ok\"\n\
           exit 0\n\
         fi\n\
         trap 'exit 0' TERM INT\n\
         sleep 30\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&mock_dmrun, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let handle = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: tmp.path().join("studio-webhook-deploy"),
        workspace_root: workspace_root_dir(),
        token: Some("wh-tok".into()),
        dmrun_bin: Some(mock_dmrun),
        ..Default::default()
    })
    .unwrap();
    let base = handle.base_url();
    let tok = Some("wh-tok");

    let (st, created) = http_json(
        "POST",
        &format!("{base}/api/v1/instances"),
        tok,
        &[],
        Some(&json!({
            "id": "deploy-inst",
            "name": "Deploy Station",
            // Keep prewarm enabled with a fixture-specific cache directory.
            // The shell fixture needs its adjacent .fail marker. The private
            // namespace is tested with a real binary in studio-offline.mjs.
            "extra_env": {"DMRUN_CACHE_DIR": tmp.path().join("mock-cache")},
            "repo_url": bare_url,
            "branch": "master",
            "auto_deploy_mode": "round_end",
            "http_port": 18399
        })),
    );
    assert_eq!(st, 201, "{created}");
    let secret = created["instance"]["webhook_secret"]
        .as_str()
        .unwrap()
        .to_string();

    // First sync & start the instance.
    let (st, _) = http_json(
        "POST",
        &format!("{base}/api/v1/instances/deploy-inst/git/sync"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200);
    let (st, _) = http_json(
        "POST",
        &format!("{base}/api/v1/instances/deploy-inst/start"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200);

    // A failed prewarm must not activate or queue the newly synced tree.
    let fail_marker = tmp.path().join("mock-dmrun-deploy.sh.fail");
    fs::write(&fail_marker, "").unwrap();
    for mode in ["round_end", "immediate"] {
        let (st, err) = http_json(
            "POST",
            &format!("{base}/api/v1/instances/deploy-inst/deploy"),
            tok,
            &[],
            Some(&json!({"mode": mode})),
        );
        assert_eq!(st, 400, "{err}");
        assert!(err.to_string().contains("prewarm failed"), "{err}");
        assert!(err.to_string().contains("exited with code 42"), "{err}");
    }
    fs::remove_file(fail_marker).unwrap();

    // Push a new commit to origin master.
    fs::write(seed.join("new_patch.dm"), "// hotfix\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "v2"]);
    let c2 = git_in(&seed, &["rev-parse", "HEAD"]);
    git_in(&seed, &["push", "origin", "master"]);

    // Fire signed GitHub `push` webhook -> triggers sync + prewarm + arm_upgrade (`pending_deploy=true`)!
    let push_payload = format!(r#"{{"ref":"refs/heads/master","after":"{c2}"}}"#);
    let sig = sign_github_webhook(&secret, push_payload.as_bytes());
    let (st, _, resp_txt) = http_raw(
        "POST",
        &format!("{base}/api/v1/webhooks/github/deploy-inst"),
        &[
            ("X-GitHub-Event", "push"),
            ("X-Hub-Signature-256", &sig),
            ("Content-Type", "application/json"),
        ],
        Some(push_payload.as_bytes()),
    );
    assert_eq!(st, 200, "{resp_txt}");
    let reply: Value = serde_json::from_str(&resp_txt).unwrap();
    assert_eq!(reply["action"], "deployed");
    assert_eq!(reply["deploy"]["mode"], "round_end");
    assert_eq!(reply["deploy"]["sync"]["commit"], c2);
    assert_eq!(reply["deploy"]["prewarm"]["ok"], true);
    assert_eq!(reply["deploy"]["arm_upgrade"]["pending_deploy"], true);

    // An unchanged pull preserves the plan. A later broken candidate cannot
    // inherit it, even when the first deploy was armed successfully.
    let instance = format!("{base}/api/v1/instances/deploy-inst");
    let (st, _) = http_json("POST", &format!("{instance}/git/sync"), tok, &[], None);
    assert_eq!(st, 200);
    let (_, before) = http_json("GET", &instance, tok, &[], None);
    let before = &before["instance"]["runtime"];
    assert_eq!(before["pending_deploy"], true);
    assert!(before["pid"].is_number());
    fs::write(seed.join("new_patch.dm"), "#error broken candidate\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "v3"]);
    let c3 = git_in(&seed, &["rev-parse", "HEAD"]);
    git_in(&seed, &["push", "origin", "master"]);
    fs::write(tmp.path().join("mock-dmrun-deploy.sh.fail"), "").unwrap();
    let (st, err) = http_json(
        "POST", &format!("{instance}/deploy"), tok, &[], Some(&json!({"mode":"round_end"})),
    );
    assert_eq!(st, 400, "{err}");
    assert!(err.to_string().contains("prewarm failed"), "{err}");
    let (_, after) = http_json("GET", &instance, tok, &[], None);
    let after = &after["instance"]["runtime"];
    assert_eq!(after["git_commit"], before["git_commit"]);
    assert_ne!(after["git_commit"], c3);
    assert_eq!(after["deployment"]["candidate_commit"], c3);
    assert_eq!(after["deployment"]["blocked"], "prewarm_failed");
    let live = tmp.path().join("studio-webhook-deploy/instances/deploy-inst/repo");
    assert!(!live.join("new_patch.dm").exists());
    assert_eq!(git_in(&live, &["rev-parse", "HEAD"]), before["git_commit"]);
    assert_eq!(after["pid"], before["pid"]);
    assert_eq!(after["pending_deploy"], false);

    // Verify structured `entries` save works for SS13 config AND `dmrun.json`.
    let (st, saved_entries) = http_json(
        "PUT",
        &format!("{base}/api/v1/instances/deploy-inst/configs/file"),
        tok,
        &[],
        Some(&json!({
            "path": "config/game_options.txt",
            "entries": [
                { "line": 1, "key": "", "value": "", "comment": "Updated Options", "kind": "comment" },
                { "line": 2, "key": "ROUND_DURATION", "value": "120", "comment": "", "kind": "number" },
                { "line": 3, "key": "DYNAMIC_MODE", "value": "false", "comment": "", "kind": "bool" }
            ]
        })),
    );
    assert_eq!(st, 200, "{saved_entries}");
    assert!(saved_entries["raw"]
        .as_str()
        .unwrap()
        .contains("ROUND_DURATION 120"));
    assert!(saved_entries["diff"]
        .as_str()
        .unwrap()
        .contains("-ROUND_DURATION 90"));

    // Invalid JSON rejected when saving dmrun.json.
    let (st, _) = http_json(
        "PUT",
        &format!("{base}/api/v1/instances/deploy-inst/configs/file"),
        tok,
        &[],
        Some(&json!({
            "path": "dmrun.json",
            "raw": "{not valid json"
        })),
    );
    assert_eq!(st, 400);

    let (st, _) = http_json(
        "POST",
        &format!("{base}/api/v1/instances/deploy-inst/stop"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200);
}

#[test]
fn workspace_replay_discovery_and_verification_boundary() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("workspace");
    fs::create_dir_all(root.join("data/replays")).unwrap();
    fs::write(root.join("data/replays/a.dmrec"), b"unfinished").unwrap();
    let mut recording = b"DMRREC1\0\x01\0\0\0\x02\0\0\0".to_vec();
    let header = br#"{"round_id":"R-3","map_name":"Delta","world_name":"Studio"}"#;
    recording.extend_from_slice(&(header.len() as u32).to_le_bytes());
    recording.extend_from_slice(header);
    let pending = root.join("data/replays/.pending");
    let recovered = root.join("data/replays/.recovered");
    fs::create_dir(&pending).unwrap();
    fs::create_dir(&recovered).unwrap();
    fs::write(pending.join("c.dmrec.partial"), &recording).unwrap();
    fs::write(pending.join("broken.dmrec.partial"), b"DMR").unwrap();
    fs::write(pending.join("ignore.dmrec"), &recording).unwrap();
    fs::write(recovered.join("ignore.dmrec.partial"), &recording).unwrap();
    let offset = recording.len() as u64;
    let index = br#"{"total_ticks":80,"duration_ms":4000,"markers":[{}],"mobs":[]}"#;
    recording.extend_from_slice(index);
    recording.extend_from_slice(&offset.to_le_bytes());
    recording.extend_from_slice(&(index.len() as u32).to_le_bytes());
    recording.extend_from_slice(b"DMRIDX1\0");
    recording.extend_from_slice(&[0; 32]);
    fs::write(recovered.join("r.recovered.dmrec"), &recording).unwrap();
    fs::write(root.join("data/replays/b.dmrec"), recording).unwrap();
    fs::write(root.join("b.dmreplay"), b"DMRPLAY1\x01\0\0\0").unwrap();
    fs::write(tmp.path().join("outside.dmreplay"), b"outside").unwrap();
    fs::create_dir(root.join("dir.dmreplay")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(tmp.path(), root.join("link")).unwrap();
        symlink(&pending, root.join(".pending")).unwrap();
        symlink(tmp.path().join("outside.dmreplay"), pending.join("escape.dmrec.partial")).unwrap();
        symlink(
            tmp.path().join("outside.dmreplay"),
            root.join("escape.dmreplay"),
        )
        .unwrap();
    }
    let handle = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: tmp.path().join("state"),
        workspace_root: root.clone(),
        ..Default::default()
    })
    .unwrap();
    let url = format!("{}/api/v1/dev/replays", handle.base_url());
    let token = handle.token();
    assert_eq!(http_json("GET", &url, None, &[], None).0, 401);
    let (status, body) = http_json("GET", &url, token, &[], None);
    assert_eq!(status, 200);
    let items = body["replays"].as_array().unwrap();
    assert_eq!(items.len(), 6, "{body}");
    assert_eq!(items[0]["format"], "DMRPLAY1");
    assert_eq!(items[0]["version"], 1);
    assert_eq!(items[0]["status"], "final");
    let item = |path: &str| items.iter().find(|r| r["path"] == path).unwrap();
    let broken = item("data/replays/.pending/broken.dmrec.partial");
    assert_eq!(broken["status"], "partial");
    assert_eq!(broken["size_bytes"], 3);
    assert!(broken["error"].is_string());
    let partial = item("data/replays/.pending/c.dmrec.partial");
    assert_eq!(partial["status"], "partial");
    assert_eq!(partial["kind"], "visual");
    assert_eq!(partial["size_bytes"], offset);
    assert_eq!(partial["round_id"], "R-3");
    assert_eq!(partial["map_name"], "Delta");
    assert!(partial.get("error").is_none() && partial.get("duration_ms").is_none());
    assert!(item("data/replays/a.dmrec")["error"].is_string());
    for (name, status) in [
        ("data/replays/b.dmrec", "final"),
        ("data/replays/.recovered/r.recovered.dmrec", "recovered"),
    ] {
        let r = item(name);
        assert_eq!(r["status"], status);
        assert_eq!(r["format"], "DMRREC1");
        assert_eq!(r["round_id"], "R-3");
        assert_eq!(r["markers_count"], 1);
        assert_eq!(r["duration_ms"], 4000);
    }
    for path in [
        "../outside.dmreplay",
        "data/../b.dmreplay",
        "..\\outside.dmreplay",
        root.join("b.dmreplay").to_str().unwrap(),
        "data/replays/a.dmrec",
        "data/replays/.pending/c.dmrec.partial",
        "data/replays/.recovered/r.recovered.dmrec",
        "dir.dmreplay",
        "escape.dmreplay",
        "link/outside.dmreplay",
        "",
    ] {
        let (status, result) = http_json(
            "POST",
            &format!("{url}/verify"),
            token,
            &[],
            Some(&json!({"path":path})),
        );
        assert_eq!(status, 400, "{path}: {result}");
    }
}

#[cfg(unix)]
#[test]
fn verify_uses_exact_argv_and_reports_both_outcomes() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("verifier");
    fs::write(
        &bin,
        r#"#!/bin/sh
[ "$#" = 3 ] && [ "$1" = --replay ] && [ "$3" = --replay-verify ] || exit 9
case "$2" in
  "$PWD/pass file.dmreplay") echo verified ;;
  "$PWD/fail.dmreplay") echo mismatch >&2; exit 2 ;;
  *) exit 10 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    let handle = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: tmp.path().join("state"),
        workspace_root: tmp.path().into(),
        dmrun_bin: Some(bin),
        ..Default::default()
    })
    .unwrap();
    for (path, code) in [("pass file.dmreplay", 0), ("fail.dmreplay", 2)] {
        fs::write(tmp.path().join(path), b"DMRPLAY1\x01\0\0\0").unwrap();
        let (status, out) = http_json(
            "POST",
            &format!("{}/api/v1/dev/replays/verify", handle.base_url()),
            handle.token(),
            &[],
            Some(&json!({"path":path})),
        );
        assert_eq!(status, 200);
        assert_eq!(out["exit_code"], code, "{out}");
        assert_eq!(out["passed"], code == 0);
        assert_eq!(out["timed_out"], false);
        if code == 0 {
            assert_eq!(out["stdout"], "verified\n");
        } else {
            assert_eq!(out["stderr"], "mismatch\n");
        }
    }
}

#[test]
fn managed_round_proxy_routes_use_instance_auth_and_handle_legacy_servers() {
    let tmp = tempfile::tempdir().unwrap();
    let admin = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let port = admin.server_addr().to_ip().unwrap().port();
    let handle = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: tmp.path().into(),
        ..Default::default()
    })
    .unwrap();
    let base = format!("{}/api/v1/instances", handle.base_url());
    let token = handle.token();
    let (status, created) = http_json(
        "POST",
        &base,
        token,
        &[],
        Some(&json!({
            "id":"rounds", "name":"Rounds", "http_port":port, "bind_addr":"0.0.0.0", "admin_token":"secret",
        })),
    );
    assert_eq!(status, 201, "{created}");
    let routes = [
        ("GET", "replay/status", "/admin/replay/status", 200),
        ("POST", "replay/start", "/admin/replay/start", 200),
        ("POST", "replay/bookmark", "/admin/replay/bookmark", 200),
        ("POST", "replay/stop", "/admin/replay/stop", 200),
        ("POST", "replay/recover", "/admin/replay/recover", 200),
        ("GET", "incidents", "/admin/incidents", 200),
        ("GET", "incidents/lag_1-42", "/admin/incidents/lag_1-42", 200),
        ("POST", "incidents/capture", "/admin/incidents/capture", 202),
        ("GET", "incidents", "/admin/incidents", 404),
        ("POST", "incidents/capture", "/admin/incidents/capture", 404),
        ("POST", "replay/recover", "/admin/replay/recover", 404),
        ("GET", "replays", "/api/replays", 200),
        (
            "POST",
            "prewarm-next-round",
            "/admin/prewarm-next-round",
            200,
        ),
        ("GET", "replay/status", "/admin/replay/status", 404),
        (
            "POST",
            "prewarm-next-round",
            "/admin/prewarm-next-round",
            401,
        ),
    ];
    let worker = thread::spawn(move || {
        for (method, _, expected, code) in routes {
            let mut req = admin.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            assert_eq!(req.url(), expected);
            assert_eq!(req.method().as_str(), method);
            assert!(req
                .headers()
                .iter()
                .any(|h| h.field.equiv("Authorization") && h.value.as_str() == "Bearer secret"));
            if expected.ends_with("bookmark") {
                let body: Value = serde_json::from_reader(req.as_reader()).unwrap();
                assert_eq!(body, json!({"label":"Arrival"}));
            }
            let body = if code == 200 || code == 202 {
                r#"{"ok":true,"forwarded":true}"#
            } else {
                "legacy"
            };
            req.respond(tiny_http::Response::from_string(body).with_status_code(code))
                .unwrap();
        }
    });
    for (method, route, _, code) in routes {
        let body = route
            .ends_with("bookmark")
            .then(|| json!({"label":"Arrival"}));
        let (status, out) = http_json(
            method,
            &format!("{base}/rounds/{route}?target=ignored"),
            token,
            &[],
            body.as_ref(),
        );
        assert_eq!(
            status,
            if code == 401 { 403 } else { code },
            "{route}: {out}"
        );
        match status {
            404 => assert_eq!(out["unsupported"], true),
            403 => assert!(out["error"].is_string()),
            _ => assert_eq!(out["forwarded"], true),
        }
    }
    worker.join().unwrap();
    for (method, route, code) in [
        ("GET", "incidents/capture", 405),
        ("POST", "incidents", 405),
        ("POST", "incidents/test", 405),
        ("GET", "replay/recover", 405),
        ("GET", "incidents/x%2Fy", 400),
        ("GET", "incidents/%2e%2e%2fstatus", 400),
        ("GET", "incidents/a..b", 400),
        ("GET", "incidents/x/extra", 404),
    ] {
        let url = format!("{base}/rounds/{route}");
        assert_eq!(http_json(method, &url, token, &[], None).0, code, "{route}");
    }
    assert_eq!(
        http_json(
            "GET",
            &format!("{base}/rounds/replay/start"),
            token,
            &[],
            None
        )
        .0,
        405
    );
}

#[test]
fn rbac_multi_token_secret_redaction_audit_and_live_ops_external_attach() {
    let data = tempfile::tempdir().unwrap();
    let game_dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(game_dir.path().join("config")).unwrap();
    fs::write(game_dir.path().join("config/config.txt"), "SERVERNAME Old\n").unwrap();
    fs::write(game_dir.path().join("config/dbconfig.txt"), "PASSWORD supersecret\n").unwrap();

    // Spawn a mock loopback game server handling telemetry, players, VV, profiler, reboot, arm-upgrade, snapshot.
    let upstream = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let upstream_port = upstream.server_addr().to_ip().unwrap().port();
    let stop_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop_flag);
    let worker = thread::spawn(move || {
        while !stop_bg.load(std::sync::atomic::Ordering::Relaxed) {
            let Ok(Some(mut req)) = upstream.recv_timeout(Duration::from_millis(50)) else {
                continue;
            };
            let url = req.url().to_string();
            let auth = req
                .headers()
                .iter()
                .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case("Authorization"))
                .map(|h| h.value.as_str().to_string());
            let mut body_str = String::new();
            let _ = req.as_reader().read_to_string(&mut body_str);

            if url == "/healthz" {
                let _ = req.respond(tiny_http::Response::from_string(
                    r#"{"ok":true,"uptime_secs":42.5,"boot":7}"#,
                ));
                continue;
            }
            if url == "/readyz" {
                let _ = req.respond(tiny_http::Response::from_string(
                    r#"{"ready":true,"phase":"ready","players":3,"tick":120,"tick_lag_ms":4.2}"#,
                ));
                continue;
            }
            if url == "/status" {
                let _ = req.respond(tiny_http::Response::from_string(
                    r#"{"players":3,"world_name":"TianGuan Test"}"#,
                ));
                continue;
            }
            if url.starts_with("/admin/") {
                assert_eq!(
                    auth.as_deref(),
                    Some("Bearer inst-secret-999"),
                    "missing admin bearer on {url}"
                );
                let resp = match url.as_str() {
                    "/admin/map/clients" => json!({
                        "ok": true,
                        "clients": [{"ckey":"alice","key":"Alice","mob_id":42,"mob_name":"Alice Tester","x":10,"y":20,"z":1}]
                    }),
                    "/admin/vv/obj?id=42" => json!({"ok": true, "id": 42, "type": "/mob/living", "vars": {"health": "100"}}),
                    "/admin/vv/set" => json!({"ok": true, "updated": true, "body": body_str}),
                    "/admin/vv/tile?x=10&y=20&z=1" => json!({"ok": true, "turf": {"id": 9, "type": "/turf/open"}}),
                    "/admin/profile/status" => json!({"ok": true, "active": false}),
                    "/admin/profile/start" => json!({"ok": true, "active": true}),
                    "/admin/profile/stop?format=json" => json!({"ok": true, "ticks": {"count": 10, "mean_ms": 2.5}}),
                    "/admin/reboot" => json!({"ok": true, "rebooting": true}),
                    "/admin/arm-upgrade" => json!({"ok": true, "armed": true}),
                    "/admin/map/snapshot/save" => json!({"ok": true, "saved": true}),
                    "/admin/map/snapshot/restore" => json!({"ok": true, "restored": true}),
                    _ => json!({"ok": false, "error": "unexpected"}),
                };
                let _ = req.respond(
                    tiny_http::Response::from_string(resp.to_string()).with_status_code(200),
                );
                continue;
            }
            let _ = req.respond(tiny_http::Response::empty(404));
        }
    });

    let studio = spawn_for_test(StudioConfig {
        bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
        http_port: 0,
        data_dir: data.path().to_path_buf(),
        workspace_root: game_dir.path().to_path_buf(),
        web_dir: workspace_root_dir().join("studio/dist"),
        token: Some("master-root-secret".into()),
        no_auth: false,
        dmrun_bin: None,
        atelier_handler: None,
        ..Default::default()
    })
    .unwrap();
    let api = format!("{}/api/v1", studio.base_url());
    let root_tok = Some("master-root-secret");

    // 1. Owner creates an external_managed instance + a second instance for scope testing.
    let (st, created) = http_json(
        "POST",
        &format!("{api}/instances"),
        root_tok,
        &[],
        Some(&json!({
            "id": "prod1",
            "name": "Production 1",
            "http_port": upstream_port,
            "worktree_dir": game_dir.path().to_string_lossy(),
            "admin_token": "inst-secret-999",
            "webhook_secret": "wh-secret-999",
            "external_managed": true,
            "systemd_unit": "dmrun-tianguan.service",
            "extra_env": {"DMRUN_RESEND_API_KEY": "re_secret", "PUBLIC_TAG": "CN"}
        })),
    );
    assert_eq!(st, 201, "{created}");
    assert_eq!(created["instance"]["external_managed"], true);

    let (st, _) = http_json(
        "POST",
        &format!("{api}/instances"),
        root_tok,
        &[],
        Some(&json!({"id": "staging2", "name": "Staging 2", "http_port": 8499})),
    );
    assert_eq!(st, 201);

    // Verify /api/v1/studio/info returns owner principal.
    let (st, info) = http_json("GET", &format!("{api}/studio/info"), root_tok, &[], None);
    assert_eq!(st, 200);
    assert_eq!(info["info"]["principal"]["role"], "owner");
    assert_eq!(info["info"]["principal"]["is_root"], true);

    // 2. External managed guards: start/stop/restart blocked, while arm-upgrade & reboot & live ops proxy cleanly!
    let (st, err) = http_json("POST", &format!("{api}/instances/prod1/start"), root_tok, &[], None);
    assert_eq!(st, 400);
    assert!(err["error"].as_str().unwrap_or("").contains("externally managed"));

    let (st, pl) = http_json("GET", &format!("{api}/instances/prod1/players"), root_tok, &[], None);
    assert_eq!(st, 200, "{pl}");
    assert_eq!(pl["clients"][0]["ckey"], "alice");

    let (st, arm) = http_json("POST", &format!("{api}/instances/prod1/arm-upgrade"), root_tok, &[], None);
    assert_eq!(st, 200, "{arm}");
    assert_eq!(arm["armed"], true);

    let (st, reb) = http_json("POST", &format!("{api}/instances/prod1/reboot"), root_tok, &[], None);
    assert_eq!(st, 200, "{reb}");
    assert_eq!(reb["rebooting"], true);

    let (st, snap) = http_json(
        "POST",
        &format!("{api}/instances/prod1/snapshot/save"),
        root_tok,
        &[],
        Some(&json!({"name": "pre-event"})),
    );
    assert_eq!(st, 200, "{snap}");

    let (st, prof) = http_json("POST", &format!("{api}/instances/prod1/profile/start"), root_tok, &[], Some(&json!({"max_ticks": 10})));
    assert_eq!(st, 200, "{prof}");
    let (st, prof_out) = http_json("POST", &format!("{api}/instances/prod1/profile/stop"), root_tok, &[], Some(&json!({"format": "json"})));
    assert_eq!(st, 200, "{prof_out}");
    assert_eq!(prof_out["ticks"]["count"], 10);

    // Config save creates backup -> preview & 1-click restore works!
    let (st, saved) = http_json(
        "PUT",
        &format!("{api}/instances/prod1/configs/file"),
        root_tok,
        &[],
        Some(&json!({"path": "config/config.txt", "raw": "SERVERNAME New\n"})),
    );
    assert_eq!(st, 200, "{saved}");
    let (st, bks) = http_json("GET", &format!("{api}/instances/prod1/configs/backups"), root_tok, &[], None);
    assert_eq!(st, 200);
    let bk_name = bks["backups"][0]["name"].as_str().unwrap().to_string();
    assert_eq!(bks["backups"][0]["target_path"], "config/config.txt");

    let (st, preview) = http_json(
        "GET",
        &format!("{api}/instances/prod1/configs/backups/read?name={bk_name}"),
        root_tok,
        &[],
        None,
    );
    assert_eq!(st, 200, "{preview}");
    assert_eq!(preview["raw"], "SERVERNAME Old\n");

    let (st, restored) = http_json(
        "POST",
        &format!("{api}/instances/prod1/configs/backups/restore"),
        root_tok,
        &[],
        Some(&json!({"name": bk_name})),
    );
    assert_eq!(st, 200, "{restored}");
    assert_eq!(fs::read_to_string(game_dir.path().join("config/config.txt")).unwrap(), "SERVERNAME Old\n");

    // 3. Issue scoped tokens for operator, moderator, developer, viewer.
    let issue = |label: &str, role: &str, scope: Vec<&str>| -> (String, String) {
        let (s, body) = http_json(
            "POST",
            &format!("{api}/access/tokens"),
            root_tok,
            &[],
            Some(&json!({"label": label, "role": role, "allowed_instances": scope})),
        );
        assert_eq!(s, 201, "issue {role}: {body}");
        (
            body["token"].as_str().unwrap().to_string(),
            body["record"]["id"].as_str().unwrap().to_string(),
        )
    };
    let (op_tok, op_id) = issue("CoHost", "operator", vec!["prod1"]);
    let (mod_tok, mod_id) = issue("ModTeam", "moderator", vec!["prod1"]);
    let (dev_tok, _) = issue("DevTeam", "developer", vec!["prod1"]);
    let (view_tok, _) = issue("Viewer", "viewer", vec!["prod1"]);

    // Secret redaction & instance scoping for non-owner roles!
    let (st, op_list) = http_json("GET", &format!("{api}/instances"), Some(&op_tok), &[], None);
    assert_eq!(st, 200);
    assert_eq!(op_list["instances"].as_array().unwrap().len(), 1);
    assert_eq!(op_list["instances"][0]["id"], "prod1");
    assert_eq!(op_list["instances"][0]["admin_token"], "");
    assert_eq!(op_list["instances"][0]["webhook_secret"], "");
    assert_eq!(op_list["instances"][0]["extra_env"]["DMRUN_RESEND_API_KEY"], "<redacted>");
    assert_eq!(op_list["instances"][0]["extra_env"]["PUBLIC_TAG"], "CN");

    // Operator cannot access staging2 (out of scope), cannot manage tokens, cannot delete instance, cannot modify admin_token!
    assert_eq!(http_json("GET", &format!("{api}/instances/staging2"), Some(&op_tok), &[], None).0, 403);
    assert_eq!(http_json("GET", &format!("{api}/access/tokens"), Some(&op_tok), &[], None).0, 403);
    assert_eq!(http_json("DELETE", &format!("{api}/instances/prod1"), Some(&op_tok), &[], None).0, 403);
    assert_eq!(
        http_json("PUT", &format!("{api}/instances/prod1"), Some(&op_tok), &[], Some(&json!({"admin_token": "hijack"}))).0,
        403
    );
    // Operator CAN edit VV, reboot, and view scoped audit log.
    assert_eq!(
        http_json("POST", &format!("{api}/instances/prod1/vv/set"), Some(&op_tok), &[], Some(&json!({"id":42,"key":"health","value":"100"}))).0,
        200
    );
    assert_eq!(http_json("GET", &format!("{api}/access/audit"), Some(&op_tok), &[], None).0, 200);

    // Moderator: CAN view players & read-only VV, CANNOT edit VV, CANNOT reboot, CANNOT read configs, CANNOT delete replays!
    assert_eq!(http_json("GET", &format!("{api}/instances/prod1/players"), Some(&mod_tok), &[], None).0, 200);
    assert_eq!(http_json("GET", &format!("{api}/instances/prod1/vv/obj?id=42"), Some(&mod_tok), &[], None).0, 200);
    assert_eq!(http_json("GET", &format!("{api}/instances/prod1/vv/tile?x=10&y=20&z=1"), Some(&mod_tok), &[], None).0, 200);
    assert_eq!(
        http_json("POST", &format!("{api}/instances/prod1/vv/set"), Some(&mod_tok), &[], Some(&json!({"id":42,"key":"health","value":"0"}))).0,
        403
    );
    assert_eq!(http_json("POST", &format!("{api}/instances/prod1/reboot"), Some(&mod_tok), &[], None).0, 403);
    assert_eq!(http_json("GET", &format!("{api}/instances/prod1/configs"), Some(&mod_tok), &[], None).0, 403);
    assert_eq!(http_json("POST", &format!("{api}/instances/prod1/replay/delete"), Some(&mod_tok), &[], Some(&json!({"id":"r1"}))).0, 403);

    // Developer: CAN use profiler & read non-secret configs, CANNOT read dbconfig.txt or reboot!
    assert_eq!(http_json("GET", &format!("{api}/instances/prod1/profile/status"), Some(&dev_tok), &[], None).0, 200);
    assert_eq!(http_json("GET", &format!("{api}/instances/prod1/configs/file?path=config/config.txt"), Some(&dev_tok), &[], None).0, 200);
    assert_eq!(http_json("GET", &format!("{api}/instances/prod1/configs/file?path=config/dbconfig.txt"), Some(&dev_tok), &[], None).0, 403);
    assert_eq!(http_json("POST", &format!("{api}/instances/prod1/reboot"), Some(&dev_tok), &[], None).0, 403);

    // Viewer: CAN view instances & players, CANNOT inspect VV, capture incidents, or mutate anything!
    assert_eq!(http_json("GET", &format!("{api}/instances/prod1/players"), Some(&view_tok), &[], None).0, 200);
    assert_eq!(http_json("GET", &format!("{api}/instances/prod1/vv/obj?id=42"), Some(&view_tok), &[], None).0, 403);
    assert_eq!(http_json("POST", &format!("{api}/instances/prod1/incidents/capture"), Some(&view_tok), &[], None).0, 403);

    // 4. Token rotate & revoke immediately take effect!
    let (st, rot) = http_json("POST", &format!("{api}/access/tokens/{op_id}/rotate"), root_tok, &[], None);
    assert_eq!(st, 200);
    let op_tok2 = rot["token"].as_str().unwrap().to_string();
    assert_eq!(http_json("GET", &format!("{api}/auth/me"), Some(&op_tok), &[], None).0, 401);
    assert_eq!(http_json("GET", &format!("{api}/auth/me"), Some(&op_tok2), &[], None).0, 200);

    assert_eq!(http_json("POST", &format!("{api}/access/tokens/{mod_id}/revoke"), root_tok, &[], None).0, 200);
    assert_eq!(http_json("GET", &format!("{api}/auth/me"), Some(&mod_tok), &[], None).0, 401);

    // 5. Audit log captured both successful mutations and 403 denials.
    let (st, audit) = http_json("GET", &format!("{api}/access/audit?limit=100"), root_tok, &[], None);
    assert_eq!(st, 200);
    let entries = audit["entries"].as_array().unwrap();
    assert!(entries.iter().any(|e| e["status"] == 403 && e["role"] == "moderator"));
    assert!(entries.iter().any(|e| e["action"].as_str().unwrap_or("").contains("access.tokens")));

    stop_flag.store(true, std::sync::atomic::Ordering::Relaxed);
    worker.join().unwrap();
}

#[test]
fn studio_self_update_detects_staged_binary_idle_and_owner_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let web_dir = tmp.path().join("web");
    fs::create_dir_all(&web_dir).unwrap();
    fs::write(web_dir.join("index.html"), "<html>ok</html>").unwrap();

    let fake_bin = tmp.path().join("dmrun-studio-bin");
    fs::write(&fake_bin, b"studio-v1").unwrap();

    // 1. Test idle auto-restart with staged binary replacement.
    let studio = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: tmp.path().join("data-idle"),
        workspace_root: tmp.path().to_path_buf(),
        web_dir: web_dir.clone(),
        token: Some("owner-secret".into()),
        self_update: dmrun_studio::self_update::SelfUpdateConfig {
            reboot_exe: Some(fake_bin.clone()),
            auto_restart_idle_secs: 1,
            auto_restart_on_round_swap: true,
            reboot_exit_code: Some(75),
            preserve_children_on_restart: None,
        },
        ..Default::default()
    })
    .unwrap();
    let api = format!("{}/api/v1", studio.base_url());
    let root_tok = Some("owner-secret");

    let (st, health) = http_json("GET", &format!("{api}/health"), None, &[], None);
    assert_eq!(st, 200, "{health}");
    assert_eq!(health["self_update"]["staged_binary_pending"], false);
    assert_eq!(health["self_update"]["mode"], "supervisor_exit");
    assert_eq!(health["self_update"]["reboot_exit_code"], 75);
    assert!(!studio.restart_requested());

    // Issue an operator token and confirm non-owner cannot trigger POST /api/v1/studio/restart.
    let (st, op) = http_json(
        "POST",
        &format!("{api}/access/tokens"),
        root_tok,
        &[],
        Some(&json!({"label": "Op", "role": "operator"})),
    );
    assert_eq!(st, 201, "{op}");
    let op_tok = op["token"].as_str().unwrap().to_string();
    assert_eq!(
        http_json("POST", &format!("{api}/studio/restart"), Some(&op_tok), &[], Some(&json!({}))).0,
        403
    );

    // Atomically replace fake_bin -> health reports staged_binary_pending = true and idle loop arms restart!
    let staged = tmp.path().join("dmrun-studio-bin.new");
    fs::write(&staged, b"studio-v2-updated-binary").unwrap();
    fs::rename(&staged, &fake_bin).unwrap();

    let (st, health2) = http_json("GET", &format!("{api}/health"), None, &[], None);
    assert_eq!(st, 200, "{health2}");
    assert_eq!(health2["self_update"]["staged_binary_pending"], true);

    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while !studio.restart_requested() {
        assert!(std::time::Instant::now() < deadline, "expected idle auto-restart to arm after staged binary replace");
        thread::sleep(Duration::from_millis(100));
    }
    let (st, info) = http_json("GET", &format!("{api}/studio/info"), root_tok, &[], None);
    assert_eq!(st, 200, "{info}");
    assert_eq!(info["info"]["self_update"]["restart_requested"], true);
    assert_eq!(info["info"]["self_update"]["restart_reason"], "idle");
    drop(studio);

    // 2. Test manual owner restart when auto-restart is disabled.
    let studio2 = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: tmp.path().join("data-manual"),
        workspace_root: tmp.path().to_path_buf(),
        web_dir,
        token: Some("owner-secret".into()),
        self_update: dmrun_studio::self_update::SelfUpdateConfig {
            reboot_exe: Some(fake_bin),
            auto_restart_idle_secs: 0,
            auto_restart_on_round_swap: false,
            reboot_exit_code: None,
            preserve_children_on_restart: None,
        },
        ..Default::default()
    })
    .unwrap();
    let api2 = format!("{}/api/v1", studio2.base_url());
    let (st, resp) = http_json(
        "POST",
        &format!("{api2}/studio/restart"),
        root_tok,
        &[],
        Some(&json!({})),
    );
    assert_eq!(st, 202, "{resp}");
    assert_eq!(resp["restarting"], true);
    assert!(studio2.restart_requested());
}

#[test]
fn workspace_readonly_blocks_atelier_disk_writes_and_reports_flag() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = tmp.path().join("ws");
    let web_dir = tmp.path().join("web");
    fs::create_dir_all(&ws).unwrap();
    fs::create_dir_all(&web_dir).unwrap();
    fs::write(web_dir.join("index.html"), "<!doctype html>").unwrap();
    let map_path = ws.join("station.dmm");
    let orig = "\"a\" = (/turf/open/space,/area/space)\n(1,1,1) = {\"\na\n\"}\n";
    fs::write(&map_path, orig).unwrap();

    let studio = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: tmp.path().join("data"),
        workspace_root: ws.clone(),
        workspace_readonly: true,
        web_dir,
        token: Some("ro-secret".into()),
        ..Default::default()
    })
    .unwrap();
    let api = format!("{}/api/v1", studio.base_url());
    let tok = Some("ro-secret");

    // 1. /studio/info advertises workspace_readonly = true.
    let (st, info) = http_json("GET", &format!("{api}/studio/info"), tok, &[], None);
    assert_eq!(st, 200, "{info}");
    assert_eq!(info["info"]["workspace_readonly"], true);

    // 2. Read-only DMM list/map still works.
    let (st, list) = http_json("GET", &format!("{api}/atelier/dmm/list"), tok, &[], None);
    assert_eq!(st, 200, "{list}");

    // 3. Disk-writing routes are blocked with 403 + workspace_readonly code.
    let (st, save_resp) = http_json(
        "POST",
        &format!("{api}/atelier/dmm/save"),
        tok,
        &[],
        Some(&json!({ "path": "station.dmm", "sha256": "00", "edits": [] })),
    );
    assert_eq!(st, 403, "{save_resp}");
    assert_eq!(save_resp["code"], "workspace_readonly");

    let (st, create_resp) = http_json(
        "POST",
        &format!("{api}/atelier/dmm/create"),
        tok,
        &[],
        Some(&json!({ "path": "new.dmm", "width": 4, "height": 4 })),
    );
    assert_eq!(st, 403, "{create_resp}");
    assert_eq!(create_resp["code"], "workspace_readonly");
    assert!(!ws.join("new.dmm").exists());
    assert_eq!(fs::read_to_string(&map_path).unwrap(), orig);
}

#[test]
fn atelier_saves_a_sprite_sheet_larger_than_one_mebibyte() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = tmp.path().join("ws");
    let web_dir = tmp.path().join("web");
    fs::create_dir_all(&ws).unwrap();
    fs::create_dir_all(&web_dir).unwrap();
    fs::write(web_dir.join("index.html"), "<!doctype html>").unwrap();
    let studio = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: tmp.path().join("data"),
        workspace_root: ws.clone(),
        web_dir,
        no_auth: true,
        ..Default::default()
    })
    .unwrap();

    let png = noise_png(640);
    let body = json!({
        "path": "large.dmi",
        "width": 640,
        "height": 640,
        "states": [{ "name": "noise", "dirs": 1, "frames": 1 }],
        "png_base64": dmrun_atelier::base64::encode(&png),
    });
    assert!(body.to_string().len() > 2 << 20);
    let (st, saved) =
        http_json("POST", &format!("{}/api/v1/atelier/dmi/save", studio.base_url()), None, &[], Some(&body));
    assert_eq!(st, 200, "{saved}");
    assert!(fs::metadata(ws.join("large.dmi")).unwrap().len() > 1 << 20);
}

fn noise_png(side: u32) -> Vec<u8> {
    let mut seed = 1u32;
    let mut rows = Vec::new();
    for _ in 0..side {
        rows.push(0);
        for _ in 0..side * 4 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            rows.push((seed >> 24) as u8);
        }
    }
    let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    zlib.write_all(&rows).unwrap();
    let mut head = [side.to_be_bytes(), side.to_be_bytes()].concat();
    head.extend([8, 6, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    for (name, data) in [(b"IHDR", head), (b"IDAT", zlib.finish().unwrap()), (b"IEND", Vec::new())] {
        let mut crc = flate2::Crc::new();
        crc.update(name);
        crc.update(&data);
        png.extend((data.len() as u32).to_be_bytes());
        png.extend(name);
        png.extend(&data);
        png.extend(crc.sum().to_be_bytes());
    }
    png
}

#[test]
fn external_managed_git_sync_webhook_preserves_config_and_triggers_hot_reload() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("origin.git");
    let seed = tmp.path().join("seed");
    let live = tmp.path().join("live-prod");
    fs::create_dir_all(&bare).unwrap();
    fs::create_dir_all(&seed).unwrap();

    // 1. Seed upstream bare repo.
    git_in(&bare, &["init", "--bare"]);
    git_in(&seed, &["init"]);
    fs::create_dir_all(seed.join("config")).unwrap();
    fs::create_dir_all(seed.join("code")).unwrap();
    fs::write(seed.join("tgstation.dme"), "/world/New()\n\t..()\n").unwrap();
    fs::write(seed.join("config/config.txt"), "SERVERNAME Default\nMAX_POP 60\n").unwrap();
    fs::write(seed.join("code/game.dm"), "// v1\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "v1"]);
    let c1 = git_in(&seed, &["rev-parse", "HEAD"]);
    let bare_url = format!("file://{}", bare.display());
    git_in(&seed, &["remote", "add", "origin", &bare_url]);
    git_in(&seed, &["push", "origin", "master"]);

    // Clone live external worktree and customize production config/config.txt.
    git_in(tmp.path(), &["clone", &bare_url, live.to_str().unwrap()]);
    let prod_cfg = "SERVERNAME TianGuan Prod\nMAX_POP 150\n";
    fs::write(live.join("config/config.txt"), prod_cfg).unwrap();

    // 2. Spin up mock loopback server recording POST /admin/hot-reload calls.
    let mock_server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let mock_port = mock_server.server_addr().to_ip().unwrap().port();
    let stop_flag = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop_flag);
    let hot_reload_hits = Arc::new(AtomicUsize::new(0));
    let hits_bg = Arc::clone(&hot_reload_hits);
    let mock_thread = thread::spawn(move || {
        while !stop_bg.load(Ordering::Relaxed) {
            let Ok(Some(mut req)) = mock_server.recv_timeout(Duration::from_millis(50)) else {
                continue;
            };
            let url = req.url().to_string();
            let method = req.method().as_str().to_string();
            let auth = req
                .headers()
                .iter()
                .find(|h| h.field.equiv("Authorization"))
                .map(|h| h.value.as_str().to_string());
            let mut body_str = String::new();
            let _ = req.as_reader().read_to_string(&mut body_str);
            if method == "POST" && url == "/admin/hot-reload" {
                assert_eq!(auth.as_deref(), Some("Bearer ext-admin-secret"));
                let parsed: Value = serde_json::from_str(&body_str).unwrap();
                assert_eq!(parsed, json!({}));
                hits_bg.fetch_add(1, Ordering::SeqCst);
                let _ = req.respond(
                    tiny_http::Response::from_string(r#"{"ok":true,"reloaded":1}"#)
                        .with_status_code(200),
                );
            } else {
                let _ = req.respond(tiny_http::Response::empty(404));
            }
        }
    });

    // 3. Spawn Studio without a local dmrun_bin (external systemd manages the game process).
    let handle = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: tmp.path().join("studio-ext"),
        workspace_root: workspace_root_dir(),
        token: Some("ext-studio-tok".into()),
        dmrun_bin: None,
        ..Default::default()
    })
    .unwrap();
    let base = handle.base_url();
    let tok = Some("ext-studio-tok");

    let (st, created) = http_json(
        "POST",
        &format!("{base}/api/v1/instances"),
        tok,
        &[],
        Some(&json!({
            "id": "ext-live",
            "name": "External Production",
            "repo_url": bare_url,
            "branch": "master",
            "worktree_dir": live.to_string_lossy(),
            "http_port": mock_port,
            "bind_addr": "127.0.0.1",
            "admin_token": "ext-admin-secret",
            "external_managed": true,
            "systemd_unit": "dmrun-tianguan.service",
            "hot_reload": true,
            "auto_pull_interval_mins": 5,
            "auto_deploy_mode": "round_end"
        })),
    );
    assert_eq!(st, 201, "{created}");
    let webhook_secret = created["instance"]["webhook_secret"]
        .as_str()
        .unwrap()
        .to_string();

    // 4. Push c2 touching code/game.dm and call POST /api/v1/instances/ext-live/git/sync.
    fs::write(seed.join("code/game.dm"), "// v2\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "v2"]);
    let c2 = git_in(&seed, &["rev-parse", "HEAD"]);
    git_in(&seed, &["push", "origin", "master"]);

    let (st, sync1) = http_json(
        "POST",
        &format!("{base}/api/v1/instances/ext-live/git/sync"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200, "{sync1}");
    assert_eq!(sync1["ok"], true);
    assert_eq!(sync1["commit"], c2);
    assert_eq!(sync1["previous_commit"], c1);
    assert_eq!(sync1["changed_files"], json!(["code/game.dm"]));
    assert_eq!(fs::read_to_string(live.join("code/game.dm")).unwrap(), "// v2\n");
    assert_eq!(fs::read_to_string(live.join("config/config.txt")).unwrap(), prod_cfg);
    assert_eq!(hot_reload_hits.load(Ordering::SeqCst), 1);

    // Instance metadata reflects synced state & logs show hot-reload trigger.
    let (st, inst) = http_json("GET", &format!("{base}/api/v1/instances/ext-live"), tok, &[], None);
    assert_eq!(st, 200, "{inst}");
    assert_eq!(inst["instance"]["runtime"]["git_commit"], c2);
    assert_eq!(inst["instance"]["runtime"]["previous_commit"], c1);
    assert_eq!(inst["instance"]["runtime"]["git_branch"], "master");
    assert_eq!(inst["instance"]["runtime"]["pull_failures"], 0);
    assert_eq!(inst["instance"]["runtime"]["deployment"]["phase"], "synced");

    let (st, logs) = http_json(
        "GET",
        &format!("{base}/api/v1/instances/ext-live/logs?tail=50"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200, "{logs}");
    assert!(
        logs["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["text"].as_str().unwrap_or("").contains("live hot-reload triggered")),
        "expected hot-reload log entry: {logs}"
    );

    // 5. Re-syncing when already up to date does NOT fire a redundant hot-reload.
    let (st, sync_noop) = http_json(
        "POST",
        &format!("{base}/api/v1/instances/ext-live/git/sync"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200, "{sync_noop}");
    assert_eq!(sync_noop["commit"], c2);
    assert_eq!(sync_noop["changed_files"], json!([]));
    assert_eq!(sync_noop["message"], "already up to date");
    assert_eq!(hot_reload_hits.load(Ordering::SeqCst), 1);

    // 6. Push c3 and trigger signed GitHub push webhook -> fast-forwards live tree + hot-reload!
    fs::write(seed.join("code/game.dm"), "// v3\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "v3"]);
    let c3 = git_in(&seed, &["rev-parse", "HEAD"]);
    git_in(&seed, &["push", "origin", "master"]);

    let push_payload = format!(r#"{{"ref":"refs/heads/master","after":"{c3}"}}"#);
    let sig = sign_github_webhook(&webhook_secret, push_payload.as_bytes());
    let (st, _, resp_txt) = http_raw(
        "POST",
        &format!("{base}/api/v1/webhooks/github/ext-live"),
        &[
            ("X-GitHub-Event", "push"),
            ("X-Hub-Signature-256", &sig),
            ("Content-Type", "application/json"),
        ],
        Some(push_payload.as_bytes()),
    );
    assert_eq!(st, 200, "{resp_txt}");
    let wh_reply: Value = serde_json::from_str(&resp_txt).unwrap();
    assert_eq!(wh_reply["action"], "deployed");
    assert_eq!(wh_reply["deploy"]["ok"], true);
    assert_eq!(wh_reply["deploy"]["sync"]["commit"], c3);
    assert!(wh_reply["deploy"]["prewarm"].is_null());
    assert!(wh_reply["deploy"]["arm_upgrade"].is_null());
    assert!(wh_reply["deploy"]["restarted_pid"].is_null());
    assert_eq!(fs::read_to_string(live.join("code/game.dm")).unwrap(), "// v3\n");
    assert_eq!(fs::read_to_string(live.join("config/config.txt")).unwrap(), prod_cfg);
    assert_eq!(hot_reload_hits.load(Ordering::SeqCst), 2);

    // 7. Explicit POST /deploy on external_managed succeeds cleanly without prewarm/arm_upgrade.
    fs::write(seed.join("code/game.dm"), "// v4\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "v4"]);
    let c4 = git_in(&seed, &["rev-parse", "HEAD"]);
    git_in(&seed, &["push", "origin", "master"]);

    let (st, dep) = http_json(
        "POST",
        &format!("{base}/api/v1/instances/ext-live/deploy"),
        tok,
        &[],
        Some(&json!({"mode": "immediate"})),
    );
    assert_eq!(st, 200, "{dep}");
    assert_eq!(dep["ok"], true);
    assert_eq!(dep["sync"]["commit"], c4);
    assert!(dep["prewarm"].is_null());
    assert!(dep["arm_upgrade"].is_null());
    assert!(dep["restarted_pid"].is_null());
    assert_eq!(hot_reload_hits.load(Ordering::SeqCst), 3);

    // 8. Dirty tracked file outside config/ is refused cleanly without clobbering local edits!
    fs::write(live.join("code/game.dm"), "// dirty local edit\n").unwrap();
    fs::write(seed.join("code/game.dm"), "// v5\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "v5"]);
    git_in(&seed, &["push", "origin", "master"]);

    let (st, dirty_err) = http_json(
        "POST",
        &format!("{base}/api/v1/instances/ext-live/git/sync"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 400, "{dirty_err}");
    assert!(
        dirty_err["error"].as_str().unwrap_or("").contains("code/game.dm"),
        "{dirty_err}"
    );
    assert_eq!(git_in(&live, &["rev-parse", "HEAD"]), c4);
    assert_eq!(
        fs::read_to_string(live.join("code/game.dm")).unwrap(),
        "// dirty local edit\n"
    );
    assert_eq!(hot_reload_hits.load(Ordering::SeqCst), 3);

    // 9. Incoming commit conflicting with locally modified config/config.txt is refused cleanly!
    git_in(&live, &["checkout", "--", "code/game.dm"]);
    fs::write(seed.join("config/config.txt"), "SERVERNAME UpstreamConflict\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "v6 config conflict"]);
    git_in(&seed, &["push", "origin", "master"]);

    let (st, cfg_err) = http_json(
        "POST",
        &format!("{base}/api/v1/instances/ext-live/git/sync"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 400, "{cfg_err}");
    assert!(
        cfg_err["error"].as_str().unwrap_or("").contains("config/config.txt"),
        "{cfg_err}"
    );
    assert_eq!(git_in(&live, &["rev-parse", "HEAD"]), c4);
    assert_eq!(fs::read_to_string(live.join("config/config.txt")).unwrap(), prod_cfg);
    assert_eq!(hot_reload_hits.load(Ordering::SeqCst), 3);

    // 10. Shut down mock server (offline): clean fast-forward still succeeds non-fatally!
    stop_flag.store(true, Ordering::Relaxed);
    mock_thread.join().unwrap();

    fs::write(seed.join("config/config.txt"), "SERVERNAME Default\nMAX_POP 60\n").unwrap();
    fs::write(seed.join("code/game.dm"), "// v7\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "v7 revert config and update code"]);
    let c7 = git_in(&seed, &["rev-parse", "HEAD"]);
    git_in(&seed, &["push", "origin", "master"]);

    let (st, sync_offline) = http_json(
        "POST",
        &format!("{base}/api/v1/instances/ext-live/git/sync"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200, "{sync_offline}");
    assert_eq!(sync_offline["commit"], c7);
    assert_eq!(fs::read_to_string(live.join("code/game.dm")).unwrap(), "// v7\n");
    assert_eq!(fs::read_to_string(live.join("config/config.txt")).unwrap(), prod_cfg);

    let (st, logs_after) = http_json(
        "GET",
        &format!("{base}/api/v1/instances/ext-live/logs?tail=50"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200, "{logs_after}");
    assert!(
        logs_after["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["text"].as_str().unwrap_or("").contains("non-fatal")),
        "expected non-fatal offline hot-reload warning in logs: {logs_after}"
    );
}

#[test]
fn platform_update_api_enforces_rbac_and_persists_policy() {
    let tmp = tempfile::tempdir().unwrap();
    let client_dir = tmp.path().join("client");
    fs::create_dir_all(client_dir.join("dist")).unwrap();
    fs::write(client_dir.join("index.html"), "<!doctype html><html>ok</html>").unwrap();
    fs::write(client_dir.join("dist/entry.js"), "console.log('v1');").unwrap();
    fs::write(client_dir.join("dist/main.js"), "console.log('main');").unwrap();
    fs::write(client_dir.join("dist/auth.js"), "console.log('auth');").unwrap();

    let handle = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: tmp.path().join("studio-data"),
        workspace_root: workspace_root_dir(),
        token: Some("owner-pu-tok".into()),
        platform_update: dmrun_studio::platform_update::PlatformUpdateConfig {
            channel: dmrun_studio::platform_update::UpdateChannel::Off,
            client_dir: Some(client_dir.clone()),
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    let base = handle.base_url();
    let owner = Some("owner-pu-tok");

    // Issue a viewer token to verify RBAC blocks mutations.
    let (st, issued) = http_json(
        "POST",
        &format!("{base}/api/v1/access/tokens"),
        owner,
        &[],
        Some(&json!({ "label": "viewer-pu", "role": "viewer" })),
    );
    assert_eq!(st, 201, "{issued}");
    let viewer_tok = issued["token"].as_str().unwrap().to_string();

    // Viewer can read status via /studio/info and /studio/platform-update.
    let (st, info) = http_json("GET", &format!("{base}/api/v1/studio/info"), Some(&viewer_tok), &[], None);
    assert_eq!(st, 200, "{info}");
    assert_eq!(info["info"]["platform_update"]["configured"], true);
    assert_eq!(info["info"]["platform_update"]["channel"], "off");
    assert_eq!(
        info["info"]["platform_update"]["targets"]["web_client"]["configured"],
        true
    );

    // Viewer gets 403 on config/check/apply/rollback mutations.
    let (st, _) = http_json(
        "PUT",
        &format!("{base}/api/v1/studio/platform-update/config"),
        Some(&viewer_tok),
        &[],
        Some(&json!({ "channel": "main" })),
    );
    assert_eq!(st, 403);
    let (st, _) = http_json(
        "POST",
        &format!("{base}/api/v1/studio/platform-update/check"),
        Some(&viewer_tok),
        &[],
        Some(&json!({})),
    );
    assert_eq!(st, 403);

    // Owner updates runtime policy; target paths remain locked to CLI config.
    let (st, updated) = http_json(
        "PUT",
        &format!("{base}/api/v1/studio/platform-update/config"),
        owner,
        &[],
        Some(&json!({
            "channel": "stable",
            "poll_interval_secs": 300,
            "auto_apply_web_client": true,
            "auto_apply_engine": false
        })),
    );
    assert_eq!(st, 200, "{updated}");
    assert_eq!(updated["platform_update"]["channel"], "stable");
    assert_eq!(updated["platform_update"]["poll_interval_secs"], 300);
    assert_eq!(updated["platform_update"]["auto_apply_web_client"], true);
    assert_eq!(updated["platform_update"]["auto_apply_engine"], false);
    assert_eq!(
        updated["platform_update"]["targets"]["web_client"]["client_dir"],
        client_dir.display().to_string()
    );

    // Rejects invalid poll_interval_secs < 30 (other than 0).
    let (st, _) = http_json(
        "PUT",
        &format!("{base}/api/v1/studio/platform-update/config"),
        owner,
        &[],
        Some(&json!({ "poll_interval_secs": 5 })),
    );
    assert_eq!(st, 400);

    // Webhook is disabled by default -> 403.
    let hook_url = format!("{base}/api/v1/webhooks/platform-update");
    let (st, _, _) = http_raw("POST", &hook_url, &[("X-GitHub-Event", "ping")], Some(b"{}"));
    assert_eq!(st, 403);

    // Viewer cannot rotate secret and never sees webhook_secret.
    let (st, _) = http_json(
        "POST",
        &format!("{base}/api/v1/studio/platform-update/rotate-webhook-secret"),
        Some(&viewer_tok),
        &[],
        Some(&json!({})),
    );
    assert_eq!(st, 403);

    // Owner switches to pure webhook trigger mode (poll=0, webhook_enabled=true).
    let (st, hook_cfg) = http_json(
        "PUT",
        &format!("{base}/api/v1/studio/platform-update/config"),
        owner,
        &[],
        Some(&json!({
            "poll_interval_secs": 0,
            "webhook_enabled": true
        })),
    );
    assert_eq!(st, 200, "{hook_cfg}");
    assert_eq!(hook_cfg["platform_update"]["poll_interval_secs"], 0);
    assert_eq!(hook_cfg["platform_update"]["webhook_enabled"], true);
    let secret = hook_cfg["platform_update"]["webhook_secret"]
        .as_str()
        .expect("owner receives auto-generated webhook secret")
        .to_string();
    assert_eq!(secret.len(), 32);

    // Viewer still sees redacted secret while webhook_enabled/configured are visible.
    let (st, v_status) = http_json(
        "GET",
        &format!("{base}/api/v1/studio/platform-update"),
        Some(&viewer_tok),
        &[],
        None,
    );
    assert_eq!(st, 200, "{v_status}");
    assert_eq!(v_status["platform_update"]["webhook_enabled"], true);
    assert_eq!(v_status["platform_update"]["webhook_secret_configured"], true);
    assert!(v_status["platform_update"]["webhook_secret"].is_null());

    // Invalid signature -> 401.
    let ping_body = br#"{"zen":"trigger-only"}"#;
    let (st, _, _) = http_raw(
        "POST",
        &hook_url,
        &[
            ("X-GitHub-Event", "ping"),
            (
                "X-Hub-Signature-256",
                "sha256=0000000000000000000000000000000000000000000000000000000000000000",
            ),
        ],
        Some(ping_body),
    );
    assert_eq!(st, 401);

    // Valid signature ping -> 200 pong.
    let sig = sign_github_webhook(&secret, ping_body);
    let (st, _, body_txt) = http_raw(
        "POST",
        &hook_url,
        &[
            ("X-GitHub-Event", "ping"),
            ("X-Hub-Signature-256", &sig),
        ],
        Some(ping_body),
    );
    assert_eq!(st, 200, "{body_txt}");
    let pong: Value = serde_json::from_str(&body_txt).unwrap();
    assert_eq!(pong["action"], "pong");

    // Ignored release action -> 200 ignored.
    let del_body = br#"{"action":"deleted"}"#;
    let del_sig = sign_github_webhook(&secret, del_body);
    let (st, _, body_txt) = http_raw(
        "POST",
        &hook_url,
        &[
            ("X-GitHub-Event", "release"),
            ("X-Hub-Signature-256", &del_sig),
        ],
        Some(del_body),
    );
    assert_eq!(st, 200, "{body_txt}");
    let del_v: Value = serde_json::from_str(&body_txt).unwrap();
    assert_eq!(del_v["action"], "ignored");

    // Rotate secret -> old signature rejected, new signature accepted.
    let (st, rot) = http_json(
        "POST",
        &format!("{base}/api/v1/studio/platform-update/rotate-webhook-secret"),
        owner,
        &[],
        Some(&json!({})),
    );
    assert_eq!(st, 200, "{rot}");
    let secret2 = rot["platform_update"]["webhook_secret"].as_str().unwrap().to_string();
    assert_ne!(secret, secret2);

    let (st, _, _) = http_raw(
        "POST",
        &hook_url,
        &[
            ("X-GitHub-Event", "ping"),
            ("X-Hub-Signature-256", &sig),
        ],
        Some(ping_body),
    );
    assert_eq!(st, 401);

    let sig2 = sign_github_webhook(&secret2, ping_body);
    let (st, _, _) = http_raw(
        "POST",
        &hook_url,
        &[
            ("X-GitHub-Event", "ping"),
            ("X-Hub-Signature-256", &sig2),
        ],
        Some(ping_body),
    );
    assert_eq!(st, 200);
}

#[cfg(unix)]
#[test]
fn build_hook_runs_before_prewarm_and_launch_and_only_owners_configure_it() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("origin.git");
    let seed = tmp.path().join("seed");
    fs::create_dir_all(&bare).unwrap();
    fs::create_dir_all(&seed).unwrap();
    git_in(&bare, &["init", "--bare"]);
    git_in(&seed, &["init"]);
    fs::write(seed.join("tgstation.dme"), "/world/New()\n\t..()\n").unwrap();
    fs::write(seed.join(".gitignore"), "out/\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "v1"]);
    let c1 = git_in(&seed, &["rev-parse", "HEAD"]);
    let bare_url = format!("file://{}", bare.display());
    git_in(&seed, &["remote", "add", "origin", &bare_url]);
    git_in(&seed, &["push", "origin", "master"]);

    let log = tmp.path().join("events.log");
    let fail = tmp.path().join("build.fail");
    let dirty = tmp.path().join("build.dirty");
    let dirty_live_fail = tmp.path().join("build.dirty-live-fail");
    let build = tmp.path().join("build.sh");
    fs::write(&build, format!(
        "#!/bin/sh\n\
         echo \"build $DMRUN_STUDIO_BUILD_STAGE $DMRUN_STUDIO_COMMIT $DMRUN_STUDIO_INSTANCE $(pwd -P)\" >> '{log}'\n\
         echo hook-output\n\
         if [ \"$DMRUN_STUDIO_BUILD_STAGE\" = live ] && [ -f '{dirty_live_fail}' ]; then\n\
           echo '// dirty live failure' >> tgstation.dme\n\
           exit 5\n\
         fi\n\
         [ -f '{fail}' ] && exit 9\n\
         mkdir -p out && echo built > out/built\n\
         [ -f '{dirty}' ] && echo '// changed' >> tgstation.dme\n\
         exit 0\n",
        log = log.display(),
        fail = fail.display(),
        dirty = dirty.display(),
        dirty_live_fail = dirty_live_fail.display(),
    )).unwrap();
    let mock_dmrun = tmp.path().join("mock-dmrun-build.sh");
    fs::write(&mock_dmrun, format!(
        "#!/bin/sh\n\
         if [ \"$1\" = deployment-protocol ]; then\n\
           echo dmrun-deploy-v1\n\
           exit 0\n\
         fi\n\
         [ -f out/built ] || exit 3\n\
         echo \"$1 $(pwd -P)\" >> '{log}'\n\
         [ \"$1\" = prewarm ] && exit 0\n\
         exec sleep 30\n",
        log = log.display(),
    )).unwrap();
    for script in [&build, &mock_dmrun] {
        fs::set_permissions(script, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let events = || fs::read_to_string(&log).unwrap_or_default();

    let data = tmp.path().join("studio-build");
    let handle = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: data.clone(),
        workspace_root: workspace_root_dir(),
        token: Some("build-owner".into()),
        dmrun_bin: Some(mock_dmrun),
        ..Default::default()
    })
    .unwrap();
    let api = format!("{}/api/v1", handle.base_url());
    let owner = Some("build-owner");
    let instance = format!("{api}/instances/builder");

    // Empty/whitespace argv[0] is rejected rather than silently shifting arguments.
    let (st, bad_cmd) = http_json("POST", &format!("{api}/instances"), owner, &[], Some(&json!({
        "id": "bad-builder",
        "name": "Bad Builder",
        "repo_url": bare_url,
        "branch": "master",
        "http_port": 18398,
        "build_command": ["", "--flag"],
    })));
    assert_eq!(st, 400, "{bad_cmd}");

    // Keep both ports distinct from the config-file and webhook tests.
    // Parallel mutations briefly bind each instance's port in check_unmanaged.
    // Meaningful empty arguments after argv[0] are preserved verbatim.
    let (st, created) = http_json("POST", &format!("{api}/instances"), owner, &[], Some(&json!({
        "id": "builder",
        "name": "Builder",
        "repo_url": bare_url,
        "branch": "master",
        "http_port": 18393,
        "extra_env": {"DMRUN_CACHE_DIR": tmp.path().join("mock-cache")},
        "build_command": [build.to_string_lossy(), "", "--secret-flag=topsecret"],
    })));
    assert_eq!(st, 201, "{created}");
    assert_eq!(
        created["instance"]["build_command"],
        json!([build.to_string_lossy(), "", "--secret-flag=topsecret"])
    );

    // Also create an instance WITHOUT build_command to verify Operator permissions remain intact there.
    let (st, plain_created) = http_json("POST", &format!("{api}/instances"), owner, &[], Some(&json!({
        "id": "plain",
        "name": "Plain",
        "repo_url": bare_url,
        "branch": "master",
        "http_port": 18394,
    })));
    assert_eq!(st, 201, "{plain_created}");

    let (st, issued) = http_json("POST", &format!("{api}/access/tokens"), owner, &[],
        Some(&json!({"label": "ops", "role": "operator", "allowed_instances": ["builder", "plain"]})));
    assert_eq!(st, 201, "{issued}");
    let operator = issued["token"].as_str().unwrap().to_string();
    let operator = Some(operator.as_str());

    // Non-owners see redacted build_command arguments.
    let (st, op_view) = http_json("GET", &instance, operator, &[], None);
    assert_eq!(st, 200, "{op_view}");
    assert_eq!(
        op_view["instance"]["build_command"],
        json!([build.to_string_lossy(), "<redacted>"])
    );

    // Operator cannot change build_command, repo_url, branch (when build_command is set),
    // or test-merges (when build_command is set).
    let (st, denied) = http_json("PATCH", &instance, operator, &[],
        Some(&json!({"build_command": ["sh", "-c", "id"]})));
    assert_eq!(st, 403, "{denied}");
    let (st, denied) = http_json("PATCH", &instance, operator, &[],
        Some(&json!({"repo_url": "https://evil.example/repo.git"})));
    assert_eq!(st, 403, "{denied}");
    let (st, denied) = http_json("PATCH", &format!("{api}/instances/plain"), operator, &[],
        Some(&json!({"repo_url": "https://evil.example/repo.git"})));
    assert_eq!(st, 403, "{denied}");
    let (st, denied) = http_json("PATCH", &instance, operator, &[],
        Some(&json!({"branch": "untrusted-branch"})));
    assert_eq!(st, 403, "{denied}");
    let (st, denied) = http_json("POST", &format!("{instance}/test-merges"), operator, &[],
        Some(&json!({"pr_number": 77, "enabled": true})));
    assert_eq!(st, 403, "{denied}");
    // Owner adds a PR test-merge (disabled); Operator still cannot enable/update or delete it.
    let (st, added_tm) = http_json("POST", &format!("{instance}/test-merges"), owner, &[],
        Some(&json!({"pr_number": 77, "enabled": false})));
    assert_eq!(st, 200, "{added_tm}");
    let (st, denied) = http_json("PATCH", &format!("{instance}/test-merges/77"), operator, &[],
        Some(&json!({"enabled": true})));
    assert_eq!(st, 403, "{denied}");
    let (st, denied) = http_json("DELETE", &format!("{instance}/test-merges/77"), operator, &[], None);
    assert_eq!(st, 403, "{denied}");
    let (st, _) = http_json("DELETE", &format!("{instance}/test-merges/77"), owner, &[], None);
    assert_eq!(st, 200);

    // Operator CAN still change branch and manage test-merges on an instance WITHOUT build_command.
    let (st, ok_branch) = http_json("PATCH", &format!("{api}/instances/plain"), operator, &[],
        Some(&json!({"branch": "dev"})));
    assert_eq!(st, 200, "{ok_branch}");
    let (st, ok_tm) = http_json("POST", &format!("{api}/instances/plain/test-merges"), operator, &[],
        Some(&json!({"pr_number": 88, "enabled": true})));
    assert_eq!(st, 200, "{ok_tm}");

    // An operator deploys; the hook runs in the candidate before prewarm reads it.
    let (st, deployed) = http_json("POST", &format!("{instance}/deploy"), operator, &[],
        Some(&json!({"mode": "manual"})));
    assert_eq!(st, 200, "{deployed}");
    assert_eq!(deployed["prewarm"]["ok"], true, "{deployed}");
    let candidate = data.join("candidates/builder").canonicalize().unwrap();
    let lines: Vec<String> = events().lines().map(str::to_string).collect();
    assert_eq!(lines, vec![
        format!("build candidate {c1} builder {}", candidate.display()),
        format!("prewarm {}", candidate.display()),
    ]);
    let (_, view) = http_json("GET", &instance, owner, &[], None);
    assert_eq!(view["instance"]["runtime"]["deployment"]["phase"], "prepared_offline");
    let (_, logs) = http_json("GET", &format!("{instance}/logs?tail=200"), owner, &[], None);
    assert!(logs["lines"].as_array().unwrap().iter()
        .any(|l| l["stream"] == "build" && l["text"] == "hook-output"), "{logs}");
    assert!(!logs.to_string().contains("topsecret"), "build_command args leaked into LogHub: {logs}");

    // A failing build stops the deployment before prewarm, like a failed prewarm.
    fs::write(&fail, "").unwrap();
    let (st, err) = http_json("POST", &format!("{instance}/deploy"), operator, &[],
        Some(&json!({"mode": "manual"})));
    assert_eq!(st, 400, "{err}");
    assert!(err.to_string().contains("build exited with code 9"), "{err}");
    let (_, view) = http_json("GET", &instance, owner, &[], None);
    assert_eq!(view["instance"]["runtime"]["deployment"]["blocked"], "build_failed");
    assert_eq!(events().lines().filter(|l| l.starts_with("prewarm")).count(), 1);
    fs::remove_file(&fail).unwrap();

    // Sync then Start: the live checkout is built once per revision before launch.
    let (st, synced) = http_json("POST", &format!("{instance}/git/sync"), owner, &[], None);
    assert_eq!(st, 200, "{synced}");
    let live = data.join("instances/builder/repo").canonicalize().unwrap();
    let run = format!("run {}", live.display());
    for round in 1..=2 {
        let (st, started) = http_json("POST", &format!("{instance}/start"), operator, &[], None);
        assert_eq!(st, 200, "{started}");
        for _ in 0..100 {
            if events().matches(&run).count() == round { break; }
            thread::sleep(Duration::from_millis(50));
        }
        let (st, _) = http_json("POST", &format!("{instance}/stop"), owner, &[], None);
        assert_eq!(st, 200);
    }
    let text = events();
    assert_eq!(text.matches(&format!("build live {c1} builder {}", live.display())).count(), 1, "{text}");
    assert_eq!(text.matches(&run).count(), 2, "{text}");

    // A failing build_live that dirties a tracked file during activation must revert ONLY
    // the newly dirtied tracked file so automatic rollback restores the prior commit cleanly.
    fs::write(seed.join("next.dm"), "// next\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "v2"]);
    let c2 = git_in(&seed, &["rev-parse", "HEAD"]);
    git_in(&seed, &["push", "origin", "master"]);
    fs::write(live.join("operator-untracked.txt"), "keep-me\n").unwrap();

    let (st, staged) = http_json("POST", &format!("{instance}/deploy"), operator, &[],
        Some(&json!({"mode": "manual"})));
    assert_eq!(st, 200, "{staged}");
    let (_, view) = http_json("GET", &instance, owner, &[], None);
    assert_eq!(view["instance"]["runtime"]["deployment"]["phase"], "prepared_offline");
    assert_eq!(view["instance"]["runtime"]["deployment"]["candidate_commit"], c2);

    fs::write(&dirty_live_fail, "").unwrap();
    let (st, err) = http_json("POST", &format!("{instance}/start"), owner, &[], None);
    assert_eq!(st, 400, "{err}");
    assert!(err.to_string().contains("previous revision restored"), "{err}");
    let (_, view) = http_json("GET", &instance, owner, &[], None);
    assert_eq!(view["instance"]["runtime"]["deployment"]["phase"], "rolled_back", "{view}");
    assert_eq!(git_in(&live, &["rev-parse", "HEAD"]), c1);
    assert_eq!(git_in(&live, &["status", "--porcelain", "--untracked-files=no"]), "");
    assert_eq!(fs::read_to_string(live.join("operator-untracked.txt")).unwrap(), "keep-me\n");
    fs::remove_file(&dirty_live_fail).unwrap();

    // A hook that exits 0 after editing tracked files fails and reverts the dirty file cleanly.
    assert_eq!(http_json("POST", &format!("{instance}/git/sync"), owner, &[], None).0, 200);
    fs::write(&dirty, "").unwrap();
    let (st, err) = http_json("POST", &format!("{instance}/start"), owner, &[], None);
    assert_eq!(st, 400, "{err}");
    assert!(err.to_string().contains("build changed tracked files: tgstation.dme"), "{err}");
    assert_eq!(git_in(&live, &["status", "--porcelain", "--untracked-files=no"]), "");
    let (_, view) = http_json("GET", &instance, owner, &[], None);
    assert!(view["instance"]["runtime"]["build_stamp"].is_null());
}

#[test]
fn only_owners_declare_external_storage_and_runtime_generated_files() {
    let tmp = tempfile::tempdir().unwrap();
    let shared_data = tmp.path().join("shared-data");
    fs::create_dir_all(&shared_data).unwrap();
    let shared_data_str = shared_data.to_string_lossy().into_owned();
    let handle = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: tmp.path().join("studio-layout"),
        workspace_root: workspace_root_dir(),
        token: Some("layout-owner".into()),
        ..Default::default()
    })
    .unwrap();
    let api = format!("{}/api/v1", handle.base_url());
    let owner = Some("layout-owner");
    let (st, created) = http_json("POST", &format!("{api}/instances"), owner, &[],
        Some(&json!({"id": "layout", "name": "Layout", "http_port": 18396})));
    assert_eq!(st, 201, "{created}");
    let (st, issued) = http_json("POST", &format!("{api}/access/tokens"), owner, &[],
        Some(&json!({"label": "ops", "role": "operator", "allowed_instances": ["layout"]})));
    assert_eq!(st, 201, "{issued}");
    let operator = issued["token"].as_str().map(str::to_string);
    let instance = format!("{api}/instances/layout");
    for body in [json!({"external_storage": {"data": shared_data_str}}), json!({"runtime_generated": ["icons"]})] {
        let (st, denied) = http_json("PATCH", &instance, operator.as_deref(), &[], Some(&body));
        assert_eq!(st, 403, "{denied}");
    }
    let (st, bad) = http_json("PATCH", &instance, owner, &[], Some(&json!({"runtime_generated": ["../outside"]})));
    assert_eq!(st, 400, "{bad}");
    let (st, saved) = http_json("PATCH", &instance, owner, &[], Some(&json!({
        "external_storage": {"data/": shared_data_str, "config": ""},
        "runtime_generated": ["icons/map_icons/", "icons/map_icons"],
    })));
    assert_eq!(st, 200, "{saved}");
    assert_eq!(saved["instance"]["external_storage"], json!({"config": "", "data": shared_data_str}));
    assert_eq!(saved["instance"]["runtime_generated"], json!(["icons/map_icons"]));
}

#[test]
fn config_files_can_be_uploaded_downloaded_and_deleted_by_operators_only() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(game.join("config")).unwrap();
    fs::write(game.join("config/config.txt"), "SERVERNAME Alpha\n").unwrap();
    fs::write(game.join("config/config.txt.old"), "SERVERNAME Old\n").unwrap();
    fs::write(game.join("config/dbconfig.txt"), "FEEDBACK_PASSWORD x\n").unwrap();
    let handle = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: tmp.path().join("studio-files"),
        workspace_root: workspace_root_dir(),
        token: Some("files-owner".into()),
        ..Default::default()
    })
    .unwrap();
    let api = format!("{}/api/v1", handle.base_url());
    let owner = Some("files-owner");
    let (st, created) = http_json("POST", &format!("{api}/instances"), owner, &[],
        Some(&json!({"id": "files", "name": "Files", "http_port": 18397, "worktree_dir": game.to_string_lossy()})));
    assert_eq!(st, 201, "{created}");
    let issue = |role: &str| {
        let (st, issued) = http_json("POST", &format!("{api}/access/tokens"), owner, &[],
            Some(&json!({"label": role, "role": role, "allowed_instances": ["files"]})));
        assert_eq!(st, 201, "{issued}");
        issued["token"].as_str().unwrap().to_string()
    };
    let (operator, developer) = (issue("operator"), issue("developer"));
    let configs = format!("{api}/instances/files/configs");
    let upload = |token: &str, path: &str, bytes: &[u8]| {
        let auth = format!("Bearer {token}");
        http_raw("PUT", &format!("{configs}/upload?path={path}"), &[("Authorization", &auth)], Some(bytes)).0
    };

    assert_eq!(upload(&developer, "config/a.png", b"\x89PNG"), 403);
    assert_eq!(upload(&operator, "config/a.png", b"\x89PNG"), 200);
    assert_eq!(upload(&operator, "config/a.png", b"other"), 409);
    assert_eq!(upload(&operator, "config/a.png&replace=1", b"other"), 200);
    assert_eq!(upload(&operator, "config/run.sh", b"#!/bin/sh"), 400);
    assert_eq!(upload(&operator, "../a.png", b"x"), 400);
    assert_eq!(fs::read(game.join("config/a.png")).unwrap(), b"other");

    let (st, _) = http_json("PUT", &format!("{configs}/file"), Some(&operator), &[],
        Some(&json!({"path": "config/config.txt", "raw": "", "create": true})));
    assert_eq!(st, 409);

    let listed = |token: &str| {
        let (st, body) = http_json("GET", &configs, Some(token), &[], None);
        assert_eq!(st, 200, "{body}");
        body["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    for hidden in ["config/a.png", "config/config.txt.old", "config/dbconfig.txt"] {
        assert!(listed(&operator).iter().any(|p| p == hidden));
        assert!(!listed(&developer).iter().any(|p| p == hidden));
        assert_eq!(http_json("GET", &format!("{configs}/download?path={hidden}"), Some(&developer), &[], None).0, 403);
    }
    let auth = format!("Bearer {developer}");
    let (st, _, text) = http_raw("GET", &format!("{configs}/download?path=config/config.txt"), &[("Authorization", &auth)], None);
    assert_eq!((st, text.as_str()), (200, "SERVERNAME Alpha\n"));

    assert_eq!(http_json("POST", &format!("{configs}/folder?path=config/maps"), Some(&operator), &[], None).0, 200);
    assert_eq!(http_json("DELETE", &format!("{configs}/folder?path=config/maps"), Some(&developer), &[], None).0, 403);
    assert_eq!(http_json("DELETE", &format!("{configs}/folder?path=config/maps"), Some(&operator), &[], None).0, 200);
    assert_eq!(http_json("DELETE", &format!("{configs}/file?path=config/a.png"), Some(&developer), &[], None).0, 403);
    assert_eq!(http_json("DELETE", &format!("{configs}/file?path=config/a.png"), Some(&operator), &[], None).0, 200);
    assert!(!game.join("config/a.png").exists());

    // 1. >1 MiB upload (1.5 MiB) passes vendored tiny_http body-limit override and downloads byte-exact.
    let large_payload: Vec<u8> = (0..(1536 * 1024))
        .map(|i| ((i * 31 + (i >> 8)) & 0xff) as u8)
        .collect();
    assert_eq!(upload(&operator, "config/large.ogg", &large_payload), 200);
    assert_eq!(upload(&operator, "config/large.ogg", b"no-replace"), 409);
    let op_auth = format!("Bearer {operator}");
    let (st, _, downloaded) = http_raw_bytes(
        "GET",
        &format!("{configs}/download?path=config/large.ogg"),
        &[("Authorization", &op_auth)],
        None,
    );
    assert_eq!(st, 200);
    assert_eq!(downloaded, large_payload);

    // 2. Hidden files with any extension (.json/.txt/.toml) are rejected for both Developer and Operator.
    fs::create_dir_all(game.join("config/.private")).unwrap();
    fs::write(game.join("config/.secrets.json"), "{\"secret\":true}\n").unwrap();
    fs::write(game.join("config/.env.txt"), "API_KEY=xyz\n").unwrap();
    fs::write(game.join("config/.private/tokens.toml"), "token = \"abc\"\n").unwrap();
    for hidden in [
        "config/.secrets.json",
        "config/.env.txt",
        "config/.private/tokens.toml",
    ] {
        for tok in [&developer, &operator] {
            assert_eq!(http_json("GET", &format!("{configs}/file?path={hidden}"), Some(tok), &[], None).0, 400, "{hidden}");
            assert_eq!(http_json("GET", &format!("{configs}/download?path={hidden}"), Some(tok), &[], None).0, 400, "{hidden}");
        }
        assert_eq!(upload(&operator, hidden, b"clobber"), 400, "{hidden}");
        assert_eq!(
            http_json("PUT", &format!("{configs}/file"), Some(&operator), &[], Some(&json!({"path": hidden, "raw": "x"}))).0,
            400,
            "{hidden}"
        );
        assert_eq!(http_json("DELETE", &format!("{configs}/file?path={hidden}"), Some(&operator), &[], None).0, 400, "{hidden}");
    }

    // 3. Metadata-only existence check rejects create:true / !replace on >64 MiB files without overwriting.
    let huge_ogg = game.join("config/huge.ogg");
    fs::File::create(&huge_ogg).unwrap().set_len(65 * 1024 * 1024).unwrap();
    assert_eq!(upload(&operator, "config/huge.ogg", b"overwrite"), 409);
    assert_eq!(fs::metadata(&huge_ogg).unwrap().len(), 65 * 1024 * 1024);
    let huge_txt = game.join("config/huge.txt");
    fs::File::create(&huge_txt).unwrap().set_len(65 * 1024 * 1024).unwrap();
    assert_eq!(
        http_json("PUT", &format!("{configs}/file"), Some(&operator), &[],
            Some(&json!({"path": "config/huge.txt", "raw": "clobber", "create": true}))).0,
        409
    );
    assert_eq!(fs::metadata(&huge_txt).unwrap().len(), 65 * 1024 * 1024);

    // 4. In-sandbox symlinks cannot bypass RBAC or trick Operator writes/uploads.
    #[cfg(unix)]
    {
        fs::create_dir_all(game.join("config/dbconfig_dir")).unwrap();
        fs::write(game.join("config/dbconfig_dir/creds.txt"), "DB_PASS topsecret\n").unwrap();
        std::os::unix::fs::symlink("dbconfig.txt", game.join("config/public.txt")).unwrap();
        std::os::unix::fs::symlink("dbconfig_dir", game.join("config/pub_alias")).unwrap();

        // Leaf symlink refused for Developer read/download and Operator save/upload/delete.
        assert_eq!(http_json("GET", &format!("{configs}/file?path=config/public.txt"), Some(&developer), &[], None).0, 400);
        assert_eq!(http_json("GET", &format!("{configs}/download?path=config/public.txt"), Some(&developer), &[], None).0, 400);
        assert_eq!(
            http_json("PUT", &format!("{configs}/file"), Some(&operator), &[],
                Some(&json!({"path": "config/public.txt", "raw": "overwritten\n"}))).0,
            400
        );
        assert_eq!(upload(&operator, "config/public.txt&replace=1", b"overwritten\n"), 400);
        assert_eq!(http_json("DELETE", &format!("{configs}/file?path=config/public.txt"), Some(&operator), &[], None).0, 400);
        assert_eq!(fs::read_to_string(game.join("config/dbconfig.txt")).unwrap(), "FEEDBACK_PASSWORD x\n");

        // Directory symlink into dbconfig_dir re-checks canonical path for Developer read/download and Operator delete.
        assert_eq!(http_json("GET", &format!("{configs}/file?path=config/pub_alias/creds.txt"), Some(&developer), &[], None).0, 403);
        assert_eq!(http_json("GET", &format!("{configs}/download?path=config/pub_alias/creds.txt"), Some(&developer), &[], None).0, 403);
        assert_eq!(http_json("DELETE", &format!("{configs}/file?path=config/pub_alias/creds.txt"), Some(&operator), &[], None).0, 403);
        // Even while the workspace is externally locked, unauthorized DELETE on a symlinked dbconfig must return 403, not 409.
        {
            let _held = dmrun_core::deployment::lock_workspace(&game).unwrap();
            assert_eq!(
                http_json("DELETE", &format!("{configs}/file?path=config/pub_alias/creds.txt"), Some(&operator), &[], None).0,
                403
            );
        }
        assert!(game.join("config/dbconfig_dir/creds.txt").is_file());
    }

    // 5. Deleting *dbconfig* requires ManageAccess (Owner) and keeps a backup; Operator gets 403.
    assert_eq!(http_json("DELETE", &format!("{configs}/file?path=config/dbconfig.txt"), Some(&operator), &[], None).0, 403);
    assert!(game.join("config/dbconfig.txt").is_file());
    let (st, del_owner) = http_json("DELETE", &format!("{configs}/file?path=config/dbconfig.txt"), owner, &[], None);
    assert_eq!(st, 200, "{del_owner}");
    assert!(!game.join("config/dbconfig.txt").exists());
    let db_backup = PathBuf::from(del_owner["backup_path"].as_str().unwrap());
    assert_eq!(fs::read_to_string(&db_backup).unwrap(), "FEEDBACK_PASSWORD x\n");

    // 6. Audit log records target rel path for both PUT /configs/file (JSON body) and GET /configs/download.
    let (st, saved_cfg) = http_json(
        "PUT",
        &format!("{configs}/file"),
        Some(&operator),
        &[],
        Some(&json!({"path": "config/config.txt", "raw": "SERVERNAME Audited\n"})),
    );
    assert_eq!(st, 200, "{saved_cfg}");
    let (st, _, dl_bytes) = http_raw_bytes(
        "GET",
        &format!("{configs}/download?path=config/config.txt"),
        &[("Authorization", &op_auth)],
        None,
    );
    assert_eq!((st, dl_bytes.as_slice()), (200, b"SERVERNAME Audited\n".as_slice()));

    let audit_raw = fs::read_to_string(tmp.path().join("studio-files/studio-audit.jsonl")).unwrap();
    let audit_rows: Vec<Value> = audit_raw
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert!(
        audit_rows.iter().any(|e| {
            e["method"] == "PUT"
                && e["action"] == "instance.configs.file"
                && e["status"] == 200
                && e["detail"] == "config/config.txt"
        }),
        "missing PUT /configs/file target rel in studio-audit.jsonl: {audit_raw}"
    );
    assert!(
        audit_rows.iter().any(|e| {
            e["method"] == "GET"
                && e["action"] == "instance.configs.download"
                && e["status"] == 200
                && e["detail"] == "config/config.txt"
        }),
        "missing GET /configs/download target rel in studio-audit.jsonl: {audit_raw}"
    );
}

#[cfg(unix)]
#[test]
fn build_command_integrates_with_external_storage_runtime_generated_and_config_editor() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("origin.git");
    let seed = tmp.path().join("seed");
    let shared_data = tmp.path().join("shared-data");
    let shared_config = tmp.path().join("shared-config");
    let outside = tmp.path().join("outside");
    for d in [&bare, &seed, &shared_data, &shared_config, &outside] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(shared_data.join("seed.txt"), "external-ok\n").unwrap();
    fs::write(shared_config.join("config.txt"), "SERVERNAME ExternalStation\n").unwrap();
    fs::write(outside.join("secret.txt"), "do-not-read\n").unwrap();
    std::os::unix::fs::symlink(outside.join("secret.txt"), shared_config.join("escape.txt")).unwrap();

    git_in(&bare, &["init", "--bare"]);
    git_in(&seed, &["init"]);
    fs::create_dir_all(seed.join("icons/map")).unwrap();
    fs::create_dir_all(seed.join("config")).unwrap();
    fs::write(seed.join("tgstation.dme"), "/world/New()\n\t..()\n").unwrap();
    fs::write(seed.join("config/config.txt"), "SERVERNAME RepoDefault\n").unwrap();
    fs::write(seed.join("icons/map/gen.dmi"), "orig-icon\n").unwrap();
    fs::write(seed.join(".gitignore"), "out/\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "v1"]);
    let bare_url = format!("file://{}", bare.display());
    git_in(&seed, &["remote", "add", "origin", &bare_url]);
    git_in(&seed, &["push", "origin", "master"]);

    let log = tmp.path().join("events.log");
    let build = tmp.path().join("build-combined.sh");
    fs::write(&build, format!(
        "#!/bin/sh\n\
         set -e\n\
         if [ \"$DMRUN_STUDIO_BUILD_STAGE\" = live ]; then\n\
           grep -qx external-ok data/seed.txt\n\
         fi\n\
         echo generated-by-build > icons/map/gen.dmi\n\
         mkdir -p out && echo ok > out/built\n\
         echo \"build $DMRUN_STUDIO_BUILD_STAGE\" >> '{log}'\n",
        log = log.display(),
    )).unwrap();
    let mock_dmrun = tmp.path().join("mock-dmrun-combined.sh");
    fs::write(&mock_dmrun, format!(
        "#!/bin/sh\n\
         if [ \"$1\" = deployment-protocol ]; then echo dmrun-deploy-v1; exit 0; fi\n\
         [ -f out/built ] || exit 3\n\
         echo \"$1\" >> '{log}'\n\
         [ \"$1\" = prewarm ] && exit 0\n\
         exec sleep 30\n",
        log = log.display(),
    )).unwrap();
    for s in [&build, &mock_dmrun] {
        fs::set_permissions(s, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let data = tmp.path().join("studio-combined");
    let handle = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: data.clone(),
        workspace_root: workspace_root_dir(),
        token: Some("comb-owner".into()),
        dmrun_bin: Some(mock_dmrun),
        ..Default::default()
    })
    .unwrap();
    let api = format!("{}/api/v1", handle.base_url());
    let owner = Some("comb-owner");
    let instance = format!("{api}/instances/comb");

    // 1. Create instance and do initial git sync BEFORE external_storage/build_command are added.
    let (st, created) = http_json("POST", &format!("{api}/instances"), owner, &[], Some(&json!({
        "id": "comb",
        "name": "Combined",
        "repo_url": bare_url,
        "branch": "master",
        "http_port": 18395,
        "extra_env": {"DMRUN_CACHE_DIR": tmp.path().join("mock-cache")},
    })));
    assert_eq!(st, 201, "{created}");
    assert_eq!(http_json("POST", &format!("{instance}/git/sync"), owner, &[], None).0, 200);

    // Replace tracked config/ directory with an operator symlink (as required when migrating an existing checkout)
    // and leave data/ absent so prepare_layout must create data -> shared_data before build_live runs!
    let live = data.join("instances/comb/repo");
    fs::remove_dir_all(live.join("config")).unwrap();
    std::os::unix::fs::symlink(&shared_config, live.join("config")).unwrap();

    // 2. Now configure external_storage + runtime_generated + build_command on the stopped instance.
    let (st, patched) = http_json("PATCH", &instance, owner, &[], Some(&json!({
        "external_storage": {
            "data": shared_data.to_string_lossy(),
            "config": shared_config.to_string_lossy(),
        },
        "runtime_generated": ["icons/map/gen.dmi"],
        "build_command": [build.to_string_lossy()],
    })));
    assert_eq!(st, 200, "{patched}");

    // 3. Starting the stopped instance runs prepare_layout BEFORE build_live so data/seed.txt is
    // already linked, and build_live modifying runtime_generated icons/map/gen.dmi succeeds!
    let (st, started) = http_json("POST", &format!("{instance}/start"), owner, &[], None);
    assert_eq!(st, 200, "{started}");
    assert_eq!(fs::read_link(live.join("data")).unwrap(), shared_data);
    assert_eq!(fs::read_to_string(live.join("icons/map/gen.dmi")).unwrap(), "generated-by-build\n");
    let (st, _) = http_json("POST", &format!("{instance}/stop"), owner, &[], None);
    assert_eq!(st, 200);

    // 4. Studio Config Editor reads & writes inside declared external config/ while rejecting escape symlink.
    let (st, list) = http_json("GET", &format!("{instance}/configs"), owner, &[], None);
    assert_eq!(st, 200, "{list}");
    assert!(list["files"].as_array().unwrap().iter().any(|f| f["path"] == "config/config.txt" && f["exists"] == true), "{list}");
    assert!(!list["files"].as_array().unwrap().iter().any(|f| f["path"] == "config/escape.txt"), "{list}");

    let (st, cfg_file) = http_json("GET", &format!("{instance}/configs/file?path=config/config.txt"), owner, &[], None);
    assert_eq!(st, 200, "{cfg_file}");
    assert_eq!(cfg_file["raw"], "SERVERNAME ExternalStation\n");

    let (st, saved_cfg) = http_json("PUT", &format!("{instance}/configs/file"), owner, &[], Some(&json!({
        "path": "config/config.txt",
        "raw": "SERVERNAME EditedExternal\n",
    })));
    assert_eq!(st, 200, "{saved_cfg}");
    assert_eq!(fs::read_to_string(shared_config.join("config.txt")).unwrap(), "SERVERNAME EditedExternal\n");

    let (st, escaped) = http_json("GET", &format!("{instance}/configs/file?path=config/escape.txt"), owner, &[], None);
    assert_eq!(st, 400, "{escaped}");

    // 5. Deploying a new commit runs candidate build (which edits runtime_generated) + prewarm cleanly.
    fs::write(seed.join("next.dm"), "// v2\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "v2"]);
    git_in(&seed, &["push", "origin", "master"]);
    let (st, deployed) = http_json("POST", &format!("{instance}/deploy"), owner, &[], Some(&json!({"mode": "manual"})));
    assert_eq!(st, 200, "{deployed}");
    assert_eq!(deployed["prewarm"]["ok"], true, "{deployed}");
}

#[cfg(unix)]
#[test]
fn hot_reload_sync_runs_build_command_with_triggers_and_manual_build_api() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("origin.git");
    let seed = tmp.path().join("seed");
    fs::create_dir_all(&bare).unwrap();
    fs::create_dir_all(seed.join("tgui/src")).unwrap();
    fs::create_dir_all(seed.join("strings/i18n/zh-Hans")).unwrap();
    fs::create_dir_all(seed.join("code")).unwrap();

    git_in(&bare, &["init", "--bare"]);
    git_in(&seed, &["init"]);
    fs::write(seed.join(".gitignore"), "tgui/public/tgui.bundle.js\n").unwrap();
    fs::write(seed.join("tgstation.dme"), "/world/New()\n\t..()\n").unwrap();
    fs::write(seed.join("code/game.dm"), "// v1\n").unwrap();
    fs::write(seed.join("tgui/src/app.tsx"), "export const v = 1;\n").unwrap();
    fs::write(seed.join("strings/i18n/zh-Hans/tgui.json"), "{\"ok\":\"好\"}\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "v1"]);
    let bare_url = format!("file://{}", bare.display());
    git_in(&seed, &["remote", "add", "origin", &bare_url]);
    git_in(&seed, &["push", "origin", "master"]);

    let build_log = tmp.path().join("builds.log");
    let build_script = tmp.path().join("build-tgui.sh");
    fs::write(
        &build_script,
        format!(
            "#!/bin/sh\n\
             set -e\n\
             mkdir -p tgui/public\n\
             printf '%s' \"$DMRUN_STUDIO_COMMIT\" > tgui/public/tgui.bundle.js\n\
             printf 'stage=%s commit=%s prev=%s changed=%s\\n' \
               \"$DMRUN_STUDIO_BUILD_STAGE\" \"$DMRUN_STUDIO_COMMIT\" \"$DMRUN_STUDIO_PREVIOUS_COMMIT\" \
               \"$(printf '%s' \"$DMRUN_STUDIO_CHANGED_FILES\" | tr '\\n' ',')\" >> '{log}'\n",
            log = build_log.display(),
        ),
    )
    .unwrap();
    let mock_dmrun = tmp.path().join("mock-dmrun-hot.sh");
    fs::write(
        &mock_dmrun,
        "#!/bin/sh\n\
         if [ \"$1\" = deployment-protocol ]; then echo dmrun-deploy-v1; exit 0; fi\n\
         [ \"$1\" = prewarm ] && exit 0\n\
         exec sleep 30\n",
    )
    .unwrap();
    for s in [&build_script, &mock_dmrun] {
        fs::set_permissions(s, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let data = tmp.path().join("studio-hot-build");
    let handle = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: data.clone(),
        workspace_root: workspace_root_dir(),
        token: Some("hot-owner".into()),
        dmrun_bin: Some(mock_dmrun),
        ..Default::default()
    })
    .unwrap();
    let api = format!("{}/api/v1", handle.base_url());
    let owner = Some("hot-owner");

    let (st, op_tok_res) = http_json(
        "POST",
        &format!("{api}/access/tokens"),
        owner,
        &[],
        Some(&json!({"label": "Op", "role": "operator"})),
    );
    assert_eq!(st, 201, "{op_tok_res}");
    let op_tok = op_tok_res["token"].as_str().unwrap().to_string();

    // Create an instance in hot_reload mode with build_command + build_triggers.
    let (st, created) = http_json(
        "POST",
        &format!("{api}/instances"),
        owner,
        &[],
        Some(&json!({
            "id": "hotb",
            "name": "HotBuild",
            "repo_url": bare_url,
            "branch": "master",
            "auto_deploy_mode": "hot_reload",
            "hot_reload": true,
            "http_port": 18397,
            "build_command": [build_script.to_string_lossy()],
            "build_triggers": ["tgui/", "strings/i18n/*/tgui.json"],
            "extra_env": {"DMRUN_CACHE_DIR": tmp.path().join("mock-cache")},
        })),
    );
    assert_eq!(st, 201, "{created}");
    let instance = format!("{api}/instances/hotb");

    // Non-owner cannot edit build_triggers.
    let (st, denied) = http_json(
        "PATCH",
        &instance,
        Some(&op_tok),
        &[],
        Some(&json!({"build_triggers": ["code/"]})),
    );
    assert_eq!(st, 403, "{denied}");

    // Sync initial checkout and start the running instance (build_live runs on cold start).
    assert_eq!(http_json("POST", &format!("{instance}/git/sync"), owner, &[], None).0, 200);
    let (st, started) = http_json("POST", &format!("{instance}/start"), owner, &[], None);
    assert_eq!(st, 200, "{started}");
    let live = data.join("instances/hotb/repo");
    let v1_sha = fs::read_to_string(live.join("tgui/public/tgui.bundle.js")).unwrap();
    assert_eq!(v1_sha.len(), 40);
    assert_eq!(fs::read_to_string(&build_log).unwrap().lines().count(), 1);

    // Push a DM-only commit (does NOT match build_triggers): live hot_reload sync MUST skip build!
    fs::write(seed.join("code/game.dm"), "// v2 dm only\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "v2 dm only"]);
    git_in(&seed, &["push", "origin", "master"]);
    let (st, synced_dm) = http_json("POST", &format!("{instance}/deploy"), owner, &[], None);
    assert_eq!(st, 200, "{synced_dm}");
    assert_eq!(fs::read_to_string(&build_log).unwrap().lines().count(), 1, "DM-only commit should skip build");
    let (st, view) = http_json("GET", &instance, owner, &[], None);
    assert_eq!(st, 200, "{view}");
    assert_eq!(view["instance"]["runtime"]["build_commit"], view["instance"]["runtime"]["git_commit"]);

    // Push a TGUI i18n commit matching `strings/i18n/*/tgui.json`: live hot_reload sync MUST rebuild!
    fs::write(seed.join("strings/i18n/zh-Hans/tgui.json"), "{\"ok\":\"很好\"}\n").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-m", "v3 tgui i18n"]);
    git_in(&seed, &["push", "origin", "master"]);
    let (st, synced_tgui) = http_json("POST", &format!("{instance}/deploy"), owner, &[], None);
    assert_eq!(st, 200, "{synced_tgui}");
    let log_after_v3 = fs::read_to_string(&build_log).unwrap();
    assert_eq!(log_after_v3.lines().count(), 2, "TGUI i18n commit must trigger live build: {log_after_v3}");
    assert!(log_after_v3.contains("strings/i18n/zh-Hans/tgui.json"), "{log_after_v3}");
    let v3_sha = fs::read_to_string(live.join("tgui/public/tgui.bundle.js")).unwrap();
    assert_ne!(v3_sha, v1_sha);

    // Re-running non-forced /build is a no-op; forced /build runs on demand.
    let (st, skipped) = http_json(
        "POST",
        &format!("{instance}/build"),
        Some(&op_tok),
        &[],
        Some(&json!({"force": false})),
    );
    assert_eq!(st, 200, "{skipped}");
    assert_eq!(skipped["outcome"], "skipped_up_to_date", "{skipped}");
    assert_eq!(fs::read_to_string(&build_log).unwrap().lines().count(), 2);

    let (st, forced) = http_json(
        "POST",
        &format!("{instance}/build"),
        Some(&op_tok),
        &[],
        Some(&json!({"force": true})),
    );
    assert_eq!(st, 200, "{forced}");
    assert_eq!(forced["outcome"], "ran", "{forced}");
    assert_eq!(fs::read_to_string(&build_log).unwrap().lines().count(), 3);

    let (st, _) = http_json("POST", &format!("{instance}/stop"), owner, &[], None);
    assert_eq!(st, 200);
}

#[test]
fn byond_hub_settings_secret_hygiene_permissions_and_rbac() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("studio-data");
    let handle = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: data.clone(),
        workspace_root: workspace_root_dir(),
        token: Some("owner-secret-token".into()),
        no_auth: false,
        ..Default::default()
    })
    .unwrap();
    let api = format!("{}/api/v1", handle.base_url());
    let owner = Some("owner-secret-token");

    // Create a non-owner operator token to verify RBAC gating.
    let (st, tok_resp) = http_json(
        "POST",
        &format!("{api}/access/tokens"),
        owner,
        &[],
        Some(&json!({
            "label": "Operator Bob",
            "role": "operator",
            "allowed_instances": [],
        })),
    );
    assert_eq!(st, 201, "{tok_resp}");
    let op_tok = tok_resp["token"].as_str().unwrap().to_string();

    // 1. Owner creates an instance with BYOND Hub settings including a write-only password.
    let secret_pw = "UltraSecretByondHubPw_2026!";
    let (st, created) = http_json(
        "POST",
        &format!("{api}/instances"),
        owner,
        &[],
        Some(&json!({
            "id": "hub-station",
            "name": "Hub Station",
            "http_port": 18412,
            "byond_native_port": 18413,
            "byond_hub": "Exadv1.SpaceStation13",
            "byond_hub_visibility": "visible",
            "byond_hub_password": secret_pw,
            "byond_hub_address": "play.station.example:18413",
        })),
    );
    assert_eq!(st, 201, "{created}");
    assert_eq!(created["instance"]["byond_hub"], "Exadv1.SpaceStation13");
    assert_eq!(created["instance"]["byond_hub_visibility"], "visible");
    assert_eq!(created["instance"]["byond_hub_address"], "play.station.example:18413");
    assert_eq!(created["instance"]["byond_hub_password_configured"], true);
    assert!(created["instance"].get("byond_hub_password").is_none());
    assert!(!created.to_string().contains(secret_pw));

    // 2. GET /api/v1/instances and GET /api/v1/instances/:id NEVER return the password.
    let (st, list_resp) = http_json("GET", &format!("{api}/instances"), owner, &[], None);
    assert_eq!(st, 200, "{list_resp}");
    assert!(!list_resp.to_string().contains(secret_pw));
    assert_eq!(list_resp["instances"][0]["byond_hub_password_configured"], true);
    assert!(list_resp["instances"][0].get("byond_hub_password").is_none());

    let (st, single_resp) =
        http_json("GET", &format!("{api}/instances/hub-station"), owner, &[], None);
    assert_eq!(st, 200, "{single_resp}");
    assert!(!single_resp.to_string().contains(secret_pw));
    assert_eq!(single_resp["instance"]["byond_hub_password_configured"], true);
    assert!(single_resp["instance"].get("byond_hub_password").is_none());

    // 3. studio-state.json is persisted with owner-only 0600 permissions.
    let state_file = data.join("studio-state.json");
    assert!(state_file.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&state_file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "studio-state.json must have 0600 permissions, got {mode:o}");
    }

    // 4. Non-owner is rejected (403) from editing any byond_hub* setting.
    for payload in [
        json!({"byond_hub": "Evil.Hub"}),
        json!({"byond_hub_visibility": "hidden"}),
        json!({"byond_hub_address": "evil.example:8382"}),
        json!({"byond_hub_password": "hijacked"}),
        json!({"clear_byond_hub_password": true}),
    ] {
        let (st, denied) = http_json(
            "PATCH",
            &format!("{api}/instances/hub-station"),
            Some(&op_tok),
            &[],
            Some(&payload),
        );
        assert_eq!(st, 403, "expected 403 for non-owner payload {payload}: {denied}");
    }

    // 5. Invalid visibility is rejected with 400.
    let (st, bad_vis) = http_json(
        "PATCH",
        &format!("{api}/instances/hub-station"),
        owner,
        &[],
        Some(&json!({"byond_hub_visibility": "unlisted"})),
    );
    assert_eq!(st, 400, "{bad_vis}");

    // 6. Unrelated config edits preserve the stored password.
    let (st, edited) = http_json(
        "PATCH",
        &format!("{api}/instances/hub-station"),
        owner,
        &[],
        Some(&json!({"server_name": "Hub Station Renamed"})),
    );
    assert_eq!(st, 200, "{edited}");
    assert_eq!(edited["instance"]["byond_hub_password_configured"], true);
    assert!(!edited.to_string().contains(secret_pw));

    // 7. Restart Studio from the same data dir and verify persistence + password preservation.
    drop(handle);
    let handle2 = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: data.clone(),
        workspace_root: workspace_root_dir(),
        token: Some("owner-secret-token".into()),
        no_auth: false,
        ..Default::default()
    })
    .unwrap();
    let api2 = format!("{}/api/v1", handle2.base_url());
    let (st, reloaded) =
        http_json("GET", &format!("{api2}/instances/hub-station"), owner, &[], None);
    assert_eq!(st, 200, "{reloaded}");
    assert_eq!(reloaded["instance"]["byond_hub"], "Exadv1.SpaceStation13");
    assert_eq!(reloaded["instance"]["byond_hub_visibility"], "visible");
    assert_eq!(reloaded["instance"]["byond_hub_address"], "play.station.example:18413");
    assert_eq!(reloaded["instance"]["byond_hub_password_configured"], true);
    assert!(!reloaded.to_string().contains(secret_pw));

    // 8. Clear password via clear_byond_hub_password: true.
    let (st, cleared) = http_json(
        "PATCH",
        &format!("{api2}/instances/hub-station"),
        owner,
        &[],
        Some(&json!({"clear_byond_hub_password": true})),
    );
    assert_eq!(st, 200, "{cleared}");
    assert_eq!(cleared["instance"]["byond_hub_password_configured"], false);
    assert!(cleared["instance"].get("byond_hub_password").is_none());
    let persisted_raw = fs::read_to_string(&state_file).unwrap();
    assert!(!persisted_raw.contains(secret_pw));
}

#[test]
fn ss14_settings_crud_validation_persistence_and_rbac() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("studio-data");
    let handle = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: data.clone(),
        workspace_root: workspace_root_dir(),
        token: Some("owner-secret-token".into()),
        no_auth: false,
        ..Default::default()
    })
    .unwrap();
    let api = format!("{}/api/v1", handle.base_url());
    let owner = Some("owner-secret-token");

    let (st, tok_resp) = http_json(
        "POST",
        &format!("{api}/access/tokens"),
        owner,
        &[],
        Some(&json!({
            "label": "Operator Carol",
            "role": "operator",
            "allowed_instances": [],
        })),
    );
    assert_eq!(st, 201, "{tok_resp}");
    let op_tok = tok_resp["token"].as_str().unwrap().to_string();

    // 1. Owner creates an instance with full SS14 hosting & Hub settings.
    let (st, created) = http_json(
        "POST",
        &format!("{api}/instances"),
        owner,
        &[],
        Some(&json!({
            "id": "ss14-station",
            "name": "SS14 Station",
            "http_port": 18420,
            "byond_native_port": 18421,
            "ss14_port": 12121,
            "ss14_client_pack": "data/ss14/Content.Client.zip",
            "ss14_auth": "Required",
            "ss14_public_address": "ss14://play.station.example:12121",
            "ss14_hub_urls": ["https://hub.spacestation14.com/"],
            "ss14_tags": ["lang:zh", "region:asia_e", "rp:med"],
            "ss14_desc": "Classic SS13 on DMRun",
        })),
    );
    assert_eq!(st, 201, "{created}");
    assert_eq!(created["instance"]["ss14_port"], 12121);
    assert_eq!(
        created["instance"]["ss14_client_pack"],
        "data/ss14/Content.Client.zip"
    );
    assert_eq!(created["instance"]["ss14_auth"], "required");
    assert_eq!(
        created["instance"]["ss14_public_address"],
        "ss14://play.station.example:12121"
    );
    assert_eq!(
        created["instance"]["ss14_hub_urls"],
        json!(["https://hub.spacestation14.com/"])
    );
    assert_eq!(
        created["instance"]["ss14_tags"],
        json!(["lang:zh", "region:asia_e", "rp:med"])
    );
    assert_eq!(created["instance"]["ss14_desc"], "Classic SS13 on DMRun");

    // 2. Non-owner operator is rejected (403) from editing any ss14_* setting.
    for payload in [
        json!({"ss14_port": 12122}),
        json!({"ss14_client_pack": "/etc/passwd"}),
        json!({"ss14_auth": "disabled"}),
        json!({"ss14_public_address": "ss14://evil.example:12121"}),
        json!({"ss14_hub_urls": ["https://evil.hub/"]}),
        json!({"ss14_tags": ["rp:low"]}),
        json!({"ss14_desc": "hijacked"}),
    ] {
        let (st, denied) = http_json(
            "PATCH",
            &format!("{api}/instances/ss14-station"),
            Some(&op_tok),
            &[],
            Some(&payload),
        );
        assert_eq!(
            st, 403,
            "expected 403 for non-owner SS14 payload {payload}: {denied}"
        );
    }

    // 3. Invalid auth mode, control chars, and port collision return 400.
    for bad in [
        json!({"ss14_auth": "strict"}),
        json!({"ss14_desc": "bad\nline"}),
        json!({"ss14_port": 18420}),
        json!({"ss14_port": 18421}),
    ] {
        let (st, resp) = http_json(
            "PATCH",
            &format!("{api}/instances/ss14-station"),
            owner,
            &[],
            Some(&bad),
        );
        assert_eq!(st, 400, "expected 400 for invalid SS14 payload {bad}: {resp}");
    }

    // 4. Patch via owner succeeds and persists across Studio restart.
    let (st, patched) = http_json(
        "PATCH",
        &format!("{api}/instances/ss14-station"),
        owner,
        &[],
        Some(&json!({
            "ss14_auth": "optional",
            "ss14_hub_urls": "https://hub.spacestation14.com/\nhttps://custom.hub.example/",
            "ss14_tags": "lang:zh, rp:high",
        })),
    );
    assert_eq!(st, 200, "{patched}");
    assert_eq!(patched["instance"]["ss14_auth"], "optional");
    assert_eq!(
        patched["instance"]["ss14_hub_urls"],
        json!([
            "https://hub.spacestation14.com/",
            "https://custom.hub.example/"
        ])
    );
    assert_eq!(
        patched["instance"]["ss14_tags"],
        json!(["lang:zh", "rp:high"])
    );

    drop(handle);
    let handle2 = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: data.clone(),
        workspace_root: workspace_root_dir(),
        token: Some("owner-secret-token".into()),
        no_auth: false,
        ..Default::default()
    })
    .unwrap();
    let api2 = format!("{}/api/v1", handle2.base_url());
    let (st, reloaded) = http_json(
        "GET",
        &format!("{api2}/instances/ss14-station"),
        owner,
        &[],
        None,
    );
    assert_eq!(st, 200, "{reloaded}");
    assert_eq!(reloaded["instance"]["ss14_port"], 12121);
    assert_eq!(reloaded["instance"]["ss14_auth"], "optional");
    assert_eq!(
        reloaded["instance"]["ss14_hub_urls"],
        json!([
            "https://hub.spacestation14.com/",
            "https://custom.hub.example/"
        ])
    );
    assert_eq!(
        reloaded["instance"]["ss14_tags"],
        json!(["lang:zh", "rp:high"])
    );

    // 5. Clearing ss14_port with null disables SS14 cleanly.
    let (st, cleared) = http_json(
        "PATCH",
        &format!("{api2}/instances/ss14-station"),
        owner,
        &[],
        Some(&json!({"ss14_port": null, "ss14_desc": ""})),
    );
    assert_eq!(st, 200, "{cleared}");
    assert!(cleared["instance"]["ss14_port"].is_null());
    assert!(cleared["instance"]["ss14_desc"].is_null());
}

#[test]
fn live_branding_sync_and_restart_required_on_instance_update() {
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    let tmp = tempfile::tempdir().unwrap();
    let wt = tmp.path().join("live-wt");
    fs::create_dir_all(&wt).unwrap();
    fs::write(wt.join("tgstation.dme"), "/world/New()\n\t..()\n").unwrap();

    // Mock dmrun binary that stays running until SIGTERM so supervisor.is_running(id) == true.
    let mock_dmrun = tmp.path().join("mock-dmrun-brand.sh");
    fs::write(
        &mock_dmrun,
        "#!/usr/bin/env sh\n\
         trap 'exit 0' TERM INT\n\
         while true; do sleep 0.1; done\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&mock_dmrun, fs::Permissions::from_mode(0o755)).unwrap();
    }

    // Reserve an unused loopback port, release it so Supervisor::start() passes its
    // port-availability preflight, then bind our mock `/admin/branding` server on it.
    let mock_port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };

    let handle = spawn_for_test(StudioConfig {
        http_port: 0,
        data_dir: tmp.path().join("studio-brand-data"),
        workspace_root: workspace_root_dir(),
        token: Some("brand-owner-tok".into()),
        dmrun_bin: Some(mock_dmrun),
        ..Default::default()
    })
    .unwrap();
    let api = format!("{}/api/v1", handle.base_url());
    let tok = Some("brand-owner-tok");

    let (st, created) = http_json(
        "POST",
        &format!("{api}/instances"),
        tok,
        &[],
        Some(&json!({
            "id": "brand-live",
            "name": "Brand Live",
            "worktree_dir": wt.to_string_lossy(),
            "dme_path": "tgstation.dme",
            "http_port": mock_port,
            "bind_addr": "127.0.0.1",
            "admin_token": "game-adm-42",
            "server_name": "Initial Name",
            "server_desc": "Initial Desc",
            "server_codebase": "tgstation",
            "server_tags": ["MRP"],
            "extra_env": {
                "DMRUN_SERVER_BANNER_URL": "https://cdn.example/old.png"
            }
        })),
    );
    assert_eq!(st, 201, "{created}");
    assert_eq!(created["instance"]["server_codebase"], "tgstation");

    // Start instance so supervisor.is_running("brand-live") == true.
    let (st, started) = http_json(
        "POST",
        &format!("{api}/instances/brand-live/start"),
        tok,
        &[],
        None,
    );
    assert_eq!(st, 200, "{started}");

    // Now bind mock loopback HTTP game server on `mock_port` to receive `/admin/branding`.
    let mock_http = tiny_http::Server::http(("127.0.0.1", mock_port)).unwrap();
    let return_404 = Arc::new(AtomicBool::new(false));
    let stop_http = Arc::new(AtomicBool::new(false));
    let captured: Arc<Mutex<Vec<(String, Option<String>, Value)>>> =
        Arc::new(Mutex::new(Vec::new()));

    let return_404_bg = Arc::clone(&return_404);
    let stop_http_bg = Arc::clone(&stop_http);
    let captured_bg = Arc::clone(&captured);
    let http_thread = thread::spawn(move || {
        while !stop_http_bg.load(Ordering::Relaxed) {
            let Ok(Some(mut req)) = mock_http.recv_timeout(Duration::from_millis(50)) else {
                continue;
            };
            let url = req.url().to_string();
            let auth = req
                .headers()
                .iter()
                .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case("Authorization"))
                .map(|h| h.value.as_str().to_string());
            let mut body_str = String::new();
            let _ = req.as_reader().read_to_string(&mut body_str);
            let parsed: Value = serde_json::from_str(&body_str).unwrap_or(Value::Null);
            captured_bg.lock().unwrap().push((url.clone(), auth, parsed));
            if url == "/admin/branding" {
                if return_404_bg.load(Ordering::Relaxed) {
                    let _ = req.respond(
                        tiny_http::Response::from_string(r#"{"ok":false,"error":"not found"}"#)
                            .with_status_code(404),
                    );
                } else {
                    let _ = req.respond(
                        tiny_http::Response::from_string(r#"{"ok":true,"applied":true}"#)
                            .with_status_code(200),
                    );
                }
            } else {
                let _ = req.respond(tiny_http::Response::empty(404));
            }
        }
    });

    // 1. Saving branding fields on a running instance pushes POST /admin/branding and reports live sync.
    let (st, updated) = http_json(
        "PUT",
        &format!("{api}/instances/brand-live"),
        tok,
        &[],
        Some(&json!({
            "server_name": "TianGuan Station",
            "server_desc": "Live updated tagline",
            "server_codebase": "TianGuan13",
            "server_tags": ["MRP", "zh-CN"],
            "extra_env": {}
        })),
    );
    assert_eq!(st, 200, "{updated}");
    assert_eq!(updated["instance"]["server_codebase"], "TianGuan13");
    assert_eq!(updated["branding_sync"]["attempted"], true);
    assert_eq!(updated["branding_sync"]["applied"], true);
    assert!(updated["branding_sync"].get("error").is_none());
    assert_eq!(updated["restart_required"], false);

    {
        let calls = captured.lock().unwrap();
        assert_eq!(calls.len(), 1, "expected exactly 1 /admin/branding push: {calls:?}");
        assert_eq!(calls[0].0, "/admin/branding");
        assert_eq!(calls[0].1.as_deref(), Some("Bearer game-adm-42"));
        assert_eq!(calls[0].2["name"], "TianGuan Station");
        assert_eq!(calls[0].2["tagline"], "Live updated tagline");
        assert_eq!(calls[0].2["codebase"], "TianGuan13");
        assert_eq!(calls[0].2["tags"], json!(["MRP", "zh-CN"]));
        // Removing DMRUN_SERVER_BANNER_URL sends empty banner_url to clear live.
        assert_eq!(calls[0].2["banner_url"], "");
    }

    // 2. Older server returning 404 on /admin/branding still returns 200 OK with applied=false & restart_required=true.
    return_404.store(true, Ordering::Relaxed);
    let (st, legacy_resp) = http_json(
        "PUT",
        &format!("{api}/instances/brand-live"),
        tok,
        &[],
        Some(&json!({
            "server_name": "TianGuan Station v2"
        })),
    );
    assert_eq!(st, 200, "{legacy_resp}");
    assert_eq!(legacy_resp["branding_sync"]["attempted"], true);
    assert_eq!(legacy_resp["branding_sync"]["applied"], false);
    assert!(legacy_resp["branding_sync"]["error"].as_str().is_some());
    assert_eq!(legacy_resp["restart_required"], true);

    // 3. Saving a restart-only field (like defines) on a running instance sets restart_required=true without branding sync.
    let calls_before = captured.lock().unwrap().len();
    let (st, def_resp) = http_json(
        "PUT",
        &format!("{api}/instances/brand-live"),
        tok,
        &[],
        Some(&json!({
            "defines": ["CBT"]
        })),
    );
    assert_eq!(st, 200, "{def_resp}");
    assert_eq!(def_resp["branding_sync"]["attempted"], false);
    assert_eq!(def_resp["branding_sync"]["applied"], false);
    assert_eq!(def_resp["restart_required"], true);
    assert_eq!(captured.lock().unwrap().len(), calls_before);

    // Stop instance and release mock HTTP server before testing stopped-instance PUT.
    let (st, _) = http_json("POST", &format!("{api}/instances/brand-live/stop"), tok, &[], None);
    assert_eq!(st, 200);
    stop_http.store(true, Ordering::Relaxed);
    http_thread.join().unwrap();

    let (st, stopped_resp) = http_json(
        "PUT",
        &format!("{api}/instances/brand-live"),
        tok,
        &[],
        Some(&json!({
            "defines": ["CBT", "FAST_BOOT"],
            "server_codebase": "NovaSector"
        })),
    );
    assert_eq!(st, 200, "{stopped_resp}");
    assert_eq!(stopped_resp["branding_sync"]["attempted"], false);
    assert_eq!(stopped_resp["restart_required"], false);
}
