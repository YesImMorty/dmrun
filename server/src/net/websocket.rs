//! WebSocket acceptance, HTTP upgrades and session I/O.
use super::*;

pub fn spawn_ws(bind: std::net::SocketAddr, events: Sender<NetEvent>, next_conn: Arc<AtomicU64>) -> anyhow::Result<()> {
    let listener = TcpListener::bind(bind)?;
    thread::Builder::new().name("dmrun-ws-accept".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let conn = next_conn.fetch_add(1, Ordering::Relaxed);
            let events = events.clone();
            if let Some(handshake) = admission::handshake() {
                let _ = thread::Builder::new()
                    .name("dmrun-ws-session".into())
                    .spawn(move || serve_ws(stream, conn, events, handshake));
            }
        }
    })?;
    Ok(())
}

const MAX_WS_INPUT: usize = 1 << 20;
const WS_FRAGMENT: usize = 16 * 1024;
pub(super) const COMPRESSED_FRAGMENT: usize = 4096;

fn ws_config() -> tungstenite::protocol::WebSocketConfig {
    tungstenite::protocol::WebSocketConfig {
        write_buffer_size: WS_FRAGMENT,
        max_message_size: Some(MAX_WS_INPUT),
        max_frame_size: Some(MAX_WS_INPUT),
        ..Default::default()
    }
}

use dmrun_core::http_listener::{HANDSHAKE_TIMEOUT, WRITE_TIMEOUT};

fn reserve_ws(query: &str, address: std::net::IpAddr)
    -> Option<(Option<admission::Slot>, Option<view_rescue::AuxSlot>)>
{
    if query_param(query, "rescue") == "aux" {
        Some((None, Some(view_rescue::AuxSlot::reserve()?)))
    } else {
        Some((Some(admission::reserve(address)?), None))
    }
}

fn serve_ws(stream: TcpStream, conn: u64, events: Sender<NetEvent>, handshake: admission::Handshake) {
    if stream.set_nodelay(true).is_err()
        || stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT)).is_err()
        || stream.set_write_timeout(Some(WRITE_TIMEOUT)).is_err()
    {
        return;
    }
    let peer = stream.peer_addr().map(|a| a.ip()).ok();
    let Ok(reader_tcp) = stream.try_clone() else { return };
    let mut query = String::new();
    let mut ip = None;
    let mut slot = None;
    let tcp_ws = TcpWsStream { writer: stream, channel: None };
    let Ok(mut ws) = tungstenite::accept_hdr_with_config(tcp_ws, |req: &tungstenite::handshake::server::Request, resp| {
        query = req.uri().query().unwrap_or("").to_string();
        let forwarded = req.headers().get_all("x-forwarded-for").iter().last()
            .or_else(|| req.headers().get("x-real-ip")).and_then(|v| v.to_str().ok());
        let address = admission::address(peer, forwarded);
        slot = reserve_ws(&query, address);
        if slot.is_none() {
            return Err(tungstenite::http::Response::builder().status(429).body(Some("Player limit reached".into())).unwrap());
        }
        ip = Some(address);
        Ok(resp)
    }, Some(ws_config())) else { return };
    let Some((_player, aux)) = slot else { return; };
    let Ok(shutdown_sock) = reader_tcp.try_clone() else { return };
    let (reader, worker) = spawn_reader(reader_tcp);
    ws.get_mut().channel = Some(reader);
    drop(handshake);
    let via_quic_bridge = query_param(&query, "quic") == "1" && peer.is_some_and(|p| p.is_loopback());
    ws_session(ws, query, ip.unwrap(), conn, events, aux, via_quic_bridge);
    let _ = shutdown_sock.shutdown(Shutdown::Both);
    let _ = worker.join();
}

