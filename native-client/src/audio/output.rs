//! The platform stream is !Send. Its owner waits for the handle to be dropped.
//! Device probes run on that same thread, never in the render loop.
use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::{OutputStream, OutputStreamHandle, Sink, Source};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

const RETRY: Duration = Duration::from_secs(1);
const MAX_RETRY: Duration = Duration::from_secs(30);
const HEARTBEAT: Duration = Duration::from_millis(250);
// Five missed callbacks tolerate scheduler jitter and slow device startup.
const STALLED: Duration = Duration::from_millis(5 * HEARTBEAT.as_millis() as u64);
// Bounded deadline for an audio driver open probe so a hung backend never sticks forever.
const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
// Periodically check the OS default output device on the audio worker thread so
// switching headphones/speakers reopens cleanly instead of playing into a stale sink.
const DEVICE_POLL_INTERVAL: Duration = Duration::from_millis(1500);

struct Active {
    handle: OutputStreamHandle,
    device_changed: Arc<AtomicBool>,
    _shutdown: mpsc::Sender<()>,
}

type Opening = mpsc::Receiver<Result<Active, String>>;

fn open() -> Opening {
    let (tx, rx) = mpsc::channel();
    let worker = tx.clone();
    if let Err(error) = std::thread::Builder::new()
        .name("dmrun-audio-out".to_string())
        .spawn(move || {
            let host = rodio::cpal::default_host();
            let Some(device) = host.default_output_device() else {
                let _ = worker.send(Err("no default audio output device".to_string()));
                return;
            };
            let opened_name = device.name().ok();
            match OutputStream::try_from_device(&device) {
                Ok((_stream, handle)) => {
                    let (stop, stopped) = mpsc::channel();
                    let device_changed = Arc::new(AtomicBool::new(false));
                    if worker
                        .send(Ok(Active {
                            handle,
                            device_changed: Arc::clone(&device_changed),
                            _shutdown: stop,
                        }))
                        .is_ok()
                    {
                        loop {
                            match stopped.recv_timeout(DEVICE_POLL_INTERVAL) {
                                Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                                Err(mpsc::RecvTimeoutError::Timeout) => {
                                    let current_name = host
                                        .default_output_device()
                                        .and_then(|d| d.name().ok());
                                    if current_name != opened_name {
                                        tracing::info!(
                                            "Default audio output device changed: {:?} -> {:?}",
                                            opened_name.as_deref().unwrap_or("<none>"),
                                            current_name.as_deref().unwrap_or("<none>")
                                        );
                                        device_changed.store(true, Ordering::Release);
                                        // Release `_stream` immediately before the new device opens.
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
                Err(error) => {
                    let _ = worker.send(Err(format!(
                        "default output device {:?} unavailable: {error}",
                        opened_name.as_deref().unwrap_or("<unnamed>")
                    )));
                }
            }
        })
    {
        let _ = tx.send(Err(error.to_string()));
    }
    rx
}

pub(super) struct Output {
    active: Option<Active>,
    opening: Option<(Opening, Instant)>,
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
        let now = Instant::now();
        let mut out = Self::idle(now);
        // Never block window startup waiting on slow/VM audio driver enumeration;
        // `poll()` attaches the stream as soon as the background probe completes.
        out.opening = Some((open(), now));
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
        if let Some(active) = &self.active {
            if active.device_changed.load(Ordering::Acquire) {
                self.lost("default output device changed", now);
                if wanted && now >= self.retry_at {
                    self.opening = Some((open(), now));
                }
                return false;
            }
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
        } else if let Some((rx, started)) = &self.opening {
            match rx.try_recv() {
                Ok(result) => self.complete(result, now),
                Err(mpsc::TryRecvError::Empty) => {
                    if now.saturating_duration_since(*started) >= OPEN_TIMEOUT {
                        self.failed("audio device open timed out", now);
                    }
                }
                Err(_) => self.failed("audio thread exited", now),
            }
            return self.ready();
        } else if wanted && now >= self.retry_at {
            self.opening = Some((open(), now));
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
        out.opening = Some((rx, now));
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

#[test]
fn opening_probe_times_out_and_backs_off() {
    let now = Instant::now();
    let mut out = Output::idle(now);
    let (_tx, rx) = mpsc::channel();
    out.opening = Some((rx, now));
    // Still pending before OPEN_TIMEOUT.
    assert!(!out.poll(now + OPEN_TIMEOUT - Duration::from_millis(1), true, false));
    assert!(out.opening.is_some());
    // At OPEN_TIMEOUT, clears the hung probe and schedules a backoff retry.
    let timed_out_at = now + OPEN_TIMEOUT;
    assert!(!out.poll(timed_out_at, true, false));
    assert!(out.opening.is_none());
    assert_eq!(out.retry_at, timed_out_at + RETRY);
}
