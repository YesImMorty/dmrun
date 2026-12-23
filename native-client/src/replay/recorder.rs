use super::archive::{self, ReplayArchiveHeader, Result};
use crate::protocol::{DecodedView, SessionEvent};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

const ROLLING_MAX_BYTES: usize = 32 << 20;
const ROLLING_MAX_MS: u64 = 180_000;
const FULL_SESSION_MAX_BYTES: usize = 256 << 20;

pub fn directory() -> Result<PathBuf> {
    Ok(dirs::data_local_dir()
        .ok_or("No local data directory")?
        .join("dmrun")
        .join("replays"))
}
pub fn list() -> Vec<String> {
    let mut files = vec![];
    if let Ok(dir) = directory().and_then(|p| Ok(p.read_dir()?)) {
        for entry in dir.flatten() {
            let p = entry.path();
            if p.extension().is_some_and(|s| s == "dmrec") && p.is_file() {
                files.push(p.to_string_lossy().into_owned());
            }
        }
    }
    files.sort_unstable_by(|a, b| b.cmp(a));
    files
}

/// Safely delete a local `.dmrec` archive inside `dir` (rejects path traversal and non-`.dmrec` files).
pub fn delete_in_dir(dir: &Path, raw_path: &str) -> Result<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err("Empty replay path".into());
    }
    let canon_dir = std::fs::canonicalize(dir)?;
    let candidate = Path::new(trimmed);
    let target = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        canon_dir.join(candidate)
    };
    let canon_target = std::fs::canonicalize(&target)?;
    if !canon_target.starts_with(&canon_dir) {
        return Err("Replay path is outside the local replays directory".into());
    }
    if !canon_target.is_file() {
        return Err("Replay path is not a regular file".into());
    }
    let is_dmrec = canon_target
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("dmrec"));
    if !is_dmrec {
        return Err("Only .dmrec replay files can be deleted".into());
    }
    std::fs::remove_file(&canon_target)?;
    Ok(canon_target)
}

/// Safely delete a local `.dmrec` replay inside [`directory()`].
pub fn delete(raw_path: &str) -> Result<PathBuf> {
    let dir = directory()?;
    delete_in_dir(&dir, raw_path)
}

// Record self-contained snapshots after dictionary expansion. A ring eviction
// can never strand a reference to an appearance slot in an older DMRB delta.
fn snapshot(v: &DecodedView) -> Value {
    let mut value = json!({"t":"view","cx":v.cx,"cy":v.cy,"cz":v.cz,"rx":v.rx,"ry":v.ry,"wt":v.wt,"tl":v.tl,
        "eyeStepFrac":v.eye_step_frac.map(|p|p.map(|n|(n*16.).round() as i32)), "ackSeq":v.ack_seq,
        "mobId":v.mob_id,"eyeId":v.eye_id,"eyeStep":v.eye_step,"eyePixel":v.eye_pixel,"eyeGlide":v.eye_glide,
        "eyeMount":v.eye_mount,"clientAnim":v.client_anim,"pipeline":v.pipeline,"sightFlags":v.sight_flags,
        "sightOpaque":v.sight_opaque,"sightTurfOpaque":v.sight_turf_opaque,"sightSolidOpaque":v.sight_solid_opaque,
        "sightShade":v.sight_shade,"lights":v.visible_lights});
    let mut apps = std::collections::HashMap::new();
    let mut compact = |app: &Arc<crate::protocol::App>| {
        apps.entry(Arc::as_ptr(app))
            .or_insert_with(|| {
                let mut a = json!(app.as_ref());
                if let Some(map) = a.as_object_mut() {
                    map.retain(|_, v| !v.is_null());
                }
                a
            })
            .clone()
    };
    value["atoms"] = Value::Array(
        v.atoms
            .iter()
            .map(|a| {
                json!([
                    a.id,
                    a.x,
                    a.y,
                    a.rank,
                    a.name.as_ref(),
                    compact(&a.app),
                    a.glide,
                    a.loc,
                    a.anchor_x,
                    a.anchor_y,
                    a.loc_mouse,
                    a.loc_plane
                ])
            })
            .collect(),
    );
    value["screen"] = Value::Array(
        v.screen
            .iter()
            .map(|a| {
                json!([
                    a.id,
                    a.screen_loc.as_ref(),
                    a.name.as_ref(),
                    compact(&a.app)
                ])
            })
            .collect(),
    );
    value
}

