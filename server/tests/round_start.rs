//! Behavioral gates for the round-start fast paths and public aggregate metrics.
use std::collections::HashMap;
use std::fs;
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use tungstenite::Message;

fn fixture(dir: &Path) -> Command {
    let mut command = isolated_command(dir);
    command.args(["run", "world.dme"]);
    command
}

fn isolated_command(dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_dmrun"));
    command.current_dir(dir);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("DMRUN_") {
            command.env_remove(key);
        }
    }
    command
}

#[test]
fn map_literals_are_independent_and_deferred_work_stays_ordered() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("world.dme"),
        r#"
/area/lobby
    var/zone = 0
/turf/floor
/obj/test
    var/list/items
    New()
        ..()
        world.log << "tile [x] sees [items[1]]"
        items[1] = x + 10
/world/New()
    ..()
    var/turf/a = locate(1, 1, 1)
    var/turf/b = locate(2, 1, 1)
    var/turf/c = locate(3, 1, 1)
    world.log << "areas [a.loc == b.loc] [b.loc == c.loc]"
    spawn(5)
        world.log << "timer long"
    spawn(1)
        world.log << "timer first"
        spawn(0)
            world.log << "timer reentrant"
    spawn(1)
        world.log << "timer second"
    sleep(1)
    world.log << "timer sleeper"
    world.fps = 20
    spawn(1)
        world.log << "timer newfps"
#include "level.dmm"
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("level.dmm"),
        r#"
"a" = (/obj/test{items = list(7)},/turf/floor,/area/lobby{zone = 1})
"b" = (/obj/test{items = list(7)},/turf/floor,/area/lobby{zone = 2})
(1,1,1) = {"
aab
"}
"#,
    )
    .unwrap();

    for mode in ["off", "on"] {
        let result = fixture(dir.path())
            .args(["--fast", "--headless", "--ticks", "8"])
            .env("DMRUN_VM", mode)
            .env("DMRUN_VERIFY_GC", "1")
            .env("DMRUN_VERIFY_GC_FATAL", "1")
            .output()
            .unwrap();
        let out = String::from_utf8(result.stdout).unwrap();
        let err = String::from_utf8(result.stderr).unwrap();
        assert!(result.status.success(), "{mode} {out} {err}");
        let lines: Vec<_> = out
            .lines()
            .filter_map(|s| s.strip_prefix("[world.log] "))
            .collect();
        assert_eq!(
            lines,
            [
                "tile 1 sees 7",
                "tile 2 sees 7",
                "tile 3 sees 7",
                "areas 1 0",
                "timer first",
                "timer second",
                "timer sleeper",
                "timer reentrant",
                "timer newfps",
                "timer long",
            ],
            "{mode} {err}"
        );
    }
}

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn listening_is_distinct_from_first_view_and_command_receipt() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("world.dme"),
        r#"
/world
    maxx = 9
    maxy = 9
    maxz = 1
/mob/Login()
    ..()
    loc = locate(5,5,1)
/mob/verb/confirm()
    src << "ROUND_ACK"