fn spawn_reader<R: Read + Send + 'static>(mut reader: R) -> (ChannelRead, thread::JoinHandle<()>) {
    let (tx, incoming) = std::sync::mpsc::sync_channel(32);
    let stopped = Arc::new(AtomicBool::new(false));
    let reader_stopped = stopped.clone();
    let session_thread = thread::current();
    let worker = thread::spawn(move || {
        let mut data = [0; 8192];
        while !reader_stopped.load(Ordering::Relaxed) {
            match reader.read(&mut data) {
                Ok(0) => break,
                Ok(n) => {
                    if tx.send(Ok(data[..n].to_vec())).is_err() {
                        break;
                    }
                    session_thread.unpark();
                }
                Err(e) if matches!(e.kind(), io::ErrorKind::Interrupted | io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => continue,
                Err(e) => {
                    let _ = tx.send(Err(e));
                    break;
                }
            }
        }
        drop(tx);
        session_thread.unpark();
    });
    (ChannelRead { incoming, pending: io::Cursor::new(Vec::new()), stopped }, worker)
}

fn ws_session<S: Read + Write>(mut ws: tungstenite::WebSocket<S>, query: String,
    address: std::net::IpAddr, conn: u64, events: Sender<NetEvent>, aux: Option<view_rescue::AuxSlot>, via_quic_bridge: bool) {
    if let Some(aux) = aux {
        return view_rescue::serve(ws, address, aux, via_quic_bridge);
    }
    let _ws_metric_guard = crate::metrics::WsConnGuard::new();
    let view_param = query_param(&query, "view");
    let view_binary = matches!(view_param.as_str(), "bin" | "binary");
    let mut token = query_param(&query, "token");
    let mut watch = None;
    let mut rescue_binding = None;
    let wants_rescue = view_rescue::enabled() && query_param(&query, "rescue") == "main";
    let mut auth_verified = false;
    let key = if let Some(auth) = crate::auth::get() {
        let session = query_param(&query, "session");
        if !session.is_empty() { token = session; }
        let Ok(key) = auth.game_key(&token) else {
            eprintln!("[ws-close] conn={conn} key=- bin={view_binary} reason=session_expired");
            let _ = ws.send(Message::Text(r#"{"t":"denied","reason":"session_expired"}"#.into()));
            let _ = ws.close(None);
            return;
        };
        if wants_rescue { rescue_binding = Some(view_rescue::binding(&token)); }
        watch = Some((auth, std::mem::take(&mut token), key.clone(), Instant::now()+Duration::from_secs(5)));
        auth_verified = true;
        key
    } else {
        let session = query_param(&query, "session");
        let auth_token = if !session.is_empty() {
            Some(session)
        } else if token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
            Some(std::mem::take(&mut token))
        } else {
            None
        };
        if let (Some(auth), Some(auth_token)) = (crate::auth::http_service(), auth_token) {
            let Ok(key) = auth.game_key(&auth_token) else {
                eprintln!("[ws-close] conn={conn} key=- bin={view_binary} reason=session_expired");
                let _ = ws.send(Message::Text(r#"{"t":"denied","reason":"session_expired"}"#.into()));
                let _ = ws.close(None);
                return;
            };
            if wants_rescue { rescue_binding = Some(view_rescue::binding(&auth_token)); }
            token.clear();
            watch = Some((auth, auth_token, key.clone(), Instant::now()+Duration::from_secs(5)));
            auth_verified = true;
            key
        } else {
            if wants_rescue && address.is_loopback() { rescue_binding = Some(view_rescue::binding("")); }
            query_param(&query, "key")
        }
    };
    let log_key = if key.is_empty() { "-".to_string() } else { key.clone() };
    let mut codec = if query_param(&query, "compress") == "deflate" {
        match deflate::Encoder::new() {
            Ok(codec) => {
                ws.set_config(|config| config.write_buffer_size = COMPRESSED_FRAGMENT);
                Some(codec)
            }
            Err(error) => { eprintln!("[net] using text frames: {error}"); None }
        }
    } else { None };
    let mut outbound = BrowserOut::new(
        view_binary || query_param(&query, "appearances") == "cache",
        view_binary || query_param(&query, "order") == "runs",
        view_binary || query_param(&query, "layers") == "cache",
    );
    outbound.rejoin_from = query_param(&query, "rejoin_from").parse().ok();
    outbound.resume = query_param(&query,"resume").parse().ok();
    outbound.edge_guard = query_param(&query, "edge") == "guard";
    outbound.sight_shade.store(query_param(&query, "sight") == "shade", Ordering::Relaxed);
    outbound.pose_deltas = query_param(&query, "poses") == "1"
        || (view_binary && query_param(&query, "poses") != "0");
    outbound.view_binary = view_binary;
    outbound.ext2 = query_param(&query,"ext2")=="1";
    outbound.ws_deflate = codec.is_some();
    // Perform any SQLite ownership check on this connection thread, off the VM tick loop.
    outbound.ckey_owned_by_http_auth = if !auth_verified && !address.is_loopback() {
        let ck = crate::world::ckey(&crate::world::clean_key(&key));
        !ck.is_empty() && crate::auth::http_service().is_some_and(|a| a.owns_ckey(&ck))
    } else {
        false
    };
    let supports_sight_turf = query_param(&query, "sight_turf") == "1";
    let outbound = Arc::new(outbound);
    let out = WsOut {
        sink: OutSink::Browser(outbound.clone()),
        native_catalog: None,
        ss14: false,
        auth_verified,
        supports_sight_turf,
        byond_hub_info: None,
    };
    let login = Login {
        key,
        locale: match query_param(&query, "locale") {
            l if l.is_empty() => "en".to_string(),
            l => l,
        },
        token,
        cid: query_param(&query, "cid").chars().filter(char::is_ascii_digit).take(10).collect(),
        address: address.to_string(),
        view_delta: view_param == "delta" || view_binary,
    };
    if events.send(NetEvent::Connect { conn, login, out }).is_err() {
        eprintln!("[ws-close] conn={conn} key={log_key} bin={view_binary} reason=events_closed");
        return;
    }
    let mut rescue: Option<view_rescue::Offer> = None;
    let mut rescue_seq = 0u32;
    let mut numbered = false;
    let mut replay = Vec::new();
    let mut next_offer = Instant::now();
    #[allow(unused_mut)]
    let mut rescue_capable = serde_json::json!({ "t": "rescue_capable" });
    #[cfg(feature = "view-quic")]
    if query_param(&query, "viewQuic") == "1" {
        if let Some(offer) = view_rescue_quic::offer() { rescue_capable["quic"] = offer.clone(); }
    }
    let use_quic = rescue_capable.get("quic").is_some();
    if rescue_binding.is_some() {
        if let Err(err) = write_text(&mut ws, &mut codec, &outbound, rescue_capable.to_string()) {
            eprintln!("[ws-close] conn={conn} key={log_key} bin={view_binary} reason=rescue_write_err:{err}");
            outbound.finish_session();
            let _ = events.send(NetEvent::Disconnect { conn });
            return;
        }
    }
    let mut last_write = Instant::now();
    let mut ping_deadline = None;
    const INTERVAL: Duration = Duration::from_secs(25);
    let mut batch = Vec::with_capacity(16);
    let mut measured = Vec::new();
    let mut reports = std::collections::VecDeque::<FlushedView>::new();
    let mut next_report = Instant::now();
    let close_reason: String;
    'session: loop {
        numbered |= rescue.as_ref().is_some_and(|offer| offer.feed.paired.load(Ordering::Acquire));
        if rescue.as_ref().is_some_and(view_rescue::Offer::retired) { rescue = None; }
        if let Some((auth, token, key, deadline)) = &mut watch {
            if Instant::now() >= *deadline {
                if auth.game_key(token).as_ref() != Ok(key) {
                    close_reason = "session_expired".to_string();
                    let _ = ws.send(Message::Text(r#"{"t":"denied","reason":"session_expired"}"#.into()));
                    let _ = ws.close(None);
                    break;
                }
                *deadline = Instant::now()+Duration::from_secs(5);
            }
        }
        let mut would_block = false;
        for _ in 0..64 {
            match ws.read() {
                Ok(Message::Text(t)) => {
                    if t.as_str() == r#"{"t":"rescue_open"}"# {
                        if let Some(binding) = rescue_binding {
                            let now = Instant::now();
                            if now >= next_offer && rescue.is_none() {
                                next_offer = now + Duration::from_secs(3);
                                if let Some(offer) = view_rescue::Offer::new(binding, use_quic) {
                                    let text = serde_json::json!({ "t": "rescue_offer", "ticket": offer.ticket.to_string() }).to_string();
                                    rescue = Some(offer);
                                    if let Err(err) = write_text(&mut ws, &mut codec, &outbound, text) {
                                        close_reason = format!("write_err:{err}");
                                        break 'session;
                                    }
                                }
                            }
                        }
                    } else if let Some(pong) = ping_reply(t.as_str()) {
                        if let Err(err) = write_text(&mut ws, &mut codec, &outbound, pong) {
                            close_reason = format!("write_err:{err}");
                            break 'session;
                        }
                    } else if events.send(NetEvent::Input { conn, text: t.to_string() }).is_err() {
                        close_reason = "events_closed".to_string();
                        break 'session;
                    }
                }
                Ok(Message::Pong(data)) if data == b"dmrun" => { ping_deadline = None; }
                Ok(Message::Close(frame)) => {
                    close_reason = match frame {
                        Some(f) if !f.reason.is_empty() => format!("client_close({:?}:{})", f.code, f.reason),
                        Some(f) => format!("client_close({:?})", f.code),
                        None => "client_close".to_string(),
                    };
                    let _ = ws.flush();
                    break 'session;
                }
                Ok(_) => {}
                Err(WsError::Io(e)) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    would_block = true;
                    break;
                }
                Err(err) => {
                    close_reason = format!("read_err:{err}");
                    break 'session;
                }
            }
        }
        if ping_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            close_reason = "ping_timeout".to_string();
            let _ = ws.close(None);
            break;
        }
        // Revisit reads after a bounded batch, even while producers keep the
        // queue nonempty. No queue lock is held during socket I/O.
        match outbound.next_batch(&mut batch, 16) {
            Next::Ready => {
                let start = Instant::now();
                numbered |= rescue.as_ref().is_some_and(|offer| offer.feed.paired.load(Ordering::Acquire));
                let keep = rescue.as_ref().is_some_and(|offer| offer.feed.attached.load(Ordering::Acquire));
                let backlog = outbound.pending_views() + usize::from(outbound.in_flight_bytes() > 128 * 1024);
                let players = admission::population();
                let written = batch.drain(..).try_for_each(|message| {
                    match message.payload {
                        payload @ (outbound::Payload::Text(_) | outbound::Payload::Shared(_)) => {
                            let raw_text = payload.into_text();
                            let text = if numbered && !view_binary {
                                rescue_seq = rescue_seq.checked_add(1).ok_or(WsError::ConnectionClosed)?;
                                let (wrapped, record) = view_rescue::wrap(rescue_seq, raw_text, start, keep, message.moving);
                                if keep { replay.push(record); }
                                wrapped
                            } else {
                                raw_text
                            };
                            if let Some(codec) = codec.as_mut() {
                                codec.adapt(backlog, players, text.len());
                            }
                            if let Some(view) = message.view {
                                let write_start = Instant::now();
                                let mut encoded = write_start;
                                queue_text_marked(&mut ws, &mut codec, text, Some(&mut encoded))?;
                                measured.push((view, write_start, encoded));
                                Ok(())
                            } else {
                                queue_text(&mut ws, &mut codec, text)
                            }
                        }
                        outbound::Payload::Binary(mut bytes) => {
                            let mut view_stamp = message.view;
                            if view_binary && bytes.len() >= 10 && &bytes[0..4] == b"DMRB" && bytes[4] == 1 {
                                rescue_seq = rescue_seq.checked_add(1).ok_or(WsError::ConnectionClosed)?;
                                bytes[6..10].copy_from_slice(&rescue_seq.to_le_bytes());
                                if let Some(view) = view_stamp.as_mut() {
                                    view.seq = rescue_seq;
                                }
                            }
                            if keep {
                                if let Some(record)=view_rescue::binary(&bytes,start,message.moving){replay.push(record);}
                            }
                            if let Some(codec) = codec.as_mut() {
                                codec.adapt(backlog, players, bytes.len());
                            }
                            let write_start=Instant::now();
                            let mut encoded=write_start;
                            queue_binary_marked(&mut ws, &mut codec, bytes, Some(&mut encoded))?;
                            if let Some(view)=view_stamp {measured.push((view,write_start,encoded));}
                            Ok(())
                        }
                    }
                }).and_then(|()| ws.flush());
                let flushed = Instant::now();
                outbound.record_write(flushed.duration_since(start));
                outbound.finish_write();
                if let Err(err) = written {
                    close_reason = format!("write_err:{err}");
                    break 'session;
                }
                if let Some(offer) = &rescue { offer.feed.commit(replay.drain(..), flushed); }
                for (view, write_start, encoded) in measured.drain(..) {
                    if reports.len() == 128 { reports.pop_front(); }
                    reports.push_back(view.flushed(write_start, encoded, flushed));
                }
                last_write = flushed;
            }
            Next::Close { overloaded } => {
                use tungstenite::protocol::{frame::coding::CloseCode, CloseFrame};
                close_reason = if overloaded {
                    "overloaded".to_string()
                } else {
                    match outbound.close_reason() {
                        Some("server_close") | None => "server_close".to_string(),
                        Some(sub) => format!("server_close:{sub}"),
                    }
                };
                let reason = overloaded.then(|| CloseFrame {
                    code: CloseCode::Again,
                    reason: "WebSocket event backlog exceeded".into(),
                });
                let _ = ws.close(reason);
                let _ = ws.flush();
                break 'session;
            }
            Next::Idle if would_block => {
                let now = Instant::now();
                let capture = outbound.capture();
                reports.retain(|report| report.capture == capture);
                // Give game traffic priority. Do not wait for a report or add it
                // to the game FIFO when that FIFO still has work.
                if !reports.is_empty() && now >= next_report {
                    let packet = serde_json::json!({ "t": "movement_transport", "capture": capture, "samples": reports });
                    reports.clear();
                    if let Err(err) = queue_text(&mut ws, &mut codec, packet.to_string()).and_then(|()| ws.flush()) {
                        close_reason = format!("write_err:{err}");
                        break;
                    }
                    next_report = Instant::now() + Duration::from_millis(250);
                    continue;
                }
                if ping_deadline.is_none() && now >= last_write + INTERVAL {
                    if let Err(err) = ws.send(Message::Ping(b"dmrun".to_vec())) {
                        close_reason = format!("write_err:{err}");
                        break;
                    }
                    last_write = now;
                    ping_deadline = Some(now + INTERVAL);
                }
                let mut deadline = ping_deadline.unwrap_or(last_write + INTERVAL);
                if !reports.is_empty() { deadline = deadline.min(next_report); }
                if let Some(expiry) = rescue.as_ref().and_then(view_rescue::Offer::idle_deadline) { deadline = deadline.min(expiry); }
                if let Some((_,_,_,check)) = &watch { deadline = deadline.min(*check); }
                thread::park_timeout(deadline.saturating_duration_since(now));
            }
            Next::Idle => {}
        }
    }
    eprintln!("[ws-close] conn={conn} key={log_key} bin={view_binary} reason={close_reason}");
    outbound.finish_session();
    drop(ws);
    let _ = events.send(NetEvent::Disconnect { conn });
}

// The protocol writer retains its largest frame buffer for the connection.
// Fragment large messages so a login asset cannot size every later write.
fn queue_text<S: Read + Write>(ws: &mut tungstenite::WebSocket<S>, codec: &mut Option<deflate::Encoder>, text: String) -> tungstenite::Result<()> {
    queue_text_marked(ws, codec, text, None)
}

fn queue_text_marked<S: Read + Write>(
    ws: &mut tungstenite::WebSocket<S>, codec: &mut Option<deflate::Encoder>, text: String,
    mut encoded: Option<&mut Instant>,
) -> tungstenite::Result<()> {
    use tungstenite::protocol::frame::{coding::{Data, OpCode}, Frame};
    if let Some(codec) = codec {
        return codec.frames(&text, |bytes, first, last| {
            if last {
                if let Some(encoded) = encoded.take() { *encoded = Instant::now(); }
            }
            if first && last { return ws.write(Message::Binary(bytes)); }
            let op = if first { Data::Binary } else { Data::Continue };
            ws.write(Message::Frame(Frame::message(bytes, OpCode::Data(op), last)))
        });
    }
    if text.len() <= WS_FRAGMENT {
        if let Some(encoded) = encoded { *encoded = Instant::now(); }
        return ws.write(Message::Text(text));
    }
    let chunks = text.as_bytes().chunks(WS_FRAGMENT);
    let count = chunks.len();
    for (i, bytes) in chunks.enumerate() {
        let op = if i == 0 { Data::Text } else { Data::Continue };
        let frame = Frame::message(bytes.to_vec(), OpCode::Data(op), i + 1 == count);
        if i + 1 == count {
            if let Some(encoded) = encoded.take() { *encoded = Instant::now(); }
        }
        ws.write(Message::Frame(frame))?;
    }
    Ok(())
}

fn queue_binary_marked<S: Read + Write>(
    ws: &mut tungstenite::WebSocket<S>,
    codec: &mut Option<deflate::Encoder>,
    bytes: Vec<u8>,
    mut encoded: Option<&mut Instant>,
) -> tungstenite::Result<()> {
    use tungstenite::protocol::frame::{coding::{Data, OpCode}, Frame};
    if let Some(codec) = codec {
        return codec.frames_bytes(&bytes, |chunk, first, last| {
            if last {
                if let Some(encoded) = encoded.take() { *encoded = Instant::now(); }
            }
            if first && last { return ws.write(Message::Binary(chunk)); }
            let op = if first { Data::Binary } else { Data::Continue };
            ws.write(Message::Frame(Frame::message(chunk, OpCode::Data(op), last)))
        });
    }
    if bytes.len() <= WS_FRAGMENT {
        if let Some(encoded) = encoded { *encoded = Instant::now(); }
        return ws.write(Message::Binary(bytes));
    }
    let chunks = bytes.chunks(WS_FRAGMENT);
    let count = chunks.len();
    for (i, chunk) in chunks.enumerate() {
        let op = if i == 0 { Data::Binary } else { Data::Continue };
        let frame = Frame::message(chunk.to_vec(), OpCode::Data(op), i + 1 == count);
        if i + 1 == count {
            if let Some(encoded) = encoded.take() { *encoded = Instant::now(); }
        }
        ws.write(Message::Frame(frame))?;
    }
    Ok(())
}

fn write_text<S: Read + Write>(ws: &mut tungstenite::WebSocket<S>, codec: &mut Option<deflate::Encoder>, out: &BrowserOut, text: String) -> tungstenite::Result<()> {
    let start = Instant::now();
    let result = queue_text(ws, codec, text).and_then(|()| ws.flush());
    out.record_write(start.elapsed());
    result
}

struct ChannelRead {
    incoming: Receiver<io::Result<Vec<u8>>>,
    pending: io::Cursor<Vec<u8>>,
    stopped: Arc<AtomicBool>,
}

impl Drop for ChannelRead {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
    }
}