#[derive(Clone)]
struct Record {
    ms: u64,
    kind: &'static str,
    data: Arc<[u8]>,
}
impl Record {
    fn cost(&self) -> usize {
        self.data.len() + std::mem::size_of::<Self>() + 16
    }
}
#[derive(Clone, Default)]
pub struct Recorder {
    ring: VecDeque<Record>,
    bytes: usize,
    last_stat_key: String,
    full_session: bool,
}
/// Detect raw URL-encoded or JSON TGUI/statbrowser IPC messages so they never
/// pollute replay chat (neither when recording nor when replaying older archives).
pub(crate) fn is_raw_tgui_ipc_payload(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return true;
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("%7b%22type%22%3a")
        || lower.starts_with("%7b%22t%22%3a")
        || lower.starts_with("%7b%22payload%22%3a")
    {
        return true;
    }
    if t.starts_with('{') && t.ends_with('}') {
        if lower.contains("\"type\":\"update_stat\"")
            || lower.contains("\"type\":\"ping/reply\"")
            || lower.contains("\"type\":\"update_split_admin_tabs\"")
            || lower.contains("\"type\":\"update_client_data\"")
            || lower.contains("\"type\":\"asset/")
            || lower.contains("\"type\":\"stat/")
        {
            return true;
        }
    }
    false
}

/// Filter and decode `SessionEvent::ChatOutput` into player-visible chat lines for replay storage.
/// Drops `statbrowser`, `tooltip`, `tgui_say`, `asset_cache_browser`, and other non-chat IPC.
pub(crate) fn extract_replay_chat_messages(control: Option<&str>, text: &str) -> Vec<String> {
    if let Some(ctrl) = control.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some((target, _func)) = ctrl.split_once(':') {
            let target_lower = target.trim().to_ascii_lowercase();
            let leaf = target_lower.rsplit('.').next().unwrap_or(&target_lower);
            if leaf == "browseroutput" {
                return crate::ui::workspace::decode_tgui_chat_messages(text)
                    .into_iter()
                    .filter(|m| !is_raw_tgui_ipc_payload(m))
                    .collect();
            }
            return Vec::new();
        }
        let ctrl_lower = ctrl.to_ascii_lowercase();
        let leaf = ctrl_lower.rsplit('.').next().unwrap_or(&ctrl_lower);
        if matches!(
            leaf,
            "browseroutput"
                | "statbrowser"
                | "asset_cache_browser"
                | "tooltip"
                | "tgui_say"
                | "commandbar_spy"
                | "escape_menu"
                | "nova_title_browser"
        ) || leaf.starts_with("tgui-window-")
        {
            return Vec::new();
        }
        if !matches!(
            ctrl_lower.as_str(),
            "output" | "outputwindow.output" | "output_legacy.output" | "chat" | "mapwindow.output"
        ) {
            return Vec::new();
        }
    }
    let trimmed = text.trim();
    if is_raw_tgui_ipc_payload(trimmed)
        || trimmed.contains("reload_tguipanel")
        || trimmed.contains("Failed to load fancy chat")
    {
        return Vec::new();
    }
    vec![text.to_owned()]
}