"#,
    )
    .unwrap();
    for (fast, protocol) in [
        (true, ""),
        (false, ""),
        (true, "&view=delta"),
        (false, "&view=delta"),
    ] {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut server = Server(
            fixture(dir.path())
                .args([
                    "--http",
                    &port.to_string(),
                    if fast {
                        "--fast-init"
                    } else {
                        "--no-fast-init"
                    },
                ])
                .env("DMRUN_BIND", "127.0.0.1")
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut scrape = |key: &str| loop {
            if let Ok(r) = ureq::get(&format!("http://127.0.0.1:{port}/metrics"))
                .timeout(Duration::from_secs(1))
                .call()
            {
                let body = r.into_string().unwrap();
                let metrics: HashMap<_, f64> = body
                    .lines()
                    .filter(|line| line.starts_with("dmrun_round_"))
                    .filter_map(|line| line.split_once(' '))
                    .map(|(name, value)| (name.to_owned(), value.parse().unwrap()))
                    .collect();
                if metrics[key] > 0.0 {
                    break metrics;
                }
            }
            assert!(server.0.try_wait().unwrap().is_none() && Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        };
        let initial = scrape("dmrun_round_ms_to_normal");
        assert_eq!(initial["dmrun_round_ms_to_first_view"], 0.0);
        assert_eq!(initial["dmrun_round_fast_init_ticks_total"] > 0.0, fast);
        let mut prev = 0.0;
        for stage in ["parsed", "vm_prepared", "world_boot", "listening", "normal"] {
            let value = initial[&format!("dmrun_round_ms_to_{stage}")];
            assert!(value > 0.0 && value >= prev, "{stage} {initial:?}");
            prev = value;
        }
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let (mut ws, _) = tungstenite::client(
            format!("ws://127.0.0.1:{port}/?key=RoundFixture{protocol}"),
            stream,
        )
        .unwrap();
        let mut got_view = false;
        loop {
            assert!(Instant::now() < deadline);
            if let Message::Text(s) = ws.read().unwrap() {
                let message: serde_json::Value = serde_json::from_str(&s).unwrap();
                if !got_view && message["t"] == "view" {
                    got_view = true;
                    ws.send(Message::Text(r#"{"t":"cmd","verb":"confirm"}"#.into()))
                        .unwrap();
                } else if got_view && message["t"] == "msg" && s.contains("ROUND_ACK") {
                    break;
                }
            }
        }
        let after = scrape("dmrun_round_first_max_input_wait_us");
        assert!(after["dmrun_round_ms_to_first_tick"] >= initial["dmrun_round_ms_to_listening"]);
        assert!(after["dmrun_round_ms_to_first_view"] >= initial["dmrun_round_ms_to_normal"]);
        assert!(after["dmrun_round_first_views_us_total"] > 0.0);
        assert_eq!(after["dmrun_round_second_ticks_total"], 0.0);
    }
}

fn read_probe(port: u16, path: &str) -> Option<(u16, serde_json::Value)> {
    let response = match ureq::get(&format!("http://127.0.0.1:{port}/{path}"))
        .timeout(Duration::from_millis(800))
        .call()
    {
        Ok(response) | Err(ureq::Error::Status(_, response)) => response,
        Err(_) => return None,
    };
    Some((
        response.status(),
        serde_json::from_str(&response.into_string().unwrap()).unwrap(),
    ))
}

fn until_probe(
    server: &mut Server,
    port: u16,
    path: &str,
    test: impl Fn(u16, &serde_json::Value) -> bool,
) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let probe = read_probe(port, path);
        if let Some((status, body)) = &probe {
            if test(*status, body) {
                return body.clone();
            }
        }
        assert!(
            server.0.try_wait().unwrap().is_none() && Instant::now() < deadline,
            "waiting for {path}: {probe:?}"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[test]
fn game_signal_and_supervisor_must_both_allow_players_and_hub() {
    use dmrun_core::deployment::{now_ms, Operation, Request, PROTOCOL};
    use dmrun_protocol::byond::{runsub_decrypt, runsub_encrypt};
    use std::io::{Read, Write};

    // Loopback-only native Hub. Verify the first publication is a visible
    // listing for this world, not just a TCP connection or a withdrawal.
    fn check_native_listing(mut peer: TcpStream) {
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let read = |peer: &mut TcpStream, kind: u16| {
            let mut header = [0; 4];
            peer.read_exact(&mut header).unwrap();
            assert_eq!(&header[..2], &kind.to_be_bytes());
            let mut body = vec![0; u16::from_be_bytes([header[2], header[3]]) as usize];
            peer.read_exact(&mut body).unwrap();
            body
        };
        let send = |peer: &mut TcpStream, kind: u16, data: &[u8]| {
            peer.write_all(&kind.to_be_bytes()).unwrap();
            peer.write_all(&(data.len() as u16).to_be_bytes()).unwrap();
            peer.write_all(data).unwrap();
        };
        read(&mut peer, 0x7b);
        let key = 1234_u32;
        let mut hello = [0; 29];
        hello[12..16].copy_from_slice(&key.to_le_bytes());
        send(&mut peer, 0x42, &hello);
        read(&mut peer, 0xdb);
        let listing = runsub_decrypt(&read(&mut peer, 0xaa), key).unwrap();
        assert_eq!(listing[4], 1);
        let hub = b"Fixture.HubGate\0";
        assert!(listing.windows(hub.len()).any(|window| window == hub));
        send(&mut peer, 0x43, &runsub_encrypt(&[30, 0], key));
    }

    for (condition, held) in [
        ("started=1", false),
        ("Controller.finished=0", false),
        ("Controller.stage=4", true),
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("world.dme"),
            r#"
/world
    fps = 20
    maxx = 3
    maxy = 3
    maxz = 1
    hub = "Fixture.HubGate"
    visibility = 1
/var/started = 0
/var/datum/controller/Controller = new
/datum/controller
    var/finished
    var/static/stage
/world/New()
    ..()
    spawn(1)
        world.name = "HubGateRunning"
        while(!fexists("allow.txt"))
            sleep(1)
        Controller.stage = 4
        Controller.finished = 0
        started = 1
        while(!fexists("change.txt"))
            sleep(1)
        started = 0
        Controller.finished = 1
        Controller.stage = 1
        text2file("changed", "changed.txt")
"#,
        )
        .unwrap();
        let bind = || TcpListener::bind("127.0.0.1:0").unwrap();
        let hub = bind();
        hub.set_nonblocking(true).unwrap();
        let byond_hub = bind();
        byond_hub.set_nonblocking(true).unwrap();
        let listeners = [bind(), bind(), bind()];
        let [http, legacy, native] = listeners.each_ref().map(|l| l.local_addr().unwrap().port());
        let mut cmd = fixture(dir.path());
        cmd.args([
            "--http",
            &http.to_string(),
            "--ws",
            &legacy.to_string(),
            "--byond-native",
            &native.to_string(),
            "--hub",
            &format!("http://{}", hub.local_addr().unwrap()),
            "--server-id",
            "fixture",
            if held {
                "--fast-init"
            } else {
                "--no-fast-init"
            },
        ])
        .env("DMRUN_READY_WHEN", condition)
        .env("DMRUN_BIND", "127.0.0.1")
        .env("DMRUN_HUB_TOKEN", "offline-fixture")
        .env("DMRUN_BYOND_HUB_ADDR", byond_hub.local_addr().unwrap().to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::null());
        if held {
            cmd.env("DMRUN_DEPLOY_CHANNEL", PROTOCOL)
                .env("DMRUN_DEPLOY_HOLD", "7");
        }
        drop(listeners);
        let mut server = Server(cmd.spawn().unwrap());
        until_probe(&mut server, http, "healthz", |s, v| {
            s == 200 && v["status"] == "ok"
        });
        let socket = |port| {
            let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            stream
        };
        let blocked = |phase: &str| {
            let denied =
                tungstenite::client(format!("ws://127.0.0.1:{http}/?key=Early"), socket(http));
            assert!(
                matches!(denied,Err(tungstenite::HandshakeError::Failure(tungstenite::Error::Http(ref response))) if response.status().as_u16()==503),
                "{denied:?}"
            );
            for port in [legacy, native] {
                let mut stream = socket(port);
                match stream.read(&mut [0]) {
                    Ok(0) => (),
                    Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => (),
                    other => panic!("early socket accepted on {port}: {other:?}"),
                }
            }
            for (name, listener) in [("DMRun", &hub), ("BYOND", &byond_hub)] {
                assert!(matches!(listener.accept(),Err(e) if e.kind()==std::io::ErrorKind::WouldBlock),
                    "advertised a closed world to the {name} Hub");
            }
            let (code, body) = read_probe(http, "status").unwrap();
            assert_eq!(code, 200);
            assert_eq!(body["players"], 0);
            assert_eq!(body["admission_open"], false);
            assert_eq!(body["admission_phase"], phase);
        };
        until_probe(&mut server, http, "readyz", |s, v| {
            s == 503 && v["phase"] == "booting"
        });
        // Wait for a periodic server_status() after the native listener is installed.
        until_probe(&mut server, http, "status", |_, v| v["name"] == "HubGateRunning");
        blocked("booting");
        fs::write(dir.path().join("allow.txt"), "").unwrap();
        if held {
            let first = until_probe(&mut server, http, "readyz", |s, v| {
                s == 503 && v["phase"] == "verifying"
            });
            let min_tick = first["tick"].as_u64().unwrap() + 11;
            let sample = until_probe(&mut server, http, "readyz", |s, v| {
                s == 503 && v["phase"] == "verifying" && v["tick"].as_u64().is_some_and(|t| t >= min_tick)
            });
            blocked("verifying");
            let (_, health) = read_probe(http, "healthz").unwrap();
            let deployment = &health["deployment"];
            assert_eq!(deployment["holding"], true);
            let open = Request {
                operation: Operation::Open,
                epoch: deployment["epoch"].as_u64().unwrap(),
                serial: deployment["serial"].as_u64().unwrap(),
                tick: sample["tick"].as_u64().unwrap(),
                plan: 7,
                issued_ms: now_ms(),
            };
            server
                .0
                .stdin
                .as_mut()
                .unwrap()
                .write_all(open.encode().as_bytes())
                .unwrap();
        }
        until_probe(&mut server, http, "readyz", |s, v| {
            s == 200 && v["ready"] == true
        });
        let deadline = Instant::now() + Duration::from_secs(6);
        let (_, listing) = read_probe(http, "status").unwrap();
        assert!(listing.get("admission_open").is_none());
        assert!(listing.get("admission_phase").is_none());
        let take = |listener: &TcpListener| loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    // BSD/macOS and Windows inherit the listener's non-blocking mode.
                    stream.set_nonblocking(false).unwrap();
                    break stream;
                }
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(15))
                }
                Err(e) => panic!("expected local heartbeat after readiness: {e}"),
            }
        };
        let mut heartbeat = take(&hub);
        heartbeat
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut prefix = [0; 30];
        heartbeat.read_exact(&mut prefix).unwrap();
        assert!(prefix.starts_with(b"POST /api/v1/servers/heartbeat"));
        heartbeat
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
            .unwrap();
        // The native publisher has its own worker, separate from the HTTP heartbeat.
        check_native_listing(take(&byond_hub));
        fs::write(dir.path().join("change.txt"), "").unwrap();
        while !dir.path().join("changed.txt").is_file() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(15));
        }
        assert_eq!(read_probe(http, "readyz").unwrap().0, 200);
        let (mut ws, _) =
            tungstenite::client(format!("ws://127.0.0.1:{http}/?key=Ready"), socket(http)).unwrap();
        ws.close(None).unwrap();
    }
}

