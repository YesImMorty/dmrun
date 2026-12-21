//! Optional HTTP/3 WebTransport carrier for the existing ordered view rescue feed.
use std::{
    net::SocketAddr,
    sync::{atomic::Ordering, Arc, OnceLock},
    time::{Duration, Instant},
};

use anyhow::{bail, ensure, Context, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::{
    io::AsyncReadExt,
    time::{sleep, timeout},
};
use wtransport::endpoint::IncomingSession;
use wtransport::{Connection, Endpoint, Identity, RecvStream, SendStream, ServerConfig, VarInt};

use super::view_rescue::{self, AuxSlot, Control, Feed, Lookup, RescuePayload, IDLE, POLL_INTERVAL, WAIT};

const PATH: &str = "/dmrun-view-quic";
const MAX_CONTROL: usize = 512;
const TRANSFER_LIMIT: Duration = Duration::from_millis(300);
fn transfer_limit(rtt: Duration) -> Duration {
    TRANSFER_LIMIT.max(rtt.saturating_mul(2))
}
const MAX_STREAMS: usize = 12;
static OFFER: OnceLock<Value> = OnceLock::new();

pub(super) fn offer() -> Option<&'static Value> {
    OFFER.get()
}

pub(super) fn start() -> Result<()> {
    listen(None)
}

pub(crate) fn proxy() -> Result<()> {
    let upstream: SocketAddr = crate::settings::env_var("DMRUN_VIEW_QUIC_UPSTREAM")
        .context("DMRUN_VIEW_QUIC_UPSTREAM is required")?
        .parse()?;
    ensure!(
        upstream.ip().is_loopback() && upstream.port() != 0,
        "WebTransport sidecar upstream must be loopback"
    );
    ensure!(
        crate::settings::env_var("DMRUN_VIEW_QUIC_BIND").is_ok(),
        "DMRUN_VIEW_QUIC_BIND is required"
    );
    listen(Some(upstream))?;
    loop {
        std::thread::park();
    }
}

fn listen(upstream: Option<SocketAddr>) -> Result<()> {
    let read = |name| crate::settings::env_var(name).with_context(|| format!("{name} is required"));
    let parse_url_and_pin = || -> Result<(url::Url, Option<String>)> {
        let url = url::Url::parse(&read("DMRUN_VIEW_QUIC_URL")?)?;
        ensure!(
            url.scheme() == "https"
                && url.path() == PATH
                && url.query().is_none()
                && url.fragment().is_none()
                && url.username().is_empty()
                && url.password().is_none()
                && url.host().is_some(),
            "Invalid WebTransport URL"
        );
        let pin = crate::settings::env_var("DMRUN_VIEW_QUIC_CERT_SHA256")
            .ok()
            .filter(|p| !p.is_empty());
        ensure!(
            pin.as_ref()
                .is_none_or(|p| p.len() == 64 && p.bytes().all(|b| b.is_ascii_hexdigit())),
            "Invalid WebTransport certificate pin"
        );
        Ok((url, pin))
    };
    let Ok(bind) = crate::settings::env_var("DMRUN_VIEW_QUIC_BIND") else {
        if upstream.is_none()
            && view_rescue::enabled()
            && crate::settings::env_var("DMRUN_VIEW_QUIC_URL")
                .ok()
                .is_some_and(|s| !s.is_empty())
        {
            let (url, pin) = parse_url_and_pin()?;
            let _ = OFFER.set(json!({"url":url.as_str(),"pin":pin}));
            eprintln!("[net] advertising external WebTransport lane at {}", url.as_str());
        }
        return Ok(());
    };
    ensure!(view_rescue::enabled(), "WebTransport requires DMRUN_VIEW_RESCUE=1");
    let bind: SocketAddr = bind.parse().context("WebTransport bind address")?;
    let (url, pin) = parse_url_and_pin()?;
    let origin = url::Url::parse(&read("DMRUN_VIEW_QUIC_ORIGIN")?)?;
    ensure!(
        origin.host() == url.host() && (origin.scheme() == "https" || bind.ip().is_loopback()),
        "WebTransport requires the configured game origin on the same host"
    );
    let origin = origin.origin().ascii_serialization();
    let source = crate::settings::env_var("DMRUN_VIEW_QUIC_SOURCE")
        .ok()
        .map(|value| value.parse::<std::net::IpAddr>())
        .transpose()?;
    let datagrams = crate::settings::env_var("DMRUN_VIEW_QUIC_DATAGRAMS").as_deref() == Ok("1");
    let cert = read("DMRUN_VIEW_QUIC_CERT")?;
    let key = read("DMRUN_VIEW_QUIC_KEY")?;
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    // The locked server enables Tokio rt, without rt-multi-thread. Shard
    // sessions across independent reactors and keep acceptance on the first.
    let endpoint = runtime.block_on(async {
        let identity = Identity::load_pemfiles(cert, key).await?;
        let config = ServerConfig::builder()
            .with_bind_address(bind)
            .with_identity(identity)
            .build();
        Ok::<_, anyhow::Error>(Endpoint::server(config)?)
    })?;
    let count = std::thread::available_parallelism().map_or(2, usize::from).clamp(2, 4);
    let mut workers = vec![runtime.handle().clone()];
    for i in 1..count {
        let worker = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        workers.push(worker.handle().clone());
        std::thread::Builder::new()
            .name(format!("dmrun-view-quic-{i}"))
            .spawn(move || worker.block_on(std::future::pending::<()>()))?;
    }
    let mut next = workers.into_iter().cycle();
    eprintln!("[net] WebTransport listening on {}", endpoint.local_addr()?);
    std::thread::Builder::new()
        .name("dmrun-view-quic".into())
        .spawn(move || {
            runtime.block_on(async move {
                loop {
                    let incoming = endpoint.accept().await;
                    if let Some(slot) = AuxSlot::reserve() {
                        let origin = origin.clone();
                        next.next().unwrap().spawn(async move {
                            let _ = accept(incoming, &origin, slot, upstream, source, datagrams).await;
                        });
                    }
                }
            })
        })?;
    let _ = OFFER.set(json!({"url":url.as_str(),"pin":pin}));
    Ok(())
}

