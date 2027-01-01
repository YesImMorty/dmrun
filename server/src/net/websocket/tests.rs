use super::*;
use outbound::{
    MAX_PENDING_EVENTS, MAX_PENDING_EVENT_BYTES, MAX_PENDING_VIEWS, MAX_PENDING_VIEW_BYTES,
};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Barrier;
use tungstenite::WebSocket;

fn paused_out() -> (Arc<BrowserOut>, WsOut) {
    let writer = Arc::new(BrowserOut::new(false, false, false));
    let out = WsOut {
        sink: OutSink::Browser(writer.clone()),
        native_catalog: None,
        ss14: false,
        auth_verified: false,
        supports_sight_turf: false,
        byond_hub_info: None,
    };
    (writer, out)
}

fn drain_one(writer: &BrowserOut) -> String {
    let mut batch = Vec::new();
    assert!(matches!(writer.next_batch(&mut batch, 1), Next::Ready));
    let text = batch.pop().unwrap().payload.into_text();
    writer.finish_write();
    text
}

#[test]
fn in_flight_batch_keeps_fifo_and_byte_accounting_until_flush() {
    let (writer, out) = paused_out();
    for text in ["one", "two", "three"] {
        out.send(text.into()).unwrap();
    }
    let mut batch = Vec::new();
    assert!(matches!(writer.next_batch(&mut batch, 2), Next::Ready));
    assert_eq!(batch.iter().map(|message| message.payload.as_text()).collect::<Vec<_>>(), ["one", "two"]);
    assert_eq!(out.telemetry().queued_bytes, 11);
    writer.finish_write();
    assert_eq!(out.telemetry().queued_bytes, 5);
    assert_eq!(drain_one(&writer), "three");
}