#[test]
fn prewarm_checks_ready_declarations_even_on_a_cache_hit() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("world.dme"),
        r#"
/var/my_stage = 0
/var/datum/controller/Controller
/datum/controller/var/finished = 0
/world/New()
    text2file("error", "ran.txt")
"#,
    )
    .unwrap();
    for (condition, ok) in [
        (None, true),
        (Some("missing=0"), false),
        (Some("Controller.unknown_member=1"), false),
        (Some("my_stage=1+1"), false),
        (Some("Controller.finished=1"), true),
        (Some("my_stage=1"), true),
    ] {
        let mut command = isolated_command(dir.path());
        command.args(["prewarm", "world.dme"]);
        if let Some(spec) = condition {
            command.env("DMRUN_READY_WHEN", spec);
        }
        let output = command.output().unwrap();
        let err = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.success(), ok, "{err}");
        if let Some(spec) = condition {
            assert!(err.contains("[cache] hit"), "{err}");
            if !ok {
                assert!(err.contains("DMRUN_READY_WHEN") && !err.contains(spec), "{err}");
            }
        }
        assert!(!dir.path().join("ran.txt").exists());
    }
}

#[test]
fn malformed_or_unknown_ready_signal_stops_before_world_new() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("world.dme"),
        "/var/my_stage = 0\n/world/New()\n    text2file(\"error\", \"ran.txt\")\n",
    )
    .unwrap();
    for condition in [
        "missing=0",
        "my_stage.unknown_member=1",
        "my_stage=1+1",
        "my_stage()=1",
    ] {
        let output = fixture(dir.path())
            .args(["--ticks", "1", "--http", "0"])
            .env("DMRUN_READY_WHEN", condition)
            .env("DMRUN_BIND", "127.0.0.1")
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success()
                && err.contains("DMRUN_READY_WHEN")
                && !err.contains(condition),
            "{err}"
        );
        assert!(!dir.path().join("ran.txt").exists());
    }
}

