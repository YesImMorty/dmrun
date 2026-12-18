use super::archive::{Archive, POV_SINGLE_VIEW, Result};
use crate::protocol::{DecodedView, SessionEvent, StatPanel, ViewAppearances, decode_dmrb_frame};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

const PLANE_MASTER_FLAG: u32 = 128;
const BLEND_DEFAULT: u8 = 1;
const BLEND_ADD: u8 = 2;
const BLEND_MULTIPLY: u8 = 4;
const REPLAY_LIGHT_MASTER_ID_BASE: u64 = 0x7FFF_0000;
const REPLAY_OLIGHT_MASTER_ID_BASE: u64 = 0x7FFF_1000;
const REPLAY_PLATE_MASTER_ID_BASE: u64 = 0x7FFF_2000;
const REPLAY_RELAY_ID_BASE: u64 = 0x7FFF_3000;
const REPLAY_MASK_MASTER_ID_BASE: u64 = 0x7FFF_4000;
const MAX_REPLAY_CHAT: usize = 500;

#[derive(Default, Clone)]
struct PlaneHints {
    lighting: BTreeSet<i32>,
    overlay_lighting: BTreeSet<i32>,
    masks: BTreeSet<i32>,
    additive: BTreeSet<i32>,
    used: BTreeSet<i32>,
}

fn is_lighting_overlay_icon(icon: &str) -> bool {
    let lower = icon.to_ascii_lowercase();
    lower.contains("lighting_object") || lower.contains("lighting_overlay")
}

fn is_aux_lighting_icon(icon: &str) -> bool {
    let lower = icon.to_ascii_lowercase();
    lower.contains("alphacolors") || lower.contains("lava_mask") || lower.contains("starlight")
}

fn is_overlay_lighting_icon(icon: &str) -> bool {
    let lower = icon.to_ascii_lowercase();
    lower.contains("light_overlays") || lower.contains("overlay_light")
}

fn scan_app_planes(
    app: &Value,
    hints: &mut PlaneHints,
    inherited_plane: Option<i32>,
    depth: usize,
) {
    if depth > 8 {
        return;
    }
    let Some(obj) = app.as_object() else {
        return;
    };
    let own_plane = obj
        .get("p")
        .and_then(|v| v.as_f64().filter(|n| n.is_finite()).map(|n| n.trunc() as i32))
        .filter(|&p| p != -32767);
    let eff_plane = own_plane.or(inherited_plane);
    if let Some(p) = eff_plane {
        if hints.used.len() < 256 {
            hints.used.insert(p);
        }
        let icon = obj.get("i").and_then(Value::as_str).unwrap_or("");
        let blend = obj.get("b").and_then(Value::as_f64).map(|n| n as i32);
        if blend == Some(2) && hints.additive.len() < 64 {
            hints.additive.insert(p);
        }
        if is_lighting_overlay_icon(icon)
            || (p > 0 && blend == Some(2) && is_aux_lighting_icon(icon))
        {
            if hints.lighting.len() < 32 {
                hints.lighting.insert(p);
            }
        } else if is_overlay_lighting_icon(icon) {
            if hints.overlay_lighting.len() < 32 {
                hints.overlay_lighting.insert(p);
            }
        } else if p <= -40 && hints.masks.len() < 32 {
            hints.masks.insert(p);
        }
    }
    for key in ["o", "u"] {
        if let Some(arr) = obj.get(key).and_then(Value::as_array) {
            for child in arr {
                scan_app_planes(child, hints, eff_plane, depth + 1);
            }
        }
    }
}

fn scan_atom_row_planes(row: &Value, hints: &mut PlaneHints) {
    let loc_plane = row
        .get(11)
        .and_then(|v| v.as_f64().filter(|n| n.is_finite()).map(|n| n.trunc() as i32))
        .filter(|&p| p != -32767);
    if let Some(app) = row.get(5) {
        scan_app_planes(app, hints, loc_plane, 0);
    }
}

