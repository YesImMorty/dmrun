use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{mpsc::SendError, Mutex};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};
use std::fmt::Write;

use super::CLOSE;

pub(super) const MAX_PENDING_VIEW_BYTES: usize = 4 * 1024 * 1024;
pub(super) const MAX_PENDING_VIEWS: usize = 6;
pub(super) const MAX_PENDING_EVENT_BYTES: usize = 4 * 1024 * 1024;
pub(super) const MAX_PENDING_EVENTS: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Telemetry,
    Event,
    Full,
    Delta,
}

/// Live browser transport counters. Byte counts include string allocation
/// capacity and a message currently being written to the socket.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WsTelemetry {
    pub queued_bytes: usize,
    pub dropped_stale_views: u64,
    pub last_write_ms: u64,
    pub max_write_stall_ms: u64,
}

impl WsTelemetry {
    pub(super) fn accumulate(&mut self, sample: Self) {
        self.queued_bytes += sample.queued_bytes;
        self.dropped_stale_views += sample.dropped_stale_views;
        self.last_write_ms = self.last_write_ms.max(sample.last_write_ms);
        self.max_write_stall_ms = self.max_write_stall_ms.max(sample.max_write_stall_ms);
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum State {
    #[default]
    Open,
    Closing,
    Overloaded,
    Closed,
}

pub(crate) struct ViewStart {
    capture: u32,
    origin: Instant,
    generated: Instant,
}

pub(super) struct ViewStamp {
    pub(super) seq: u32,
    start: ViewStart,
    enqueued: Instant,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct FlushedView {
    #[serde(skip)]
    pub(super) capture: u32,
    pub(super) seq: u32,
    generated_ms: f64,
    enqueued_ms: f64,
    write_start_ms: f64,
    encoded_ms: f64,
    flushed_ms: f64,
}

impl ViewStamp {
    pub(super) fn flushed(self, write_start: Instant, encoded: Instant, flushed: Instant) -> FlushedView {
        let ms = |at: Instant| at.duration_since(self.start.origin).as_micros() as f64 / 1000.0;
        FlushedView {
            capture: self.start.capture,
            seq: self.seq,
            generated_ms: ms(self.start.generated),
            enqueued_ms: ms(self.enqueued),
            write_start_ms: ms(write_start),
            encoded_ms: ms(encoded),
            flushed_ms: ms(flushed),
        }
    }
}

pub(super) enum Payload {
    Text(String),
    Shared(std::sync::Arc<str>),
    Binary(Vec<u8>),
}

impl Payload {
    #[inline]
    pub(super) fn capacity(&self) -> usize {
        match self {
            Self::Text(text) => text.capacity(),
            Self::Shared(text) => text.len(),
            Self::Binary(bytes) => bytes.capacity(),
        }
    }

    #[cfg(test)]
    pub(super) fn as_text(&self) -> &str {
        match self {
            Self::Text(text) => text.as_str(),
            Self::Shared(text) => text,
            Self::Binary(_) => panic!("expected text payload, got binary"),
        }
    }

    pub(super) fn into_text(self) -> String {
        match self {
            Self::Text(text) => text,
            Self::Shared(text) => text.to_string(),
            Self::Binary(_) => panic!("expected text payload, got binary"),
        }
    }
}

pub(super) struct Message {
    pub(super) payload: Payload,
    pub(super) view: Option<Box<ViewStamp>>,
    pub(super) moving: bool,
}

#[derive(Default)]
struct Pending {
    messages: VecDeque<(Kind, Message)>,
    capture: u32,
    origin: Option<Instant>,
    view_seq: u32,
    state: State,
    view_bytes: usize,
    views: usize,
    event_bytes: usize,
    in_flight_bytes: usize,
    // Consuming the notification does not repair the missing delta baseline.
    waiting_for_full: bool,
}

pub(super) enum Next {
    Idle,
    Close { overloaded: bool },
    Ready,
}

pub(super) struct BrowserOut {
    pub(super) rejoin_from: Option<u64>,
    pub(super) resume: Option<uuid::Uuid>,
    pub(super) compact_views: bool,
    pub(super) order_runs: bool,
    pub(super) layer_cache: bool,
    pub(super) edge_guard: bool,
    pub(super) sight_shade: bool,
    pub(super) pose_deltas: bool,
    pub(super) view_binary: bool,
    pub(super) ws_deflate: bool,
    pub(super) ext2: bool,
    views: AtomicUsize,
    waiting: AtomicBool,
    flight: AtomicUsize,
    pending: Mutex<Pending>,
    capture: AtomicU32,
    thread: Thread,
    needs_full_resync: AtomicBool,
    queued_bytes: AtomicUsize,
    dropped_stale_views: AtomicU64,
    last_write_ms: AtomicU64,
    max_write_stall_ms: AtomicU64,
}

impl BrowserOut {
    pub(super) fn new(compact_views: bool, order_runs: bool, layer_cache: bool) -> Self {
        Self {
            rejoin_from: None,
            resume: None,
            compact_views,
            order_runs,
            layer_cache,
            edge_guard: false,
            sight_shade: false,
            pose_deltas: false,
            view_binary: false,
            ws_deflate: false,
            ext2: false,
            views: Default::default(),
            waiting: Default::default(),
            flight: Default::default(),
            pending: Mutex::default(),
            capture: Default::default(),
            thread: thread::current(),
            needs_full_resync: AtomicBool::default(),
            queued_bytes: AtomicUsize::default(),
            dropped_stale_views: AtomicU64::default(),
            last_write_ms: AtomicU64::default(),
            max_write_stall_ms: AtomicU64::default(),
        }
    }

    pub(super) fn send(&self, kind: Kind, text: String) -> Result<(), SendError<String>> {
        self.send_view(kind, text, None, true)
    }

    pub(super) fn capture(&self) -> u32 {
        self.capture.load(Relaxed)
    }

    pub(super) fn set_capture(&self, capture: u32) {
        if self.capture() == capture { return; }
        let mut queue = self.pending.lock().unwrap();
        if queue.state == State::Open {
            queue.capture = capture;
            queue.origin = (capture > 0).then(Instant::now);
            self.capture.store(capture, Relaxed);
        }
    }

    pub(super) fn view_start(&self) -> Option<ViewStart> {
        if self.capture() == 0 { return None; }
        let queue = self.pending.lock().unwrap();
        Some(ViewStart { capture: queue.capture, origin: queue.origin?, generated: Instant::now() })
    }

    pub(super) fn send_event(&self, kind:Kind, payload: Payload) -> Result<(), Payload> {
        let mut queue = self.pending.lock().unwrap();
        if queue.state != State::Open { return Err(payload); }
        if queue.messages.len() - queue.views >= MAX_PENDING_EVENTS
            || payload.capacity() > MAX_PENDING_EVENT_BYTES - queue.event_bytes {
            queue.state = State::Overloaded;
            drop(queue);
            self.thread.unpark();
            return Err(payload);
        }
        let wake = queue.messages.is_empty();
        queue.event_bytes += payload.capacity();
        queue.messages.push_back((kind, Message { payload, view: None, moving: false }));
        self.update_bytes(&queue);
        drop(queue);
        if wake { self.thread.unpark(); }
        Ok(())
    }

    pub(super) fn send_view(&self, kind: Kind, mut text: String, start: Option<ViewStart>, moving: bool) -> Result<(), SendError<String>> {
        if matches!(kind,Kind::Event|Kind::Telemetry) && text != CLOSE {
            return self.send_event(kind,Payload::Text(text)).map_err(|p| SendError(p.into_text()));
        }
        let mut queue = self.pending.lock().unwrap();
        if queue.state != State::Open {
            return Err(SendError(text));
        }
        let wake = queue.messages.is_empty();
        if text == CLOSE {
            queue.state = State::Closing;
        } else {
            let view = start.filter(|start| start.capture == queue.capture)
                .and_then(|start| {
                    if !text.ends_with('}') { return None; }
                    queue.view_seq = queue.view_seq.checked_add(1)?;
                    text.pop();
                    write!(text, ",\"transportCapture\":{},\"transportSeq\":{}}}", start.capture, queue.view_seq).unwrap();
                    Some(Box::new(ViewStamp { seq: queue.view_seq, start, enqueued: Instant::now() }))
                });
            self.push_view(&mut queue, kind, Message { payload: Payload::Text(text), view, moving });
        }
        self.update_bytes(&queue);
        drop(queue);
        // A writer with work already queued will revisit the FIFO before
        // parking. Only an empty-to-ready transition needs a wakeup.
        if wake { self.thread.unpark(); }
        Ok(())
    }

    pub(super) fn send_view_binary(&self, kind: Kind, bytes: Vec<u8>, start: Option<ViewStart>, moving: bool) -> Result<(), SendError<Vec<u8>>> {
        let mut queue = self.pending.lock().unwrap();
        if queue.state != State::Open {
            return Err(SendError(bytes));
        }
        let wake = queue.messages.is_empty();
        let view = start.filter(|s| s.capture==queue.capture).and_then(|start| {
            let seq = u32::from_le_bytes(bytes.get(6..10)?.try_into().ok()?);
            Some(Box::new(ViewStamp { seq, start, enqueued: Instant::now() }))
        });
        self.push_view(&mut queue, kind, Message { payload: Payload::Binary(bytes), view, moving });
        self.update_bytes(&queue);
        drop(queue);
        if wake { self.thread.unpark(); }
        Ok(())
    }

    fn push_view(&self, queue: &mut Pending, kind: Kind, message: Message) {
        if kind == Kind::Delta && queue.waiting_for_full {
            self.dropped_stale_views.fetch_add(1, Relaxed);
            return;
        }
        if kind == Kind::Full && Self::tail(queue).is_some_and(|i|queue.messages[i].0==Kind::Full) {
            self.drop_tail_view(queue);
        }
        let fits = |queue: &Pending| {
            queue.views < MAX_PENDING_VIEWS
                && message.payload.capacity() <= MAX_PENDING_VIEW_BYTES - queue.view_bytes
        };
        if !fits(queue) {
            // The FIFO prefix remains decodable. Never remove a view on the
            // far side of an event, which may depend on that view (e.g. flick).
            while Self::tail(queue).is_some() {
                self.drop_tail_view(queue);
            }
            if kind == Kind::Delta || !fits(queue) {
                queue.waiting_for_full = true;
                self.needs_full_resync.store(true, Relaxed);
                self.dropped_stale_views.fetch_add(1, Relaxed);
                return;
            }
        }
        if kind == Kind::Full {
            queue.waiting_for_full = false;
            self.needs_full_resync.store(false, Relaxed);
        }
        queue.view_bytes += message.payload.capacity();
        queue.views += 1;
        queue.messages.push_back((kind, message));
    }

    fn tail(q:&Pending)->Option<usize>{
        q.messages.iter().rposition(|(k,_)| *k!=Kind::Telemetry).filter(|&i|q.messages[i].0!=Kind::Event)
    }

    fn drop_tail_view(&self, queue: &mut Pending) {
        let (_, message) = queue.messages.remove(Self::tail(queue).unwrap()).unwrap();
        queue.view_bytes -= message.payload.capacity();
        queue.views -= 1;
        self.dropped_stale_views.fetch_add(1, Relaxed);
    }

    pub(super) fn take_needs_full_resync(&self) -> bool {
        if !self.needs_full_resync.load(Relaxed) {
            return false;
        }
        let queue = self.pending.lock().unwrap();
        queue.state == State::Open
            && queue.views == 0
            && queue.in_flight_bytes == 0
            && self.needs_full_resync.swap(false, Relaxed)
    }

    pub(super) fn next_batch(&self, batch: &mut Vec<Message>, limit: usize) -> Next {
        let mut queue = self.pending.lock().unwrap();
        debug_assert!(batch.is_empty() && limit > 0 && queue.in_flight_bytes == 0);
        if queue.messages.is_empty() {
            return match queue.state {
                State::Open => Next::Idle,
                state => Next::Close { overloaded: state == State::Overloaded },
            };
        }
        // Keep a single large frame on its own. All selected messages remain
        // in flight for telemetry and resync until the socket flush completes.
        while batch.len() < limit {
            let Some((_, next)) = queue.messages.front() else { break };
            if !batch.is_empty() && queue.in_flight_bytes + next.payload.capacity() > 128 * 1024 { break; }
            let (kind, message) = queue.messages.pop_front().unwrap();
            let bytes = message.payload.capacity();
            if matches!(kind,Kind::Event|Kind::Telemetry) {
                queue.event_bytes -= bytes;
            } else {
                queue.view_bytes -= bytes;
                queue.views -= 1;
            }
            queue.in_flight_bytes += bytes;
            batch.push(message);
        }
        self.update_bytes(&queue);
        Next::Ready
    }

    pub(super) fn pending_views(&self)->usize { self.views.load(Relaxed) }
    pub(super) fn waiting_for_full(&self)->bool { self.waiting.load(Relaxed) }
    pub(super) fn in_flight_bytes(&self)->usize { self.flight.load(Relaxed) }

    fn update_bytes(&self, queue: &Pending) {
        self.views.store(queue.views,Relaxed);
        self.waiting.store(queue.waiting_for_full,Relaxed);
        self.flight.store(queue.in_flight_bytes,Relaxed);
        self.queued_bytes.store(
            queue.view_bytes + queue.event_bytes + queue.in_flight_bytes,
            Relaxed,
        );
    }

    pub(super) fn record_write(&self, elapsed: Duration) {
        let ms = elapsed.as_millis() as u64;
        self.last_write_ms.store(ms, Relaxed);
        self.max_write_stall_ms.fetch_max(ms, Relaxed);
    }

    pub(super) fn finish_write(&self) {
        let mut queue = self.pending.lock().unwrap();
        queue.in_flight_bytes = 0;
        self.update_bytes(&queue);
    }

    pub(super) fn finish_session(&self) {
        let mut queue = self.pending.lock().unwrap();
        *queue = Pending {
            state: State::Closed,
            ..Pending::default()
        };
        self.update_bytes(&queue);
        self.needs_full_resync.store(false, Relaxed);
        self.capture.store(0, Relaxed);
    }

    pub(super) fn telemetry(&self) -> WsTelemetry {
        WsTelemetry {
            queued_bytes: self.queued_bytes.load(Relaxed),
            dropped_stale_views: self.dropped_stale_views.load(Relaxed),
            last_write_ms: self.last_write_ms.load(Relaxed),
            max_write_stall_ms: self.max_write_stall_ms.load(Relaxed),
        }
    }
}