impl Read for ChannelRead {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pending.position() as usize == self.pending.get_ref().len() {
            match self.incoming.try_recv() {
                Ok(Ok(data)) => self.pending = io::Cursor::new(data),
                Ok(Err(e)) => return Err(e),
                Err(TryRecvError::Empty) => return Err(io::ErrorKind::WouldBlock.into()),
                Err(TryRecvError::Disconnected) => return Ok(0),
            }
        }
        self.pending.read(buf)
    }
}

struct TcpWsStream {
    writer: TcpStream,
    channel: Option<ChannelRead>,
}

impl Read for TcpWsStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match &mut self.channel {
            Some(ch) => ch.read(buf),
            None => self.writer.read(buf),
        }
    }
}

impl Write for TcpWsStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> { self.writer.write(buf) }
    fn flush(&mut self) -> io::Result<()> { self.writer.flush() }
}

// tiny-http owns separate socket halves. A bounded reader thread lets the
// websocket loop send immediately while the peer is idle, without buffering an
// unlimited amount of incoming data.
struct UpgradedStream {
    channel: ChannelRead,
    writer: Box<dyn Write + Send>,
}
impl Read for UpgradedStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.channel.read(buf)
    }
}
impl Write for UpgradedStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> { self.writer.write(buf) }
    fn flush(&mut self) -> io::Result<()> { self.writer.flush() }
}