pub(crate) fn extract_replay_stat_snapshot(control: Option<&str>, text: &str) -> Option<Value> {
    let ctrl = control?.trim();
    let (target, _func) = ctrl.split_once(':')?;
    let target_lower = target.trim().to_ascii_lowercase();
    let leaf = target_lower.rsplit('.').next().unwrap_or(&target_lower);
    if leaf != "statbrowser" {
        return None;
    }
    let decoded = crate::ui::workspace::decode_callback_json(text);
    let val: Value = serde_json::from_str(&decoded).ok()?;
    let list = if let Some(arr) = val.as_array() {
        arr.as_slice()
    } else {
        std::slice::from_ref(&val)
    };
    let mut lines: Vec<(String, String, Option<u64>)> = Vec::new();
    for item in list {
        if item.get("type").and_then(Value::as_str) != Some("update_stat") {
            continue;
        }
        let Some(payload) = item.get("payload") else {
            continue;
        };
        for field in ["global_data", "other_str"] {
            if let Some(arr) = payload.get(field).and_then(Value::as_array) {
                crate::ui::workspace::append_statbrowser_entries(arr, &mut lines);
            }
        }
    }
    if lines.is_empty() {
        return None;
    }
    let wire_lines: Vec<Value> = lines
        .into_iter()
        .map(|(k, v, id)| match id {
            Some(i) => json!([k, v, i]),
            None => json!([k, v]),
        })
        .collect();
    Some(json!({
        "active": "Status",
        "panels": [{"name": "Status", "lines": wire_lines}]
    }))
}

