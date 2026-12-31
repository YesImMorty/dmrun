//! Exercise the production executable, including the coroutine unwind, thread
//! handoff, file publication and the real HTTP listener.
use dmrun_protocol::replay_archive::ReplayArchiveReader;
use serde_json::Value;
use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn launch(dir: &Path, mode: &str, opts: &[&str]) -> Server {
    let log = fs::File::create(dir.join("stderr")).unwrap();
    Server(
        Command::new(env!("CARGO_BIN_EXE_dmrun"))
            .current_dir(dir)
            .env_remove("DMRUN_ADMIN_TOKEN")
            .env("DMRUN_VIEW_RESCUE", "1")
            .args([
                "run",
                "game.dme",
                "--warm-next-round",
                mode,
                "--no-cache",
                "--no-fast-init",
                "--no-hub",
                "--replay-checkpoint-interval",
                "0",
            ])
            .args(opts)
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .unwrap(),
    )
}
fn wait(dir: &Path, mut condition: impl FnMut(&str) -> bool) -> String {
    let t = Instant::now();
    loop {
        let log = fs::read_to_string(dir.join("stderr")).unwrap_or_default();
        if condition(&log) {
            return log;
        }
        assert!(t.elapsed() < Duration::from_secs(10), "{log}");
        thread::sleep(Duration::from_millis(10));
    }
}
fn rounds(mode: &str) {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let sleeper = if mode == "live" {
        "    while(1)\n        sleep(5)"
    } else {
        ""
    };
    fs::write(
        d.join("game.dme"),
        format!(
            r#"
/world
    maxx = 4
    maxy = 4
    maxz = 1
    var/random_lobby
/world/New()
    random_lobby = rand(1,100000)
    spawn(2)
        world << "hello"
        hearers(2, locate(2,2,1)) << "local"
        world.Reboot()
{sleeper}
/world/Del()
    world.Reboot()
"#
        ),
    )
    .unwrap();
    let server = launch(d, mode, &["--headless", "--replay-dir", "record"]);
    let log = wait(d, |s| {
        s.lines()
            .filter(|l| l.contains("[standby] promoted") && l.contains("round="))
            .count()
            >= 2
    });
    drop(server);
    let mut last = 0;
    for line in log.lines().filter(|s| s.contains("promoted")) {
        let val = |key: &str| {
            line.split_once(key)
                .unwrap()
                .1
                .split_whitespace()
                .next()
                .unwrap()
                .parse::<u64>()
                .unwrap()
        };
        let boot = val("boot=");
        assert!(boot > last);
        last = boot;
        let swap_us = val("swap_us=");
        println!("{mode} {line}");
        assert!(swap_us < 1_000_000, "unexpectedly slow standby swap: {swap_us} us");
    }
    assert!(log.contains(&format!("{mode} ready")));
    let mut seeds = std::collections::HashSet::new();
    let mut visual = 0;
    for f in fs::read_dir(d.join("record")).unwrap().flatten() {
        let p = f.path();
        if p.extension().is_some_and(|ext| ext == "dmreplay") {
            let file = dmrun::replay::ReplayFile::load(&p).unwrap();
            assert_eq!(file.header.checkpoint_interval, 0);
            assert_eq!(
                file.events
                    .iter()
                    .filter(|e| matches!(e.event, dmrun::replay::ReplayEvent::Checkpoint { .. }))
                    .count(),
                2
            );
            assert!(seeds.insert(file.header.random_seed));
            let check = Command::new(env!("CARGO_BIN_EXE_dmrun"))
                .current_dir(d)
                .args(["run", "game.dme", "--headless", "--replay-verify", "--replay"])
                .arg(&p)
                .output()
                .unwrap();
            assert!(check.status.success(), "{}", String::from_utf8_lossy(&check.stderr));
        } else if p.extension().is_some_and(|ext| ext == "dmrec") {
            let mut r = ReplayArchiveReader::new(fs::File::open(&p).unwrap()).unwrap();
            r.verify().unwrap();
            assert!(r.index["markers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["kind"] == "round_end"));
            assert_eq!(
                r.read_segment(0).unwrap()["ticks"][0]["chunks"]
                    .as_array()
                    .unwrap()
                    .len(),
                1
            );
            let n = r.index["segments"].as_array().unwrap().len() as u32;
            let all_ticks: Vec<Value> = (0..n)
                .flat_map(|i| {
                    r.read_segment(i).unwrap()["ticks"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                })
                .collect();
            assert!(all_ticks.iter().any(|t| t["chat"]
                .as_array()
                .is_some_and(|msgs| msgs.iter().any(|m| m["text"] == "hello"))));
            assert!(all_ticks.iter().any(|t| t["chat"]
                .as_array()
                .is_some_and(|messages| messages
                    .iter()
                    .any(|msg| msg["text"] == "local" && msg["x"] == 2 && msg["vis"] == "public"))));
            visual += 1;
        }
    }
    assert!(seeds.len() >= 2 && visual >= 2);
}
#[test]
fn snapshot_rounds() {
    rounds("snapshot")
}
#[test]
fn live_rounds_with_sleeping_controller() {
    rounds("live")
}

#[test]
fn edits_invalidate_boot_reads_and_dependencies() {
    for name in [
        "game.dme",
        "options.dm",
        "map.dmm",
        "config/rules",
        "dmrun.toml",
        "data/next_map.txt",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        fs::create_dir(d.join("config")).unwrap();
        fs::create_dir(d.join("data")).unwrap();
        fs::write(d.join("options.dm"), "// original\n").unwrap();
        fs::write(d.join("config/rules"), "rules").unwrap();
        fs::write(d.join("map.dmm"), "\"a\" = (/turf,/area)\n(1,1,1) = {\"\na\n\"}\n").unwrap();
        fs::write(
            d.join("game.dme"),
            r#"#include "options.dm"
#include "map.dmm"
/world/New()
    file2text("config/rules")
    fexists("data/next_map.txt")
    spawn(3)
        world.Reboot()
"#,
        )
        .unwrap();
        let _server = launch(d, "snapshot", &["--headless"]);
        wait(d, |l| l.contains("snapshot ready"));
        fs::write(d.join(name), "// changed").unwrap();
        let log = wait(d, |l| l.contains("invalidated") || l.contains("promoted"));
        assert!(log.contains("invalidated"), "{name}: {log}");
    }
}
fn http(port: u16, method: &str, path: &str, headers: &str, body: &str) -> (String, Vec<u8>) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{headers}Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut data = vec![];
    s.read_to_end(&mut data).unwrap();
    let i = data.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    (String::from_utf8_lossy(&data[..i]).into_owned(), data[i + 4..].to_vec())
}
#[test]
fn post_round_only_bookmark_and_range() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(
        d.join("dmrun.toml"),
        "[replay]\nenabled=true\ninclude_admin_track=true\npublish_after_round_end=true\n",
    )
    .unwrap();
    fs::write(
        d.join("game.dme"),
        r#"
/world/New()
    spawn(1)
        while(!fexists("go"))
            sleep(1)
        world.Reboot()
"#,
    )
    .unwrap();
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let _server = launch(d, "snapshot", &["--bind", "127.0.0.1", "--http", &port.to_string()]);
    wait(d, |l| l.contains("snapshot ready"));
    let post = |cmd: &str, body: &str| http(port, "POST", cmd, "", body).0;
    let get = |path: &str| {
        let (h, b) = http(port, "GET", path, "", "");
        assert!(h.contains(" 200 "), "{h}");
        serde_json::from_slice::<Value>(&b).unwrap()
    };
    assert!(http(
        port,
        "POST",
        "/admin/replay/stop",
        "Origin: https://example.com\r\n",
        ""
    )
    .0
    .contains("403"));
    assert!(post("/admin/prewarm-next-round", "").contains("202"));
    wait(d, |s| s.contains("live ready"));
    assert!(post("/admin/replay/bookmark", r#"{"label":"landing"}"#).contains("202"));
    assert!(post("/admin/replay/stop", "").contains("202"));
    wait(d, |_| get("/admin/replay/status")["recording"] == false);
    assert_eq!(get("/api/replays"), serde_json::json!([]));
    assert!(post("/admin/replay/start", "").contains("202"));
    wait(d, |_| get("/admin/replay/status")["recording"] == true);
    fs::write(d.join("go"), "ready").unwrap();
    wait(d, |l| l.contains("promoted"));
    let list = get("/api/replays");
    let item = list
        .as_array()
        .unwrap()
        .iter()
        .find(|item| {
            let id = item["id"].as_str().unwrap();
            let index = get(&format!("/api/replays/{id}/index"));
            index["index"]["markers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["label"] == "landing")
        })
        .expect("bookmark was not persisted");
    let id = item["id"].as_str().unwrap();
    let (h, b) = http(
        port,
        "GET",
        &format!("/api/replays/{id}/file"),
        "Range: bytes=0-7\r\n",
        "",
    );
    assert!(
        h.contains(" 206 ") && h.to_lowercase().contains("content-range: bytes 0-7/"),
        "{h}"
    );
    assert_eq!(&b, b"DMRREC1\0");
    assert!(http(port, "GET", &format!("/api/replays/{id}.admin/file"), "", "")
        .0
        .contains("404"));
}

#[test]
fn negotiated_binary_and_json_movement_ack_and_lights() {
    use tungstenite::Message;
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(
        d.join("game.dme"),
        r##"
/world
    maxx = 10
    maxy = 10
    maxz = 1
    view = 3
/obj/lamp
    icon = 'lamp.dmi'
    opacity = 1
    density = 1
    var/light_power = 2
    var/light_range = 3
    var/light_color = "#223344"
    var/light_angle = 90
/world/New()
    var/turf/wall_tile = locate(4,5,1)
    wall_tile.opacity = 1
    new /obj/lamp(locate(6,5,1))
/mob/Login()
    ..()
    loc = locate(5,5,1)
"##,
    )
    .unwrap();
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let _server = launch(d, "snapshot", &["--bind", "127.0.0.1", "--http", &port.to_string()]);
    wait(d, |l| l.contains("snapshot ready"));
    for view in ["bin", "delta"] {
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let (mut ws, _) = tungstenite::client(
            format!("ws://127.0.0.1:{port}/?key=Tester{view}&view={view}&ext2=1"),
            stream,
        )
        .unwrap();
        let mut read_view = |send: bool| {
            if send {
                ws.send(Message::Text(r#"{"t":"move","dir":4,"seq":4294967295}"#.into()))
                    .unwrap();
            }
            loop {
                let v = match ws.read().unwrap() {
                    Message::Text(s) if view == "delta" => {
                        let v: Value = serde_json::from_str(&s).unwrap();
                        if v["t"] != "view" && v["t"] != "view_delta" {
                            continue;
                        }
                        v
                    }
                    Message::Binary(b) if view == "bin" && b.starts_with(b"DMRB") => {
                        let mut map = serde_json::Map::new();
                        dmrun_protocol::binary_view::decode_view_frame(&b)
                            .unwrap()
                            .extras
                            .ext2_json(&mut map);
                        Value::Object(map)
                    }
                    _ => continue,
                };
                if !send || !v["ackSeq"].is_null() {
                    break v;
                }
            }
        };
        let v = read_view(false);
        assert_eq!(v["lights"][0][4], 34, "{v}");
        assert_eq!(v["lights"][0][8], 45);
        assert!(v["sightSolidOpaque"].as_str().unwrap().chars().any(|c| c != '0'));
        assert_eq!(v["eyeStepFrac"], serde_json::json!([0, 0]));
        assert_eq!(read_view(true)["ackSeq"], u32::MAX);
        let _ = ws.close(None);
    }
}

fn browser(port: u16, query: &str) -> tungstenite::WebSocket<TcpStream> {
    let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
    tungstenite::client(format!("ws://127.0.0.1:{port}/?{query}"), s)
        .unwrap()
        .0
}
fn next_json(ws: &mut tungstenite::WebSocket<TcpStream>, kind: &str) -> Value {
    loop {
        if let tungstenite::Message::Text(text) = ws.read().unwrap() {
            let v: Value = serde_json::from_str(&text).unwrap();
            if v["t"] == kind {
                return v;
            }
        }
    }
}

fn join_and_recover(n: usize) {
    use tungstenite::Message;
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(
        d.join("game.dme"),
        r#"
/world
    maxx = 64
    maxy = 64
    maxz = 1
    view = 3
    fps = 20
/mob/Login()
    ..()
    loc = locate(rand(2,62),rand(2,62),1)
"#,
    )
    .unwrap();
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let _server = launch(
        d,
        "snapshot",
        &[
            "--bind",
            "127.0.0.1",
            "--http",
            &port.to_string(),
            "--max-conns-per-ip",
            "0",
        ],
    );
    wait(d, |s| s.contains("snapshot ready"));
    let start = Instant::now();
    // Keep every socket open throughout the burst. The delayed reads and
    // discarded primary frames below model application gaps, not TCP loss.
    let sockets = thread::scope(|scope| {
        let workers = n.min(16);
        (0..workers)
            .map(|i| {
                scope.spawn(move || {
                    (i..n)
                        .step_by(workers)
                        .map(|id| {
                            let mut ws = browser(port, &format!("key=Burst{id}&view=bin&ext2=1&rescue=main"));
                            let mut aux = None;
                            if id % 20 == 0 {
                                next_json(&mut ws, "rescue_capable");
                                ws.send(Message::Text(r#"{"t":"rescue_open"}"#.into())).unwrap();
                                let ticket = next_json(&mut ws, "rescue_offer")["ticket"].clone();
                                let mut pair = browser(port, "rescue=aux");
                                pair.send(Message::Text(
                                    serde_json::json!({"t":"rescue_pair","ticket":ticket,"session":""}).to_string(),
                                ))
                                .unwrap();
                                next_json(&mut pair, "rescue_ready");
                                aux = Some(pair);
                            }
                            (id, ws, aux)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .flat_map(|t| t.join().unwrap())
            .collect::<Vec<_>>()
    });
    let mut sockets = sockets;
    let mut last = Duration::ZERO;
    for (_, ws, _) in &mut sockets {
        loop {
            if let Message::Binary(b) = ws.read().unwrap() {
                dmrun_protocol::binary_view::decode_view_frame(&b).unwrap();
                last = start.elapsed();
                break;
            }
        }
    }
    println!("{n} concurrent WebSockets, all first views received in {last:?}");
    for (id, ws, _) in &mut sockets {
        ws.send(Message::Text(
            serde_json::json!({"t":"move","seq":*id,"dir":4}).to_string(),
        ))
        .unwrap();
    }
    let moved = Instant::now();
    sockets.sort_by_key(|(id, _, _)| match id % 4 {
        0 => 400,
        1 => 250,
        _ => 0,
    });
    let mut recovered = 0;
    for (id, ws, aux) in &mut sockets {
        let delay = Duration::from_millis(match *id % 4 {
            0 => 400,
            1 => 250,
            _ => 0,
        });
        thread::sleep(delay.saturating_sub(moved.elapsed()));
        let seq = loop {
            if let Message::Binary(b) = ws.read().unwrap() {
                let frame = dmrun_protocol::binary_view::decode_view_frame(&b).unwrap();
                if frame.extras.ack_seq == Some(*id as u32) {
                    break frame.header.seq;
                }
            }
        };
        if let Some(pair) = aux {
            pair.send(Message::Text(
                serde_json::json!({"t":"rescue_get","from":seq,"grace":0}).to_string(),
            ))
            .unwrap();
            let raw = loop {
                match pair.read().unwrap() {
                    Message::Binary(b) => break b,
                    Message::Text(text) => {
                        let packet: Value = serde_json::from_str(&text).unwrap();
                        if packet["t"] == "rescue_packet" {
                            assert_eq!(packet["seq"], seq);
                            assert!(packet["packet"]["dmrb_b64"].as_str().unwrap().starts_with("RE1SQ"));
                            break Vec::new();
                        }
                    }
                    _ => {}
                }
            };
            if !raw.is_empty() {
                assert!(raw.starts_with(b"DMRB"));
                let frame = dmrun_protocol::binary_view::decode_view_frame(&raw).unwrap();
                assert_eq!(frame.header.seq, seq);
            }
            recovered += 1;
        }
    }
    assert_eq!(recovered, n.div_ceil(20));
    println!(
        "{n} movement ACKs, {recovered} delayed rescue replies in {:?}",
        moved.elapsed()
    );
}
#[test]
fn binary_rescue_after_four_hundred_ms() {
    join_and_recover(1)
}
#[test]
#[ignore = "load test opens 210 sockets and hundreds of server threads"]
fn loopback_join_storm() {
    join_and_recover(200)
}

#[test]
fn dirty_chunk_delta_and_next_independent_keyframe() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(
        d.join("dmrun.toml"),
        "[replay]\nenabled=true\ndir='record'\nrecord_hz=10\nkeyframe_secs=1\n",
    )
    .unwrap();
    fs::write(
        d.join("game.dme"),
        r#"
/world
    maxx = 32
    maxy = 1
    maxz = 1
    turf = /turf/floor
/turf/floor
    icon = 'floor.dmi'
    icon_state = "floor"
/world/New()
    spawn(3)
        var/turf/T = locate(17,1,1)
        T.name = "changed tile"
"#,
    )
    .unwrap();
    let mut server = launch(d, "off", &["--headless", "--ticks", "12"]);
    wait(d, |l| l.contains("[replay] saved"));
    assert!(server.0.wait().unwrap().success());
    let path = fs::read_dir(d.join("record"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|ext| ext == "dmrec"))
        .unwrap();
    let mut reader = ReplayArchiveReader::new(fs::File::open(path).unwrap()).unwrap();
    reader.verify().unwrap();
    let mut delta = false;
    let mut second = false;
    for i in 0..reader.index["segments"].as_array().unwrap().len() {
        let body = reader.read_segment(i as u32).unwrap();
        let ticks = body["ticks"].as_array().unwrap();
        if body["keyframe"] == true {
            let chunks = ticks[0]["chunks"].as_array().unwrap();
            if i == 0 {
                assert_eq!(chunks.len(), 2);
                assert!(chunks.iter().all(|c| c["base"] == true));
            } else {
                // Subsequent keyframes are diffed against the immutable baseline (`from_base: true`),
                // omitting unchanged chunk 0 and emitting only chunk 1's changed tile patch.
                assert_eq!(body["from_base"], true);
                assert_eq!(chunks.len(), 1);
                assert_eq!(chunks[0]["cx"], 1);
                assert!(chunks[0].to_string().contains("changed tile"));
                second = true;
            }
        } else {
            for t in ticks {
                let Some(chunks) = t.get("chunks").and_then(Value::as_array) else {
                    continue;
                };
                if !chunks.is_empty() {
                    assert_eq!(chunks.len(), 1);
                    assert_eq!(chunks[0]["cx"], 1);
                    assert!(chunks[0].to_string().contains("changed tile"));
                    delta = true;
                }
            }
        }
    }
    assert!(delta && second);
}

fn get_json(port: u16, path: &str) -> Value {
    let (head, body) = http(port, "GET", path, "", "");
    assert!(head.contains(" 200 "), "{path}: {head}");
    serde_json::from_slice(&body).unwrap()
}
fn metric(port: u16, name: &str) -> u64 {
    let (head, body) = http(port, "GET", "/metrics", "", "");
    assert!(head.contains(" 200 "), "{head}");
    let body = String::from_utf8(body).unwrap();
    body.lines()
        .find_map(|l| l.strip_prefix(&format!("dmrun_{name} ")))
        .unwrap()
        .parse()
        .unwrap()
}
fn test_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

#[test]
fn reboot_notice_precedes_close_and_only_successful_matching_returns_count() {
    for mode in ["snapshot", "live", "off"] {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        fs::write(
            d.join("game.dme"),
            r#"
/world
    maxx = 3
    maxy = 3
    maxz = 1
/mob/Login()
    ..()
    loc = locate(2,2,1)
    spawn(1)
        while(!fexists("go"))
            sleep(1)
        fdel("go")
        world.Reboot()
"#,
        )
        .unwrap();
        let port = test_port();
        let _server = launch(d, mode, &["--bind", "127.0.0.1", "--http", &port.to_string()]);
        wait(d, |l| {
            if mode == "off" {
                TcpStream::connect(("127.0.0.1", port)).is_ok()
            } else {
                l.contains(&format!("{mode} ready"))
            }
        });
        let boot = get_json(port, "/admin/replay/status")["boot"].as_u64().unwrap();
        let mut ws = browser(port, "key=Player");
        let scope = next_json(&mut ws, "world_cache_scope");
        next_json(&mut ws, "view");
        fs::write(d.join("go"), "").unwrap();
        let notice = next_json(&mut ws, "reboot");
        assert_eq!(notice["previous_boot"], boot);
        assert_eq!(notice["warm"], mode != "off");
        if mode == "off" {
            assert!(notice.get("retry_after_ms").is_none() && notice.get("jitter_ms").is_none());
            continue;
        }
        assert_eq!(notice["retry_after_ms"], 40);
        assert_eq!(notice["jitter_ms"], 120);
        wait(d, |l| l.contains("promoted"));
        let mut other = browser(port, "key=Other&rejoin_from=1");
        next_json(&mut other, "view");
        assert_eq!(metric(port, "warm_rejoin_returns_total"), 0);
        let mut ws = browser(port, &format!("key=Player&rejoin_from={boot}"));
        assert_ne!(next_json(&mut ws, "world_cache_scope"), scope);
        next_json(&mut ws, "view");
        assert_eq!(metric(port, "warm_rejoin_returns_total"), 1);
        assert!(metric(port, "warm_rejoin_last_ms") > 0);
        assert_ne!(get_json(port, "/admin/replay/status")["boot"], boot);
    }
}

#[test]
fn killed_visual_writer_recovers_privately_and_skips_live_leases() {
    use dmrun_protocol::replay_archive::FLAG_HAS_ADMIN_TRACK;
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(d.join("game.dme"), "/world\n    fps = 20\n").unwrap();
    fs::write(
        d.join("dmrun.toml"),
        "[replay]\nenabled=true\ninclude_admin_track=true\npublish_after_round_end=true\n",
    )
    .unwrap();
    let port = test_port();
    let server = launch(d, "snapshot", &["--bind", "127.0.0.1", "--http", &port.to_string()]);
    let root = d.join("data/replays");
    let pending = root.join(".pending");
    wait(d, |l| {
        l.contains("snapshot ready")
            && fs::read_dir(&pending)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| {
                    e.path().extension().is_some_and(|ext| ext == "partial") && e.metadata().unwrap().len() > 400
                })
                .count()
                == 2
    });
    let recover = |port| {
        let (h, b) = http(port, "POST", "/admin/replay/recover", "", "");
        assert!(h.contains(" 200 "), "{h}");
        serde_json::from_slice::<Value>(&b).unwrap()
    };
    assert_eq!(recover(port)["skipped"], 2);
    drop(server);
    let src = fs::read_dir(&pending)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().unwrap() == "partial")
        .unwrap();
    fs::copy(src, pending.join("held.dmrec.partial")).unwrap();
    let lock = pending.join("held.dmrec.partial.lock");
    fs::write(&lock, std::process::id().to_string()).unwrap();
    fs::write(d.join("dmrun.toml"), "[replay]\npublish_after_round_end=true\n").unwrap();
    let port = test_port();
    let _next = launch(d, "snapshot", &["--bind", "127.0.0.1", "--http", &port.to_string()]);
    wait(d, |l| l.contains("snapshot ready"));
    let status = get_json(port, "/admin/replay/status");
    let files = status["recovered"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    let mut admin = 0;
    for item in files {
        let name = item["name"].as_str().unwrap();
        let mut r = ReplayArchiveReader::new(fs::File::open(root.join(".recovered").join(name)).unwrap()).unwrap();
        r.verify().unwrap();
        assert_eq!(r.read_segment(0).unwrap()["keyframe"], true);
        admin += usize::from(r.flags & FLAG_HAS_ADMIN_TRACK != 0);
        assert!(
            http(port, "GET", &format!("/api/replays/.recovered/{name}/file"), "", "")
                .0
                .contains("404")
        );
    }
    assert_eq!(admin, 1);
    assert_eq!(get_json(port, "/api/replays"), serde_json::json!([]));
    assert_eq!(recover(port)["skipped"], 1);
    fs::remove_file(lock).unwrap();
    assert_eq!(recover(port)["recovered"].as_array().unwrap().len(), 1);
    assert_eq!(get_json(port, "/api/replays"), serde_json::json!([]));
}

#[test]
fn flight_recorder_http_capture_cooldown_and_retention() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(
        d.join("game.dme"),
        "/world\n    fps = 20\n/world/New()\n    spawn(2)\n        while(1)\n            sleep(1)\n",
    )
    .unwrap();
    fs::write(
        d.join("dmrun.toml"),
        r#"
[flight_recorder]
dir = "reports"
overrun_ratio = 0.0
absolute_spike_ms = 0.0
max_incidents = 2
cooldown_secs = 60
"#,
    )
    .unwrap();
    let port = test_port();
    let _server = launch(d, "snapshot", &["--bind", "127.0.0.1", "--http", &port.to_string()]);
    wait(d, |l| l.contains("snapshot ready"));
    let list = || get_json(port, "/admin/incidents");
    let capture = "/admin/incidents/capture";
    wait(d, |_| list().as_array().unwrap().len() == 1);
    let first = list()[0].clone();
    assert_eq!(first["trigger_reason"], "lag_spike");
    assert!(first["spike_ms"].as_f64().unwrap() > 0.);
    assert!(http(port, "POST", capture, "Origin: https://example.com\r\n", "")
        .0
        .contains("403"));
    assert!(
        http(port, "GET", "/admin/incidents", "Origin: https://example.com\r\n", "")
            .0
            .contains("403")
    );
    assert!(http(port, "GET", capture, "", "").0.contains("405"));
    assert!(http(port, "GET", "/admin/incidents/../game.dme", "", "")
        .0
        .contains("404"));
    for i in 2..=3 {
        assert!(http(port, "POST", capture, "", "").0.contains("202"));
        wait(d, |_| metric(port, "flight_recorder_incidents_total") == i);
    }
    let files = list();
    assert_eq!(files.as_array().unwrap().len(), 2);
    assert_eq!(files[0]["trigger_reason"], "manual");
    assert_eq!(files[1]["trigger_reason"], "manual");
    assert!(!d.join("reports").join(first["id"].as_str().unwrap()).exists());
    let detail = get_json(port, &format!("/admin/incidents/{}", files[0]["id"].as_str().unwrap()));
    assert_eq!(detail["manifest"], files[0]);
    let ticks = detail["ticks"].as_array().unwrap();
    assert!(ticks.len() >= 3);
    assert_eq!(ticks.last().unwrap()["tick"], files[0]["tick"]);
    assert!(detail["heap_summary"]["total_objs"].as_u64().unwrap() > 0);
    assert!(detail["heap_summary"]["top_types"].as_array().unwrap().len() <= 20);
    assert!(detail["stacks_folded"].is_string());
    assert_eq!(metric(port, "flight_recorder_dropped_total"), 0);
}

#[test]
fn headless_flight_override_and_injected_vm_work() {
    for active in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        fs::write(
            d.join("game.dme"),
            r#"
/world
    fps = 20
/world/New()
    spawn(2)
        var/n = 0
        for(var/i in 1 to 300000)
            n += i
        world.log << n
"#,
        )
        .unwrap();
        fs::write(
            d.join("dmrun.toml"),
            format!(
                "[flight_recorder]\nenabled={}\nabsolute_spike_ms=1.0\noverrun_ratio=0.0\n",
                !active
            ),
        )
        .unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_dmrun"))
            .current_dir(d)
            .env("DMRUN_FLIGHT_RECORDER", if active { "1" } else { "0" })
            .args([
                "run",
                "game.dme",
                "--headless",
                "--no-cache",
                "--ticks",
                "10",
                "--warm-next-round",
                "off",
                "--no-fast-init",
            ])
            .output()
            .unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        let incidents = d.join("data/incidents");
        if !active {
            assert!(!incidents.exists());
            continue;
        }
        let files = fs::read_dir(incidents).unwrap().flatten().collect::<Vec<_>>();
        assert_eq!(files.len(), 1);
        let manifest: Value =
            serde_json::from_slice(&fs::read(files[0].path().join("manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest["trigger_reason"], "lag_spike");
        assert!(manifest["spike_ms"].as_f64().unwrap() > 1.);
    }
}

#[test]
fn round_end_shuttle_map_vote_reprewarm_and_overlay_isolation() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::create_dir_all(d.join("data")).unwrap();
    fs::create_dir_all(d.join("tmp")).unwrap();
    fs::write(d.join("tmp/live_audio.ogg"), b"LIVE_ROUND_SOUND").unwrap();
    fs::write(d.join("data/next_map.json"), r#"{"map_name":"MetaStation"}"#).unwrap();

    // Configure tgstation-family rules declaratively via dmrun.toml (zero engine hardcoding!).
    fs::write(
        d.join("dmrun.toml"),
        r#"
[warm_standby]
mode = "round-end"
trigger_when = [
  "shuttle_escape@SSshuttle.emergency.mode=escape",
  "round_end_countdown@SSticker.current_state>=4",
  "reboot_timer@SSticker.reboot_timer",
]
wait_when = [
  "SSvote.active_vote",
  "SSshuttle.emergency.mode=escape",
]
wait_until = [
  "SSmap_vote.already_voted",
  "SSticker.current_state>=4",
  "SSticker.reboot_timer",
]
wait_limit_secs = 75
watch_file = "data/next_map.json"
sql_allow_tables = ["round"]
"#,
    )
    .unwrap();

    // Mimics TianGuan13/NovaSector round-end shuttle escape, map vote, fdel("tmp/"),
    // boot log writing, fresh RNG away-mission roll, and world.Reboot().
    fs::write(
        d.join("game.dme"),
        r#"
/datum/shuttle_port
    var/mode = "idle"
/datum/shuttle_sys
    var/datum/shuttle_port/emergency
/datum/ticker_sys
    var/current_state = 3
    var/reboot_timer = null
/datum/map_vote_sys
    var/already_voted = 0

var/datum/shuttle_sys/SSshuttle
var/datum/ticker_sys/SSticker
var/datum/map_vote_sys/SSmap_vote
var/boot_map = ""
var/boot_rng = 0

/world/New()
    SSshuttle = new
    SSshuttle.emergency = new
    SSticker = new
    SSmap_vote = new
    // Simulate SSserver_maint wiping tmp/ on boot (must NOT delete live round's tmp/live_audio.ogg!).
    fdel("tmp/")
    text2file("standby_tmp_marker", "tmp/marker.txt")
    var/raw = file2text("data/next_map.json")
    boot_map = raw ? raw : "none"
    boot_rng = rand(1, 10000000)
    text2file("boot_map=[boot_map] rng=[boot_rng]", "data/logs/boot.log")
    name = "Map:[boot_map]|RNG:[boot_rng]"
    spawn(0)
        loop()

/world/proc/loop()
    // Wait until a control file asks us to advance round-end phases.
    while(1)
        sleep(2)
        var/cmd = file2text("data/phase.txt")
        if(cmd == "shuttle_escape")
            SSshuttle.emergency.mode = "escape"
        else if(cmd == "vote_done")
            SSshuttle.emergency.mode = "escape"
            SSmap_vote.already_voted = 1
        else if(cmd == "reboot")
            fdel("data/phase.txt")
            world.Reboot()
"#,
    )
    .unwrap();

    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let _server = launch(d, "round-end", &["--http", &port.to_string()]);

    let get_status = || -> Value {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        s.write_all(b"GET /status HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut buf = String::new();
        let _ = s.read_to_string(&mut buf);
        let body = buf.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("{}");
        serde_json::from_str(body).unwrap_or(Value::Null)
    };

    // Wait until initial round is online & confirm standby stays IDLE during normal play!
    let t0 = Instant::now();
    let first_status = loop {
        if let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = s.write_all(b"GET /readyz HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
            let mut buf = String::new();
            let _ = s.read_to_string(&mut buf);
            if buf.contains("200 OK") {
                let st = get_status();
                if st["warm_standby"]["mode"] == "round-end" {
                    break st;
                }
            }
        }
        assert!(t0.elapsed() < Duration::from_secs(15), "{}", fs::read_to_string(d.join("stderr")).unwrap_or_default());
        thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(first_status["warm_standby"]["state"], "idle");
    let first_name = first_status["name"].as_str().unwrap().to_string();
    assert!(first_name.contains("MetaStation"), "{first_name}");

    // Restore live tmp/live_audio.ogg (initial boot wiped tmp/ normally as live round!).
    fs::create_dir_all(d.join("tmp")).unwrap();
    fs::write(d.join("tmp/live_audio.ogg"), b"LIVE_ROUND_SOUND").unwrap();

    // 1. Shuttle enters SHUTTLE_ESCAPE before map vote finishes -> transitions to waiting_vote!
    fs::write(d.join("data/phase.txt"), "shuttle_escape").unwrap();
    let t1 = Instant::now();
    loop {
        let st = get_status();
        if st["warm_standby"]["state"] == "waiting_vote" {
            break;
        }
        assert!(t1.elapsed() < Duration::from_secs(10), "status={st}");
        thread::sleep(Duration::from_millis(100));
    }

    // 2. Map vote finishes -> writes BoxStation into data/next_map.json & sets already_voted=1 -> auto-prewarms BoxStation!
    fs::write(d.join("data/next_map.json"), r#"{"map_name":"BoxStation"}"#).unwrap();
    fs::write(d.join("data/phase.txt"), "vote_done").unwrap();
    let t2 = Instant::now();
    loop {
        let st = get_status();
        if st["warm_standby"]["state"] == "ready" && st["warm_standby"]["map_name"] == "BoxStation" {
            break;
        }
        assert!(t2.elapsed() < Duration::from_secs(15), "status={st}\nlog={}", fs::read_to_string(d.join("stderr")).unwrap_or_default());
        thread::sleep(Duration::from_millis(100));
    }
    // Live round's tmp/live_audio.ogg MUST STILL BE INTACT despite standby calling fdel("tmp/")!
    assert_eq!(fs::read(d.join("tmp/live_audio.ogg")).unwrap(), b"LIVE_ROUND_SOUND");

    // 3. Admin changes map to DeltaStation after prewarm finished -> engine auto-invalidates & re-prewarms DeltaStation!
    thread::sleep(Duration::from_millis(30));
    fs::write(d.join("data/next_map.json"), r#"{"map_name":"DeltaStation"}"#).unwrap();
    let t3 = Instant::now();
    loop {
        let st = get_status();
        if st["warm_standby"]["state"] == "ready" && st["warm_standby"]["map_name"] == "DeltaStation" {
            break;
        }
        assert!(t3.elapsed() < Duration::from_secs(15), "status={st}\nlog={}", fs::read_to_string(d.join("stderr")).unwrap_or_default());
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(fs::read(d.join("tmp/live_audio.ogg")).unwrap(), b"LIVE_ROUND_SOUND");

    // 4. Trigger world.Reboot() -> instant warm swap into prewarmed DeltaStation with fresh RNG!
    fs::write(d.join("data/phase.txt"), "reboot").unwrap();
    let log = wait(d, |l| l.contains("[standby] promoted"));
    assert!(log.contains("[standby] promoted"), "{log}");

    let t4 = Instant::now();
    let second_status = loop {
        let st = get_status();
        let name = st["name"].as_str().unwrap_or("");
        if name.contains("DeltaStation") && st["warm_standby"]["swaps_total"].as_u64() == Some(1) {
            break st;
        }
        assert!(t4.elapsed() < Duration::from_secs(10), "status={st}\nlog={log}");
        thread::sleep(Duration::from_millis(50));
    };
    let second_name = second_status["name"].as_str().unwrap().to_string();
    assert!(second_name.contains("DeltaStation"), "{second_name}");
    assert_ne!(first_name, second_name, "fresh RNG + new map expected");
    assert_eq!(second_status["warm_standby"]["state"], "idle");
    // Promoted overlay boot log should exist on real disk with DeltaStation!
    let boot_log = fs::read_to_string(d.join("data/logs/boot.log")).unwrap();
    assert!(boot_log.contains("DeltaStation"), "{boot_log}");
}

#[test]
fn round_end_generic_game_via_dm_hook_without_shuttle_or_map_file() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::create_dir_all(d.join("data")).unwrap();

    // Completely generic DM game (e.g. Ratwood / custom world) with NO SSshuttle, NO SSticker,
    // and NO next_map.json — uses the universal DM hook `world.SetConfig("dmrun", "prewarm_next_round", "1")`.
    fs::write(
        d.join("game.dme"),
        r#"
var/round_seed = 0

/world/New()
    round_seed = rand(1, 10000000)
    name = "KingdomSeed:[round_seed]"
    spawn(0)
        loop()

/world/proc/loop()
    while(1)
        sleep(2)
        var/cmd = file2text("data/cmd.txt")
        if(cmd == "arm")
            fdel("data/cmd.txt")
            world.SetConfig("dmrun", "prewarm_next_round", "1")
        else if(cmd == "cancel")
            fdel("data/cmd.txt")
            world.SetConfig("dmrun", "prewarm_next_round", "0")
        else if(cmd == "reboot")
            fdel("data/cmd.txt")
            world.Reboot()
"#,
    )
    .unwrap();

    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let _server = launch(d, "round-end", &["--http", &port.to_string()]);

    let get_status = || -> Value {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        s.write_all(b"GET /status HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut buf = String::new();
        let _ = s.read_to_string(&mut buf);
        let body = buf.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("{}");
        serde_json::from_str(body).unwrap_or(Value::Null)
    };

    let t0 = Instant::now();
    let first = loop {
        if let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = s.write_all(b"GET /readyz HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
            let mut buf = String::new();
            let _ = s.read_to_string(&mut buf);
            if buf.contains("200 OK") {
                let st = get_status();
                if st["warm_standby"]["mode"] == "round-end" {
                    break st;
                }
            }
        }
        assert!(t0.elapsed() < Duration::from_secs(15), "{}", fs::read_to_string(d.join("stderr")).unwrap_or_default());
        thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(first["warm_standby"]["state"], "idle");
    assert!(first["warm_standby"]["map_name"].is_null());
    let first_name = first["name"].as_str().unwrap().to_string();

    // 1. Trigger prewarm via DM hook -> reaches ready with reason "dm_hook".
    fs::write(d.join("data/cmd.txt"), "arm").unwrap();
    let t1 = Instant::now();
    loop {
        let st = get_status();
        if st["warm_standby"]["state"] == "ready" && st["warm_standby"]["reason"] == "dm_hook" {
            break;
        }
        assert!(t1.elapsed() < Duration::from_secs(15), "status={st}");
        thread::sleep(Duration::from_millis(50));
    }

    // 2. Cancel via DM hook -> returns to idle.
    fs::write(d.join("data/cmd.txt"), "cancel").unwrap();
    let t2 = Instant::now();
    loop {
        let st = get_status();
        if st["warm_standby"]["state"] == "idle" && st["warm_standby"]["reason"] == "cancelled" {
            break;
        }
        assert!(t2.elapsed() < Duration::from_secs(10), "status={st}");
        thread::sleep(Duration::from_millis(50));
    }

    // 3. Re-arm and swap instantly with fresh seed.
    fs::write(d.join("data/cmd.txt"), "arm").unwrap();
    let t3 = Instant::now();
    loop {
        let st = get_status();
        if st["warm_standby"]["state"] == "ready" {
            break;
        }
        assert!(t3.elapsed() < Duration::from_secs(15), "status={st}");
        thread::sleep(Duration::from_millis(50));
    }
    fs::write(d.join("data/cmd.txt"), "reboot").unwrap();
    let log = wait(d, |l| l.contains("[standby] promoted"));
    assert!(log.contains("[standby] promoted"), "{log}");

    let t4 = Instant::now();
    let second = loop {
        let st = get_status();
        if st["warm_standby"]["swaps_total"].as_u64() == Some(1) {
            break st;
        }
        assert!(t4.elapsed() < Duration::from_secs(10), "status={st}");
        thread::sleep(Duration::from_millis(50));
    };
    assert_ne!(first_name, second["name"].as_str().unwrap_or(""));
}

#[test]
fn round_end_skips_prewarm_when_sources_changed() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::create_dir_all(d.join("data")).unwrap();
    fs::write(
        d.join("dmrun.toml"),
        r#"
[warm_standby]
mode = "round-end"
trigger_when = [
  "shuttle_escape@SSshuttle.emergency.mode=escape",
]
"#,
    )
    .unwrap();
    let base_dme = r#"
/datum/shuttle_port
    var/mode = "idle"
/datum/shuttle_sys
    var/datum/shuttle_port/emergency
var/datum/shuttle_sys/SSshuttle

/world/New()
    SSshuttle = new
    SSshuttle.emergency = new
    text2file("boot\n", "data/boots.log")
    spawn(0)
        loop()

/world/proc/loop()
    while(1)
        if(fexists("data/cmd.txt"))
            var/cmd = file2text("data/cmd.txt")
            fdel("data/cmd.txt")
            if(cmd == "escape")
                SSshuttle.emergency.mode = "escape"
        sleep(1)
"#;
    fs::write(d.join("game.dme"), base_dme).unwrap();

    let port = TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let _server = launch(d, "round-end", &["--http", &port.to_string()]);

    let get_status = || -> serde_json::Value {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        s.write_all(b"GET /status HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut buf = String::new();
        s.read_to_string(&mut buf).unwrap();
        let body = buf.split("\r\n\r\n").nth(1).unwrap_or("");
        serde_json::from_str(body).unwrap_or(serde_json::Value::Null)
    };

    let t0 = Instant::now();
    loop {
        if let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = s.write_all(b"GET /readyz HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
            let mut buf = String::new();
            let _ = s.read_to_string(&mut buf);
            if buf.contains("200 OK") {
                break;
            }
        }
        assert!(t0.elapsed() < Duration::from_secs(15), "{}", fs::read_to_string(d.join("stderr")).unwrap_or_default());
        thread::sleep(Duration::from_millis(50));
    }

    // Modify source file on disk (simulating Studio git pull / hot-reload).
    // Because cold reboot is now guaranteed at round end, warm standby MUST skip prewarm
    // instead of spawning a doomed standby VM (which would insert phantom SQL round rows).
    thread::sleep(Duration::from_millis(20));
    fs::write(d.join("game.dme"), format!("{base_dme}\n// hot-reloaded edit\n")).unwrap();
    fs::write(d.join("data/cmd.txt"), "escape").unwrap();

    let t1 = Instant::now();
    loop {
        let st = get_status();
        if st["warm_standby"]["reason"] == "sources_changed" {
            assert_eq!(st["warm_standby"]["state"], "idle");
            break;
        }
        assert!(
            t1.elapsed() < Duration::from_secs(10),
            "expected warm_standby to skip prewarm with sources_changed, status={st}, stderr={}",
            fs::read_to_string(d.join("stderr")).unwrap_or_default()
        );
        thread::sleep(Duration::from_millis(50));
    }
    let stderr = fs::read_to_string(d.join("stderr")).unwrap_or_default();
    assert!(
        stderr.contains("[standby] skipping prewarm: cold reboot already required (reason=sources_changed)"),
        "expected skip log, got:\n{stderr}"
    );
    assert!(
        !stderr.contains("[standby] warming next round"),
        "must not spawn a doomed warm standby when sources changed:\n{stderr}"
    );
}

#[cfg(unix)]
#[test]
fn a_connection_made_during_shutdown_is_answered_by_the_next_world() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(
        d.join("game.dme"),
        r#"
/world
    maxx = 1
    maxy = 1
    maxz = 1
/world/New()
    ..()
    text2file("up", "boots")
    spawn(1)
        while(!fexists("go"))
            sleep(1)
        fdel("go")
        text2file("down", "closing")
        var/end = world.timeofday + 10
        while(world.timeofday < end)
            continue
        world.Reboot()
/world/Topic(T)
    return "boot [length(splittext(trimtext(file2text("boots")), "\n"))]"
"#,
    )
    .unwrap();
    let (http, native) = (test_port().to_string(), test_port());
    let shared = native.to_string();
    let args = ["--bind", "127.0.0.1", "--http", &http, "--byond-native", &shared, "--byond-topic", &shared];
    let _server = launch(d, "off", &args);
    wait(d, |_| TcpStream::connect(("127.0.0.1", native)).is_ok());
    assert!(ask(native).contains("boot 1"));
    fs::write(d.join("go"), "").unwrap();
    wait(d, |_| d.join("closing").exists());
    assert!(ask(native).contains("boot 2"));
}

#[cfg(unix)]
fn ask(port: u16) -> String {
    let mut topic = TcpStream::connect(("127.0.0.1", port)).unwrap();
    topic.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    topic.write_all(b"\0\x83\0\x0b\0\0\0\0\0?boot\0").unwrap();
    let mut answer = [0; 64];
    let n = topic.read(&mut answer).unwrap();
    String::from_utf8_lossy(&answer[..n]).into_owned()
}

#[cfg(unix)]
#[test]
fn reboot_restores_cloexec_before_world_new_and_handles_multiple_reboots() {
    struct KillPid(Option<i32>);
    impl Drop for KillPid {
        fn drop(&mut self) {
            if let Some(pid) = self.0.take() {
                unsafe {
                    libc::kill(pid, libc::SIGKILL);
                }
            }
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(
        d.join("game.dme"),
        r#"
/world
    maxx = 1
    maxy = 1
    maxz = 1
/world/New()
    ..()
    text2file("up", "boots")
    var/n = length(splittext(trimtext(file2text("boots")), "\n"))
    if(n == 2)
        shell("printf '%s' \"${DMRUN_INHERITED_NATIVE_LISTENER:-unset}\" > child_env.txt; sleep 30 >/dev/null 2>&1 </dev/null & echo $! > child.pid")
    spawn(1)
        while(!fexists("go"))
            sleep(1)
        fdel("go")
        world.Reboot()
/world/Topic(T)
    return "boot [length(splittext(trimtext(file2text("boots")), "\n"))]"
"#,
    )
    .unwrap();
    let (http, native) = (test_port().to_string(), test_port());
    let shared = native.to_string();
    let args = [
        "--trusted",
        "--bind",
        "127.0.0.1",
        "--http",
        &http,
        "--byond-native",
        &shared,
        "--byond-topic",
        &shared,
    ];
    let server = launch(d, "off", &args);
    let mut child_guard = KillPid(None);
    wait(d, |_| TcpStream::connect(("127.0.0.1", native)).is_ok());
    assert!(ask(native).contains("boot 1"));

    // Reboot 1 -> 2: child spawned during /world/New() must see neither the env var nor the fd.
    fs::write(d.join("go"), "").unwrap();
    wait(d, |_| d.join("child.pid").exists() && d.join("child_env.txt").exists());
    let pid: i32 = fs::read_to_string(d.join("child.pid")).unwrap().trim().parse().unwrap();
    child_guard.0 = Some(pid);
    assert_eq!(fs::read_to_string(d.join("child_env.txt")).unwrap(), "unset");
    assert!(ask(native).contains("boot 2"));

    // Reboot 2 -> 3: consecutive handover continues cleanly.
    fs::write(d.join("go"), "").unwrap();
    wait(d, |_| fs::read_to_string(d.join("boots")).unwrap_or_default().lines().count() >= 3);
    assert!(ask(native).contains("boot 3"));

    // Stopping dmrun while the /world/New() child is still alive must immediately free the port.
    drop(server);
    assert_eq!(unsafe { libc::kill(pid, 0) }, 0, "background child should still be alive");
    let rebound = TcpListener::bind(("127.0.0.1", native))
        .expect("native game port must not leak into child processes spawned during /world/New()");
    drop(rebound);
}

#[cfg(unix)]
#[test]
fn reboot_closes_inherited_native_port_when_config_changes_port() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let (http, port_a, port_b) = (test_port().to_string(), test_port(), test_port());
    fs::write(
        d.join("dmrun.toml"),
        format!(
            "[server]\nbyond_native = {port_a}\nbyond_topic = {port_a}\n"
        ),
    )
    .unwrap();
    fs::write(
        d.join("game.dme"),
        r#"
/world
    maxx = 1
    maxy = 1
    maxz = 1
/world/New()
    ..()
    text2file("up", "boots")
    spawn(1)
        while(!fexists("go"))
            sleep(1)
        fdel("go")
        world.Reboot()
/world/Topic(T)
    return "boot [length(splittext(trimtext(file2text("boots")), "\n"))]"
"#,
    )
    .unwrap();
    let args = ["--bind", "127.0.0.1", "--http", &http];
    let _server = launch(d, "off", &args);
    wait(d, |_| TcpStream::connect(("127.0.0.1", port_a)).is_ok());
    assert!(ask(port_a).contains("boot 1"));

    // Change the configured native port before world.Reboot().
    fs::write(
        d.join("dmrun.toml"),
        format!(
            "[server]\nbyond_native = {port_b}\nbyond_topic = {port_b}\n"
        ),
    )
    .unwrap();
    fs::write(d.join("go"), "").unwrap();
    wait(d, |_| TcpStream::connect(("127.0.0.1", port_b)).is_ok());
    assert!(ask(port_b).contains("boot 2"));

    // The old inherited port must have been closed, not left bound as a zombie listener.
    let rebound = TcpListener::bind(("127.0.0.1", port_a))
        .expect("old native port must be closed after config port change across reboot");
    drop(rebound);
}
