//! A bounded, opt-in replay of views that have already flushed on the primary socket.
use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::sync::{Arc, LazyLock, Mutex, Weak, atomic::{AtomicBool, AtomicUsize, Ordering}};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use tungstenite::{Error, Message, WebSocket};
use uuid::Uuid;

static MAX_PEERS: LazyLock<usize> = LazyLock::new(|| {
    crate::settings::env_var("DMRUN_VIEW_RESCUE_MAX_PEERS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(512)
        .clamp(1, 1024)
});
const MAX_UNPAIRED: usize = 128;
pub(super) const MAX_PACKET: usize = 128 * 1024;
const MAX_REPLY_BYTES: usize = 256 * 1024;
const MAX_HISTORY_BYTES: usize = 512 * 1024;
const HISTORY: usize = 24;
const FRESH: Duration = Duration::from_millis(1000);
const PAIR_TTL: Duration = Duration::from_secs(8);
pub(super) const IDLE: Duration = Duration::from_secs(90);
pub(super) const POLL_INTERVAL: Duration = Duration::from_millis(35);
pub(super) const WAIT: Duration = Duration::from_millis(100);

static FEEDS: AtomicUsize = AtomicUsize::new(0);
static UNPAIRED: AtomicUsize = AtomicUsize::new(0);
static PAIRED: AtomicUsize = AtomicUsize::new(0);
static OFFERS: LazyLock<Mutex<HashMap<Uuid, Weak<Feed>>>> = LazyLock::new(Default::default);
static ENABLED: LazyLock<bool> = LazyLock::new(|| crate::settings::env_var("DMRUN_VIEW_RESCUE").as_deref() == Ok("1"));

pub(super) fn enabled() -> bool { *ENABLED }

fn take(counter: &AtomicUsize, limit: usize) -> bool {
    if counter.fetch_add(1, Ordering::Relaxed) < limit { return true; }
    counter.fetch_sub(1, Ordering::Relaxed);
    false
}

pub(super) struct AuxSlot { paired: bool }

impl AuxSlot {
    pub(super) fn reserve() -> Option<Self> {
        (enabled() && take(&UNPAIRED, MAX_UNPAIRED)).then(|| Self { paired: false })
    }

    pub(super) fn pair(&mut self) -> bool {
        if !take(&PAIRED, *MAX_PEERS) { return false; }
        self.paired = true;
        UNPAIRED.fetch_sub(1, Ordering::Relaxed);
        true
    }
}

impl Drop for AuxSlot {
    fn drop(&mut self) {
        let counter = if self.paired { &PAIRED } else { &UNPAIRED };
        counter.fetch_sub(1, Ordering::Relaxed);
    }
}

pub(super) type Binding = [u8; 32];

pub(super) fn binding(token: &str) -> Binding {
    Sha256::digest(token.as_bytes()).into()
}

pub(super) struct Feed {
    identity: Binding,
    quic: bool,
    expires: Instant,
    history: Mutex<VecDeque<Record>>,
    pub(super) alive: AtomicBool,
    pub(super) paired: AtomicBool,
    pub(super) attached: AtomicBool,
    armed: AtomicBool,
    pub(super) push_enabled: AtomicBool,
    #[cfg(feature = "view-quic")]
    pub(super) quic_notify: tokio::sync::Notify,
    auxiliary: Mutex<Option<thread::Thread>>,
    pub(super) primary: thread::Thread,
}

pub(super) struct Offer {
    pub(super) ticket: Uuid,
    pub(super) feed: Arc<Feed>,
}

impl Offer {
    pub(super) fn new(identity: Binding, quic: bool) -> Option<Self> {
        if !take(&FEEDS, *MAX_PEERS) { return None; }
        let ticket = Uuid::new_v4();
        let feed = Arc::new(Feed {
            identity,
            quic,
            expires: Instant::now() + PAIR_TTL,
            history: Mutex::default(),
            alive: AtomicBool::new(true),
            paired: AtomicBool::new(false),
            attached: AtomicBool::new(false),
            armed: AtomicBool::new(false),
            push_enabled: AtomicBool::new(false),
            #[cfg(feature = "view-quic")]
            quic_notify: tokio::sync::Notify::new(),
            auxiliary: Mutex::default(),
            primary: thread::current(),
        });
        OFFERS.lock().unwrap().insert(ticket, Arc::downgrade(&feed));
        Some(Self { ticket, feed })
    }

    pub(super) fn idle_deadline(&self) -> Option<Instant> {
        (!self.feed.attached.load(Ordering::Acquire)).then_some(self.feed.expires)
    }

    pub(super) fn retired(&self) -> bool {
        !self.feed.attached.load(Ordering::Acquire) &&
            (self.feed.paired.load(Ordering::Acquire) || Instant::now() >= self.feed.expires)
    }
}

impl Drop for Offer {
    fn drop(&mut self) {
        self.feed.alive.store(false, Ordering::Release);
        FEEDS.fetch_sub(1, Ordering::Relaxed);
        OFFERS.lock().unwrap().remove(&self.ticket);
        self.feed.history.lock().unwrap().clear();
        if let Some(thread) = &*self.feed.auxiliary.lock().unwrap() { thread.unpark(); }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum RescuePayload {
    Text(String),
    Binary(Vec<u8>),
}

impl RescuePayload {
    #[inline]
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Text(s) => s.len(),
            Self::Binary(b) => b.len(),
        }
    }

    #[inline]
    #[cfg(feature = "view-quic")]
    pub(super) fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Text(s) => s.as_bytes(),
            Self::Binary(b) => b.as_slice(),
        }
    }

    #[inline]
    pub(super) fn into_ws_message(self) -> Message {
        match self {
            Self::Text(s) => Message::Text(s),
            Self::Binary(b) => Message::Binary(b),
        }
    }
}

