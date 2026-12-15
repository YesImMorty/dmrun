use super::archive::{self, ReplayArchiveHeader, Result};
use crate::protocol::{DecodedView, SessionEvent};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io::{Read, Write},
    path::PathBuf,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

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
}
impl Recorder {
    pub fn push(&mut self, ms: u64, event: &SessionEvent) -> Result<()> {
        let (kind, value) = match event {
            SessionEvent::PovKeyframe(packet) => (
                "pov_dmrb_b64",
                Value::String(crate::webview_ipc::encode_base64(packet)),
            ),
            SessionEvent::View(v) => ("pov_view", snapshot(v)),
            SessionEvent::Sound(s) => ("sounds", json!(s)),
            SessionEvent::Flick(f) => ("flicks", json!(f)),
            SessionEvent::ChatOutput { text, .. } => ("chat", json!({"text":text})),
            _ => return Ok(()),
        };
        let raw = serde_json::to_vec(&value)?;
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
    fn trim(&mut self, now: u64) {
        while self.ring.front().is_some_and(|f| {
            self.bytes > 32 << 20
                || now.saturating_sub(f.ms) > 180000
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
        };
        // Expand and re-compress a single tick at a time. Materializing the
        // entire ring as JSON can take gigabytes in a sprite-heavy world.
        let mut entries = self.ring.iter().peekable();
        let mut wt = 0.;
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
                    } else {
                        t[item.kind].as_array_mut().unwrap().push(value);
                    }
                }
                let mut body = json!({"keyframe":!t["pov_view"].is_null()||!t["pov_dmrb_b64"].is_null(),"world_time_start":t["wt"]});
                body["ticks"] = Value::Array(vec![t]);
                Ok(body)
            })())
        });
        archive::encode_stream(&header, archive::POV_SINGLE_VIEW, groups)
    }
    pub fn save(&mut self, now: u64, base: Option<String>) -> Result<String> {
        let data = self.encode(now, base)?;
        let dir = directory()?;
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!(
            "clip-{}.dmrec",
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis()
        ));
        let mut f = std::fs::File::create_new(&path)?;
        f.write_all(&data)?;
        f.sync_all()?;
        Ok(path.to_string_lossy().into_owned())
    }
}