async fn accept(
    incoming: IncomingSession,
    origin: &str,
    mut slot: AuxSlot,
    upstream: Option<SocketAddr>,
    source: Option<std::net::IpAddr>,
    datagrams: bool,
) -> Result<()> {
    let request = timeout(Duration::from_secs(3), incoming).await??;
    if request.path() != PATH
        || request.origin() != Some(origin)
        || source.is_some_and(|allowed| allowed != request.remote_address().ip())
    {
        request.forbidden().await;
        return Ok(());
    }
    let address = request.remote_address().ip();
    let connection = timeout(Duration::from_secs(3), request.accept()).await??;
    let result = if let Some(upstream) = upstream {
        bridge(&connection, upstream, address, &mut slot, datagrams).await
    } else {
        session(&connection, address, &mut slot, datagrams).await
    };
    connection.close(VarInt::from_u32(0), b"");
    result
}

struct Attached(Arc<Feed>);

impl Drop for Attached {
    fn drop(&mut self) {
        self.0.attached.store(false, Ordering::Release);
        self.0.primary.unpark();
    }
}

struct IncomingControls {
    reader: RecvStream,
    bytes: Vec<u8>,
}

impl IncomingControls {
    async fn next(&mut self) -> Result<Control> {
        loop {
            if let [hi, lo, ..] = self.bytes.as_slice() {
                let len = u16::from_be_bytes([*hi, *lo]) as usize;
                ensure!((1..=MAX_CONTROL).contains(&len), "Invalid view control length");
                if self.bytes.len() >= len + 2 {
                    let message = serde_json::from_slice(&self.bytes[2..len + 2])?;
                    self.bytes.drain(..len + 2);
                    return Ok(message);
                }
            }
            let mut chunk = [0; MAX_CONTROL + 2];
            let n = AsyncReadExt::read(&mut self.reader, &mut chunk).await?;
            if n == 0 {
                bail!("View control closed");
            }
            self.bytes.extend_from_slice(&chunk[..n]);
        }
    }
}

async fn write_control(connection: &Connection, writer: &mut SendStream, text: &str) -> Result<()> {
    let len = u16::try_from(text.len())?;
    timeout(transfer_limit(connection.rtt()), async {
        writer.write_all(&len.to_be_bytes()).await?;
        writer.write_all(text.as_bytes()).await
    })
    .await??;
    Ok(())
}

