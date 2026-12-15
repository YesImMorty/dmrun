//! The platform stream is !Send. Its owner waits for the handle to be dropped.
//! Device probes run on that same thread, never in the render loop.
use rodio::{OutputStream, OutputStreamHandle, Sink, Source};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

const RETRY: Duration = Duration::from_secs(1);
const MAX_RETRY: Duration = Duration::from_secs(30);
const HEARTBEAT: Duration = Duration::from_millis(250);
// Five missed callbacks tolerate scheduler jitter and slow device startup.
const STALLED: Duration = Duration::from_millis(5 * HEARTBEAT.as_millis() as u64);

struct Active {
    handle: OutputStreamHandle,
    _shutdown: mpsc::Sender<()>,
}

type Opening = mpsc::Receiver<Result<Active, String>>;

fn open() -> Opening {
    let (tx, rx) = mpsc::channel();
    let worker = tx.clone();
    if let Err(error) = std::thread::Builder::new()
        .name("dmrun-audio-out".to_string())
        .spawn(move || match OutputStream::try_default() {
            Ok((_stream, handle)) => {
                let (stop, stopped) = mpsc::channel();
                if worker
                    .send(Ok(Active {
                        handle,
                        _shutdown: stop,
                    }))
                    .is_ok()
                {
                    let _ = stopped.recv();
                }
            }
            Err(error) => {
                let _ = worker.send(Err(error.to_string()));
            }
        })
    {
        let _ = tx.send(Err(error.to_string()));
    }
    rx
}

pub(super) struct Output {
    active: Option<Active>,
    opening: Option<Opening>,
    retry_at: Instant,
    backoff: Duration,
    progress: Arc<AtomicU64>,
    observed: u64,
    last_progress: Instant,
}

impl Output {
    fn idle(now: Instant) -> Self {
        Self {
            active: None,
            opening: None,
            retry_at: now,
            backoff: RETRY,
            progress: Arc::default(),
            observed: 0,
            last_progress: now,
        }
    }

    pub(super) fn new() -> Self {
        let mut out = Self::idle(Instant::now());
        // Preserve synchronous first use for normal devices, cap a slow open.
        let rx = open();
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(result) => out.complete(result, Instant::now()),
            Err(mpsc::RecvTimeoutError::Timeout) => out.opening = Some(rx),
            Err(_) => out.failed("audio thread exited", Instant::now()),
        }
        out
    }

    pub(super) fn ready(&self) -> bool {
        self.active.is_some()
    }

    fn complete(&mut self, result: Result<Active, String>, now: Instant) {
        self.opening = None;
        match result {
            Ok(device) => {
                self.active = Some(device);
                self.last_progress = now;
                self.progress = Arc::default();
                self.observed = 0;
            }
            Err(reason) => self.failed(&reason, now),
        }
    }

    fn failed(&mut self, reason: &str, now: Instant) {
        tracing::warn!(
            "Audio output unavailable: {reason}. Next retry in {:?}",
            self.backoff
        );
        self.active = None;
        self.opening = None;
        self.retry_at = now + self.backoff;
        self.backoff = (self.backoff * 2).min(MAX_RETRY);
    }

    // Retry an established stream immediately on loss. If the replacement
    // never consumes samples, retain exponential backoff to avoid a probe loop.
    fn lost(&mut self, reason: &str, now: Instant) {
        if self.backoff == RETRY {
            tracing::warn!("Audio output lost: {reason}. Retrying on next playback poll");
            self.active = None;
            self.retry_at = now;
            self.backoff = RETRY * 2;
        } else {
            self.failed(reason, now);
        }
    }

    /// True once per successful reopen. A device error can leave rodio's
    /// handle alive while CPAL has completely stopped consuming samples.
    pub(super) fn poll(&mut self, now: Instant, wanted: bool, has_sinks: bool) -> bool {
        if self.ready() {
            let progress = self.progress.load(Ordering::Relaxed);
            if self.observed != progress {
                self.observed = progress;
                self.last_progress = now;
                self.backoff = RETRY;
            } else if !wanted || !has_sinks {
                self.last_progress = now;
            } else if now.saturating_duration_since(self.last_progress) >= STALLED {
                self.lost("device stopped consuming audio", now);
            }
        } else if let Some(rx) = &self.opening {
            match rx.try_recv() {
                Ok(result) => self.complete(result, now),
                Err(mpsc::TryRecvError::Empty) => (),
                Err(_) => self.failed("audio thread exited", now),
            }
            return self.ready();
        } else if wanted && now >= self.retry_at {
            self.opening = Some(open());
        }
        false
    }

    pub(super) fn sink(&mut self) -> Option<Sink> {
        let device = self.active.as_ref()?;
        // Equivalent to Sink::try_new, observing the existing queue only.
        // No test tone, extra source, hardware enumeration or polling thread.
        let (sink, queue) = Sink::new_idle();
        let progress = Arc::clone(&self.progress);
        let source = queue.periodic_access(HEARTBEAT, move |_| {
            progress.fetch_add(1, Ordering::Relaxed);
        });
        if let Err(error) = device.handle.play_raw(source) {
            self.lost(&error.to_string(), Instant::now());
            return None;
        }
        Some(sink)
    }
}

#[test]
fn failed_device_probes_are_serialized_and_back_off_even_after_a_thread_exit() {
    let mut now = Instant::now();
    let mut out = Output::idle(now);
    for delay in [1, 2, 4, 8, 16, 30, 30] {
        let (tx, rx) = mpsc::channel();
        out.opening = Some(rx);
        assert!(!out.poll(now, true, false));
        assert!(out.opening.is_some());
        if delay != 2 {
            tx.send(Err("offline".into())).unwrap();
        }
        drop(tx);
        assert!(!out.poll(now, true, false));
        assert_eq!(out.retry_at, now + Duration::from_secs(delay));
        assert!(!out.poll(now, true, false));
        assert!(out.opening.is_none());
        now = out.retry_at;
        // Once the deadline passes an idle/muted client still does not probe.
        assert!(!out.poll(now, false, false));
        assert!(out.opening.is_none());
    }
}

#[test]
fn stream_loss_retries_immediately_once_then_backs_off() {
    let now = Instant::now();
    let mut out = Output::idle(now);
    out.lost("device removed", now);
    assert_eq!(out.retry_at, now);
    assert!(!out.poll(now, false, false));
    assert!(out.opening.is_none());
    out.lost("replacement stalled", now + STALLED);
    assert_eq!(out.retry_at, now + STALLED + RETRY * 2);
}
