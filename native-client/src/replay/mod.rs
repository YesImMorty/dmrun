pub mod archive;
pub mod export;
pub mod player;
pub mod recorder;
pub mod ui;

use crate::protocol::SessionEvent;
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{self, Receiver, Sender, SyncSender},
    },
    time::{Duration, Instant},
};

pub enum Update {
    Ready(String, String),
    Frame(Value, Vec<SessionEvent>),
    Error(String),
}
pub struct Playback {
    tx: Sender<Value>,
    pub rx: Receiver<Update>,
    pub source_path: String,
    paused_hint: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.cancel.store(true, Relaxed);
    }
}

fn coalesce_camera_command(base: &mut Value, next: &Value) {
    let Some(dst) = base.as_object_mut() else {
        return;
    };
    let Some(src) = next.as_object() else {
        return;
    };
    for (abs_key, delta_key) in [("x", "dx"), ("y", "dy")] {
        if let Some(abs_val) = src.get(abs_key).and_then(Value::as_f64).filter(|v| v.is_finite()) {
            dst.insert(abs_key.into(), json!(abs_val));
            dst.remove(delta_key);
        }
        if let Some(d_val) = src.get(delta_key).and_then(Value::as_f64).filter(|v| v.is_finite()) {
            let cur = dst
                .get(delta_key)
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
                .unwrap_or(0.0);
            dst.insert(delta_key.into(), json!(cur + d_val));
        }
    }
    if let Some(z_val) = src.get("z").and_then(Value::as_i64) {
        dst.insert("z".into(), json!(z_val));
        dst.remove("dz");
    }
    if let Some(dz_val) = src.get("dz").and_then(Value::as_i64) {
        let cur = dst.get("dz").and_then(Value::as_i64).unwrap_or(0);
        dst.insert("dz".into(), json!(cur + dz_val));
    }
}

impl Playback {
    pub fn open(path: String, asset_override: Option<String>) -> Self {
        Self::open_with_wake(path, asset_override, None)
    }