#[test]
fn paused_writer_keeps_the_latest_adjacent_full_view() {
    let (writer, out) = paused_out();
    out.send(r#"{"t":"view","frame":1}"#.into()).unwrap();
    let latest = r#"{ "frame": 2, "t": "view" }"#;
    out.send(latest.into()).unwrap();
    assert_eq!(out.telemetry().queued_bytes, latest.len());
    assert_eq!(out.telemetry().dropped_stale_views, 1);
    assert_eq!(drain_one(&writer), latest);
    assert!(matches!(writer.next_batch(&mut Vec::new(), 1), Next::Idle));
    assert_eq!(out.telemetry().queued_bytes, 0);
    assert!(!out.take_needs_full_resync());
}

#[test]
fn game_events_are_fifo_barriers_for_coalescing() {
    let (writer, out) = paused_out();
    let mut expected = Vec::new();
    for (frame, event) in ["flick", "reboot", "chat", "skin", "replaced", "sound"]
        .into_iter()
        .enumerate()
    {
        expected.push(format!(r#"{{"t":"view","frame":{frame}}}"#));
        expected.push(format!(r#"{{"t":"{event}"}}"#));
    }
    expected.push(r#"{"t":"view","frame":10}"#.into());
    expected.push(r#"{"t":"view_delta","frame":11}"#.into());
    expected.push(r#"{"t":"view","frame":12}"#.into());
    // Drain an ordered prefix to stay inside the six-view limit.
    for message in &expected[..6] {out.send(message.clone()).unwrap();}
    for message in expected.drain(..6) {assert_eq!(drain_one(&writer),message);}
    for message in &expected {out.send(message.clone()).unwrap();}
    out.send(CLOSE.into()).unwrap();
    assert!(out.send(r#"{"t":"chat"}"#.into()).is_err());
    for message in expected {
        assert_eq!(drain_one(&writer), message);
    }
    assert_eq!(out.telemetry().dropped_stale_views, 0);
    assert!(matches!(writer.next_batch(&mut Vec::new(), 1), Next::Close { overloaded: false }));
}

#[test]
fn delta_overflow_recovers_only_with_a_new_full_view() {
    let (writer, out) = paused_out();
    let first = r#"{"t":"view","frame":0}"#;
    let flick = r#"{"t":"flick","frame":0}"#;
    let delta = r#"{"t":"vdelta","frame":1}"#;
    out.send(first.into()).unwrap();
    out.send(flick.into()).unwrap();
    let deltas = 4_096;
    for _ in 0..deltas {
        out.send(delta.into()).unwrap();
        assert!(
            out.telemetry().queued_bytes
                <= first.len() + flick.len() + (MAX_PENDING_VIEWS - 1) * delta.len()
        );
    }
    assert_eq!(out.telemetry().queued_bytes, first.len() + flick.len());
    assert_eq!(out.telemetry().dropped_stale_views, deltas);
    assert!(!out.take_needs_full_resync());
    assert_eq!(drain_one(&writer), first);
    let mut batch = Vec::new();
    assert!(matches!(writer.next_batch(&mut batch, 1), Next::Ready) && batch.len() == 1 && batch[0].payload.as_text() == flick);
    assert_eq!(out.telemetry().queued_bytes, flick.len());
    assert!(!out.take_needs_full_resync());
    writer.finish_write();
    assert!(out.take_needs_full_resync());
    assert!(!out.take_needs_full_resync());

    out.send(delta.into()).unwrap();
    assert!(matches!(writer.next_batch(&mut Vec::new(), 1), Next::Idle));
    let full = r#"{"t":"view","frame":2}"#;
    out.send_view_msg(false, full.into()).unwrap();
    out.send_view_msg(true, delta.into()).unwrap();
    assert_eq!(drain_one(&writer), full);
    assert_eq!(drain_one(&writer), delta);
    assert!(!out.take_needs_full_resync());
}

#[test]
fn view_byte_budget_counts_capacity_and_allows_a_replacement_baseline() {
    let (writer, out) = paused_out();
    let mut oversized = String::with_capacity(MAX_PENDING_VIEW_BYTES + 1);
    oversized.push_str(r#"{"t":"view"}"#);
    out.send(oversized).unwrap();
    assert_eq!(out.telemetry().queued_bytes, 0);
    assert!(out.take_needs_full_resync());

    let mut delta = String::with_capacity(MAX_PENDING_VIEW_BYTES);
    delta.push_str(r#"{"t":"view_delta"}"#);
    out.send(r#"{"t":"view"}"#.into()).unwrap();
    assert_eq!(drain_one(&writer), r#"{"t":"view"}"#);
    // Fill the budget even though the serialized content is small.
    out.send(delta).unwrap();
    assert_eq!(out.telemetry().queued_bytes, MAX_PENDING_VIEW_BYTES);
    let full = r#"{"t":"view","frame":2}"#;
    out.send(full.into()).unwrap();
    assert_eq!(out.telemetry().queued_bytes, full.len());
    assert_eq!(out.telemetry().dropped_stale_views, 2);
    assert!(!out.take_needs_full_resync());
    assert_eq!(drain_one(&writer), full);
}

#[test]
fn event_overload_rejects_new_events_and_drains_every_accepted_event() {
    let (writer, out) = paused_out();
    let mut first = String::with_capacity(MAX_PENDING_EVENT_BYTES);
    first.push_str(r#"{"t":"chat"}"#);
    out.send(first).unwrap();
    let rejected = r#"{"t":"browse"}"#;
    assert_eq!(out.send(rejected.into()).unwrap_err().0, rejected);
    assert_eq!(drain_one(&writer), r#"{"t":"chat"}"#);
    assert!(matches!(writer.next_batch(&mut Vec::new(), 1), Next::Close { overloaded: true }));

    let (writer, out) = paused_out();
    for sequence in 0..MAX_PENDING_EVENTS {
        out.send(format!(r#"{{"t":"chat","sequence":{sequence}}}"#))
            .unwrap();
    }
    assert!(out.send(rejected.into()).is_err());
    for sequence in 0..MAX_PENDING_EVENTS {
        assert_eq!(
            drain_one(&writer),
            format!(r#"{{"t":"chat","sequence":{sequence}}}"#)
        );
    }
    assert!(matches!(writer.next_batch(&mut Vec::new(), 1), Next::Close { overloaded: true }));
    writer.finish_session();
    assert_eq!(out.telemetry().queued_bytes, 0);
}

#[test]
fn telemetry_sums_backlogs_and_takes_maximum_write_times() {
    let (writer_a, a) = paused_out();
    let (writer_b, b) = paused_out();
    for _ in 0..3 {
        a.send(r#"{"t":"view"}"#.into()).unwrap();
    }
    b.send(r#"{"t":"chat"}"#.into()).unwrap();
    writer_a.record_write(Duration::from_millis(21));
    writer_a.record_write(Duration::from_millis(1));
    writer_b.record_write(Duration::from_millis(5));
    let totals = WsOut::aggregate_telemetry([&a, &b]);
    assert_eq!(
        totals,
        WsTelemetry {
            queued_bytes: r#"{"t":"view"}{"t":"chat"}"#.len(),
            dropped_stale_views: 2,
            last_write_ms: 5,
            max_write_stall_ms: 21,
        }
    );
}

const IO_TIMEOUT: Duration = Duration::from_secs(8);

fn connect_ws(addr: SocketAddr, key: &str) -> WebSocket<TcpStream> {
    let stream = TcpStream::connect_timeout(&addr, IO_TIMEOUT).unwrap();
    stream.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
    stream.set_write_timeout(Some(IO_TIMEOUT)).unwrap();
    let url = format!("ws://{addr}/?key={key}&view=delta");
    tungstenite::client(url, stream).unwrap().0
}

fn ping(ws: &mut WebSocket<TcpStream>, request: &str, expected: Value) {
    ws.send(Message::Text(request.into())).unwrap();
    let reply = ws.read().unwrap().into_text().unwrap();
    assert_eq!(serde_json::from_str::<Value>(&reply).unwrap(), expected);
}


#[test]
fn large_outbound_text_reassembles_across_utf8_boundaries() {
    use tungstenite::protocol::Role;
    let text = "界".repeat(WS_FRAGMENT + 1);
    let mut server = WebSocket::from_raw_socket(io::Cursor::new(Vec::new()), Role::Server, Some(ws_config()));
    queue_text(&mut server, &mut None, text.clone()).unwrap();
    queue_text(&mut server, &mut None, "next".into()).unwrap();
    server.flush().unwrap();
    server.get_mut().set_position(0);
    let mut client = WebSocket::from_raw_socket(server.get_mut(), Role::Client, None);
    assert_eq!(client.read().unwrap(), Message::Text(text));
    assert_eq!(client.read().unwrap(), Message::Text("next".into()));
}

#[test]
fn websocket_config_limits_frames_and_reassembled_messages() {
    use tungstenite::protocol::{frame::coding::{Data, OpCode}, frame::Frame, Role};
    for fragment in [false, true] {
        let mut client = WebSocket::from_raw_socket(io::Cursor::new(Vec::new()), Role::Client, None);
        if fragment {
            let first = Frame::message(vec![b'a'; MAX_WS_INPUT], OpCode::Data(Data::Text), false);
            let last = Frame::message(vec![b'b'], OpCode::Data(Data::Continue), true);
            client.send(Message::Frame(first)).unwrap();
            client.send(Message::Frame(last)).unwrap();
        } else {
            client.send(Message::Binary(vec![0; MAX_WS_INPUT + 1])).unwrap();
        }
        client.get_mut().set_position(0);
        let mut server = WebSocket::from_raw_socket(client.get_mut(), Role::Server, Some(ws_config()));
        assert!(matches!(server.read(), Err(WsError::Capacity(_))));
    }
}

#[test]
fn transport_capture_follows_the_surviving_view_and_flush() {
    let (writer, out) = paused_out();
    let packet = r#"{"t":"view"}"#;
    out.send_view_traced(false, packet.into(), out.view_start(), true).unwrap();
    assert_eq!(drain_one(&writer), packet);

    out.set_view_capture(1);
    let stale = out.view_start();
    out.set_view_capture(2);
    out.send_view_traced(false, packet.into(), stale, true).unwrap();
    assert_eq!(drain_one(&writer), packet);
    for delta in [false, false, true] {
        out.send_view_traced(delta, packet.into(), out.view_start(), true).unwrap();
    }
    let mut batch = Vec::new();
    assert!(matches!(writer.next_batch(&mut batch, 16), Next::Ready));
    let flush = Instant::now();
    let samples: Vec<_> = batch.into_iter().map(|message| {
        let wire = serde_json::from_str::<Value>(message.payload.as_text()).unwrap();
        let stamp = message.view.unwrap();
        assert_eq!(wire["transportCapture"], 2);
        assert_eq!(wire["transportSeq"], stamp.seq);
        serde_json::to_value(stamp.flushed(flush, flush, flush)).unwrap()
    }).collect();
    assert_eq!(samples.len(), 2);
    assert_eq!(samples[0]["seq"], 2);
    assert_eq!(samples[1]["seq"], 3);
    assert_eq!(samples[0]["flushedMs"], samples[1]["flushedMs"]);
    assert_eq!(samples[1].as_object().unwrap().len(), 6);
    writer.finish_write();
    out.set_view_capture(0);
    assert!(out.view_start().is_none());
    writer.finish_session();
    out.set_view_capture(3);
    assert!(out.view_start().is_none());
}

#[test]
fn idle_session_sends_protocol_ping_and_accepts_pong() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (events, _received) = channel();
    let worker = thread::spawn(move || serve_ws(listener.accept().unwrap().0, 1, events, admission::handshake().unwrap()));
    let mut ws = connect_ws(addr, "Idle");
    ws.get_ref().set_read_timeout(Some(Duration::from_secs(35))).unwrap();
    assert_eq!(ws.read().unwrap(), Message::Ping(b"dmrun".to_vec()));
    ws.flush().unwrap();
    ping(&mut ws, r#"{"t":"ping","id":1}"#, json!({"t":"pong","id":1}));
    ws.close(None).unwrap();
    worker.join().unwrap();
}

#[test]
fn loopback_ping_echo_bypasses_the_tick_and_preserves_ordinary_input() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (events, received) = channel();
    let worker = thread::spawn(move || serve_ws(listener.accept().unwrap().0, 41, events, admission::handshake().unwrap()));
    let mut ws = connect_ws(addr, "Rtt");
    // The application event receiver is intentionally idle during ping.
    ping(
        &mut ws,
        r#"{"t":"ping","id":42,"ts":1234}"#,
        json!({"t":"pong","id":42,"ts":1234}),
    );
    ping(
        &mut ws,
        r#"{ "id": {"a":[null,true,"测试"]}, "t": "ping" }"#,
        json!({"t":"pong","id":{"a":[null,true,"测试"]}}),
    );
    ping(
        &mut ws,
        r#"{"t":"ping","ts":12.5}"#,
        json!({"t":"pong","ts":12.5}),
    );
    for text in [
        r#"{"t":"cmd","command":"north"}"#,
        r#"{"query":"ping","t":"topic"}"#,
        r#"{"t":"winget_reply","value":"ok"}"#,
    ] {
        ws.send(Message::Text(text.into())).unwrap();
    }
    let NetEvent::Connect {
        conn: 41,
        login,
        out,
    } = received.recv_timeout(IO_TIMEOUT).unwrap()
    else {
        panic!("missing connect event")
    };
    assert_eq!(login.key, "Rtt");
    assert!(login.view_delta);
    for expected in [
        r#"{"t":"cmd","command":"north"}"#,
        r#"{"query":"ping","t":"topic"}"#,
        r#"{"t":"winget_reply","value":"ok"}"#,
    ] {
        assert!(
            matches!(received.recv_timeout(IO_TIMEOUT).unwrap(), NetEvent::Input { conn: 41, text } if text == expected)
        );
    }
    out.send(r#"{"t":"chat","text":"hello"}"#.into()).unwrap();
    assert_eq!(
        ws.read().unwrap().into_text().unwrap(),
        r#"{"t":"chat","text":"hello"}"#
    );
    ws.close(None).unwrap();
    assert!(matches!(ws.read().unwrap(), Message::Close(_)));
    assert!(matches!(
        received.recv_timeout(IO_TIMEOUT).unwrap(),
        NetEvent::Disconnect { conn: 41 }
    ));
    // Leave the peer socket open. The dedicated listener must still join
    // its reader on a close handshake.
    worker.join().unwrap();
    assert!(out.send("after close".into()).is_err());
}

#[test]
fn burst_websocket_upgrades_do_not_stall_or_leak_workers() {
    const CLIENTS: usize = 100;
    const COMMANDS: usize = 64;
    let listener = http_listener("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tiny_http::Server::from_listener(listener, None).unwrap();
    let (events, received) = channel();
    let (worker_done, finished) = channel();
    let dispatcher = thread::spawn(move || {
        let mut workers = Vec::new();
        for conn in 0..CLIENTS as u64 {
            let Some(req) = server.recv_timeout(IO_TIMEOUT).unwrap() else {
                break;
            };
            let events = events.clone();
            let worker_done = worker_done.clone();
            workers.push(thread::spawn(move || {
                upgrade_ws(req, events, conn, admission::handshake().unwrap());
                let _ = worker_done.send(conn);
            }));
        }
        workers
    });

    let start = Arc::new(Barrier::new(CLIENTS + 1));
    let clients: Vec<_> = (0..CLIENTS)
        .map(|id| {
            let start = start.clone();
            thread::spawn(move || {
                start.wait();
                let mut ws = connect_ws(addr, &format!("Burst{id}"));
                ping(
                    &mut ws,
                    &json!({"t":"ping","id":id}).to_string(),
                    json!({"t":"pong","id":id}),
                );
                for sequence in 0..COMMANDS {
                    let command = json!({"t":"cmd", "verb":"sequence", "arg":sequence});
                    ws.send(Message::Text(command.to_string().into())).unwrap();
                }
                ws
            })
        })
        .collect();
    let started = Instant::now();
    start.wait();
    let sockets: Vec<_> = clients
        .into_iter()
        .map(|client| client.join().unwrap())
        .collect();
    assert!(
        started.elapsed() < IO_TIMEOUT,
        "burst took {:?}",
        started.elapsed()
    );
    let mut logins = std::collections::HashSet::new();
    let mut received_commands = std::collections::HashMap::new();
    for _ in 0..CLIENTS * (COMMANDS + 1) {
        match received.recv_timeout(IO_TIMEOUT).unwrap() {
            NetEvent::Connect { conn, login, .. } => {
                assert!(logins.insert(login.key));
                assert!(received_commands.insert(conn, 0).is_none());
            }
            NetEvent::Input { conn, text } => {
                let command: serde_json::Value = serde_json::from_str(&text).unwrap();
                let sequence = received_commands.get_mut(&conn).unwrap();
                assert_eq!(command["t"], "cmd");
                assert_eq!(command["verb"], "sequence");
                assert_eq!(command["arg"].as_u64().unwrap(), *sequence);
                *sequence += 1;
            }
            _ => panic!("unexpected event during the command burst"),
        }
    }
    assert_eq!(received_commands.len(), CLIENTS);
    assert!(received_commands.values().all(|&count| count == COMMANDS as u64));
    drop(sockets);
    for _ in 0..CLIENTS {
        assert!(matches!(
            received.recv_timeout(IO_TIMEOUT).unwrap(),
            NetEvent::Disconnect { .. }
        ));
        finished
            .recv_timeout(IO_TIMEOUT)
            .expect("upgrade worker did not exit");
    }
    for worker in dispatcher.join().unwrap() {
        worker.join().unwrap();
    }
}

#[test]
fn telemetry_does_not_pin_views_or_starve_recovery() {
    let (writer, out) = paused_out();
    for _ in 0..MAX_PENDING_VIEWS {
        out.send_view_msg(true, "delta".into()).unwrap();
        out.send(r#"{"t":"clock"}"#.into()).unwrap();
    }
    assert_eq!(writer.pending_views(), MAX_PENDING_VIEWS);
    out.send_view_msg(true, "over".into()).unwrap();
    assert_eq!(writer.pending_views(), 0);
    assert!(out.waiting_for_full());
    out.send(r#"{"t":"server_stats"}"#.into()).unwrap();
    assert!(out.take_needs_full_resync());
    out.send_view_msg(false, "baseline".into()).unwrap();
    assert!(!writer.waiting_for_full());
    for _ in 0..MAX_PENDING_VIEWS {
        assert_eq!(drain_one(&writer), r#"{"t":"clock"}"#);
    }
    assert_eq!(drain_one(&writer), r#"{"t":"server_stats"}"#);
    assert_eq!(drain_one(&writer), "baseline");
}

#[test]
fn views_overtake_bulk_ui_flood_and_coalesce_statpanels_verbs() {
    let (writer, out) = paused_out();
    let browse = r#"{"t":"browse","options":"window=tgui","html":"<b>hello</b>"}"#;
    let winset_after = r#"{"t":"winset","control":"tgui","params":"is-visible=true"}"#;
    let output_after = r#"{"t":"output","control":"tgui:update","text":"{}"}"#;
    let stat_old = r#"{"t":"statpanels","active":"Status","panels":[{"name":"old"}]}"#;
    let stat_new = r#"{"t":"statpanels","active":"Status","panels":[{"name":"new"}]}"#;
    let verbs_old = r#"{"t":"verbs","list":["a"]}"#;
    let verbs_new = r#"{"t":"verbs","list":["b","c"]}"#;
    let view = r#"{"t":"view","frame":1}"#;
    let delta = r#"{"t":"vdelta","frame":2}"#;

    // Enqueue a join-time UI flood first, then viewport updates.
    out.send(browse.into()).unwrap();
    out.send(winset_after.into()).unwrap();
    out.send(output_after.into()).unwrap();
    out.send(stat_old.into()).unwrap();
    out.send(verbs_old.into()).unwrap();
    out.send(stat_new.into()).unwrap();
    out.send(verbs_new.into()).unwrap();
    out.send(view.into()).unwrap();
    out.send(delta.into()).unwrap();

    // Primary lane (views) overtakes bulk UI immediately.
    assert_eq!(drain_one(&writer), view);
    assert_eq!(drain_one(&writer), delta);

    // Bulk lane preserves browse -> winset -> output order and coalesces statpanels/verbs.
    assert_eq!(drain_one(&writer), browse);
    assert_eq!(drain_one(&writer), winset_after);
    assert_eq!(drain_one(&writer), output_after);
    assert_eq!(drain_one(&writer), stat_new);
    assert_eq!(drain_one(&writer), verbs_new);
    assert!(matches!(writer.next_batch(&mut Vec::new(), 1), Next::Idle));
    assert_eq!(out.telemetry().queued_bytes, 0);
}

#[test]
fn bulk_ui_lane_makes_progress_under_sustained_views_and_slices_batches() {
    let (writer, out) = paused_out();
    let big_a = format!(r#"{{"t":"browse","html":"{}"}}"#, "a".repeat(20 * 1024));
    let big_b = format!(r#"{{"t":"browse","html":"{}"}}"#, "b".repeat(20 * 1024));
    out.send(big_a.clone()).unwrap();
    out.send(big_b.clone()).unwrap();

    // Two primary batches run first, then anti-starvation yields one <= 32 KiB bulk slice.
    out.send(r#"{"t":"view","frame":1}"#.into()).unwrap();
    assert_eq!(drain_one(&writer), r#"{"t":"view","frame":1}"#);
    out.send(r#"{"t":"view","frame":2}"#.into()).unwrap();
    assert_eq!(drain_one(&writer), r#"{"t":"view","frame":2}"#);
    out.send(r#"{"t":"view","frame":3}"#.into()).unwrap();

    let mut batch = Vec::new();
    assert!(matches!(writer.next_batch(&mut batch, 16), Next::Ready));
    // Only the first 20 KiB browse fits in the 32 KiB bulk slice while view #3 is waiting.
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].payload.as_text(), big_a);
    batch.clear();
    writer.finish_write();

    // View #3 immediately runs next, before the second 20 KiB browse.
    assert_eq!(drain_one(&writer), r#"{"t":"view","frame":3}"#);
    assert_eq!(drain_one(&writer), big_b);
    assert!(matches!(writer.next_batch(&mut Vec::new(), 1), Next::Idle));
}