fn native_world_entry_title(native: u16) -> Vec<u8> {
    use dmrun_protocol::byond::{runsub_decrypt, runsub_encrypt};
    use std::io::{Read, Write};
    fn read(peer: &mut TcpStream) -> (u16, Vec<u8>) {
        let mut head = [0; 4];
        peer.read_exact(&mut head).unwrap();
        let mut kind = u16::from_be_bytes([head[0], head[1]]);
        let mut size = u32::from(u16::from_be_bytes([head[2], head[3]]));
        if kind == 160 && size == 6 {
            let mut long = [0; 6];
            peer.read_exact(&mut long).unwrap();
            kind = u16::from_be_bytes([long[0], long[1]]);
            size = u32::from_be_bytes(long[2..].try_into().unwrap());
        }
        let mut body = vec![0; size as usize];
        peer.read_exact(&mut body).unwrap();
        (kind, body)
    }
    fn send(peer: &mut TcpStream, sequence: Option<u16>, kind: u16, body: &[u8]) {
        let mut out = Vec::new();
        out.extend(sequence.into_iter().flat_map(u16::to_be_bytes));
        out.extend(kind.to_be_bytes());
        out.extend((body.len() as u16).to_be_bytes());
        out.extend(body);
        peer.write_all(&out).unwrap();
    }

    let mut peer = TcpStream::connect(("127.0.0.1", native)).unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let (seed, sequence) = (0x1234_5678u32, 1u16);
    let mut hello = Vec::new();
    for value in [516u32, 490, seed] {
        hello.extend(value.to_le_bytes());
    }
    hello.extend(sequence.to_le_bytes());
    hello.extend(1688u16.to_le_bytes());
    send(&mut peer, None, 1, &hello);
    let base = seed.wrapping_add(490 << 16).wrapping_add(516);
    let reply = runsub_decrypt(&read(&mut peer).1, base).unwrap();
    let key = base.wrapping_add(u32::from_le_bytes(reply[15..19].try_into().unwrap()));
    send(&mut peer, Some(sequence), 26, &runsub_encrypt(b"guest\0", key));
    while read(&mut peer).0 != 205 {}
    let next = u32::from(sequence) * 0x43d4;
    let next = next + next / 0xfff1 * 15;
    send(&mut peer, Some(next as u16), 183, &runsub_encrypt(&[], key));
    let entry = loop {
        let (kind, body) = read(&mut peer);
        if kind == 114 {
            break runsub_decrypt(&body, key).unwrap();
        }
    };
    entry.split(|b| *b == 0).next().unwrap().to_vec()
}