    pub fn open_with_wake(
        path: String,
        asset_override: Option<String>,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Self {
        let source_path = path.clone();
        // Unbounded command queue guarantees pause/play/follow/jump/minimap are never dropped.
        let (tx, commands) = mpsc::channel::<Value>();
        let (frames, rx) = mpsc::sync_channel(8);
        let paused_hint = Arc::new(AtomicBool::new(false));
        let paused_worker = Arc::clone(&paused_hint);
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = Arc::clone(&cancel);
        std::thread::spawn(move || {
            let notify = || {
                if let Some(cb) = wake.as_ref() {
                    cb();
                }
            };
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
                notify();
                let mut delta = player::StatusDeltaTracker::default();
                frames.send(Update::Frame(p.status_delta(&mut delta, true), first))?;
                notify();
                // Off-thread base-chunk hydrator streams late static station chunks without ever
                // blocking pause/play/follow/jump/minimap on synchronous HTTP Range downloads.
                let mut hydrator = p.archive.spawn_base_hydrator(Arc::clone(&cancel_worker));
                let mut start = Instant::now();
                let mut deferred = None;
                loop {
                    if cancel_worker.load(Relaxed) {
                        return Ok(());
                    }
                    let mut command = if deferred.is_some() {
                        deferred.take()
                    } else {
                        match commands.recv_timeout(Duration::from_millis(8)) {
                            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                            Err(mpsc::RecvTimeoutError::Timeout) => None,
                            Ok(c) => Some(c),
                        }
                    };
                    // Drain non-blocking background hydrated base chunks (0ms wait).
                    let mut hydrate_outcome = player::HydrateOutcome::default();
                    if let Some(hrx) = hydrator.as_ref() {
                        let mut drained = 0usize;
                        let mut disconnected = false;
                        while drained < 8 {
                            match hrx.try_recv() {
                                Ok(batch) => {
                                    let step = p.ingest_hydrated_base_batch(batch);
                                    hydrate_outcome.viewport_dirty |= step.viewport_dirty;
                                    hydrate_outcome.minimap_dirty |= step.minimap_dirty;
                                    hydrate_outcome.z_levels_dirty |= step.z_levels_dirty;
                                    drained += 1;
                                }
                                Err(mpsc::TryRecvError::Empty) => break,
                                Err(mpsc::TryRecvError::Disconnected) => {
                                    disconnected = true;
                                    break;
                                }
                            }
                        }
                        if disconnected {
                            hydrator = None;
                        }
                    }
                    // Coalesce superseded seeks or consecutive camera/pan steps so holding WASD
                    // or dragging the timeline never builds up lag behind pause/follow/minimap.
                    if command.as_ref().is_some_and(|c| c["action"] == "seek") {
                        while let Ok(next) = commands.try_recv() {
                            if next["action"] != "seek" {
                                deferred = Some(next);
                                break;
                            }
                            command = Some(next);
                        }
                    } else if command
                        .as_ref()
                        .is_some_and(|c| matches!(c["action"].as_str(), Some("camera" | "pan")))
                    {
                        while let Ok(next) = commands.try_recv() {
                            if !matches!(next["action"].as_str(), Some("camera" | "pan")) {
                                deferred = Some(next);
                                break;
                            }
                            if let Some(base_cmd) = command.as_mut() {
                                coalesce_camera_command(base_cmd, &next);
                            }
                        }
                    }
                    let dt = start.elapsed().as_secs_f64();
                    start = Instant::now();
                    // Execute pause/play/step/seek/jump/follow/minimap/lighting/speed directly
                    // BEFORE advancing time so clicking Pause or Follow responds immediately without
                    // fetching another segment first.
                    let force_mobs = command.as_ref().is_some_and(|c| {
                        matches!(
                            c["action"].as_str(),
                            Some("seek" | "jump" | "step" | "minimap" | "pause" | "follow")
                        )
                    });
                    let events = match command.as_ref() {
                        Some(c)
                            if matches!(
                                c["action"].as_str(),
                                Some(
                                    "pause"
                                        | "play"
                                        | "step"
                                        | "seek"
                                        | "jump"
                                        | "follow"
                                        | "minimap"
                                        | "minimap_close"
                                        | "lighting"
                                        | "speed"
                                )
                            ) =>
                        {
                            let ev = p.control(c)?;
                            paused_worker.store(!p.playing, Relaxed);
                            ev
                        }
                        Some(c) => {
                            let mut events = if paused_worker.load(Relaxed) {
                                p.playing = false;
                                Vec::new()
                            } else {
                                p.advance(dt)?
                            };
                            events.extend(p.control(c)?);
                            events
                        }
                        None => {
                            if paused_worker.load(Relaxed) {
                                p.playing = false;
                                if hydrate_outcome.viewport_dirty {
                                    p.advance(0.)?
                                } else {
                                    Vec::new()
                                }
                            } else {
                                p.advance(dt)?
                            }
                        }
                    };
                    if command.is_some()
                        || !events.is_empty()
                        || hydrate_outcome.viewport_dirty
                        || hydrate_outcome.minimap_dirty
                        || hydrate_outcome.z_levels_dirty
                    {
                        frames.send(Update::Frame(p.status_delta(&mut delta, force_mobs), events))?;
                        notify();
                    }
                }
            };
            let res = run();
            cancel_worker.store(true, Relaxed);
            if let Err(e) = res {
                let _ = frames.send(Update::Error(e.to_string()));
                notify();
            }
        });
        Self {
            tx,
            rx,
            source_path,
            paused_hint,
            cancel,
        }
    }
    pub fn control(&self, c: Value) {
        match c["action"].as_str() {
            Some("pause" | "step") => self.paused_hint.store(true, Relaxed),
            Some("play") => self.paused_hint.store(false, Relaxed),
            _ => {}
        }
        let _ = self.tx.send(c);
    }
    pub fn is_paused_hint(&self) -> bool {
        self.paused_hint.load(Relaxed)
    }
}

