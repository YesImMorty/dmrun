use super::archive::{Archive, POV_SINGLE_VIEW, Result};
use crate::protocol::{DecodedView, SessionEvent, StatPanel, ViewAppearances, decode_dmrb_frame};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};

const PLANE_MASTER_FLAG: u32 = 128;
const BLEND_MULTIPLY: u8 = 4;

fn is_lighting_overlay_icon(icon: &str) -> bool {
    let lower = icon.to_ascii_lowercase();
    lower.contains("lighting_object") || lower.contains("lighting_overlay")
}

fn is_aux_lighting_icon(icon: &str) -> bool {
    let lower = icon.to_ascii_lowercase();
    lower.contains("alphacolors") || lower.contains("lava_mask") || lower.contains("starlight")
}

fn scan_app_planes(
    app: &Value,
    lighting: &mut BTreeSet<i32>,
    masks: &mut BTreeSet<i32>,
    depth: usize,
) {
    if depth > 8 {
        return;
    }
    let Some(obj) = app.as_object() else {
        return;
    };
    if let Some(p) = obj
        .get("p")
        .and_then(|v| v.as_f64().filter(|n| n.is_finite()).map(|n| n.trunc() as i32))
    {
        if p != -32767 {
            let icon = obj.get("i").and_then(Value::as_str).unwrap_or("");
            let blend = obj.get("b").and_then(Value::as_f64).map(|n| n as i32);
            if is_lighting_overlay_icon(icon)
                || (p > 0 && blend == Some(2) && is_aux_lighting_icon(icon))
            {
                if lighting.len() < 32 {
                    lighting.insert(p);
                }
            } else if p <= -40 && masks.len() < 32 {
                masks.insert(p);
            }
        }
    }
    for key in ["o", "u"] {
        if let Some(arr) = obj.get(key).and_then(Value::as_array) {
            for child in arr {
                scan_app_planes(child, lighting, masks, depth + 1);
            }
        }
    }
}

fn synthesize_replay_plane_masters(
    atoms: &[Value],
    known_lighting: &BTreeSet<i32>,
    known_masks: &BTreeSet<i32>,
) -> Vec<Value> {
    let mut lighting = known_lighting.clone();
    let mut masks = known_masks.clone();
    for row in atoms {
        if let Some(app) = row.get(5) {
            scan_app_planes(app, &mut lighting, &mut masks, 0);
        }
    }
    let mut screen = Vec::new();
    let mut seq = 0i64;
    for plane in &lighting {
        seq += 1;
        screen.push(json!([
            -90000 - seq,
            "CENTER,CENTER",
            "replay_lighting_master",
            {"p": plane, "f": PLANE_MASTER_FLAG, "b": BLEND_MULTIPLY, "m": 0, "l": 0}
        ]));
    }
    for plane in &masks {
        if lighting.contains(plane) {
            continue;
        }
        seq += 1;
        screen.push(json!([
            -91000 - seq,
            "CENTER,CENTER",
            "replay_mask_master",
            {"p": plane, "f": PLANE_MASTER_FLAG, "m": 0, "l": 0, "rt": format!("*replay_hidden_{plane}")}
        ]));
    }
    screen
}

fn parse_statpanels(v: &Value) -> Option<(Option<String>, Vec<StatPanel>)> {
    let arr = v.get("panels")?.as_array()?;
    let active = v.get("active").and_then(Value::as_str).map(str::to_owned);
    let mut panels = Vec::new();
    for p in arr {
        let name = p
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Status")
            .to_owned();
        let mut lines = Vec::new();
        for row in p.get("lines").and_then(Value::as_array).into_iter().flatten() {
            if let Some(a) = row.as_array() {
                let k = a.first().and_then(Value::as_str).unwrap_or("").to_owned();
                let val = a.get(1).and_then(Value::as_str).unwrap_or("").to_owned();
                let id = a.get(2).and_then(Value::as_u64);
                lines.push((k, val, id));
            }
        }
        panels.push(StatPanel { name, lines });
    }
    (!panels.is_empty()).then_some((active, panels))
}