pub(super) struct Record {
    seq: u32,
    packet: Option<RescuePayload>,
    moving_view: bool,
    flushed: Instant,
}

pub(super) fn binary(bytes: &[u8], flushed: Instant, moving_view: bool) -> Option<Record> {
    if !bytes.starts_with(b"DMRB") {
        return None;
    }
    let seq = u32::from_le_bytes(bytes.get(6..10)?.try_into().ok()?);
    let packet = (bytes.len() <= MAX_PACKET).then(|| RescuePayload::Binary(bytes.to_vec()));
    Some(Record {
        seq,
        packet,
        moving_view,
        flushed,
    })
}

pub(super) fn wrap(seq: u32, mut packet: String, start: Instant, keep: bool, moving: bool) -> (String, Record) {
    let prefix = format!(r#"{{"t":"rescue_packet","seq":{seq},"packet":"#);
    // Only ordered views and read-only telemetry can be replayed. Events
    // with controls, side effects, or unknown types remain primary barriers.
    let kind = (keep && packet.len() + prefix.len() < MAX_PACKET).then(|| super::message_type(&packet)).flatten();
    let is_view = matches!(kind.as_deref(), Some("view" | "view_delta"));
    let eligible = is_view || matches!(kind.as_deref(), Some("clock" | "stats"|"server_stats"));
    packet.insert_str(0, &prefix);
    packet.push('}');
    let record = Record {
        seq,
        packet: eligible.then(|| RescuePayload::Text(packet.clone())),
        moving_view: is_view && moving,
        flushed: start,
    };
    (packet, record)
}

impl Feed {
    pub(super) fn commit(&self, batch: impl IntoIterator<Item = Record>, flushed: Instant) {
        let mut records = self.history.lock().unwrap();
        let mut bytes = records.iter().filter_map(|r| r.packet.as_ref()).map(RescuePayload::len).sum::<usize>();
        for mut packet in batch {
            bytes += packet.packet.as_ref().map_or(0, RescuePayload::len);
            while records.len() == HISTORY || bytes > MAX_HISTORY_BYTES {
                let old = records.pop_front().unwrap();
                bytes -= old.packet.as_ref().map_or(0, RescuePayload::len);
            }
            packet.flushed = flushed;
            records.push_back(packet);
        }
        drop(records);
        let push = self.push_enabled.load(Ordering::Acquire);
        if self.armed.load(Ordering::Acquire) || push {
            if let Some(thread) = &*self.auxiliary.lock().unwrap() { thread.unpark(); }
        }
        #[cfg(feature = "view-quic")]
        if push {
            self.quic_notify.notify_one();
        }
    }

    pub(super) fn take_push(&self, last_seq: &mut u32, now: Instant) -> Vec<RescuePayload> {
        let records = self.history.lock().unwrap();
        let mut bytes = 0usize;
        let mut replies = Vec::new();
        for record in records.iter() {
            if record.seq <= *last_seq { continue; }
            if now.duration_since(record.flushed) > FRESH {
                *last_seq = record.seq;
                continue;
            }
            let Some(packet) = &record.packet else {
                // Skip non-replayable barriers so proactive push continues on subsequent views.
                *last_seq = record.seq;
                continue;
            };
            if replies.len() == 3 || (!replies.is_empty() && bytes + packet.len() > MAX_REPLY_BYTES) {
                break;
            }
            bytes += packet.len();
            *last_seq = record.seq;
            replies.push(packet.clone());
        }
        replies
    }

    pub(super) fn lookup(&self, from: u32, now: Instant, grace: Duration) -> Lookup {
        let records = self.history.lock().unwrap();
        let Some(first) = records.iter().find(|record| record.seq >= from) else { return Lookup::Pending; };
        if first.seq != from || now.duration_since(first.flushed) > FRESH { return Lookup::Miss; }
        if first.packet.is_none() { return Lookup::Barrier; }
        let due = first.flushed + grace;
        if now < due { return Lookup::WaitUntil(due); }
        let mut next = from;
        let mut bytes = 0;
        let mut replies = Vec::new();
        for record in records.iter().skip_while(|record| record.seq < from) {
            if record.seq != next || now.duration_since(record.flushed) > FRESH { break; }
            let Some(packet) = &record.packet else { break; };
            if replies.len() == 3 || (!replies.is_empty() && bytes + packet.len() > MAX_REPLY_BYTES) { break; }
            bytes += packet.len();
            replies.push(packet.clone());
            // Deliver one movement view at a time. Preceding stationary
            // views and read-only events must arrive in the same order.
            if record.moving_view { break; }
            let Some(seq) = next.checked_add(1) else { break; };
            next = seq;
        }
        Lookup::Ready(replies)
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Lookup {
    Pending,
    WaitUntil(Instant),
    Miss,
    Barrier,
    Ready(Vec<RescuePayload>),
}

#[derive(Deserialize, serde::Serialize)]
#[serde(tag = "t", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Control {
    RescuePair { ticket: String, session: String },
    RescueGet { from: u32, grace: u32 },
    RescueCancel { through: u32 },
    RescuePush { enable: bool },
    RescueKeepalive,
}

pub(super) fn preflight(ticket: Uuid, session: &str, address: IpAddr, quic: bool) -> Option<Arc<Feed>> {
    if session.len() > 256 { return None; }
    let auth = crate::auth::get();
    if let Some(auth) = auth { auth.game_key(session).ok()?; }
    else if !address.is_loopback() || !session.is_empty() { return None; }
    let mut offers = OFFERS.lock().unwrap();
    let feed = offers.get(&ticket)?.upgrade()?;
    if !feed.alive.load(Ordering::Acquire) || Instant::now() >= feed.expires
        || feed.identity != binding(session) || feed.quic != quic { return None; }
    offers.remove(&ticket);
    feed.attached.store(true, Ordering::Release);
    Some(feed)
}

pub(super) fn serve<S: Read + Write>(mut ws: WebSocket<S>, address: IpAddr, mut slot: AuxSlot, via_quic_bridge: bool) {
    ws.set_config(|config| {
        config.max_message_size = Some(512);
        config.max_frame_size = Some(512);
    });
    let mut feed = None;
    let mut deadline = Instant::now() + Duration::from_secs(3);
    let mut next_lookup = Instant::now();
    let mut last_from = 0;
    let mut last_pushed = 0u32;
    let mut push_enabled = false;
    let mut pending: Option<(u32, Duration, Instant)> = None;
    'aux: loop {
        let now = Instant::now();
        if now >= deadline || feed.as_ref().is_some_and(|f: &Arc<Feed>| !f.alive.load(Ordering::Acquire)) { break; }
        // Read cancellation first, even when a new view woke this session.
        for _ in 0..16 {
            match ws.read() {
                Ok(Message::Text(text)) if text.len() <= 512 => {
                    let Ok(message) = serde_json::from_str::<Control>(&text) else { break 'aux; };
                    match message {
                        Control::RescuePair { ticket, session } if feed.is_none() => {
                            let Some(pair) = ticket.parse().ok().and_then(|id| preflight(id, &session, address, via_quic_bridge)) else { break 'aux; };
                            feed = Some(pair);
                            let pair = feed.as_ref().unwrap();
                            if !slot.pair() || ws.send(Message::Text(r#"{"t":"rescue_ready"}"#.into())).is_err() { break 'aux; }
                            *pair.auxiliary.lock().unwrap() = Some(thread::current());
                            pair.paired.store(true, Ordering::Release);
                            deadline = now + IDLE;
                        }
                        Control::RescueGet { from, grace } if feed.is_some() && from > 0 && grace <= 45 => {
                            if now < next_lookup || from < last_from || pending.is_some() { continue; }
                            next_lookup = now + POLL_INTERVAL;
                            last_from = from;
                            deadline = now + IDLE;
                            pending = Some((from, Duration::from_millis(u64::from(grace)), now + WAIT));
                            feed.as_ref().unwrap().armed.store(true, Ordering::Release);
                        }
                        Control::RescueCancel { through } if feed.is_some() => {
                            if pending.is_some_and(|(seq, _, _)| seq <= through) {
                                pending = None;
                                feed.as_ref().unwrap().armed.store(false, Ordering::Release);
                            }
                        }
                        Control::RescuePush { enable } if feed.is_some() => {
                            push_enabled = enable;
                            feed.as_ref().unwrap().push_enabled.store(enable, Ordering::Release);
                            deadline = now + IDLE;
                        }
                        Control::RescueKeepalive if feed.is_some() => { deadline = now + IDLE; }
                        _ => break 'aux,
                    }
                }
                Ok(Message::Ping(_) | Message::Pong(_)) => { if ws.flush().is_err() { break 'aux; } }
                Err(Error::Io(e)) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => break,
                _ => break 'aux,
            }
        }
        let mut wake_at = deadline;
        if let Some(pair) = &feed {
            if let Some((seq, grace, expires)) = pending {
                let now = Instant::now();
                let reply = pair.lookup(seq, now, grace);
                match reply {
                    Lookup::Ready(packets) => {
                        last_pushed = last_pushed.max(seq + packets.len().saturating_sub(1) as u32);
                        if packets.into_iter().try_for_each(|pkt| ws.write(pkt.into_ws_message())).and_then(|()| ws.flush()).is_err() { break; }
                        pending = None;
                    }
                    Lookup::Pending | Lookup::WaitUntil(_) if now < expires => {
                        wake_at = wake_at.min(expires);
                        if let Lookup::WaitUntil(due) = reply { wake_at = wake_at.min(due); }
                    }
                    _ => {
                        let barrier = matches!(reply, Lookup::Barrier);
                        if ws.send(Message::Text(format!(r#"{{"t":"rescue_miss","from":{seq},"barrier":{barrier}}}"#).into())).is_err() { break; }
                        pending = None;
                    }
                }
                if pending.is_none() { pair.armed.store(false, Ordering::Release); }
            }
            if push_enabled {
                let packets = pair.take_push(&mut last_pushed, Instant::now());
                if !packets.is_empty() {
                    deadline = Instant::now() + IDLE;
                    wake_at = wake_at.min(deadline);
                    if pending.is_some_and(|(seq, ..)| seq <= last_pushed) {
                        pending = None;
                        pair.armed.store(false, Ordering::Release);
                    }
                    if packets.into_iter().try_for_each(|pkt| ws.write(pkt.into_ws_message())).and_then(|()| ws.flush()).is_err() { break; }
                }
            }
        }
        thread::park_timeout(wake_at.saturating_duration_since(Instant::now()));
    }
    if let Some(pair) = feed {
        pair.armed.store(false, Ordering::Release);
        pair.attached.store(false, Ordering::Release);
        pair.primary.unpark();
    }
    let _ = ws.close(None);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(now: Instant) -> Feed {
        Feed { identity: binding("sample"), quic: false, expires: now + PAIR_TTL,
            history: Mutex::default(), alive: AtomicBool::new(true), paired: AtomicBool::new(false),
            attached: AtomicBool::new(false), armed: AtomicBool::new(false), push_enabled: AtomicBool::new(false),
            #[cfg(feature = "view-quic")]
            quic_notify: tokio::sync::Notify::new(),
            auxiliary: Mutex::default(), primary: thread::current() }
    }

    #[test]
    fn rescue_history_keeps_exact_packets_and_stops_at_an_ordered_barrier() {
        let now = Instant::now();
        let feed = feed(now);
        let game_packets = [
            r#"{"t":"view_delta","rows":[]}"#,
            r#"{"t":"stats","frame":2}"#,
            r#"{"t":"clock","wt":5}"#,
            r#"{"t":"sound","private":true}"#,
            r#"{"t":"view_delta","rows":[]}"#,
        ];
        let (expected, records): (Vec<_>, Vec<_>) = game_packets.into_iter().enumerate()
            .map(|(index, packet)| wrap(index as u32 + 1, packet.into(), now, true, true)).unzip();
        let expected: Vec<_> = expected.into_iter().map(RescuePayload::Text).collect();
        assert_eq!(feed.lookup(1, now, Duration::ZERO), Lookup::Pending);
        feed.commit(records, now);
        assert_eq!(feed.lookup(1, now, Duration::ZERO), Lookup::Ready(expected[..1].to_vec()));
        assert_eq!(feed.lookup(2, now, Duration::ZERO), Lookup::Ready(expected[1..3].to_vec()));
        assert_eq!(feed.lookup(1, now, Duration::from_millis(35)), Lookup::WaitUntil(now + Duration::from_millis(35)));
        assert_eq!(feed.lookup(4, now, Duration::ZERO), Lookup::Barrier);
        assert_eq!(feed.lookup(5, now, Duration::ZERO), Lookup::Ready(expected[4..5].to_vec()));
        assert_eq!(feed.lookup(1, now + FRESH + Duration::from_millis(1), Duration::ZERO), Lookup::Miss);
    }

    #[test]
    fn rescue_reaches_the_first_movement_after_stationary_views() {
        let now = Instant::now();
        let feed = feed(now);
        let view = r#"{"t":"view_delta","atoms":[]}"#;
        feed.commit((1..=4).map(|seq| wrap(seq, view.into(), now, true, seq >= 3).1), now);
        let Lookup::Ready(packets) = feed.lookup(1, now, Duration::ZERO) else { panic!("missing history") };
        assert_eq!(packets.len(), 3);
        assert_eq!(packets[2], RescuePayload::Text(wrap(3, view.into(), now, true, true).0));
    }

    #[test]
    fn rescue_history_never_skips_a_missing_or_oversized_view() {
        let now = Instant::now();
        let feed = feed(now);
        let view = format!(r#"{{"t":"view_delta","rows":"{}"}}"#, "x".repeat(120 * 1024));
        let long_view = format!(r#"{{"t":"view_delta","rows":"{}"}}"#, "x".repeat(MAX_PACKET));
        feed.commit((1..=5).map(|seq| wrap(seq, view.clone(), now, true, true).1), now);
        assert_eq!(feed.lookup(1, now, Duration::ZERO), Lookup::Miss);
        assert!(matches!(feed.lookup(2, now, Duration::ZERO), Lookup::Ready(packets) if packets.len() == 1));
        feed.commit([wrap(6, long_view, now, true, true).1, wrap(7, view, now, true, true).1], now);
        assert_eq!(feed.lookup(6, now, Duration::ZERO), Lookup::Barrier);
        assert!(matches!(feed.lookup(7, now, Duration::ZERO), Lookup::Ready(packets) if packets.len() == 1));
    }

    #[test]
    fn proactive_push_advances_monotonically_and_skips_barriers() {
        let now = Instant::now();
        let feed = feed(now);
        let view = r#"{"t":"view_delta","atoms":[],"poses":[[1,2,3,4,0,4,6]]}"#;
        let barrier = r#"{"t":"msg","text":"hi"}"#;
        feed.commit([
            wrap(1, view.into(), now, true, true).1,
            wrap(2, barrier.into(), now, true, false).1,
            wrap(3, view.into(), now, true, true).1,
        ], now);
        let mut cursor = 0;
        let first = feed.take_push(&mut cursor, now);
        assert_eq!(cursor, 3);
        assert_eq!(first.len(), 2);
        assert!(feed.take_push(&mut cursor, now).is_empty());
        feed.commit([wrap(4, view.into(), now, true, true).1], now);
        assert_eq!(feed.take_push(&mut cursor, now).len(), 1);
        assert_eq!(cursor, 4);
        assert!(*MAX_PEERS >= 1);
    }
}

#[test]
fn binary_history_uses_dmrb_sequence_and_stores_raw_bytes() {
    let now = Instant::now();
    let mut packet = b"DMRB\x01\x01".to_vec();
    packet.extend(4321u32.to_le_bytes());
    packet.resize(96 * 1024, 0x5a);
    let record = binary(&packet, now, true).unwrap();
    let offer = Offer::new(binding("binary"), true).unwrap();
    offer.feed.commit([record], now);
    let Lookup::Ready(res) = offer
        .feed
        .lookup(4321, now + Duration::from_millis(800), Duration::ZERO)
    else {
        panic!()
    };
    assert_eq!(res, vec![RescuePayload::Binary(packet)]);
}
