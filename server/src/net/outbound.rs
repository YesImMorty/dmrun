use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{mpsc::SendError, Mutex};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};
use std::fmt::Write;

use super::CLOSE;

pub(super) const MAX_PENDING_VIEW_BYTES: usize = 4 * 1024 * 1024;
pub(super) const MAX_PENDING_VIEWS: usize = 12;
pub(super) const MAX_PENDING_EVENT_BYTES: usize = 4 * 1024 * 1024;
pub(super) const MAX_PENDING_EVENTS: usize = 1024;
/// Maximum bulk UI payload bytes flushed in a single batch so views and
/// interactive inputs are never head-of-line blocked behind join/TGUI bursts.
const BULK_BATCH_BYTES: usize = 32 * 1024;
/// Anti-starvation cap: flush one budgeted bulk batch after this many
/// consecutive primary batches while bulk UI frames are waiting.
const MAX_PRIMARY_STREAK: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BulkKind {
    /// Coalesceable full status panel snapshots (newest supersedes older queued copy).
    StatPanels,
    /// Coalesceable verb list snapshots (newest supersedes older queued copy).
    Verbs,
    /// Ordered low-priority UI payloads (`browse`, `output`, `msg`, `font_resource`, `preload`,
    /// and trailing `winset`/`winclone` while UI frames are queued) that keep strict relative
    /// order with each other without blocking viewport/movement updates.
    Ui,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Telemetry,
    /// Non-view-dependent event (`sound`, `prompt`, `winget`, `winset`, etc.):
    /// superseded views behind it can safely be dropped under backpressure.
    Event,
    /// View-order-dependent event (e.g. `flick`): views preceding it must never
    /// be dropped while this event remains queued.
    ViewBarrier,
    Bulk(BulkKind),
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
    Closing(&'static str),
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
    bulk: VecDeque<(BulkKind, Message)>,
    bulk_ui: usize,
    primary_streak: u8,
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

impl Pending {
    #[inline]
    fn is_empty(&self) -> bool {
        self.messages.is_empty() && self.bulk.is_empty()
    }

    #[inline]
    fn pending_events(&self) -> usize {
        (self.messages.len() - self.views) + self.bulk.len()
    }
}

pub(super) enum Next {
    Idle,
    Close { overloaded: bool },
    Ready,
}

pub(super) struct BrowserOut {
    pub(super) rejoin_from: Option<u64>,
    pub(super) resume: Option<uuid::Uuid>,
    pub(super) ckey_owned_by_http_auth: bool,
    pub(super) compact_views: bool,
    pub(super) order_runs: bool,
    pub(super) layer_cache: bool,
    pub(super) edge_guard: bool,
    pub(super) sight_shade: AtomicBool,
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
            ckey_owned_by_http_auth: false,
            compact_views,
            order_runs,
            layer_cache,
            edge_guard: false,
            sight_shade: AtomicBool::new(false),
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

    pub(super) fn send_event(&self, kind: Kind, payload: Payload) -> Result<(), Payload> {
        self.send_event_ordered(kind, payload, false)
    }

    /// Enqueue a non-view event. When `follow_ui` is true (e.g. `winset`/`winclone`),
    /// the frame stays in the primary lane when the bulk UI lane is empty, or joins
    /// the tail of the bulk UI lane while `browse`/`output` frames are queued so
    /// relative `browse -> winset -> output` ordering is strictly preserved.
    pub(super) fn send_event_ordered(
        &self,
        kind: Kind,
        payload: Payload,
        follow_ui: bool,
    ) -> Result<(), Payload> {
        let mut queue = self.pending.lock().unwrap();
        if queue.state != State::Open {
            return Err(payload);
        }
        let effective_kind = if follow_ui && queue.bulk_ui > 0 {
            Kind::Bulk(BulkKind::Ui)
        } else {
            kind
        };
        let wake = queue.is_empty();
        if let Kind::Bulk(bulk_kind) = effective_kind {
            if matches!(bulk_kind, BulkKind::StatPanels | BulkKind::Verbs) {
                if let Some(idx) = queue.bulk.iter().rposition(|(k, _)| *k == bulk_kind) {
                    let old_bytes = queue.bulk[idx].1.payload.capacity();
                    let new_bytes = payload.capacity();
                    if new_bytes > MAX_PENDING_EVENT_BYTES - (queue.event_bytes - old_bytes) {
                        queue.state = State::Overloaded;
                        drop(queue);
                        self.thread.unpark();
                        return Err(payload);
                    }
                    queue.event_bytes = queue.event_bytes - old_bytes + new_bytes;
                    queue.bulk[idx].1 = Message { payload, view: None, moving: false };
                    self.update_bytes(&queue);
                    drop(queue);
                    return Ok(());
                }
            }
            if queue.pending_events() >= MAX_PENDING_EVENTS
                || payload.capacity() > MAX_PENDING_EVENT_BYTES - queue.event_bytes
            {
                queue.state = State::Overloaded;
                drop(queue);
                self.thread.unpark();
                return Err(payload);
            }
            queue.event_bytes += payload.capacity();
            if bulk_kind == BulkKind::Ui {
                queue.bulk_ui += 1;
            }
            queue.bulk.push_back((bulk_kind, Message { payload, view: None, moving: false }));
            self.update_bytes(&queue);
            drop(queue);
            if wake {
                self.thread.unpark();
            }
            return Ok(());
        }
        if queue.pending_events() >= MAX_PENDING_EVENTS
            || payload.capacity() > MAX_PENDING_EVENT_BYTES - queue.event_bytes
        {
            queue.state = State::Overloaded;
            drop(queue);
            self.thread.unpark();
            return Err(payload);
        }
        queue.event_bytes += payload.capacity();
        queue.messages.push_back((effective_kind, Message { payload, view: None, moving: false }));
        self.update_bytes(&queue);
        drop(queue);
        if wake {
            self.thread.unpark();
        }
        Ok(())
    }

    pub(super) fn send_view(&self, kind: Kind, mut text: String, start: Option<ViewStart>, moving: bool) -> Result<(), SendError<String>> {
        if matches!(kind, Kind::Event | Kind::ViewBarrier | Kind::Telemetry | Kind::Bulk(_)) && text != CLOSE {
            return self.send_event(kind, Payload::Text(text)).map_err(|p| SendError(p.into_text()));
        }
        let mut queue = self.pending.lock().unwrap();
        if queue.state != State::Open {
            return Err(SendError(text));
        }
        let wake = queue.is_empty();
        if text == CLOSE {
            queue.state = State::Closing("server_close");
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

    pub(super) fn close_with_reason(&self, reason: &'static str) {
        let mut queue = self.pending.lock().unwrap();
        if queue.state != State::Open {
            return;
        }
        let wake = queue.is_empty();
        queue.state = State::Closing(reason);
        self.update_bytes(&queue);
        drop(queue);
        if wake {
            self.thread.unpark();
        }
    }

    pub(super) fn close_reason(&self) -> Option<&'static str> {
        match self.pending.lock().unwrap().state {
            State::Closing(reason) => Some(reason),
            _ => None,
        }
    }

    pub(super) fn send_view_binary(&self, kind: Kind, bytes: Vec<u8>, start: Option<ViewStart>, moving: bool) -> Result<(), SendError<Vec<u8>>> {
        let mut queue = self.pending.lock().unwrap();
        if queue.state != State::Open {
            return Err(SendError(bytes));
        }
        let wake = queue.is_empty();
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
            // Queue is already overflowing and entering full-resync recovery:
            // purge every obsolete queued view behind non-barrier events (e.g.
            // `sound`/`winset`) while preserving views preceding a `ViewBarrier`
            // (`flick`) so dead views never clog slow sockets.
            while let Some(idx) = Self::overflow_tail(queue) {
                self.drop_view_at(queue, idx);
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

    /// Adjacent-view tail used under normal (non-overflow) coalescing: treats
    /// all non-telemetry events as FIFO barriers.
    fn tail(q:&Pending)->Option<usize>{
        q.messages.iter().rposition(|(k,_)| *k!=Kind::Telemetry).filter(|&i| !matches!(q.messages[i].0, Kind::Event | Kind::ViewBarrier))
    }

    /// Overflow-recovery tail: skips non-view-dependent `Kind::Event` frames
    /// (`sound`, `winset`, etc.) so superseded views are purged immediately,
    /// stopping only at `Kind::ViewBarrier` (`flick`).
    fn overflow_tail(q: &Pending) -> Option<usize> {
        for i in (0..q.messages.len()).rev() {
            match q.messages[i].0 {
                Kind::Full | Kind::Delta => return Some(i),
                Kind::ViewBarrier => return None,
                Kind::Telemetry | Kind::Event | Kind::Bulk(_) => {}
            }
        }
        None
    }

    fn drop_tail_view(&self, queue: &mut Pending) {
        let idx = Self::tail(queue).unwrap();
        self.drop_view_at(queue, idx);
    }

    fn drop_view_at(&self, queue: &mut Pending, idx: usize) {
        let (_, message) = queue.messages.remove(idx).unwrap();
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
        if queue.is_empty() {
            return match queue.state {
                State::Open => Next::Idle,
                State::Overloaded => Next::Close { overloaded: true },
                State::Closing(_) | State::Closed => Next::Close { overloaded: false },
            };
        }
        // Serve primary views and urgent/ordered gameplay events ahead of bulk UI
        // bursts (`browse`/`output`/`statpanels`/`verbs`), while guaranteeing forward
        // progress for bulk UI after `MAX_PRIMARY_STREAK` consecutive primary batches.
        let prefer_bulk = queue.messages.is_empty()
            || (!queue.bulk.is_empty() && queue.primary_streak >= MAX_PRIMARY_STREAK);
        if prefer_bulk {
            queue.primary_streak = 0;
            let byte_cap = if queue.messages.is_empty() {
                128 * 1024
            } else {
                BULK_BATCH_BYTES
            };
            while batch.len() < limit {
                let Some((_, next)) = queue.bulk.front() else { break };
                if !batch.is_empty() && queue.in_flight_bytes + next.payload.capacity() > byte_cap {
                    break;
                }
                let (bulk_kind, message) = queue.bulk.pop_front().unwrap();
                if bulk_kind == BulkKind::Ui {
                    queue.bulk_ui -= 1;
                }
                let bytes = message.payload.capacity();
                queue.event_bytes -= bytes;
                queue.in_flight_bytes += bytes;
                batch.push(message);
                // When primary views/events are waiting, slice bulk traffic tightly
                // so movement frames can overtake large HTML/UI bursts immediately.
                if !queue.messages.is_empty() && queue.in_flight_bytes >= BULK_BATCH_BYTES {
                    break;
                }
            }
        } else {
            if !queue.bulk.is_empty() {
                queue.primary_streak = queue.primary_streak.saturating_add(1);
            } else {
                queue.primary_streak = 0;
            }
            // Keep a single large frame on its own. All selected messages remain
            // in flight for telemetry and resync until the socket flush completes.
            while batch.len() < limit {
                let Some((_, next)) = queue.messages.front() else { break };
                if !batch.is_empty() && queue.in_flight_bytes + next.payload.capacity() > 128 * 1024 { break; }
                let (kind, message) = queue.messages.pop_front().unwrap();
                let bytes = message.payload.capacity();
                if matches!(kind, Kind::Event | Kind::ViewBarrier | Kind::Telemetry | Kind::Bulk(_)) {
                    queue.event_bytes -= bytes;
                } else {
                    queue.view_bytes -= bytes;
                    queue.views -= 1;
                }
                queue.in_flight_bytes += bytes;
                batch.push(message);
            }
        }
        self.update_bytes(&queue);
        Next::Ready
    }

    pub(super) fn pending_views(&self)->usize { self.views.load(Relaxed) }
    #[cfg(test)]
    pub(super) fn clear_test_views(&self) {
        let mut queue = self.pending.lock().unwrap();
        queue.views = 0;
        queue.view_bytes = 0;
        queue.waiting_for_full = false;
        self.update_bytes(&queue);
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_with_reason_preserves_first_reason_and_drains_queued_messages() {
        let out = BrowserOut::new(false, false, false);
        out.send(Kind::Event, r#"{"t":"replaced"}"#.into()).unwrap();
        out.close_with_reason("replaced");
        // Subsequent close attempts and sends must not overwrite the initial reason.
        out.close_with_reason("dm_delete_client");
        assert!(out.send(Kind::Event, r#"{"t":"chat"}"#.into()).is_err());
        assert_eq!(out.close_reason(), Some("replaced"));

        let mut batch = Vec::new();
        assert!(matches!(out.next_batch(&mut batch, 4), Next::Ready));
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].payload.as_text(), r#"{"t":"replaced"}"#);
        batch.clear();
        out.finish_write();

        assert!(matches!(
            out.next_batch(&mut batch, 4),
            Next::Close { overloaded: false }
        ));
        assert_eq!(out.close_reason(), Some("replaced"));
    }

    #[test]
    fn close_sentinel_defaults_to_server_close_and_overload_clears_subreason() {
        let out = BrowserOut::new(false, false, false);
        out.send(Kind::Event, CLOSE.to_owned()).unwrap();
        assert_eq!(out.close_reason(), Some("server_close"));
        assert!(matches!(
            out.next_batch(&mut Vec::new(), 1),
            Next::Close { overloaded: false }
        ));

        let overloaded = BrowserOut::new(false, false, false);
        let mut huge = String::with_capacity(MAX_PENDING_EVENT_BYTES + 1);
        huge.push_str(r#"{"t":"chat"}"#);
        assert!(overloaded.send(Kind::Event, huge).is_err());
        assert_eq!(overloaded.close_reason(), None);
        assert!(matches!(
            overloaded.next_batch(&mut Vec::new(), 1),
            Next::Close { overloaded: true }
        ));
    }

    #[test]
    fn overflow_view_purging_skips_non_barrier_events_but_stops_at_flick_barrier() {
        // 1. Interleaved non-barrier events (`sound`) must not trap stale views during overflow.
        let out = BrowserOut::new(false, false, true);
        out.send_view_binary(Kind::Full, vec![1u8; 8192], None, false)
            .unwrap();
        for tick in 0..30 {
            let _ = out.send_view_binary(Kind::Delta, vec![2u8; 2048], None, true);
            out.send(Kind::Event, format!(r#"{{"t":"sound","file":"s_{tick}.ogg"}}"#))
                .unwrap();
        }
        assert!(out.needs_full_resync.load(Relaxed));
        assert_eq!(
            out.dropped_stale_views.load(Relaxed),
            31,
            "all 31 superseded views behind sound events must be purged immediately"
        );

        // 2. An explicit `ViewBarrier` (`flick`) still protects pre-flick views from overflow purging.
        let barrier_out = BrowserOut::new(false, false, true);
        barrier_out
            .send_view_binary(Kind::Full, vec![1u8; 1024], None, false)
            .unwrap();
        barrier_out
            .send(Kind::ViewBarrier, r#"{"t":"flick"}"#.to_owned())
            .unwrap();
        for tick in 0..16 {
            let _ = barrier_out.send_view_binary(Kind::Delta, vec![2u8; 1024], None, true);
            barrier_out
                .send(Kind::Event, format!(r#"{{"t":"sound","file":"b_{tick}.ogg"}}"#))
                .unwrap();
        }
        let mut batch = Vec::new();
        assert!(matches!(barrier_out.next_batch(&mut batch, 64), Next::Ready));
        assert!(
            matches!(batch.first().map(|m| &m.payload), Some(Payload::Binary(b)) if b.len() == 1024 && b[0] == 1),
            "pre-flick full view before ViewBarrier must remain intact"
        );
    }
}