fn synthesize_replay_plane_masters(atoms: &[Value], known: &PlaneHints) -> Vec<Value> {
    let mut hints = known.clone();
    for row in atoms {
        scan_atom_row_planes(row, &mut hints);
    }
    let lighting_snapshot: Vec<i32> = hints.lighting.iter().copied().collect();
    for lp in lighting_snapshot {
        let candidate = lp.saturating_add(1);
        if !hints.lighting.contains(&candidate)
            && hints.additive.contains(&candidate)
            && hints.overlay_lighting.len() < 32
        {
            hints.overlay_lighting.insert(candidate);
        }
    }
    hints.overlay_lighting.retain(|p| !hints.lighting.contains(p));
    hints
        .masks
        .retain(|p| !hints.lighting.contains(p) && !hints.overlay_lighting.contains(p));

    let mut occupied = hints.used.clone();
    occupied.extend(hints.lighting.iter().copied());
    occupied.extend(hints.overlay_lighting.iter().copied());
    occupied.extend(hints.masks.iter().copied());

    let mut paired: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
    let mut unpaired_overlays: Vec<i32> = Vec::new();
    if !hints.lighting.is_empty() {
        for &op in &hints.overlay_lighting {
            let prev = op.saturating_sub(1);
            let target_lp = if hints.lighting.contains(&prev) {
                prev
            } else if let Some(&lp) = hints.lighting.range(..op).next_back() {
                lp
            } else {
                *hints.lighting.iter().next().unwrap()
            };
            paired.entry(target_lp).or_default().push(op);
        }
    } else {
        unpaired_overlays.extend(hints.overlay_lighting.iter().copied());
    }

    let mut screen = Vec::new();
    let mut light_seq = 0u64;
    let mut olight_seq = 0u64;
    let mut plate_seq = 0u64;
    let mut relay_seq = 0u64;
    let mut mask_seq = 0u64;

    for &lp in &hints.lighting {
        if let Some(ops) = paired.get(&lp) {
            let max_plane = ops.iter().copied().fold(lp, i32::max);
            let mut plate_plane = max_plane.saturating_add(1);
            while occupied.contains(&plate_plane) {
                plate_plane = plate_plane.saturating_add(1);
            }
            occupied.insert(plate_plane);

            let light_rt = format!("*replay_light_{lp}");
            light_seq += 1;
            screen.push(json!([
                REPLAY_LIGHT_MASTER_ID_BASE + light_seq,
                "CENTER,CENTER",
                "replay_lighting_master",
                {"p": lp, "f": PLANE_MASTER_FLAG, "m": 0, "l": 0, "rt": light_rt}
            ]));

            let mut olight_rts = Vec::with_capacity(ops.len());
            for &op in ops {
                let olight_rt = format!("*replay_olight_{op}");
                olight_seq += 1;
                screen.push(json!([
                    REPLAY_OLIGHT_MASTER_ID_BASE + olight_seq,
                    "CENTER,CENTER",
                    "replay_olight_master",
                    {"p": op, "f": PLANE_MASTER_FLAG, "m": 0, "l": 0, "rt": olight_rt}
                ]));
                olight_rts.push(olight_rt);
            }

            plate_seq += 1;
            screen.push(json!([
                REPLAY_PLATE_MASTER_ID_BASE + plate_seq,
                "CENTER,CENTER",
                "replay_lighting_plate",
                {"p": plate_plane, "f": PLANE_MASTER_FLAG, "b": BLEND_MULTIPLY, "m": 0, "l": 0}
            ]));

            relay_seq += 1;
            screen.push(json!([
                REPLAY_RELAY_ID_BASE + relay_seq,
                "1,1",
                "replay_light_relay",
                {"p": plate_plane, "rs": light_rt, "b": BLEND_DEFAULT, "l": 1, "m": 0}
            ]));

            for (idx, olight_rt) in olight_rts.into_iter().enumerate() {
                relay_seq += 1;
                screen.push(json!([
                    REPLAY_RELAY_ID_BASE + relay_seq,
                    "1,1",
                    "replay_olight_relay",
                    {"p": plate_plane, "rs": olight_rt, "b": BLEND_ADD, "l": 2 + idx as i32, "m": 0}
                ]));
            }
        } else {
            light_seq += 1;
            screen.push(json!([
                REPLAY_LIGHT_MASTER_ID_BASE + light_seq,
                "CENTER,CENTER",
                "replay_lighting_master",
                {"p": lp, "f": PLANE_MASTER_FLAG, "b": BLEND_MULTIPLY, "m": 0, "l": 0}
            ]));
        }
    }

    for op in unpaired_overlays {
        olight_seq += 1;
        screen.push(json!([
            REPLAY_OLIGHT_MASTER_ID_BASE + olight_seq,
            "CENTER,CENTER",
            "replay_hidden_olight_master",
            {"p": op, "f": PLANE_MASTER_FLAG, "m": 0, "l": 0, "rt": format!("*replay_hidden_olight_{op}")}
        ]));
    }

    for &plane in &hints.masks {
        mask_seq += 1;
        screen.push(json!([
            REPLAY_MASK_MASTER_ID_BASE + mask_seq,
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
    plane_hints: PlaneHints,
    pov: Option<DecodedView>,
    statpanels: Option<(Option<String>, Vec<StatPanel>)>,
    wt: f64,
}
impl World {
    fn seed_base(&mut self, bases: Vec<((i32, i32, i32), Vec<Value>)>) {
        for (key, rows) in bases {
            if rows.is_empty() {
                self.chunks.remove(&key);
            } else {
                if self.screen_masters.is_empty() {
                    for row in &rows {
                        scan_atom_row_planes(row, &mut self.plane_hints);
                    }
                }
                self.chunks.insert(key, rows);
            }
        }
    }
    fn apply_chunk(&mut self, c: &Value) -> Result<()> {
        let key = (coord(&c["z"])?, coord(&c["cx"])?, coord(&c["cy"])?);
        if c.get("rows").is_some() {
            let rows: Vec<_> = items(&c["rows"]).cloned().collect();
            if rows.is_empty() {
                self.chunks.remove(&key);
            } else {
                if self.screen_masters.is_empty() {
                    for row in &rows {
                        scan_atom_row_planes(row, &mut self.plane_hints);
                    }
                }
                self.chunks.insert(key, rows);
            }
            return Ok(());
        }
        let has_put = c.get("put").and_then(Value::as_array).is_some_and(|a| !a.is_empty());
        let has_del = c.get("del").and_then(Value::as_array).is_some_and(|a| !a.is_empty());
        if !has_put && !has_del {
            return Ok(());
        }
        let mut by_id: BTreeMap<u64, Value> = BTreeMap::new();
        let mut unkeyed: Vec<Value> = Vec::new();
        if let Some(existing) = self.chunks.remove(&key) {
            for row in existing {
                if let Some(id) = row.get(0).and_then(Value::as_u64) {
                    by_id.insert(id, row);
                } else {
                    unkeyed.push(row);
                }
            }
        }
        if let Some(del_arr) = c.get("del").and_then(Value::as_array) {
            for id in del_arr.iter().filter_map(Value::as_u64) {
                by_id.remove(&id);
            }
        }
        for row in items(&c["put"]) {
            if self.screen_masters.is_empty() {
                scan_atom_row_planes(row, &mut self.plane_hints);
            }
            if let Some(id) = row.get(0).and_then(Value::as_u64) {
                by_id.insert(id, row.clone());
            } else {
                unkeyed.push(row.clone());
            }
        }
        let mut merged: Vec<Value> = by_id.into_values().collect();
        merged.extend(unkeyed);
        if merged.is_empty() {
            self.chunks.remove(&key);
        } else {
            self.chunks.insert(key, merged);
        }
        Ok(())
    }
}
pub struct Player {
    pub archive: Archive,
    pub tick: u32,
    pub playing: bool,
    pub speed: f64,
    pub camera: [i32; 3],
    pub follow: Option<u64>,
    world: World,
    chat: VecDeque<Value>,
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
            chat: VecDeque::new(),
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
    pub fn tick_rate(&self) -> f64 {
        if self.archive.flags & POV_SINGLE_VIEW != 0 {
            self.archive.header.record_hz
        } else {
            (10. / self.archive.header.tick_lag).min(1000.)
        }
    }
    pub fn status(&self) -> Value {
        let mut mob_entries: Vec<&Value> = self.world.mobs.iter().collect();
        mob_entries.sort_by_key(|m| {
            let is_player = m.get("player").and_then(Value::as_bool) == Some(true)
                || m.get("key")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty());
            !is_player
        });
        let mobs: Vec<Value> = mob_entries
            .into_iter()
            .take(1024)
            .map(|m| {
                let mut obj = json!({
                    "id": m["id"],
                    "name": m["name"],
                    "x": m["x"],
                    "y": m["y"],
                    "z": m["z"],
                });
                if let Some(k) = m
                    .get("key")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    obj["key"] = json!(k);
                }
                if let Some(p) = m.get("player").and_then(Value::as_bool) {
                    obj["player"] = json!(p);
                }
                if let Some(a) = m
                    .get("area")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    obj["area"] = json!(a);
                }
                obj
            })
            .collect();
        json!({
            "playing": self.playing,
            "tick": self.tick,
            "speed": self.speed,
            "first": self.archive.index.segments[0].start_tick,
            "last": self.last(),
            "camera": self.camera,
            "x": self.camera[0],
            "y": self.camera[1],
            "z": self.camera[2],
            "max_x": self.archive.header.max_x,
            "max_y": self.archive.header.max_y,
            "max_z": self.archive.header.max_z,
            "follow": self.follow,
            "pov": self.archive.flags & POV_SINGLE_VIEW != 0,
            "rate": self.tick_rate(),
            "round_id": self.archive.header.round_id,
            "export_formats": super::export::detect_available_formats(),
            "mobs": mobs,
            "chat": self.chat.iter().cloned().collect::<Vec<_>>(),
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
                .map(|m| {
                    let mut obj = json!({
                        "tick": m["tick"],
                        "kind": m["kind"],
                        "label": m["label"],
                    });
                    if let Some(x) = m.get("x").and_then(Value::as_i64) {
                        obj["x"] = json!(x);
                    }
                    if let Some(y) = m.get("y").and_then(Value::as_i64) {
                        obj["y"] = json!(y);
                    }
                    if let Some(z) = m.get("z").and_then(Value::as_i64) {
                        obj["z"] = json!(z);
                    }
                    if let Some(mid) = m.get("mob_id").and_then(Value::as_u64) {
                        obj["mob_id"] = json!(mid);
                    }
                    obj
                })
                .collect(),
        )
    }
    fn apply(
        &mut self,
        tick: u32,
        t: &Value,
        events: &mut Vec<SessionEvent>,
        emit: bool,
    ) -> Result<()> {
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
                w.apply_chunk(c)?;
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
        for msg in items(&t["chat"]) {
            if let Some(text) = msg
                .as_str()
                .or_else(|| msg["text"].as_str())
                .or_else(|| msg["html"].as_str())
            {
                if !super::recorder::is_raw_tgui_ipc_payload(text) {
                    let mut entry = json!({
                        "tick": tick,
                        "text": text,
                    });
                    if let Some(x) = msg.get("x").and_then(Value::as_i64) {
                        entry["x"] = json!(x);
                    }
                    if let Some(y) = msg.get("y").and_then(Value::as_i64) {
                        entry["y"] = json!(y);
                    }
                    if let Some(z) = msg.get("z").and_then(Value::as_i64) {
                        entry["z"] = json!(z);
                    }
                    if self.chat.len() >= MAX_REPLAY_CHAT {
                        self.chat.pop_front();
                    }
                    self.chat.push_back(entry);
                    if emit {
                        events.push(SessionEvent::ChatOutput {
                            control: None,
                            text: text.into(),
                        });
                    }
                }
            }
        }
        if emit {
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
            synthesize_replay_plane_masters(&atoms, &self.world.plane_hints)
        };
        let v = json!({"t":"view","cx":x,"cy":y,"cz":z,"rx":7,"ry":7,"wt":self.world.wt,"tl":self.archive.header.tick_lag,"eyeId":self.follow,"atoms":atoms,"screen":screen,"pipeline":true});
        Ok(self.apps.decode_view_json(&v)?)
    }
    fn advance_to(&mut self, target: u32, seek: bool) -> Result<Vec<SessionEvent>> {
        let target = target.clamp(self.archive.index.segments[0].start_tick, self.last());
        if seek || self.rows.is_empty() {
            self.world = World::default();
            self.chat.clear();
            self.apps = ViewAppearances::new();
            self.segment = self.archive.keyframe(target);
            let seg = self.archive.segment(self.segment)?;
            if seg.from_base {
                let bases = self.archive.base_chunks(self.segment)?;
                self.world.seed_base(bases);
            }
            self.rows = seg.ticks;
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
                let seg = self.archive.segment(self.segment)?;
                self.rows = seg.ticks;
                self.cursor = 0;
                if self.archive.index.segments[self.segment].keyframe {
                    self.world = World::default();
                    self.apps = ViewAppearances::new();
                    if seg.from_base {
                        let bases = self.archive.base_chunks(self.segment)?;
                        self.world.seed_base(bases);
                    }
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
            self.apply(n, &t, &mut out, !seek || n == target)?;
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
    pub fn seek_forward(&mut self, t: u32) -> Result<Vec<SessionEvent>> {
        self.advance_to(t, false)
    }
    pub fn advance(&mut self, secs: f64) -> Result<Vec<SessionEvent>> {
        if self.rows.is_empty() {
            return self.seek(self.tick);
        }
        // Full-world segment ticks are simulation tick_count, often sparse
        // when record_hz < world.fps. POV ticks use the recorder clock.
        let rate = self.tick_rate();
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
    fn apply_camera_coords(&mut self, c: &Value) -> bool {
        if self.archive.flags & POV_SINGLE_VIEW != 0 {
            return false;
        }
        let h = &self.archive.header;
        let mut changed = false;
        for (i, (key, max)) in [("x", h.max_x), ("y", h.max_y), ("z", h.max_z)]
            .into_iter()
            .enumerate()
        {
            if let Ok(n) = coord(&c[key]) {
                self.camera[i] = n.clamp(1, max.clamp(1, 10_000_000) as i32);
                changed = true;
            }
        }
        if changed {
            self.follow = None;
            self.dirty = true;
        }
        changed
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
            "seek" => {
                self.apply_camera_coords(c);
                return self.seek(c["tick"].as_u64().ok_or("Missing tick")?.try_into()?);
            }
            "jump" => {
                self.apply_camera_coords(c);
                if let Some(tick) = c["tick"].as_u64() {
                    return self.seek(tick.try_into()?);
                }
            }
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