pub const SPEEDS: [f64; 6] = [0.25, 0.5, 1., 2., 4., 8.];
fn items(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten().filter(|e| {
        e.get("admin").is_none_or(|a| a != true)
            && e.get("vis")
                .is_none_or(|v| v.is_null() || v == 0 || v == "public")
    })
}
fn coord(v: &Value) -> Result<i32> {
    let n = v.as_i64().ok_or("Missing coordinate")?;
    if n.abs_diff(0) > 10_000_000 {
        return Err("Invalid coordinate".into());
    }
    Ok(n as i32)
}
#[derive(Default)]
struct World {
    chunks: HashMap<(i32, i32, i32), Vec<Value>>,
    mobs: Vec<Value>,
    screen_masters: Vec<Value>,
    lighting_planes: BTreeSet<i32>,
    mask_planes: BTreeSet<i32>,
    pov: Option<DecodedView>,
    statpanels: Option<(Option<String>, Vec<StatPanel>)>,
    wt: f64,
}
pub struct Player {
    pub archive: Archive,
    pub tick: u32,
    pub playing: bool,
    pub speed: f64,
    pub camera: [i32; 3],
    pub follow: Option<u64>,
    world: World,
    apps: ViewAppearances,
    debt: f64,
    segment: usize,
    rows: Vec<Value>,
    cursor: usize,
    dirty: bool,
}
impl Player {
    pub fn open(path: &str) -> Result<Self> {
        let archive = Archive::open(path)?;
        let h = &archive.header;
        let camera = [
            h.max_x.clamp(1, 10_000_000).div_ceil(2) as i32,
            h.max_y.clamp(1, 10_000_000).div_ceil(2) as i32,
            1,
        ];
        let tick = archive.index.segments[0].start_tick;
        Ok(Self {
            archive,
            tick,
            playing: true,
            speed: 1.,
            camera,
            follow: None,
            world: World::default(),
            apps: ViewAppearances::new(),
            debt: 0.,
            segment: 0,
            rows: vec![],
            cursor: 0,
            dirty: true,
        })
    }
    pub fn last(&self) -> u32 {
        self.archive.index.segments.last().unwrap().end_tick
    }
    pub fn status(&self) -> Value {
        json!({
            "playing": self.playing, "tick": self.tick, "speed": self.speed,
            "first": self.archive.index.segments[0].start_tick, "last": self.last(),
            "camera": self.camera, "z":self.camera[2], "max_z":self.archive.header.max_z,
            "follow": self.follow, "pov":self.archive.flags & POV_SINGLE_VIEW != 0,
            "mobs": self.world.mobs.iter().take(512)
                .map(|m|json!({"id":m["id"],"name":m["name"]})).collect::<Vec<_>>()
        })
    }
    pub fn public_markers(&self) -> Value {
        Value::Array(
            self.archive
                .index
                .markers
                .iter()
                .filter(|m| m["vis"].is_null() || m["vis"] == 0 || m["vis"] == "public")
                .filter(|m| m["admin"] != true && m["tick"].is_u64())
                .take(1024)
                .map(|m| json!({"tick":m["tick"],"kind":m["kind"],"label":m["label"]}))
                .collect(),
        )
    }
    fn apply(&mut self, t: &Value, events: &mut Vec<SessionEvent>, emit: bool) -> Result<()> {
        let w = &mut self.world;
        w.wt = t["wt"].as_f64().unwrap_or(w.wt);
        if self.archive.flags & POV_SINGLE_VIEW != 0 {
            if let Some(packet) = t["pov_dmrb_b64"].as_str() {
                let bytes = crate::webview_ipc::decode_base64(packet)?;
                w.pov = Some(decode_dmrb_frame(&bytes, &mut self.apps)?);
            } else if t["pov_view"].is_object() {
                let mut v = t["pov_view"].clone();
                if v["t"].is_null() {
                    v["t"] = json!("view");
                }
                if v["screen"].is_null() {
                    v["screen"] = json!([]);
                }
                w.pov = Some(self.apps.decode_view_json(&v)?);
            }
        } else {
            if let Some(masters) = t.get("screen_masters").and_then(Value::as_array) {
                if !masters.is_empty() {
                    w.screen_masters = masters.clone();
                }
            }
            for c in items(&t["chunks"]) {
                let key = (coord(&c["z"])?, coord(&c["cx"])?, coord(&c["cy"])?);
                let rows: Vec<_> = items(&c["rows"]).cloned().collect();
                if rows.is_empty() {
                    w.chunks.remove(&key);
                } else {
                    if w.screen_masters.is_empty() {
                        for row in &rows {
                            if let Some(app) = row.get(5) {
                                scan_app_planes(
                                    app,
                                    &mut w.lighting_planes,
                                    &mut w.mask_planes,
                                    0,
                                );
                            }
                        }
                    }
                    w.chunks.insert(key, rows);
                }
            }
            if t["mobs"].is_array() {
                w.mobs = items(&t["mobs"]).cloned().collect();
            }
        }
        if let Some(parsed) = t.get("statpanels").and_then(parse_statpanels) {
            w.statpanels = Some(parsed.clone());
            if emit {
                events.push(SessionEvent::StatPanels {
                    active: parsed.0,
                    panels: parsed.1,
                });
            }
        }
        if emit {
            for msg in items(&t["chat"]) {
                if let Some(text) = msg
                    .as_str()
                    .or_else(|| msg["text"].as_str())
                    .or_else(|| msg["html"].as_str())
                {
                    if !super::recorder::is_raw_tgui_ipc_payload(text) {
                        events.push(SessionEvent::ChatOutput {
                            control: None,
                            text: text.into(),
                        });
                    }
                }
            }
            for v in items(&t["sounds"]) {
                if let Ok(cue) = serde_json::from_value(v.get("cue").unwrap_or(v).clone()) {
                    events.push(SessionEvent::Sound(cue));
                }
            }
            for v in items(&t["flicks"]) {
                if let Ok(flick) = serde_json::from_value(v.clone()) {
                    events.push(SessionEvent::Flick(flick));
                }
            }
        }
        Ok(())
    }
    fn slice(&mut self) -> Result<DecodedView> {
        if self.archive.flags & POV_SINGLE_VIEW != 0 {
            return self.world.pov.clone().ok_or("Missing POV snapshot".into());
        }
        if let Some(m) = self
            .follow
            .and_then(|id| self.world.mobs.iter().find(|m| m["id"] == id))
        {
            self.camera = [coord(&m["x"])?, coord(&m["y"])?, coord(&m["z"])?];
        }
        let [x, y, z] = self.camera;
        let chunk = |c: i32| (c - 1).div_euclid(16);
        let mut atoms = vec![];
        for cy in chunk(y - 7)..=chunk(y + 7) {
            for cx in chunk(x - 7)..=chunk(x + 7) {
                if let Some(rows) = self.world.chunks.get(&(z, cx, cy)) {
                    for row in rows {
                        if coord(&row[1])?.abs_diff(x) <= 7 && coord(&row[2])?.abs_diff(y) <= 7 {
                            atoms.push(row.clone());
                        }
                    }
                }
            }
        }
        let screen = if !self.world.screen_masters.is_empty() {
            self.world.screen_masters.clone()
        } else {
            synthesize_replay_plane_masters(
                &atoms,
                &self.world.lighting_planes,
                &self.world.mask_planes,
            )
        };
        let v = json!({"t":"view","cx":x,"cy":y,"cz":z,"rx":7,"ry":7,"wt":self.world.wt,"tl":self.archive.header.tick_lag,"eyeId":self.follow,"atoms":atoms,"screen":screen,"pipeline":true});
        Ok(self.apps.decode_view_json(&v)?)
    }
    fn advance_to(&mut self, target: u32, seek: bool) -> Result<Vec<SessionEvent>> {
        let target = target.clamp(self.archive.index.segments[0].start_tick, self.last());
        if seek || self.rows.is_empty() {
            self.world = World::default();
            self.apps = ViewAppearances::new();
            self.segment = self.archive.keyframe(target);
            self.rows = self.archive.segment(self.segment)?;
            self.cursor = 0;
            self.debt = 0.;
        }
        let mut out = vec![];
        let mut changed = self.dirty || seek;
        loop {
            if self.cursor >= self.rows.len() {
                if self
                    .archive
                    .index
                    .segments
                    .get(self.segment + 1)
                    .is_none_or(|e| e.start_tick > target)
                {
                    break;
                }
                self.segment += 1;
                self.rows = self.archive.segment(self.segment)?;
                self.cursor = 0;
                if self.archive.index.segments[self.segment].keyframe {
                    self.world = World::default();
                    self.apps = ViewAppearances::new();
                }
                continue;
            }
            let n = self.rows[self.cursor]["tick"]
                .as_u64()
                .ok_or("Invalid tick")? as u32;
            if n > target {
                break;
            }
            let t = self.rows[self.cursor].take();
            self.cursor += 1;
            changed = true;
            self.apply(&t, &mut out, !seek || n == target)?;
        }
        self.tick = target;
        if target == self.last() {
            self.playing = false;
        }
        self.dirty = false;
        if !changed {
            return Ok(out);
        }
        let mut v = self.slice()?;
        if !(0..=128).contains(&v.rx)
            || !(0..=128).contains(&v.ry)
            || v.cx.unsigned_abs() > 10_000_000
            || v.cy.unsigned_abs() > 10_000_000
            || v.atoms
                .iter()
                .any(|a| a.x.unsigned_abs() > 10_000_000 || a.y.unsigned_abs() > 10_000_000)
        {
            return Err("Invalid replay viewport".into());
        }
        v.wt = Some(self.world.wt);
        out.insert(
            0,
            SessionEvent::Clock {
                wt: self.world.wt,
                tl: v.tl,
            },
        );
        out.insert(1, SessionEvent::View(Box::new(v)));
        if seek {
            if let Some((active, panels)) = self.world.statpanels.clone() {
                out.push(SessionEvent::StatPanels { active, panels });
            }
        }
        Ok(out)
    }
    pub fn seek(&mut self, t: u32) -> Result<Vec<SessionEvent>> {
        self.advance_to(t, true)
    }
    pub fn advance(&mut self, secs: f64) -> Result<Vec<SessionEvent>> {
        if self.rows.is_empty() {
            return self.seek(self.tick);
        }
        // Full-world segment ticks are simulation tick_count, often sparse
        // when record_hz < world.fps. POV ticks use the recorder clock.
        let rate = if self.archive.flags & POV_SINGLE_VIEW != 0 {
            self.archive.header.record_hz
        } else {
            (10. / self.archive.header.tick_lag).min(1000.)
        };
        if self.playing {
            self.debt += secs * self.speed * rate;
        }
        let steps = if self.playing {
            (self.debt as u32).min(64)
        } else {
            0
        };
        if steps == 0 && !self.dirty {
            return Ok(vec![]);
        }
        self.debt -= steps as f64;
        self.advance_to(self.tick.saturating_add(steps), false)
    }
    pub fn control(&mut self, c: &Value) -> Result<Vec<SessionEvent>> {
        let action = c["action"].as_str().unwrap_or("");
        if self.archive.flags & POV_SINGLE_VIEW != 0
            && matches!(action, "camera" | "follow" | "pan" | "z")
        {
            return Ok(vec![]);
        }
        match action {
            "play" => self.playing = self.tick < self.last(),
            "pause" => self.playing = false,
            "speed" => {
                if let Some(s) = c["speed"].as_f64().filter(|s| SPEEDS.contains(s)) {
                    self.speed = s
                }
            }
            "step" => {
                self.playing = false;
                return self.seek(
                    self.tick
                        .saturating_add_signed(coord(&c["delta"])?.signum()),
                );
            }
            "seek" => return self.seek(c["tick"].as_u64().ok_or("Missing tick")?.try_into()?),
            "follow" => {
                self.follow = c["id"].as_u64().or_else(|| c["mob_id"].as_u64());
                self.dirty = true;
            }
            "camera" | "pan" | "z" => {
                self.follow = None;
                let h = &self.archive.header;
                for (i, (key, d, max)) in [
                    ("x", "dx", h.max_x),
                    ("y", "dy", h.max_y),
                    ("z", "dz", h.max_z),
                ]
                .into_iter()
                .enumerate()
                {
                    let n = coord(&c[key]).unwrap_or(self.camera[i]) + coord(&c[d]).unwrap_or(0);
                    self.camera[i] = n.clamp(1, max.clamp(1, 10_000_000) as i32);
                }
                self.dirty = true;
            }
            _ => {}
        }
        self.advance(0.)
    }
}