enum Capture {
    Event(u64, SessionEvent),
    SetFullSession(bool),
    Save(u64, Option<String>),
    SaveSync(u64, Option<String>, SyncSender<archive::Result<String>>),
}
pub struct Runtime {
    pub playback: Option<Playback>,
    pub status: Value,
    capture: Option<SyncSender<Capture>>,
    full_session: bool,
    has_view: bool,
    captured_full: bool,
    export_cancel: Option<Arc<AtomicBool>>,
    pub replies: Receiver<Value>,
    reply: SyncSender<Value>,
}
impl Default for Runtime {
    fn default() -> Self {
        let (reply, replies) = mpsc::sync_channel(32);
        Self {
            playback: None,
            status: Value::Null,
            capture: None,
            full_session: false,
            has_view: false,
            captured_full: false,
            export_cancel: None,
            replies,
            reply,
        }
    }
}
impl Runtime {
    pub fn recording(&self) -> bool {
        self.capture.is_some()
    }
    pub fn is_full_session(&self) -> bool {
        self.full_session
    }
    pub fn has_recorded_view(&self) -> bool {
        self.has_view && self.capture.is_some()
    }
    pub fn cancel_export(&mut self) {
        if let Some(flag) = self.export_cancel.take() {
            flag.store(true, Relaxed);
        }
    }
    pub fn start_export_video(
        &mut self,
        req: export::VideoExportRequest,
        assets: crate::scene::AssetManager,
        render_settings: crate::render::RenderSettings,
    ) {
        self.cancel_export();
        let cancel = Arc::new(AtomicBool::new(false));
        self.export_cancel = Some(Arc::clone(&cancel));
        let tx = self.reply.clone();
        std::thread::spawn(move || {
            let res = export::export_clip_video(req, assets, render_settings, &cancel, |p| {
                let _ = tx.try_send(json!({
                    "t": "replay_export",
                    "event": "progress",
                    "phase": p.phase,
                    "fraction": p.fraction,
                    "tick": p.tick,
                    "startTick": p.start_tick,
                    "endTick": p.end_tick,
                }));
            });
            match res {
                Ok(done) => {
                    let _ = tx.send(json!({
                        "t": "replay_export",
                        "event": "done",
                        "filename": done.filename,
                        "path": done.path.to_string_lossy(),
                        "size": done.size,
                    }));
                }
                Err(e) => {
                    let _ = tx.send(json!({
                        "t": "replay_export",
                        "event": if cancel.load(Relaxed) { "cancelled" } else { "error" },
                        "error": e.to_string(),
                    }));
                }
            }
        });
    }
    pub fn start_export_dmrec(&mut self, source_path: String, start_tick: u32, end_tick: u32) {
        self.cancel_export();
        let cancel = Arc::new(AtomicBool::new(false));
        self.export_cancel = Some(Arc::clone(&cancel));
        let tx = self.reply.clone();
        std::thread::spawn(move || {
            let res = recorder::directory().and_then(|dir| {
                export::export_clip_dmrec(&source_path, start_tick, end_tick, &dir, &cancel, |p| {
                    let _ = tx.try_send(json!({
                        "t": "replay_export",
                        "event": "progress",
                        "phase": p.phase,
                        "fraction": p.fraction,
                        "tick": p.tick,
                        "startTick": p.start_tick,
                        "endTick": p.end_tick,
                    }));
                })
            });
            match res {
                Ok(done) => {
                    let _ = tx.send(json!({
                        "t": "replay_export",
                        "event": "done",
                        "filename": done.filename,
                        "path": done.path.to_string_lossy(),
                        "size": done.size,
                        "files": recorder::list(),
                    }));
                }
                Err(e) => {
                    let _ = tx.send(json!({
                        "t": "replay_export",
                        "event": if cancel.load(Relaxed) { "cancelled" } else { "error" },
                        "error": e.to_string(),
                    }));
                }
            }
        });
    }
    pub fn record(&mut self, on: bool) {
        self.record_with_mode(on, false);
    }
    pub fn record_with_mode(&mut self, on: bool, full_session: bool) {
        if !on {
            self.capture = None;
            self.full_session = false;
            self.has_view = false;
            self.captured_full = false;
            return;
        }
        if let Some(tx) = &self.capture {
            if self.full_session != full_session {
                self.full_session = full_session;
                let _ = tx.try_send(Capture::SetFullSession(full_session));
            }
            return;
        }
        self.full_session = full_session;
        self.has_view = false;
        let (tx, rx) = mpsc::sync_channel(256);
        self.capture = Some(tx);
        let reply = self.reply.clone();
        std::thread::spawn(move || {
            let mut recorder = if full_session {
                recorder::Recorder::new_full_session()
            } else {
                recorder::Recorder::default()
            };
            while let Ok(msg) = rx.recv() {
                match msg {
                    Capture::Event(ms, ev) => {
                        if let Err(e) = recorder.push(ms, &ev) {
                            tracing::warn!("POV: {e}");
                        }
                    }
                    Capture::SetFullSession(full) => {
                        recorder.set_full_session(full);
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
                    Capture::SaveSync(ms, base, done) => {
                        let result = if recorder.has_recorded_view() {
                            recorder.save_with_prefix(ms, base, "session")
                        } else {
                            Err("No recorded view yet".into())
                        };
                        let _ = done.send(result);
                    }
                }
            }
        });
    }
    pub fn tap(&mut self, ms: u64, e: &SessionEvent) {
        if let Some(tx) = &self.capture {
            if matches!(e, SessionEvent::PovKeyframe(_)) {
                let sent = tx.try_send(Capture::Event(ms, e.clone())).is_ok();
                self.captured_full = sent;
                if sent {
                    self.has_view = true;
                }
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
                } else if matches!(e, SessionEvent::View(_)) {
                    self.has_view = true;
                }
            }
        }
    }
    pub fn save(&self, ms: u64, base: Option<String>) -> bool {
        self.capture
            .as_ref()
            .is_some_and(|tx| tx.try_send(Capture::Save(ms, base)).is_ok())
    }
    /// Synchronously flush and write the current recorded session to disk (bounded by `timeout`),
    /// returning `None` when recording is inactive or no view frame has been captured yet.
    pub fn save_sync(
        &mut self,
        ms: u64,
        base: Option<String>,
        timeout: Duration,
    ) -> Option<archive::Result<String>> {
        if !self.has_view {
            return None;
        }
        let tx = self.capture.as_ref()?;
        let (done_tx, done_rx) = mpsc::sync_channel(1);
        if tx.send(Capture::SaveSync(ms, base, done_tx)).is_err() {
            return None;
        }
        self.has_view = false;
        match done_rx.recv_timeout(timeout) {
            Ok(res) => Some(res),
            Err(e) => Some(Err(format!("Replay save timed out: {e}").into())),
        }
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
            let fetch = || -> archive::Result<(Vec<String>, Vec<Value>)> {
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
                let mut files = Vec::new();
                let mut replays = Vec::new();
                for r in rows {
                    let Some(id_val) = r.get("id").or_else(|| r.get("round_id")) else {
                        continue;
                    };
                    let Some(id) = id_val
                        .as_str()
                        .map(str::to_owned)
                        .or_else(|| id_val.as_u64().map(|n| n.to_string()))
                    else {
                        continue;
                    };
                    if id.is_empty()
                        || id.starts_with('.')
                        || id.contains("..")
                        || !id
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
                    {
                        continue;
                    }
                    let url = format!("{base}/api/replays/{id}/file");
                    files.push(url.clone());
                    let header = r.get("header");
                    let world_name = header
                        .and_then(|h| h.get("world_name"))
                        .and_then(Value::as_str)
                        .or_else(|| r.get("world_name").and_then(Value::as_str));
                    let map_name = header
                        .and_then(|h| h.get("map_name"))
                        .and_then(Value::as_str)
                        .or_else(|| r.get("map_name").and_then(Value::as_str));
                    let mut entry = json!({
                        "id": id,
                        "path": url,
                        "name": world_name.unwrap_or(&id),
                    });
                    if let Some(m) = map_name.filter(|s| !s.is_empty()) {
                        entry["map_name"] = json!(m);
                    }
                    if let Some(d) = r.get("duration_ms").and_then(Value::as_u64) {
                        entry["duration_ms"] = json!(d);
                    }
                    if let Some(b) = r
                        .get("byte_len")
                        .or_else(|| r.get("size_bytes"))
                        .and_then(Value::as_u64)
                    {
                        entry["byte_len"] = json!(b);
                    }
                    replays.push(entry);
                }
                Ok((files, replays))
            };
            let _ = tx.send(match fetch() {
                Ok((files, replays)) => json!({"source":"server","files":files,"replays":replays}),
                Err(e) => json!({"message":e.to_string()}),
            });
        });
    }
}

#[cfg(test)]
mod tests;