#[test]
fn native_window_title_follows_a_name_set_during_startup() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("world.dme"),
        r#"
/world
    name = "CompiledName"
    maxx = 3
    maxy = 3
    maxz = 1
/world/New()
    ..()
    spawn(1)
        world.name = "StartupName"
"#,
    )
    .unwrap();
    let bind = || TcpListener::bind("127.0.0.1:0").unwrap();
    let listeners = [bind(), bind(), bind()];
    let [http, legacy, native] = listeners.each_ref().map(|l| l.local_addr().unwrap().port());
    let mut cmd = fixture(dir.path());
    cmd.args(["--http", &http.to_string(), "--ws", &legacy.to_string(), "--byond-native", &native.to_string()]);
    drop(listeners);
    let mut server = Server(cmd.spawn().unwrap());
    until_probe(&mut server, http, "status", |_, v| v["name"] == "StartupName");

    assert_eq!(native_world_entry_title(native), b"StartupName");
}

#[test]
fn native_window_title_updates_immediately_on_world_name_write_with_utf8_and_markers() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("world.dme"),
        r#"
/world
    name = "CompiledName"
    maxx = 3
    maxy = 3
    maxz = 1
    tick_lag = 10
/mob/Login()
    ..()
    loc = locate(2, 2, 1)
/mob/verb/rename_utf8()
    world.name = "\improper 天宫空间站 #190"
    src << "RENAMED_UTF8"
/mob/verb/clear_name()
    world.name = null
    src << "CLEARED_NAME"
"#,
    )
    .unwrap();
    let bind = || TcpListener::bind("127.0.0.1:0").unwrap();
    let listeners = [bind(), bind(), bind()];
    let [http, legacy, native] = listeners.each_ref().map(|l| l.local_addr().unwrap().port());
    let mut cmd = fixture(dir.path());
    cmd.args(["--http", &http.to_string(), "--ws", &legacy.to_string(), "--byond-native", &native.to_string()]);
    drop(listeners);
    let mut server = Server(cmd.spawn().unwrap());
    until_probe(&mut server, http, "status", |_, v| v["name"] == "CompiledName");

    let stream = TcpStream::connect(("127.0.0.1", legacy)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let (mut ws, _) = tungstenite::client(format!("ws://127.0.0.1:{legacy}/?key=Renamer"), stream).unwrap();
    let wait_msg = |ws: &mut tungstenite::WebSocket<TcpStream>, needle: &str| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            assert!(Instant::now() < deadline, "timed out waiting for {needle}");
            if let Message::Text(s) = ws.read().unwrap() {
                if s.contains(needle) {
                    return;
                }
            }
        }
    };
    wait_msg(&mut ws, "\"t\":\"view\"");

    // With tick_lag = 10 (1s/tick), server_status() refreshes only once every 10s.
    // Writing world.name must update the native window title immediately with markers stripped.
    let started = Instant::now();
    ws.send(Message::Text(r#"{"t":"cmd","verb":"rename_utf8"}"#.into())).unwrap();
    wait_msg(&mut ws, "RENAMED_UTF8");
    assert_eq!(native_world_entry_title(native), "天宫空间站 #190".as_bytes());
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "title rename waited for periodic server_status() refresh ({:?})",
        started.elapsed()
    );

    ws.send(Message::Text(r#"{"t":"cmd","verb":"clear_name"}"#.into())).unwrap();
    wait_msg(&mut ws, "CLEARED_NAME");
    assert_eq!(native_world_entry_title(native), b"");
}