pub(super) fn http_address(req: &tiny_http::Request, peer: Option<std::net::IpAddr>) -> std::net::IpAddr {
    let headers = req.headers();
    let forwarded = headers.iter().rev().find(|h| h.field.equiv("X-Forwarded-For"))
        .or_else(|| headers.iter().find(|h| h.field.equiv("X-Real-IP")));
    admission::address(peer, forwarded.map(|h| h.value.as_str()))
}

pub(super) fn upgrade_ws(req: tiny_http::Request, events: Sender<NetEvent>, conn: u64, handshake: admission::Handshake) {
    let mut builder = tungstenite::handshake::server::Request::builder()
        .method(req.method().as_str()).uri(req.url())
        .version(if req.http_version().1 >= 1 { tungstenite::http::Version::HTTP_11 } else { tungstenite::http::Version::HTTP_10 });
    for header in req.headers() {
        builder = builder.header(header.field.as_str().as_str(), header.value.as_str());
    }
    let response = builder.body(()).ok().and_then(|r| tungstenite::handshake::server::create_response(&r).ok());
    let Some(response) = response else {
        let _ = req.respond(tiny_http::Response::from_string("invalid WebSocket handshake").with_status_code(400));
        return;
    };
    let peer = req.remote_addr().map(|addr| addr.ip());
    let query = req.url().split_once('?').map(|(_, q)| q.to_string()).unwrap_or_default();
    let address = http_address(&req, peer);
    let Some((_player, aux)) = reserve_ws(&query, address) else {
        let _ = req.respond(tiny_http::Response::from_string("Player limit reached").with_status_code(429));
        return;
    };
    drop(handshake);
    let mut upgrade = tiny_http::Response::empty(101);
    for (name, value) in response.headers() {
        if name.as_str() != "connection" && name.as_str() != "upgrade" {
            if let Ok(header) = tiny_http::Header::from_bytes(name.as_str(), value.as_bytes()) {
                upgrade = upgrade.with_header(header);
            }
        }
    }
    let Some(socket) = req.upgrade_socket() else { return };
    let (reader, writer) = req.upgrade_split("websocket", upgrade);
    let (channel, worker) = spawn_reader(reader);
    let stream = UpgradedStream { channel, writer };
    let ws = tungstenite::WebSocket::from_raw_socket(stream, tungstenite::protocol::Role::Server, Some(ws_config()));
    let via_quic_bridge = query_param(&query, "quic") == "1" && peer.is_some_and(|p| p.is_loopback());
    ws_session(ws, query, address, conn, events, aux, via_quic_bridge);
    let _ = socket.shutdown(Shutdown::Both);
    let _ = worker.join();
}

#[cfg(test)]
mod tests;