async fn session(
    connection: &Connection,
    address: std::net::IpAddr,
    slot: &mut AuxSlot,
    datagrams: bool,
) -> Result<()> {
    let (mut writer, reader) = timeout(Duration::from_secs(3), connection.accept_bi()).await??;
    let mut controls = IncomingControls {
        reader,
        bytes: Vec::new(),
    };
    let Control::RescuePair { ticket, session } = timeout(Duration::from_secs(3), controls.next()).await?? else {
        bail!("Unpaired WebTransport session");
    };
    let ticket = ticket.parse()?;
    let feed =
        tokio::task::spawn_blocking(move || view_rescue::preflight(ticket, &session, address, true).map(Attached))
            .await?
            .context("Invalid view pairing")?;
    ensure!(slot.pair(), "No auxiliary slot");
    let generation = datagrams.then(|| rand::random::<u32>().max(1));
    let mut ready = json!({"t":"rescue_ready"});
    if let Some(generation) = generation {
        ready["generation"] = json!(generation);
    }
    write_control(connection, &mut writer, &ready.to_string()).await?;
    feed.0.paired.store(true, Ordering::Release);
    feed.0.push_enabled.store(true, Ordering::Release);
    let _ = connection.send_datagram(b"dmrun-view-quic-v1");

    let mut pending: Option<(u32, Duration, Instant)> = None;
    let mut next_lookup = Instant::now();
    let mut last_from = 0;
    let mut last_pushed = 0u32;
    let mut idle = Instant::now() + IDLE;
    let mut active = tokio::task::JoinSet::new();
    loop {
        let now = Instant::now();
        if now >= idle || !feed.0.alive.load(Ordering::Acquire) {
            break;
        }
        let wait = if pending.is_some() {
            Duration::from_millis(4)
        } else {
            Duration::from_millis(100)
        };
        tokio::select! {
            biased;
            command = controls.next() => match command? {
                Control::RescueGet { from, grace } if from > 0 && grace <= 45 => {
                    if now >= next_lookup && from >= last_from && pending.is_none() {
                        next_lookup = now + POLL_INTERVAL;
                        last_from = from;
                        idle = now + IDLE;
                        pending = Some((from, Duration::from_millis(u64::from(grace)), now + WAIT));
                    }
                }
                Control::RescueCancel { through } => {
                    if pending.is_some_and(|(seq, _, _)| seq <= through) { pending = None; }
                }
                Control::RescuePush { enable } => {
                    feed.0.push_enabled.store(enable, Ordering::Release);
                    idle = now + IDLE;
                }
                Control::RescueKeepalive => { idle = now + IDLE; }
                _ => bail!("Invalid post-pair control"),
            },
            _ = feed.0.quic_notify.notified() => {},
            _ = active.join_next(), if !active.is_empty() => {},
            _ = sleep(wait) => {},
            _ = connection.closed() => break,
        }
        if let Some((seq, grace, expires)) = pending {
            let now = Instant::now();
            match feed.0.lookup(seq, now, grace) {
                Lookup::Ready(packets) if active.len() + packets.len() <= MAX_STREAMS => {
                    last_pushed = last_pushed.max(seq + packets.len().saturating_sub(1) as u32);
                    pending = None;
                    for packet in packets {
                        let conn = connection.clone();
                        active.spawn(async move {
                            let _ = send_packet(&conn, packet, generation).await;
                        });
                    }
                }
                Lookup::Pending | Lookup::WaitUntil(_) | Lookup::Ready(_) if now < expires => {}
                result => {
                    pending = None;
                    let barrier = matches!(result, Lookup::Barrier);
                    write_control(
                        connection,
                        &mut writer,
                        &format!(r#"{{"t":"rescue_miss","from":{seq},"barrier":{barrier}}}"#),
                    )
                    .await?;
                }
            }
        }
        if feed.0.push_enabled.load(Ordering::Acquire) && active.len() < MAX_STREAMS {
            let packets = feed.0.take_push(&mut last_pushed, Instant::now());
            if !packets.is_empty() {
                idle = Instant::now() + IDLE;
                if pending.is_some_and(|(seq, ..)| seq <= last_pushed) {
                    pending = None;
                }
                for packet in packets {
                    if active.len() >= MAX_STREAMS {
                        break;
                    }
                    let conn = connection.clone();
                    active.spawn(async move {
                        let _ = send_packet(&conn, packet, generation).await;
                    });
                }
            }
        }
    }
    Ok(())
}

async fn send_packet(connection: &Connection, packet: RescuePayload, generation: Option<u32>) -> Result<()> {
    let shards = generation
        .zip(connection.max_datagram_size())
        .and_then(|(generation, budget)| {
            let seq = match &packet {
                RescuePayload::Text(text) => {
                    let prefix = r#"{"t":"rescue_packet","seq":"#;
                    let (seq, _) = text.strip_prefix(prefix)?.split_once(',')?;
                    seq.parse().ok()?
                }
                RescuePayload::Binary(bytes) => {
                    if !bytes.starts_with(b"DMRB") {
                        return None;
                    }
                    u32::from_le_bytes(bytes.get(6..10)?.try_into().ok()?)
                }
            };
            super::view_rescue_datagram::encode(generation, seq, packet.as_bytes(), budget, true)
        });
    if shards.is_some_and(|items| items.into_iter().all(|shard| connection.send_datagram(shard).is_ok())) {
        return Ok(());
    }
    let limit = transfer_limit(connection.rtt());
    let mut stream = timeout(limit, async {
        Ok::<_, anyhow::Error>(connection.open_uni().await?.await?)
    })
    .await??;
    if !matches!(
        timeout(limit, async {
            stream.write_all(packet.as_bytes()).await?;
            stream.finish().await
        })
        .await,
        Ok(Ok(()))
    ) {
        let _ = stream.reset(VarInt::from_u32(1));
    }
    Ok(())
}

// Fixed loopback bridge. The existing DMRun auxiliary handler owns authentication,
// history and ordering; no message from this lane can enter gameplay input.
async fn bridge(
    connection: &Connection,
    upstream: SocketAddr,
    address: std::net::IpAddr,
    slot: &mut AuxSlot,
    datagrams: bool,
) -> Result<()> {
    use tungstenite::{client::IntoClientRequest, protocol::WebSocketConfig, Message};
    let (mut writer, reader) = timeout(Duration::from_secs(3), connection.accept_bi()).await??;
    let mut controls = IncomingControls {
        reader,
        bytes: Vec::new(),
    };
    let pair = timeout(Duration::from_secs(3), controls.next()).await??;
    ensure!(
        matches!(&pair, Control::RescuePair { session, .. } if !session.is_empty() || upstream.ip() == address && address.is_loopback()),
        "Unpaired WebTransport session"
    );
    let socket = timeout(Duration::from_secs(3), tokio::net::TcpStream::connect(upstream)).await??;
    let config = WebSocketConfig {
        max_message_size: Some(view_rescue::MAX_PACKET),
        max_frame_size: Some(view_rescue::MAX_PACKET),
        ..Default::default()
    };
    let mut request = format!("ws://{upstream}/ws?rescue=aux&quic=1").into_client_request()?;
    request
        .headers_mut()
        .insert("x-forwarded-for", address.to_string().parse()?);
    let (mut ws, _) = timeout(
        Duration::from_secs(3),
        tokio_tungstenite::client_async_with_config(request, socket, Some(config)),
    )
    .await??;
    timeout(
        transfer_limit(connection.rtt()),
        ws.send(Message::Text(serde_json::to_string(&pair)?)),
    )
    .await??;

    let response = timeout(Duration::from_secs(3), ws.next())
        .await?
        .context("Auxiliary pairing closed")??;
    ensure!(
        matches!(response, Message::Text(ref text) if super::message_type(text).as_deref() == Some("rescue_ready")),
        "Auxiliary pairing rejected"
    );
    ensure!(slot.pair(), "No auxiliary slot");
    let generation = datagrams.then(|| rand::random::<u32>().max(1));
    let mut ready = json!({"t":"rescue_ready"});
    if let Some(generation) = generation {
        ready["generation"] = json!(generation);
    }
    write_control(connection, &mut writer, &ready.to_string()).await?;
    let _ = connection.send_datagram(b"dmrun-view-quic-v1");
    timeout(
        transfer_limit(connection.rtt()),
        ws.send(Message::Text(r#"{"t":"rescue_push","enable":true}"#.into())),
    )
    .await??;

    let mut next_control = Instant::now();
    let mut active = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            command = controls.next() => {
                let command = command?;
                match &command {
                    Control::RescueGet { from, grace } if *from > 0 && *grace <= 45 => {
                        let now = Instant::now();
                        if now < next_control { continue; }
                        next_control = now + POLL_INTERVAL;
                    }
                    Control::RescueCancel { .. } | Control::RescueKeepalive => {}
                    _ => bail!("Invalid post-pair control"),
                }
                timeout(transfer_limit(connection.rtt()), ws.send(Message::Text(serde_json::to_string(&command)?))).await??;
            },
            response = ws.next() => match response {
                Some(Ok(Message::Text(packet))) => match super::message_type(&packet).as_deref() {
                    Some("rescue_packet") if active.len() < MAX_STREAMS => {
                        let conn = connection.clone();
                        active.spawn(async move { let _ = send_packet(&conn, RescuePayload::Text(packet), generation).await; });
                    }
                    Some("rescue_packet") => {}
                    Some("rescue_miss") => write_control(connection,&mut writer, &packet).await?,
                    _ => bail!("Invalid loopback response"),
                },
                Some(Ok(Message::Binary(packet))) if packet.starts_with(b"DMRB") && packet.len() >= 10 => {
                    if active.len() < MAX_STREAMS {
                        let conn = connection.clone();
                        active.spawn(async move { let _ = send_packet(&conn, RescuePayload::Binary(packet), generation).await; });
                    }
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => ws.flush().await?,
                _ => break,
            },
            _ = active.join_next(), if !active.is_empty() => {},
            _ = connection.closed() => break,
        }
    }
    Ok(())
}

#[test]
fn overseas_round_trip_timeout() {
    assert_eq!(transfer_limit(Duration::from_millis(12)), Duration::from_millis(300));
    assert_eq!(transfer_limit(Duration::from_millis(400)), Duration::from_millis(800));
}