impl Recorder {
    pub fn new_full_session() -> Self {
        Self {
            full_session: true,
            ..Self::default()
        }
    }
    pub fn set_full_session(&mut self, full: bool) {
        self.full_session = full;
    }
    pub fn is_full_session(&self) -> bool {
        self.full_session
    }
    pub fn has_recorded_view(&self) -> bool {
        self.ring.iter().any(|r| r.kind.starts_with("pov_"))
    }
    fn push_value(&mut self, ms: u64, kind: &'static str, value: &Value) -> Result<()> {
        let raw = serde_json::to_vec(value)?;
        if raw.len() > 48 << 20 {
            return Err("POV frame too large".into());
        }
        let item = Record {
            ms,
            kind,
            data: archive::compress(&raw)?.into(),
        };
        self.bytes += item.cost();
        self.ring.push_back(item);
        self.trim(ms);
        Ok(())
    }
    fn push_statpanels(&mut self, ms: u64, snap: Value) -> Result<()> {
        let key = snap.to_string();
        if key == self.last_stat_key {
            return Ok(());
        }
        self.last_stat_key = key;
        self.push_value(ms, "statpanels", &snap)
    }
    pub fn push(&mut self, ms: u64, event: &SessionEvent) -> Result<()> {
        if let SessionEvent::ChatOutput { control, text } = event {
            if let Some(stat) = extract_replay_stat_snapshot(control.as_deref(), text) {
                return self.push_statpanels(ms, stat);
            }
            for msg in extract_replay_chat_messages(control.as_deref(), text) {
                self.push_value(ms, "chat", &json!({"text": msg}))?;
            }
            return Ok(());
        }
        if let SessionEvent::StatPanels { active, panels } = event {
            if panels.is_empty() {
                return Ok(());
            }
            let wire_panels: Vec<Value> = panels
                .iter()
                .map(|p| {
                    let lines: Vec<Value> = p
                        .lines
                        .iter()
                        .map(|(k, v, id)| match id {
                            Some(i) => json!([k, v, i]),
                            None => json!([k, v]),
                        })
                        .collect();
                    json!({"name": p.name, "lines": lines})
                })
                .collect();
            return self.push_statpanels(ms, json!({"active": active, "panels": wire_panels}));
        }
        let (kind, value) = match event {
            SessionEvent::PovKeyframe(packet) => (
                "pov_dmrb_b64",
                Value::String(crate::webview_ipc::encode_base64(packet)),
            ),
            SessionEvent::View(v) => ("pov_view", snapshot(v)),
            SessionEvent::Sound(s) => ("sounds", json!(s)),
            SessionEvent::Flick(f) => ("flicks", json!(f)),
            _ => return Ok(()),
        };
        self.push_value(ms, kind, &value)
    }
    fn trim(&mut self, now: u64) {
        let max_bytes = if self.full_session {
            FULL_SESSION_MAX_BYTES
        } else {
            ROLLING_MAX_BYTES
        };
        while self.ring.front().is_some_and(|f| {
            self.bytes > max_bytes
                || (!self.full_session && now.saturating_sub(f.ms) > ROLLING_MAX_MS)
                || !f.kind.starts_with("pov_")
        }) {
            self.bytes -= self.ring.pop_front().unwrap().cost();
        }
    }
    pub fn encode(&mut self, now: u64, base: Option<String>) -> Result<Vec<u8>> {
        self.trim(now);
        let start = self.ring.front().ok_or("No recorded view yet")?.ms;
        let end = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64;
        let header = ReplayArchiveHeader {
            round_id: json!(end),
            world_name: "Local POV".into(),
            map_name: String::new(),
            max_x: 0,
            max_y: 0,
            max_z: 1,
            icon_size: 32,
            tick_lag: 0.5,
            record_hz: 20.,
            started_unix_ms: end.saturating_sub(now.saturating_sub(start)),
            ended_unix_ms: Some(end),
            asset_base_url: base,
            asset_hash: None,
            z_levels: Vec::new(),
        };
        // Expand and re-compress a single tick at a time. Materializing the
        // entire ring as JSON can take gigabytes in a sprite-heavy world.
        let mut entries = self.ring.iter().peekable();
        let mut wt = 0.;
        let mut latest_stat: Option<Value> = None;
        let groups = std::iter::from_fn(move || {
            let n = (entries.peek()?.ms - start) / 50;
            Some((|| -> Result<Value> {
                let mut t = json!({"tick":n,"wt":wt,"chat":[],"sounds":[],"flicks":[]});
                while let Some(item) = entries.next_if(|item| (item.ms - start) / 50 == n) {
                    let mut raw = vec![];
                    flate2::read::DeflateDecoder::new(item.data.as_ref()).read_to_end(&mut raw)?;
                    let value: Value = serde_json::from_slice(&raw)?;
                    if item.kind.starts_with("pov_") {
                        if let Some(map) = t.as_object_mut() {
                            map.remove("pov_view");
                            map.remove("pov_dmrb_b64");
                        }
                        wt = if let Some(s) = value.as_str() {
                            let raw = crate::webview_ipc::decode_base64(s)?;
                            crate::protocol::peek_dmrb_header(&raw)?
                                .0
                                .world_time
                                .map(f64::from)
                        } else {
                            value["wt"].as_f64()
                        }
                        .unwrap_or(n as f64 * 0.5);
                        t["wt"] = json!(wt);
                        t[item.kind] = value;
                    } else if item.kind == "statpanels" {
                        latest_stat = Some(value.clone());
                        t["statpanels"] = value;
                    } else {
                        t[item.kind].as_array_mut().unwrap().push(value);
                    }
                }
                let is_key = !t["pov_view"].is_null() || !t["pov_dmrb_b64"].is_null();
                if is_key && t.get("statpanels").is_none() {
                    if let Some(stat) = latest_stat.as_ref() {
                        t["statpanels"] = stat.clone();
                    }
                }
                let mut body = json!({"keyframe":is_key,"world_time_start":t["wt"]});
                body["ticks"] = Value::Array(vec![t]);
                Ok(body)
            })())
        });
        archive::encode_stream(&header, archive::POV_SINGLE_VIEW, groups)
    }
    pub fn save_with_prefix(
        &mut self,
        now: u64,
        base: Option<String>,
        prefix: &str,
    ) -> Result<String> {
        let data = self.encode(now, base)?;
        let dir = directory()?;
        std::fs::create_dir_all(&dir)?;
        let clean_prefix = if prefix.is_empty() { "clip" } else { prefix };
        let path = dir.join(format!(
            "{clean_prefix}-{}.dmrec",
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis()
        ));
        let mut f = std::fs::File::create_new(&path)?;
        f.write_all(&data)?;
        f.sync_all()?;
        Ok(path.to_string_lossy().into_owned())
    }
    pub fn save(&mut self, now: u64, base: Option<String>) -> Result<String> {
        let prefix = if self.full_session { "session" } else { "clip" };
        self.save_with_prefix(now, base, prefix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_statbrowser_and_tgui_ipc_from_replay_chat() {
        assert!(extract_replay_chat_messages(
            Some("statbrowser:update"),
            "%7b%22type%22%3a%22update_stat%22%2c%22payload%22%3a%7b%7d%7d"
        )
        .is_empty());
        assert!(extract_replay_chat_messages(
            None,
            "%7b%22type%22%3a%22update_split_admin_tabs%22%2c%22payload%22%3a0%7d"
        )
        .is_empty());
        assert!(extract_replay_chat_messages(
            Some("tooltip:show"),
            "{\"type\":\"ping/reply\"}"
        )
        .is_empty());
        assert!(is_raw_tgui_ipc_payload(
            "%7b%22type%22%3a%22update_stat%22%2c%22payload%22%3a%7b%7d%7d"
        ));
        assert!(!is_raw_tgui_ipc_payload("Lyra Q says, \"Hello!\""));
        assert_eq!(
            extract_replay_chat_messages(None, "Round start"),
            vec!["Round start".to_string()]
        );
        assert_eq!(
            extract_replay_chat_messages(Some("outputwindow.output"), "<b>Welcome</b>"),
            vec!["<b>Welcome</b>".to_string()]
        );
    }

    #[test]
    fn delete_in_dir_allows_only_dmrec_inside_replays_dir() {
        let base = std::env::temp_dir().join(format!(
            "dmrun-replay-del-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let replays_dir = base.join("replays");
        std::fs::create_dir_all(&replays_dir).unwrap();
        let valid = replays_dir.join("session-123.dmrec");
        let non_dmrec = replays_dir.join("notes.txt");
        let outside = base.join("outside.dmrec");
        std::fs::write(&valid, b"ok").unwrap();
        std::fs::write(&non_dmrec, b"nope").unwrap();
        std::fs::write(&outside, b"outside").unwrap();

        assert!(delete_in_dir(&replays_dir, non_dmrec.to_str().unwrap()).is_err());
        assert!(delete_in_dir(&replays_dir, outside.to_str().unwrap()).is_err());
        assert!(delete_in_dir(&replays_dir, "../outside.dmrec").is_err());
        assert!(outside.exists());
        assert!(non_dmrec.exists());

        let deleted = delete_in_dir(&replays_dir, valid.to_str().unwrap()).unwrap();
        assert_eq!(deleted.file_name().unwrap(), "session-123.dmrec");
        assert!(!valid.exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn full_session_recorder_retains_frames_beyond_rolling_three_minute_window() {
        use crate::protocol::ViewAppearances;
        let v1 = ViewAppearances::new()
            .decode_view_json(&json!({"t":"view","atoms":[],"screen":[],"wt":1.0,"cx":10,"cy":10}))
            .unwrap();
        let v2 = ViewAppearances::new()
            .decode_view_json(&json!({"t":"view","atoms":[],"screen":[],"wt":500.0,"cx":12,"cy":10}))
            .unwrap();

        let mut rolling = Recorder::default();
        rolling
            .push(0, &SessionEvent::View(std::sync::Arc::new(v1.clone())))
            .unwrap();
        rolling
            .push(
                300_000,
                &SessionEvent::View(std::sync::Arc::new(v2.clone())),
            )
            .unwrap();
        assert_eq!(rolling.ring.len(), 1, "rolling clip should evict frames >180s old");

        let mut full = Recorder::new_full_session();
        full.push(0, &SessionEvent::View(std::sync::Arc::new(v1)))
            .unwrap();
        full.push(300_000, &SessionEvent::View(std::sync::Arc::new(v2)))
            .unwrap();
        assert_eq!(full.ring.len(), 2, "full-session recorder should keep full round beyond 180s");
        assert!(full.has_recorded_view());
    }
}
