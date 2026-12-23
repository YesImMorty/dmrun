//! DMRREC1 range reader and playback. Hosts fetch byte ranges, check the
//! archive digest and inflate raw DEFLATE. Decoded bodies can be cached or
//! discarded independently of the clock. No filesystem or host clock required.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};

pub const FLAG_FULL_WORLD: u32 = 1;
pub const FLAG_POV_SINGLE_VIEW: u32 = 2;
pub const FLAG_HAS_ADMIN_TRACK: u32 = 4;
pub const SEGMENT_DEFLATE: u32 = 1;
pub const FOOTER_LEN: usize = 52;
pub const SEGMENT_HEADER_LEN: usize = 24;
const MAX_META: usize = 16 << 20;
pub const MAX_SEGMENT: usize = 64 << 20;
pub type ReplayResult<T> = Result<T, &'static str>;

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ReplayAreaMeta {
    pub name: String,
    pub min_x: i32,
    pub min_y: i32,
    pub max_x: i32,
    pub max_y: i32,
    pub cx: i32,
    pub cy: i32,
    pub tiles: u32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_ruin: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ReplayZLevelMeta {
    pub z: i32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub traits: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_station: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorded: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub areas: Vec<ReplayAreaMeta>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplayArchiveHeader {
    pub round_id: Value,
    pub world_name: String,
    pub map_name: String,
    pub max_x: u32,
    pub max_y: u32,
    pub max_z: u32,
    pub icon_size: u32,
    pub tick_lag: f64,
    pub record_hz: f64,
    pub started_unix_ms: u64,
    pub ended_unix_ms: Option<u64>,
    pub asset_base_url: Option<String>,
    pub asset_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub z_levels: Vec<ReplayZLevelMeta>,
}

fn word(bytes: &[u8], offset: usize) -> ReplayResult<u32> {
    let raw = bytes.get(offset..offset + 4).ok_or("truncated word")?;
    Ok(u32::from_le_bytes(raw.try_into().unwrap()))
}

pub fn parse_header(bytes: &[u8]) -> ReplayResult<(ReplayArchiveHeader, u32, usize)> {
    if !bytes.starts_with(b"DMRREC1\0") || word(bytes, 8)? != 1 {
        return Err("bad replay magic or version");
    }
    let flags = word(bytes, 12)?;
    if !matches!(
        flags & (FLAG_FULL_WORLD | FLAG_POV_SINGLE_VIEW),
        FLAG_FULL_WORLD | FLAG_POV_SINGLE_VIEW
    ) {
        return Err("expected exactly one replay mode");
    }
    let end = 20usize
        .checked_add(word(bytes, 16)? as usize)
        .ok_or("header overflow")?;
    if end > MAX_META + 20 {
        return Err("header too large");
    }
    let header: ReplayArchiveHeader =
        serde_json::from_slice(bytes.get(20..end).ok_or("short header")?)
            .map_err(|_| "invalid header JSON")?;
    if header.record_hz > 1000.
        || header.record_hz <= 0.
        || header.tick_lag <= 0.
        || header.icon_size == 0
    {
        return Err("invalid timing or icon size");
    }
    Ok((header, flags, end))
}

pub fn parse_footer_locator(tail: &[u8]) -> ReplayResult<(u64, u32, [u8; 32])> {
    if tail.len() != FOOTER_LEN || &tail[12..20] != b"DMRIDX1\0" {
        return Err("bad replay footer");
    }
    let offset = u64::from_le_bytes(tail[..8].try_into().unwrap());
    let len = word(tail, 8)?;
    if len as usize > MAX_META {
        return Err("index too large");
    }
    offset.checked_add(u64::from(len)).ok_or("index overflow")?;
    Ok((offset, len, tail[20..].try_into().unwrap()))
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReplaySegmentIndex {
    #[serde(alias = "segment_id")]
    pub id: u32,
    pub start_tick: u32,
    pub end_tick: u32,
    pub start_wt: f64,
    pub end_wt: f64,
    pub offset: u64,
    pub byte_len: u64,
    pub keyframe: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_base: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(try_from = "WireIndex")]
pub struct ReplaySeekIndex {
    pub segments: Vec<ReplaySegmentIndex>,
    pub markers: Vec<Value>,
    pub mobs: Vec<Value>,
    pub total_ticks: u32,
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub z_levels: Vec<ReplayZLevelMeta>,
    #[serde(skip)]
    keyframes: Vec<usize>,
}

#[derive(Deserialize)]
struct WireIndex {
    segments: Vec<ReplaySegmentIndex>,
    #[serde(default)]
    markers: Vec<Value>,
    #[serde(default)]
    mobs: Vec<Value>,
    total_ticks: u32,
    duration_ms: u64,
    #[serde(default)]
    z_levels: Vec<ReplayZLevelMeta>,
}

impl TryFrom<WireIndex> for ReplaySeekIndex {
    type Error = &'static str;
    fn try_from(wire: WireIndex) -> ReplayResult<Self> {
        let mut keyframes = Vec::new();
        for (i, s) in wire.segments.iter().enumerate() {
            if s.end_tick < s.start_tick
                || s.offset.checked_add(s.byte_len).is_none()
                || (i > 0 && wire.segments[i - 1].end_tick >= s.start_tick)
            {
                return Err("invalid or overlapping replay segments");
            }
            if s.keyframe {
                keyframes.push(i);
            }
        }
        Ok(Self {
            segments: wire.segments,
            markers: wire.markers,
            mobs: wire.mobs,
            total_ticks: wire.total_ticks,
            duration_ms: wire.duration_ms,
            z_levels: wire.z_levels,
            keyframes,
        })
    }
}

pub fn parse_seek_index(bytes: &[u8]) -> ReplayResult<ReplaySeekIndex> {
    if bytes.len() > MAX_META {
        return Err("index too large");
    }
    serde_json::from_slice(bytes).map_err(|_| "invalid replay seek index")
}

impl ReplaySeekIndex {
    pub fn visible_markers(&self, include_admin: bool) -> impl Iterator<Item = &Value> {
        self.markers
            .iter()
            .filter(move |v| visible(v, include_admin))
    }
}

/// One binary search over keyframes, including runs of arbitrarily many deltas.
pub fn segment_for_tick(index: &ReplaySeekIndex, tick: u32) -> Option<usize> {
    let n = index
        .keyframes
        .partition_point(|&i| index.segments[i].start_tick <= tick);
    Some(index.keyframes[n.checked_sub(1)?])
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ReplaySegmentHeader {
    pub segment_id: u32,
    pub flags: u32,
    pub start_tick: u32,
    pub end_tick: u32,
    pub uncompressed_len: u32,
    pub payload_len: u32,
}

/// Read one 24-byte prefix and return exactly the advertised payload.
pub fn parse_segment(bytes: &[u8]) -> ReplayResult<(ReplaySegmentHeader, &[u8])> {
    let h = ReplaySegmentHeader {
        segment_id: word(bytes, 0)?,
        flags: word(bytes, 4)?,
        start_tick: word(bytes, 8)?,
        end_tick: word(bytes, 12)?,
        uncompressed_len: word(bytes, 16)?,
        payload_len: word(bytes, 20)?,
    };
    if h.uncompressed_len as usize > MAX_SEGMENT
        || h.flags & !SEGMENT_DEFLATE != 0
        || h.end_tick < h.start_tick
        || (h.flags == 0 && h.uncompressed_len != h.payload_len)
    {
        return Err("invalid segment header");
    }
    let payload = bytes[SEGMENT_HEADER_LEN..]
        .get(..h.payload_len as usize)
        .ok_or("short payload")?;
    Ok((h, payload))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplaySegmentBody {
    pub keyframe: bool,
    #[serde(default)]
    pub from_base: bool,
    pub world_time_start: f64,
    pub ticks: Vec<ReplayTick>,
}

impl ReplaySegmentBody {
    /// Use the host's existing stateful DMRB decoder for binary-only POV frames.
    /// Supply full resolved views, including for deltas, in recording order.
    pub fn decode_pov<E>(
        &mut self,
        mut decode: impl FnMut(&str) -> Result<Value, E>,
    ) -> Result<(), E> {
        for tick in &mut self.ticks {
            if let Some(packet) = &tick.pov_dmrb_b64 {
                tick.pov_view = Some(decode(packet)?);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayChunk {
    pub z: i32,
    pub cx: i32,
    pub cy: i32,
    #[serde(default)]
    pub rows: Option<Vec<Value>>,
    #[serde(default)]
    pub put: Vec<Value>,
    #[serde(default)]
    pub del: Vec<u64>,
    #[serde(default)]
    pub base: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayHeldItem {
    pub id: u64,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplayMobState {
    pub mob_id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stat: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combat_mode: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_hand: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held_items: Vec<ReplayHeldItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pulling: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buckled: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayHudItem {
    pub id: u64,
    pub name: String,
    pub screen_loc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayPlayerHud {
    pub mob_id: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ReplayHudItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayMob {
    pub id: u64,
    pub name: String,
    pub key: Option<String>,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReplayTick {
    pub tick: u32,
    pub wt: f64,
    #[serde(default)]
    pub chunks: Vec<ReplayChunk>,
    pub pov_dmrb_b64: Option<String>,
    pub pov_view: Option<Value>,
    /// An omitted roster preserves the previous one. An empty roster clears it.
    pub mobs: Option<Vec<ReplayMob>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mob_states: Vec<ReplayMobState>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub player_hud: Vec<ReplayPlayerHud>,
    #[serde(default)]
    pub chat: Vec<Value>,
    #[serde(default)]
    pub sounds: Vec<Value>,
    #[serde(default)]
    pub flicks: Vec<Value>,
    #[serde(default)]
    pub markers: Vec<Value>,
}

/// Zero-based standalone clock. Archive playback uses the inclusive first
/// and last ticks in the index, so one-based recordings also work.
#[derive(Debug, Clone, Serialize)]
pub struct ReplayTimeline {
    pub playing: bool,
    pub speed: f64,
    pub current_tick: u32,
    first: u32,
    last: u32,
    record_hz: f64,
    #[serde(skip)]
    fraction: f64,
}

impl ReplayTimeline {
    pub fn new(total_ticks: u32, record_hz: f64) -> Self {
        Self {
            playing: false,
            speed: 1.,
            current_tick: 0,
            first: 0,
            last: total_ticks.saturating_sub(1),
            record_hz: if record_hz.is_finite() && record_hz > 0. {
                record_hz
            } else {
                1.
            },
            fraction: 0.,
        }
    }

    pub fn play(&mut self) {
        self.playing = self.current_tick < self.last;
    }
    pub fn pause(&mut self) {
        self.playing = false;
    }
    pub fn set_speed(&mut self, speed: f64) {
        self.speed = if speed.is_nan() {
            1.
        } else {
            speed.clamp(0.25, 8.)
        };
    }
    pub fn seek_tick(&mut self, tick: u32) {
        self.current_tick = tick.clamp(self.first, self.last);
        self.fraction = 0.;
        if self.current_tick == self.last {
            self.pause();
        }
    }
    pub fn step_delta(&mut self, delta: i32) {
        self.pause();
        self.seek_tick(self.current_tick.saturating_add_signed(delta));
    }
    pub fn advance_ms(&mut self, dt_ms: f64) -> Vec<u32> {
        if !self.playing || !dt_ms.is_finite() || dt_ms < 0. {
            return Vec::new();
        }
        self.set_speed(self.speed);
        self.fraction += dt_ms * self.speed * self.record_hz / 1000.;
        // Return huge catch-ups in bounded batches. advance_ms(0) drains debt.
        let count = (self.fraction as u32)
            .min(1 << 20)
            .min(self.last.saturating_sub(self.current_tick));
        let start = self.current_tick;
        self.current_tick += count;
        self.fraction -= f64::from(count);
        if self.current_tick == self.last {
            self.pause();
            self.fraction = 0.;
        }
        (1..=count).map(|n| start + n).collect()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ReplayViewport {
    pub t: &'static str,
    #[serde(rename = "eyeId", skip_serializing_if = "Option::is_none")]
    pub eye_id: Option<u64>,
    pub tick: u32,
    pub wt: f64,
    pub cx: i32,
    pub cy: i32,
    pub cz: i32,
    pub rx: i32,
    pub ry: i32,
    pub atoms: Vec<Value>,
    pub screen: Vec<Value>,
    pub chat: Vec<Value>,
    pub sounds: Vec<Value>,
    pub flicks: Vec<Value>,
    pub markers: Vec<Value>,
    pub pov_dmrb_b64: Option<String>,
}

fn visible(v: &Value, admin: bool) -> bool {
    admin
        || (v.get("admin") != Some(&Value::Bool(true))
            && match v.get("vis") {
                None | Some(Value::Null) => true,
                Some(Value::String(s)) => s.eq_ignore_ascii_case("public"),
                Some(n) => n.as_u64() == Some(0),
            })
}

// Resolve sparse JSON views against the previous frame only. Move each
// old row at most once, so hostile order runs cannot amplify a large row.
fn merge_pov(mut old: Value, delta: &Value) -> Option<Value> {
    use crate::{apply_pose_delta, resolve_order, OrderRun, Pose, PoseDelta};
    old.as_object()?;
    for (field, runs, order) in [
        ("atoms", "atom_runs", "atom_order"),
        ("screen", "screen_runs", "screen_order"),
    ] {
        let before = old.get_mut(field).map(Value::take).unwrap_or_default();
        let mut ids = Vec::new();
        let mut rows = HashMap::new();
        if let Value::Array(previous) = before {
            for row in previous {
                let id = row.get(0)?.as_u64()?;
                ids.push(id);
                rows.insert(id, row);
            }
        }
        let old_len = ids.len();
        if let Some(changes) = delta.get(field) {
            for row in changes.as_array()? {
                let id = row.get(0)?.as_u64()?;
                if !rows.contains_key(&id) {
                    ids.push(id);
                }
                rows.insert(id, row.clone());
            }
        }
        let next = match delta.get(runs) {
            Some(Value::Null) => {
                ids.truncate(old_len);
                ids
            }
            Some(list) => {
                let runs: Vec<OrderRun> = serde_json::from_value(list.clone()).ok()?;
                resolve_order(&ids[..old_len], Some(Some(&runs)), &[]).ok()?
            }
            None => match delta.get(order) {
                Some(list) => serde_json::from_value(list.clone()).ok()?,
                None => ids,
            },
        };
        if field == "atoms" {
            if let Some(poses) = delta.get("poses") {
                for p in poses.as_array()? {
                    let d: PoseDelta = serde_json::from_value(p.clone()).ok()?;
                    let row = rows.get_mut(&d.id)?.as_array_mut()?;
                    let app = row.get_mut(5)?.as_object_mut()?;
                    let pose = apply_pose_delta(
                        Pose {
                            pixel_x: app.get("x").and_then(Value::as_f64).map(|v| v as f32),
                            pixel_y: app.get("y").and_then(Value::as_f64).map(|v| v as f32),
                            step: app
                                .get("step")
                                .and_then(|v| serde_json::from_value(v.clone()).ok()),
                            ..Pose::default()
                        },
                        d,
                    );
                    app.insert("d".into(), pose.dir.into());
                    for (k, v) in [
                        ("step", serde_json::json!(pose.step)),
                        ("x", serde_json::json!(pose.pixel_x)),
                        ("y", serde_json::json!(pose.pixel_y)),
                    ] {
                        if v.is_null() {
                            app.remove(k);
                        } else {
                            app.insert(k.into(), v);
                        }
                    }
                    row[1] = pose.x.into();
                    row[2] = pose.y.into();
                    if row.len() > 7 {
                        row[6] = d.glide.into();
                    } else {
                        row.truncate(6);
                        if let Some(g) = pose.glide {
                            row.push(g.into());
                        }
                    }
                }
            }
        }
        old[field] = Value::Array(
            next.into_iter()
                .map(|id| rows.remove(&id))
                .collect::<Option<_>>()?,
        );
    }
    for key in ["cx", "cy", "cz", "rx", "ry", "eyeId"] {
        if let Some(v) = delta.get(key) {
            old[key] = v.clone();
        }
    }
    Some(old)
}

fn coord(v: Option<&Value>) -> Option<i32> {
    i32::try_from(v?.as_i64()?).ok()
}

#[derive(Debug, Clone)]
pub struct ReplayWorldState {
    pub chunks: HashMap<(i32, i32, i32), Vec<Value>>,
    pub mobs: HashMap<u64, ReplayMob>,
    pub current_tick: Option<u32>,
    pub wt: f64,
    pub flags: u32,
    pub chat_log: VecDeque<Value>,
    pub markers: Vec<Value>,
    chat_limit: Option<usize>,
    chat: Vec<Value>,
    sounds: Vec<Value>,
    flicks: Vec<Value>,
    tick_markers: Vec<Value>,
    pov_view: Option<Value>,
    pov_dmrb_b64: Option<String>,
}

impl Default for ReplayWorldState {
    fn default() -> Self {
        Self::new(FLAG_FULL_WORLD)
    }
}

impl ReplayWorldState {
    pub fn new(flags: u32) -> Self {
        Self {
            chunks: HashMap::new(),
            mobs: HashMap::new(),
            current_tick: None,
            wt: 0.,
            flags,
            chat_log: VecDeque::new(),
            markers: Vec::new(),
            chat_limit: None,
            chat: Vec::new(),
            sounds: Vec::new(),
            flicks: Vec::new(),
            tick_markers: Vec::new(),
            pov_view: None,
            pov_dmrb_b64: None,
        }
    }

    /// None retains all chat since the last seek. The limit counts messages.
    pub fn set_chat_limit(&mut self, limit: Option<usize>) {
        self.chat_limit = limit;
        if let Some(n) = limit {
            self.chat_log.drain(..self.chat_log.len().saturating_sub(n));
        }
    }

    pub fn visible_chat(&self, include_admin: bool) -> impl Iterator<Item = &Value> {
        self.chat_log
            .iter()
            .filter(move |v| visible(v, include_admin))
    }

    pub fn visible_markers(&self, include_admin: bool) -> impl Iterator<Item = &Value> {
        self.markers
            .iter()
            .filter(move |v| visible(v, include_admin))
    }

    fn clear_scene(&mut self) {
        self.chunks.clear();
        self.mobs.clear();
        self.pov_view = None;
        self.pov_dmrb_b64 = None;
    }

    fn apply_chunk(&mut self, chunk: &ReplayChunk) {
        let key = (chunk.z, chunk.cx, chunk.cy);
        if let Some(rows) = &chunk.rows {
            if rows.is_empty() {
                self.chunks.remove(&key);
            } else {
                self.chunks.insert(key, rows.clone());
            }
            return;
        }
        if chunk.put.is_empty() && chunk.del.is_empty() {
            return;
        }
        let mut by_id: HashMap<u64, Value> = HashMap::new();
        let mut order: Vec<u64> = Vec::new();
        if let Some(existing) = self.chunks.get(&key) {
            for row in existing {
                if let Some(id) = row.get(0).and_then(Value::as_u64) {
                    if !by_id.contains_key(&id) {
                        order.push(id);
                    }
                    by_id.insert(id, row.clone());
                }
            }
        }
        for id in &chunk.del {
            by_id.remove(id);
        }
        for row in &chunk.put {
            if let Some(id) = row.get(0).and_then(Value::as_u64) {
                if !by_id.contains_key(&id) {
                    order.push(id);
                }
                by_id.insert(id, row.clone());
            }
        }
        let mut merged = Vec::with_capacity(by_id.len());
        for id in order {
            if let Some(row) = by_id.remove(&id) {
                merged.push(row);
            }
        }
        if merged.is_empty() {
            self.chunks.remove(&key);
        } else {
            self.chunks.insert(key, merged);
        }
    }

    /// Each dirty chunk replaces all its rows or applies per-atom `put`/`del` patches.
    pub fn apply_tick(&mut self, tick: &ReplayTick) {
        self.current_tick = Some(tick.tick);
        self.wt = tick.wt;
        if self.flags & FLAG_POV_SINGLE_VIEW != 0 {
            if tick.pov_view.is_some() || tick.pov_dmrb_b64.is_some() {
                self.pov_view = match &tick.pov_view {
                    Some(view) if view.get("t").and_then(Value::as_str) == Some("view_delta") => {
                        self.pov_view.take().and_then(|old| merge_pov(old, view))
                    }
                    view => view.clone(),
                };
            }
            self.pov_dmrb_b64.clone_from(&tick.pov_dmrb_b64);
        } else {
            for chunk in &tick.chunks {
                self.apply_chunk(chunk);
            }
        }
        if let Some(mobs) = &tick.mobs {
            self.mobs.clear();
            self.mobs.extend(mobs.iter().map(|m| (m.id, m.clone())));
        }
        self.chat.clone_from(&tick.chat);
        self.sounds.clone_from(&tick.sounds);
        self.flicks.clone_from(&tick.flicks);
        self.tick_markers.clone_from(&tick.markers);
        self.chat_log.extend(tick.chat.iter().cloned());
        self.set_chat_limit(self.chat_limit);
        self.markers.extend(tick.markers.iter().cloned());
    }

    /// POV is locked to the recorded camera. World chunks use one-based
    /// tiles (chunk 0 covers 1..=16) and standard [id,x,y,rank,name,app,...] rows.
    #[allow(clippy::too_many_arguments)]
    pub fn slice_viewport(
        &self,
        cam_x: i32,
        cam_y: i32,
        cam_z: i32,
        rx: i32,
        ry: i32,
        follow_mob_id: Option<u64>,
        include_admin: bool,
    ) -> ReplayViewport {
        let mut eye_id = None;
        let mut cx = cam_x;
        let mut cy = cam_y;
        let mut cz = cam_z;
        let mut rx = rx.max(0);
        let mut ry = ry.max(0);
        let mut atoms = Vec::new();
        let mut screen = Vec::new();
        if self.flags & FLAG_POV_SINGLE_VIEW != 0 {
            if let Some(view) = &self.pov_view {
                eye_id = view.get("eyeId").and_then(Value::as_u64);
                cx = coord(view.get("cx")).unwrap_or(cx);
                cy = coord(view.get("cy")).unwrap_or(cy);
                cz = coord(view.get("cz")).unwrap_or(cz);
                rx = coord(view.get("rx")).unwrap_or(rx).max(0);
                ry = coord(view.get("ry")).unwrap_or(ry).max(0);
                for (name, out) in [("atoms", &mut atoms), ("screen", &mut screen)] {
                    if let Some(rows) = view.get(name).and_then(Value::as_array) {
                        out.extend(rows.iter().filter(|v| visible(v, include_admin)).cloned());
                    }
                }
            }
        } else {
            if let Some(mob) = follow_mob_id.and_then(|id| self.mobs.get(&id)) {
                eye_id = Some(mob.id);
                (cx, cy, cz) = (mob.x, mob.y, mob.z);
            }
            let chunk = |x: i32| (i64::from(x) - 1).div_euclid(16) as i32;
            let xs = chunk(cx.saturating_sub(rx))..=chunk(cx.saturating_add(rx));
            let ys = chunk(cy.saturating_sub(ry))..=chunk(cy.saturating_add(ry));
            let mut append = |rows: &Vec<Value>| {
                for row in rows {
                    let x = coord(row.get(1).or_else(|| row.get("x")));
                    let y = coord(row.get(2).or_else(|| row.get("y")));
                    if x.is_some_and(|x| x.abs_diff(cx) <= rx as u32)
                        && y.is_some_and(|y| y.abs_diff(cy) <= ry as u32)
                        && visible(row, include_admin)
                    {
                        atoms.push(row.clone());
                    }
                }
            };
            // Normal cameras do a handful of hash lookups. For a giant or
            // untrusted viewport bound the work by the actual sparse world.
            let area = (i64::from(*xs.end()) - i64::from(*xs.start()) + 1)
                * (i64::from(*ys.end()) - i64::from(*ys.start()) + 1);
            if area <= self.chunks.len() as i64 + 16 {
                for y in ys {
                    for x in xs.clone() {
                        if let Some(rows) = self.chunks.get(&(cz, x, y)) {
                            append(rows);
                        }
                    }
                }
            } else {
                let mut keys: Vec<_> = self
                    .chunks
                    .keys()
                    .filter(|(z, x, y)| *z == cz && xs.contains(x) && ys.contains(y))
                    .collect();
                keys.sort_unstable_by_key(|&&(_, x, y)| (y, x));
                for key in keys {
                    append(&self.chunks[key]);
                }
            }
        }
        let events = |items: &[Value]| {
            items
                .iter()
                .filter(|v| {
                    visible(v, include_admin)
                        && coord(v.get("z")).is_none_or(|z| z == cz)
                        && coord(v.get("x")).is_none_or(|x| x.abs_diff(cx) <= rx as u32)
                        && coord(v.get("y")).is_none_or(|y| y.abs_diff(cy) <= ry as u32)
                })
                .cloned()
                .collect()
        };
        ReplayViewport {
            t: "view",
            eye_id,
            tick: self.current_tick.unwrap_or_default(),
            wt: self.wt,
            cx,
            cy,
            cz,
            rx,
            ry,
            atoms,
            screen,
            chat: events(&self.chat),
            sounds: events(&self.sounds),
            flicks: events(&self.flicks),
            markers: events(&self.tick_markers),
            pov_dmrb_b64: self.pov_dmrb_b64.clone(),
        }
    }
}

/// Cache keys are segment *indices*, independent of wire segment IDs.
/// Hosts may preload just the keyframe through the seek target.
#[derive(Debug)]
pub struct ReplayPlayer {
    pub header: ReplayArchiveHeader,
    pub index: ReplaySeekIndex,
    pub timeline: ReplayTimeline,
    pub world: ReplayWorldState,
    loaded: HashMap<usize, ReplaySegmentBody>,
}

impl ReplayPlayer {
    pub fn new(header: ReplayArchiveHeader, flags: u32, index: ReplaySeekIndex) -> Self {
        let mut timeline = ReplayTimeline::new(index.total_ticks, header.record_hz);
        if let (Some(first), Some(last)) = (index.segments.first(), index.segments.last()) {
            timeline.first = first.start_tick;
            timeline.current_tick = first.start_tick;
            timeline.last = last.end_tick;
        }
        Self {
            header,
            index,
            timeline,
            world: ReplayWorldState::new(flags),
            loaded: HashMap::new(),
        }
    }

    /// Parse a complete archive without decoding or copying any segment payloads.
    /// The caller verifies the returned digest against the archive prefix.
    pub fn open(bytes: &[u8]) -> ReplayResult<(Self, [u8; 32])> {
        let (header, flags, start) = parse_header(bytes)?;
        let end = bytes
            .len()
            .checked_sub(FOOTER_LEN)
            .ok_or("missing footer")?;
        let (offset, len, digest) = parse_footer_locator(&bytes[end..])?;
        let offset = usize::try_from(offset).map_err(|_| "index offset overflow")?;
        if offset < start || offset.checked_add(len as usize) != Some(end) {
            return Err("index outside archive");
        }
        let index = parse_seek_index(&bytes[offset..end])?;
        if !index.segments.first().is_some_and(|s| s.keyframe) {
            return Err("missing initial keyframe");
        }
        let mut cursor = start as u64;
        for s in &index.segments {
            if s.offset < cursor
                || s.byte_len < SEGMENT_HEADER_LEN as u64
                || s.byte_len > (MAX_SEGMENT + 65536) as u64
                || s.offset + s.byte_len > offset as u64
            {
                return Err("invalid segment range");
            }
            cursor = s.offset + s.byte_len;
        }
        Ok((Self::new(header, flags, index), digest))
    }

    /// Authenticate a complete archive with the host's SHA-256 function.
    /// Only the trailing 32 digest bytes are excluded from hashing.
    pub fn open_verified(
        bytes: &[u8],
        sha256: impl FnOnce(&[u8]) -> [u8; 32],
    ) -> ReplayResult<Self> {
        let (player, expected) = Self::open(bytes)?;
        if sha256(&bytes[..bytes.len() - 32]) != expected {
            return Err("replay SHA-256 mismatch");
        }
        Ok(player)
    }

    /// Pass exactly the indexed range. The callback receives raw DEFLATE
    /// bytes and the expected output size and should cap inflation at that size.
    pub fn load_segment_bytes(
        &mut self,
        i: usize,
        bytes: &[u8],
        inflate: impl FnOnce(&[u8], usize) -> ReplayResult<Vec<u8>>,
    ) -> ReplayResult<()> {
        let entry = self.index.segments.get(i).ok_or("unknown segment")?;
        let (h, payload) = parse_segment(bytes)?;
        if (h.segment_id, h.start_tick, h.end_tick) != (entry.id, entry.start_tick, entry.end_tick)
            || bytes.len() as u64 != entry.byte_len
            || payload.len() + SEGMENT_HEADER_LEN != bytes.len()
        {
            return Err("segment/index mismatch");
        }
        let inflated;
        let json = if h.flags & SEGMENT_DEFLATE != 0 {
            inflated = inflate(payload, h.uncompressed_len as usize)?;
            if inflated.len() != h.uncompressed_len as usize {
                return Err("wrong inflated length");
            }
            &inflated[..]
        } else {
            payload
        };
        self.load_segment(
            i,
            serde_json::from_slice(json).map_err(|_| "invalid segment JSON")?,
        )
    }

    pub fn load_segment(&mut self, i: usize, body: ReplaySegmentBody) -> ReplayResult<()> {
        let entry = self.index.segments.get(i).ok_or("unknown segment")?;
        if entry.keyframe != body.keyframe
            || body.ticks.first().map(|t| t.tick) != Some(entry.start_tick)
            || body.ticks.last().map(|t| t.tick) != Some(entry.end_tick)
            || body.ticks.windows(2).any(|w| w[0].tick >= w[1].tick)
        {
            return Err("invalid segment ticks or keyframe");
        }
        self.loaded.insert(i, body);
        Ok(())
    }

    /// Resolve DMRB after loading a raw or compressed range. Start the
    /// host decoder at the same keyframe used for the seek.
    pub fn decode_pov(
        &mut self,
        i: usize,
        decode: impl FnMut(&str) -> ReplayResult<Value>,
    ) -> ReplayResult<()> {
        self.loaded
            .get_mut(&i)
            .ok_or("segment not loaded")?
            .decode_pov(decode)
    }

    pub fn unload_segment(&mut self, i: usize) {
        self.loaded.remove(&i);
    }

    /// Rebuild after a random seek. Validate every required range before
    /// touching the displayed world, so a cache miss is safe to retry.
    pub fn seek_tick(&mut self, tick: u32) -> ReplayResult<()> {
        let mut next = self.timeline.clone();
        next.seek_tick(tick);
        self.apply_through(next.current_tick, true, |_| {})?;
        self.timeline = next;
        Ok(())
    }

    pub fn step_delta(&mut self, delta: i32) -> ReplayResult<()> {
        let mut next = self.timeline.clone();
        next.step_delta(delta);
        self.apply_through(next.current_tick, delta < 0, |_| {})?;
        self.timeline = next;
        Ok(())
    }

    pub fn advance_ms(&mut self, dt_ms: f64) -> ReplayResult<Vec<u32>> {
        self.advance_ms_with(dt_ms, |_| {})
    }

    /// Deliver every recorded tick before moving on, including transient
    /// sound and flick events crossed at fast playback speeds.
    pub fn advance_ms_with(
        &mut self,
        dt_ms: f64,
        on_tick: impl FnMut(&ReplayWorldState),
    ) -> ReplayResult<Vec<u32>> {
        let mut next = self.timeline.clone();
        let ticks = next.advance_ms(dt_ms);
        if !ticks.is_empty() {
            self.apply_through(next.current_tick, false, on_tick)?;
        }
        self.timeline = next;
        Ok(ticks)
    }

    fn apply_through(
        &mut self,
        target: u32,
        reset: bool,
        mut on_tick: impl FnMut(&ReplayWorldState),
    ) -> ReplayResult<()> {
        let segments = &self.index.segments;
        let previous = self.world.current_tick.filter(|&t| !reset && t <= target);
        let first = if let Some(t) = previous {
            segments.partition_point(|s| s.end_tick <= t)
        } else {
            segment_for_tick(&self.index, target).ok_or("missing keyframe")?
        };
        let end = segments.partition_point(|s| s.start_tick <= target);
        if !(first..end).all(|i| self.loaded.contains_key(&i)) {
            return Err("segment not loaded");
        }
        let needs_base_until = (first..end)
            .filter(|i| self.loaded[i].keyframe && self.loaded[i].from_base)
            .max();
        if let Some(max_key) = needs_base_until {
            let missing_base = segments
                .iter()
                .enumerate()
                .take(max_key + 1)
                .any(|(idx, s)| s.has_base && !self.loaded.contains_key(&idx));
            if missing_base {
                return Err("segment not loaded");
            }
        }
        if previous.is_none() {
            self.world.clear_scene();
            self.world.chat_log.clear();
            self.world.markers.clear();
        }
        for i in first..end {
            let body = &self.loaded[&i];
            let from = body
                .ticks
                .partition_point(|t| previous.is_some_and(|p| t.tick <= p));
            if from == 0 && body.keyframe {
                self.world.clear_scene();
                if body.from_base {
                    for (idx, seg) in segments.iter().enumerate().take(i) {
                        if !seg.has_base {
                            continue;
                        }
                        if let Some(base_body) = self.loaded.get(&idx) {
                            for bt in &base_body.ticks {
                                for c in &bt.chunks {
                                    if c.base {
                                        self.world.apply_chunk(c);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            for tick in body.ticks[from..].iter().take_while(|t| t.tick <= target) {
                self.world.apply_tick(tick);
                on_tick(&self.world);
            }
        }
        // Sparse POV archives omit idle ticks. Hold the scene, never repeat
        // the previous tick's events or binary delta during the gap.
        if self.world.current_tick != Some(target) {
            self.world.apply_tick(&ReplayTick {
                tick: target,
                wt: self.world.wt,
                ..Default::default()
            });
        }
        Ok(())
    }
}
