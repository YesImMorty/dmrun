pub mod archive;
pub mod player;
pub mod recorder;
pub mod ui;

use crate::protocol::SessionEvent;
use serde_json::{Value, json};
use std::{
    sync::mpsc::{self, Receiver, SyncSender},
    time::{Duration, Instant},
};

pub enum Update {
    Ready(String, String),
    Frame(Value, Vec<SessionEvent>),
    Error(String),
}
pub struct Playback {
    tx: SyncSender<Value>,
    pub rx: Receiver<Update>,
}
impl Playback {
    pub fn open(path: String, asset_override: Option<String>) -> Self {
        let (tx, commands) = mpsc::sync_channel::<Value>(32);
        let (frames, rx) = mpsc::sync_channel(4);
        std::thread::spawn(move || {
            let run = || -> archive::Result<()> {
                let mut p = player::Player::open(&path)?;
                let base = asset_override
                    .or_else(|| p.archive.header.asset_base_url.clone())
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        path.split_once("/api/replays/")
                            .map(|(url, _)| url.to_owned())
                    })
                    .unwrap_or_default();
                let first = p.advance(0.)?;
                frames.send(Update::Ready(base, p.archive.header.world_name.clone()))?;
                let markers = p.public_markers();
                let status = |p: &player::Player| {
                    let mut status = p.status();
                    status["markers"] = markers.clone();
                    status
                };
                frames.send(Update::Frame(status(&p), first))?;
                let mut start = Instant::now();
                let mut deferred = None;
                loop {
                    let mut command = if deferred.is_some() {
                        deferred.take()
                    } else {
                        match commands.recv_timeout(Duration::from_millis(8)) {
                            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                            Err(mpsc::RecvTimeoutError::Timeout) => None,
                            Ok(c) => Some(c),
                        }
                    };
                    // A timeline drag can produce many seeks during a single
                    // HTTP request. Skip superseded seeks, preserving command order.
                    if command.as_ref().is_some_and(|c| c["action"] == "seek") {
                        while let Ok(next) = commands.try_recv() {
                            if next["action"] != "seek" {
                                deferred = Some(next);
                                break;
                            }
                            command = Some(next);
                        }
                    }
                    let dt = start.elapsed().as_secs_f64();
                    start = Instant::now();
                    // Drag and key repeats may keep the queue permanently busy.
                    // Charge that elapsed time too, without playing old media on a seek.
                    let events = match command.as_ref() {
                        Some(c) if matches!(c["action"].as_str(), Some("step" | "seek")) => {
                            p.control(c)?
                        }
                        Some(c) => {
                            let mut events = p.advance(dt)?;
                            events.extend(p.control(c)?);
                            events
                        }
                        None => p.advance(dt)?,
                    };
                    if command.is_some() || !events.is_empty() {
                        frames.send(Update::Frame(status(&p), events))?;
                    }
                }
            };
            if let Err(e) = run() {
                let _ = frames.send(Update::Error(e.to_string()));
            }
        });
        Self { tx, rx }
    }
    pub fn control(&self, c: Value) {
        let _ = self.tx.try_send(c);
    }
}

enum Capture {
    Event(u64, SessionEvent),
    Save(u64, Option<String>),
}
pub struct Runtime {
    pub playback: Option<Playback>,
    pub status: Value,
    capture: Option<SyncSender<Capture>>,
    captured_full: bool,
    pub replies: Receiver<Value>,
    reply: SyncSender<Value>,
}
impl Default for Runtime {
    fn default() -> Self {
        let (reply, replies) = mpsc::sync_channel(8);
        Self {
            playback: None,
            status: Value::Null,
            capture: None,
            captured_full: false,
            replies,
            reply,
        }
    }
}
impl Runtime {
    pub fn recording(&self) -> bool {
        self.capture.is_some()
    }
    pub fn record(&mut self, on: bool) {
        if !on {
            self.capture = None;
            self.captured_full = false;
            return;
        }
        if self.recording() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(128);
        self.capture = Some(tx);
        let reply = self.reply.clone();
        std::thread::spawn(move || {
            let mut recorder = recorder::Recorder::default();
            while let Ok(msg) = rx.recv() {
                match msg {
                    Capture::Event(ms, ev) => {
                        if let Err(e) = recorder.push(ms, &ev) {
                            tracing::warn!("POV: {e}");
                        }
                    }
                    Capture::Save(ms, base) => {
                        let mut clip = recorder.clone();
                        let tx = reply.clone();
                        std::thread::spawn(move || {
                            let msg = match clip.save(ms, base) {
                                Ok(path) => format!("Saved {path}"),
                                Err(e) => e.to_string(),
                            };
                            let _ = tx.send(json!({"message":msg,"files":recorder::list()}));
                        });
                    }
                }
            }
        });
    }
    pub fn tap(&mut self, ms: u64, e: &SessionEvent) {
        if let Some(tx) = &self.capture {
            if matches!(e, SessionEvent::PovKeyframe(_)) {
                self.captured_full = tx.try_send(Capture::Event(ms, e.clone())).is_ok();
                return;
            }
            if matches!(e, SessionEvent::View(_)) && std::mem::take(&mut self.captured_full) {
                return;
            }
            if matches!(
                e,
                SessionEvent::View(_)
                    | SessionEvent::Sound(_)
                    | SessionEvent::ChatOutput { .. }
                    | SessionEvent::StatPanels { .. }
                    | SessionEvent::Flick(_)
            ) {
                if tx.try_send(Capture::Event(ms, e.clone())).is_err() {
                    tracing::warn!("POV recording skipped an event under load");
                }
            }
        }
    }
    pub fn save(&self, ms: u64, base: Option<String>) -> bool {
        self.capture
            .as_ref()
            .is_some_and(|tx| tx.try_send(Capture::Save(ms, base)).is_ok())
    }
    pub fn choose_file(&self, assets: Value) {
        let tx = self.reply.clone();
        std::thread::spawn(move || {
            let result = crate::studio_bridge::pick_native_path(
                "file",
                recorder::directory().ok().as_deref(),
                Some("Open replay (.dmrec)"),
            );
            let msg = match result {
                Ok(Some(path)) => json!({"selection":{"path":path,"asset_base_url":assets}}),
                Ok(None) => return,
                Err(e) => json!({"message":e}),
            };
            let _ = tx.send(msg);
        });
    }
    pub fn fetch(&self, base: String) {
        let tx = self.reply.clone();
        std::thread::spawn(move || {
            let fetch = || -> archive::Result<Vec<String>> {
                use std::io::Read;
                let base = base.trim_end_matches('/');
                let resp = ureq::get(&format!("{base}/api/replays"))
                    .timeout(Duration::from_secs(10))
                    .call()?;
                let v: Value = serde_json::from_reader(resp.into_reader().take(4 << 20))?;
                let rows = v
                    .as_array()
                    .or_else(|| v["replays"].as_array())
                    .or_else(|| v["items"].as_array())
                    .ok_or("Missing replay list")?;
                Ok(rows
                    .iter()
                    .filter_map(|r| {
                        let id = r.get("id").or_else(|| r.get("round_id"))?;
                        let id = id
                            .as_str()
                            .map(str::to_owned)
                            .or_else(|| id.as_u64().map(|n| n.to_string()))?;
                        if id.is_empty()
                            || !id
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
                        {
                            return None;
                        }
                        Some(format!("{base}/api/replays/{id}/file"))
                    })
                    .collect())
            };
            let _ = tx.send(match fetch() {
                Ok(files) => json!({"files":files}),
                Err(e) => json!({"message":e.to_string()}),
            });
        });
    }
}

#[cfg(test)]
mod tests;
