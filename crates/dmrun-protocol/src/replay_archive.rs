//! DMRREC1. Offsets are absolute and cover the 24-byte segment prefix.
//! JSON maps preserve optional and future fields without interpreting appearance rows.
use anyhow::{ensure, Context, Result};
use flate2::{write::DeflateEncoder, Compression, Decompress, FlushDecompress, Status};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom, Write};
use std::{fs::File, path::Path};

pub const MAGIC: &[u8; 8] = b"DMRREC1\0";
pub const INDEX_MAGIC: &[u8; 8] = b"DMRIDX1\0";
pub const VERSION: u32 = 1;
pub const FLAG_FULL_WORLD: u32 = 1;
pub const FLAG_POV_SINGLE_VIEW: u32 = 2;
pub const FLAG_HAS_ADMIN_TRACK: u32 = 4;
const MAX_HEADER: usize = 1 << 20;
const MAX_INDEX: usize = 64 << 20;
const MAX_BODY: usize = 256 << 20;
const FOOTER: u64 = 52;
pub type ReplayArchiveHeader = Value;
pub type ReplaySegmentBody = Value;
pub type ReplaySeekIndex = Value;

#[derive(Clone, Debug, PartialEq)]
pub struct ReplayAreaMeta {
    pub name: String,
    pub min_x: i32,
    pub min_y: i32,
    pub max_x: i32,
    pub max_y: i32,
    pub cx: i32,
    pub cy: i32,
    pub tiles: u32,
    pub is_ruin: bool,
}

impl ReplayAreaMeta {
    pub fn to_json(&self) -> Value {
        let mut obj = serde_json::Map::with_capacity(9);
        obj.insert("name".into(), Value::String(self.name.clone()));
        obj.insert("min_x".into(), self.min_x.into());
        obj.insert("min_y".into(), self.min_y.into());
        obj.insert("max_x".into(), self.max_x.into());
        obj.insert("max_y".into(), self.max_y.into());
        obj.insert("cx".into(), self.cx.into());
        obj.insert("cy".into(), self.cy.into());
        obj.insert("tiles".into(), self.tiles.into());
        if self.is_ruin {
            obj.insert("is_ruin".into(), Value::Bool(true));
        }
        Value::Object(obj)
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        Some(Self {
            name: obj.get("name")?.as_str()?.to_owned(),
            min_x: i32::try_from(obj.get("min_x")?.as_i64()?).ok()?,
            min_y: i32::try_from(obj.get("min_y")?.as_i64()?).ok()?,
            max_x: i32::try_from(obj.get("max_x")?.as_i64()?).ok()?,
            max_y: i32::try_from(obj.get("max_y")?.as_i64()?).ok()?,
            cx: i32::try_from(obj.get("cx")?.as_i64()?).ok()?,
            cy: i32::try_from(obj.get("cy")?.as_i64()?).ok()?,
            tiles: u32::try_from(obj.get("tiles")?.as_u64()?).ok()?,
            is_ruin: obj.get("is_ruin").and_then(Value::as_bool).unwrap_or(false),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReplayZLevelMeta {
    pub z: i32,
    pub name: String,
    pub traits: Vec<String>,
    pub is_station: bool,
    pub recorded: Option<bool>,
    pub areas: Vec<ReplayAreaMeta>,
}

impl ReplayZLevelMeta {
    pub fn to_json(&self) -> Value {
        let mut obj = serde_json::Map::with_capacity(6);
        obj.insert("z".into(), self.z.into());
        obj.insert("name".into(), Value::String(self.name.clone()));
        if !self.traits.is_empty() {
            obj.insert(
                "traits".into(),
                Value::Array(self.traits.iter().cloned().map(Value::String).collect()),
            );
        }
        if self.is_station {
            obj.insert("is_station".into(), Value::Bool(true));
        }
        if let Some(recorded) = self.recorded {
            obj.insert("recorded".into(), Value::Bool(recorded));
        }
        if !self.areas.is_empty() {
            obj.insert(
                "areas".into(),
                Value::Array(self.areas.iter().map(ReplayAreaMeta::to_json).collect()),
            );
        }
        Value::Object(obj)
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let traits = obj
            .get("traits")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let areas = obj
            .get("areas")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(ReplayAreaMeta::from_json).collect())
            .unwrap_or_default();
        Some(Self {
            z: i32::try_from(obj.get("z")?.as_i64()?).ok()?,
            name: obj.get("name")?.as_str()?.to_owned(),
            traits,
            is_station: obj.get("is_station").and_then(Value::as_bool).unwrap_or(false),
            recorded: obj.get("recorded").and_then(Value::as_bool),
            areas,
        })
    }
}

pub fn z_levels_to_json(levels: &[ReplayZLevelMeta]) -> Vec<Value> {
    levels.iter().map(ReplayZLevelMeta::to_json).collect()
}

pub fn z_levels_from_json(val: &Value) -> Vec<ReplayZLevelMeta> {
    val.as_array()
        .map(|arr| arr.iter().filter_map(ReplayZLevelMeta::from_json).collect())
        .unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ReplayHeldItem {
    pub id: u64,
    pub name: String,
    pub slot: Option<String>,
}

impl ReplayHeldItem {
    pub fn to_json(&self) -> Value {
        let mut obj = serde_json::Map::with_capacity(3);
        obj.insert("id".into(), self.id.into());
        obj.insert("name".into(), Value::String(self.name.clone()));
        if let Some(slot) = &self.slot {
            if !slot.is_empty() {
                obj.insert("slot".into(), Value::String(slot.clone()));
            }
        }
        Value::Object(obj)
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        Some(Self {
            id: obj.get("id")?.as_u64()?,
            name: obj.get("name")?.as_str()?.to_owned(),
            slot: obj
                .get("slot")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReplayMobState {
    pub mob_id: u64,
    pub health: Option<f64>,
    pub stat: Option<i32>,
    pub combat_mode: Option<bool>,
    pub active_hand: Option<String>,
    pub held_items: Vec<ReplayHeldItem>,
    pub pulling: Option<u64>,
    pub buckled: Option<u64>,
}

impl ReplayMobState {
    pub fn is_empty(&self) -> bool {
        self.health.is_none()
            && self.stat.is_none()
            && self.combat_mode.is_none()
            && self.active_hand.is_none()
            && self.held_items.is_empty()
            && self.pulling.is_none()
            && self.buckled.is_none()
    }

    pub fn to_json(&self) -> Value {
        let mut obj = serde_json::Map::with_capacity(8);
        obj.insert("mob_id".into(), self.mob_id.into());
        if let Some(health) = self.health.filter(|h| h.is_finite()) {
            obj.insert("health".into(), health.into());
        }
        if let Some(stat) = self.stat {
            obj.insert("stat".into(), stat.into());
        }
        if let Some(combat_mode) = self.combat_mode {
            obj.insert("combat_mode".into(), Value::Bool(combat_mode));
        }
        if let Some(active_hand) = &self.active_hand {
            if !active_hand.is_empty() {
                obj.insert("active_hand".into(), Value::String(active_hand.clone()));
            }
        }
        if !self.held_items.is_empty() {
            obj.insert(
                "held_items".into(),
                Value::Array(self.held_items.iter().map(ReplayHeldItem::to_json).collect()),
            );
        }
        if let Some(pulling) = self.pulling {
            obj.insert("pulling".into(), pulling.into());
        }
        if let Some(buckled) = self.buckled {
            obj.insert("buckled".into(), buckled.into());
        }
        Value::Object(obj)
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let held_items = obj
            .get("held_items")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(ReplayHeldItem::from_json).collect())
            .unwrap_or_default();
        Some(Self {
            mob_id: obj.get("mob_id")?.as_u64()?,
            health: obj
                .get("health")
                .and_then(Value::as_f64)
                .filter(|h| h.is_finite()),
            stat: obj
                .get("stat")
                .and_then(Value::as_i64)
                .and_then(|n| i32::try_from(n).ok()),
            combat_mode: obj.get("combat_mode").and_then(Value::as_bool),
            active_hand: obj
                .get("active_hand")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            held_items,
            pulling: obj.get("pulling").and_then(Value::as_u64),
            buckled: obj.get("buckled").and_then(Value::as_u64),
        })
    }
}

pub fn mob_states_to_json(states: &[ReplayMobState]) -> Vec<Value> {
    states.iter().map(ReplayMobState::to_json).collect()
}

pub fn mob_states_from_json(val: &Value) -> Vec<ReplayMobState> {
    val.as_array()
        .map(|arr| arr.iter().filter_map(ReplayMobState::from_json).collect())
        .unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ReplayHudItem {
    pub id: u64,
    pub name: String,
    pub screen_loc: String,
    pub icon_state: Option<String>,
}

impl ReplayHudItem {
    pub fn to_json(&self) -> Value {
        let mut obj = serde_json::Map::with_capacity(4);
        obj.insert("id".into(), self.id.into());
        obj.insert("name".into(), Value::String(self.name.clone()));
        obj.insert("screen_loc".into(), Value::String(self.screen_loc.clone()));
        if let Some(icon_state) = &self.icon_state {
            if !icon_state.is_empty() {
                obj.insert("icon_state".into(), Value::String(icon_state.clone()));
            }
        }
        Value::Object(obj)
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        Some(Self {
            id: obj.get("id")?.as_u64()?,
            name: obj.get("name")?.as_str()?.to_owned(),
            screen_loc: obj.get("screen_loc")?.as_str()?.to_owned(),
            icon_state: obj
                .get("icon_state")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplayPlayerHud {
    pub mob_id: u64,
    pub items: Vec<ReplayHudItem>,
}

impl ReplayPlayerHud {
    pub fn to_json(&self) -> Value {
        let mut obj = serde_json::Map::with_capacity(2);
        obj.insert("mob_id".into(), self.mob_id.into());
        if !self.items.is_empty() {
            obj.insert(
                "items".into(),
                Value::Array(self.items.iter().map(ReplayHudItem::to_json).collect()),
            );
        }
        Value::Object(obj)
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let items = obj
            .get("items")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(ReplayHudItem::from_json).collect())
            .unwrap_or_default();
        Some(Self {
            mob_id: obj.get("mob_id")?.as_u64()?,
            items,
        })
    }
}

pub fn player_hud_to_json(hud: &[ReplayPlayerHud]) -> Vec<Value> {
    hud.iter().map(ReplayPlayerHud::to_json).collect()
}

pub fn player_hud_from_json(val: &Value) -> Vec<ReplayPlayerHud> {
    val.as_array()
        .map(|arr| arr.iter().filter_map(ReplayPlayerHud::from_json).collect())
        .unwrap_or_default()
}

fn read<const N: usize>(r: &mut impl Read) -> Result<[u8; N]> {
    let mut buf = [0; N];
    r.read_exact(&mut buf)?;
    Ok(buf)
}
fn word(r: &mut impl Read) -> Result<u32> {
    Ok(u32::from_le_bytes(read(r)?))
}
fn number(v: &Value, k: &str) -> Result<u64> {
    v[k].as_u64().with_context(|| format!("invalid {k}"))
}
fn tick(v: &Value) -> Result<u32> {
    Ok(number(v, "tick")?.try_into()?)
}
fn hash(r: &mut (impl Read + Seek), len: u64) -> Result<[u8; 32]> {
    r.rewind()?;
    let mut h = Sha256::new();
    ensure!(std::io::copy(&mut r.take(len), &mut h)? == len, "truncated archive");
    Ok(h.finalize().into())
}
fn read_json(r: &mut impl Read, len: usize, limit: usize) -> Result<Value> {
    ensure!(len <= limit, "oversized JSON");
    let mut bytes = vec![0; len];
    r.read_exact(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}

pub struct ReplayArchiveWriter<W> {
    out: W,
    header: ReplayArchiveHeader,
    header_len: usize,
    segments: Vec<Value>,
    markers: Vec<Value>,
    mobs: std::collections::BTreeMap<u64, Value>,
    z_levels: Vec<Value>,
    last: u32,
}
impl<W: Read + Write + Seek> ReplayArchiveWriter<W> {
    /// Supply an empty, readable and writable file or Cursor. Space padding
    /// allows finalizing the end time without moving any segments.
    pub fn new(mut out: W, flags: u32, header: ReplayArchiveHeader) -> Result<Self> {
        ensure!(out.seek(SeekFrom::End(0))? == 0, "archive must be empty");
        ensure!(header.is_object() && flags & !7 == 0, "bad header");
        let z_levels = header
            .get("z_levels")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut bytes = serde_json::to_vec(&header)?;
        let header_len = bytes.len() + 32;
        ensure!(header_len <= MAX_HEADER, "header too large");
        bytes.resize(header_len, b' ');
        out.write_all(MAGIC)?;
        for n in [VERSION, flags, header_len as u32] {
            out.write_all(&n.to_le_bytes())?;
        }
        out.write_all(&bytes)?;
        Ok(Self {
            out,
            header,
            header_len,
            segments: vec![],
            markers: vec![],
            mobs: Default::default(),
            z_levels,
            last: 0,
        })
    }

    pub fn set_z_levels(&mut self, levels: &[ReplayZLevelMeta]) {
        self.z_levels = z_levels_to_json(levels);
    }

    pub fn set_z_levels_json(&mut self, levels: Vec<Value>) {
        self.z_levels = levels;
    }
    pub fn write_segment(&mut self, body: &ReplaySegmentBody) -> Result<()> {
        let (start, end) = self.validate(body)?;
        let raw = serde_json::to_vec(body)?;
        ensure!(raw.len() <= MAX_BODY, "segment too large");
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&raw)?;
        let bytes = enc.finish()?;
        ensure!(bytes.len() <= MAX_BODY, "payload too large");
        self.append(body, start, end, 1, raw.len(), &bytes)
    }

    /// Write a pre-serialized segment JSON buffer directly without constructing
    /// a `serde_json::Value` DOM tree for hundreds of thousands of chunk rows.
    #[allow(clippy::too_many_arguments)]
    pub fn write_segment_raw_json(
        &mut self,
        keyframe: bool,
        has_base: bool,
        start_tick: u32,
        end_tick: u32,
        start_wt: f32,
        end_wt: f32,
        markers: &[Value],
        mobs: &[Value],
        raw: &[u8],
    ) -> Result<()> {
        let id = u32::try_from(self.segments.len())?;
        ensure!(id != 0 || keyframe, "first segment must be a keyframe");
        ensure!(id == 0 || start_tick >= self.last, "unordered ticks");
        ensure!(end_tick >= start_tick, "unordered ticks");
        ensure!(raw.len() <= MAX_BODY, "segment too large");
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(raw)?;
        let bytes = enc.finish()?;
        ensure!(bytes.len() <= MAX_BODY, "payload too large");
        let offset = self.out.stream_position()?;
        for n in [
            id,
            1u32,
            start_tick,
            end_tick,
            raw.len() as u32,
            bytes.len() as u32,
        ] {
            self.out.write_all(&n.to_le_bytes())?;
        }
        self.out.write_all(&bytes)?;
        self.out.flush()?;
        self.last = end_tick;
        let mut seg = json!({
            "id": id,
            "start_tick": start_tick,
            "end_tick": end_tick,
            "start_wt": start_wt,
            "end_wt": end_wt,
            "offset": offset,
            "byte_len": 24 + bytes.len(),
            "keyframe": keyframe,
        });
        if has_base {
            seg["has_base"] = Value::Bool(true);
        }
        self.segments.push(seg);
        for m in markers.iter().filter(|m| m.is_object()) {
            let mut marker = m.clone();
            if marker.get("tick").and_then(Value::as_u64).is_none() {
                marker["tick"] = end_tick.into();
            }
            if marker.get("wt").and_then(Value::as_f64).is_none() {
                marker["wt"] = end_wt.into();
            }
            self.markers.push(marker);
        }
        for m in mobs {
            if let Some(mid) = m["id"].as_u64() {
                self.mobs.insert(mid, m.clone());
            }
        }
        Ok(())
    }

    fn validate(&self, body: &Value) -> Result<(u32, u32)> {
        let ticks = body["ticks"].as_array().context("missing ticks")?;
        let first = ticks.first().context("empty segment")?;
        let last = ticks.last().unwrap();
        let start_tick = tick(first)?;
        let end_tick = tick(last)?;
        let id = u32::try_from(self.segments.len())?;
        let keyframe = body["keyframe"].as_bool().context("keyframe")?;
        ensure!(id != 0 || keyframe, "first segment must be a keyframe");
        let mut previous = self.last;
        for (i, t) in ticks.iter().enumerate() {
            let n = tick(t)?;
            ensure!((id == 0 && i == 0) || n >= previous, "unordered ticks");
            previous = n;
            ensure!(t["wt"].is_number(), "missing wt");
        }
        Ok((start_tick, end_tick))
    }

    // Recovery keeps the sealed payload byte-for-byte, including raw codec 0.
    fn append(
        &mut self,
        body: &Value,
        start_tick: u32,
        end_tick: u32,
        codec: u32,
        raw: usize,
        bytes: &[u8],
    ) -> Result<()> {
        let ticks = body["ticks"].as_array().unwrap();
        let (first, last) = (&ticks[0], ticks.last().unwrap());
        let keyframe = &body["keyframe"];
        let id = u32::try_from(self.segments.len())?;
        let offset = self.out.stream_position()?;
        for n in [id, codec, start_tick, end_tick, raw as u32, bytes.len() as u32] {
            self.out.write_all(&n.to_le_bytes())?;
        }
        self.out.write_all(bytes)?;
        self.out.flush()?;
        self.last = end_tick;
        let has_base = ticks.iter().any(|t| {
            t["chunks"]
                .as_array()
                .is_some_and(|cs| cs.iter().any(|c| c["base"].as_bool() == Some(true)))
        });
        let mut seg = json!({"id":id,"start_tick":start_tick,"end_tick":end_tick,"start_wt":first["wt"],"end_wt":last["wt"],"offset":offset,"byte_len":24+bytes.len(),"keyframe":keyframe});
        if has_base {
            seg["has_base"] = Value::Bool(true);
        }
        self.segments.push(seg);
        for t in ticks {
            if let Some(markers) = t["markers"].as_array() {
                for m in markers.iter().filter(|m| m.is_object()) {
                    let mut marker = m.clone();
                    marker["tick"] = t["tick"].clone();
                    marker["wt"] = t["wt"].clone();
                    self.markers.push(marker);
                }
            }
            if let Some(mobs) = t["mobs"].as_array() {
                for m in mobs {
                    if let Some(id) = m["id"].as_u64() {
                        self.mobs.insert(id, m.clone());
                    }
                }
            }
        }
        Ok(())
    }
    pub fn output(&self) -> &W {
        &self.out
    }

    pub fn finish(mut self, ended_unix_ms: u64) -> Result<W> {
        ensure!(!self.segments.is_empty(), "no segments");
        let duration_ms = ended_unix_ms.saturating_sub(number(&self.header, "started_unix_ms")?);
        self.header["ended_unix_ms"] = ended_unix_ms.into();
        let mut header = serde_json::to_vec(&self.header)?;
        ensure!(header.len() <= self.header_len, "header grew");
        header.resize(self.header_len, b' ');
        let offset = self.out.stream_position()?;
        self.out.seek(SeekFrom::Start(20))?;
        self.out.write_all(&header)?;
        self.out.seek(SeekFrom::Start(offset))?;
        let mut index = json!({"segments":self.segments,"markers":self.markers,"mobs":self.mobs.into_values().collect::<Vec<_>>(),"total_ticks":self.last,"duration_ms":duration_ms});
        if !self.z_levels.is_empty() {
            index["z_levels"] = Value::Array(self.z_levels);
        }
        let bytes = serde_json::to_vec(&index)?;
        ensure!(bytes.len() <= MAX_INDEX, "index too large");
        self.out.write_all(&bytes)?;
        self.out.write_all(&offset.to_le_bytes())?;
        self.out.write_all(&(bytes.len() as u32).to_le_bytes())?;
        self.out.write_all(INDEX_MAGIC)?;
        let size = self.out.stream_position()?;
        let digest = hash(&mut self.out, size)?;
        self.out.write_all(&digest)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

fn read_header(input: &mut impl Read) -> Result<(u32, Value, usize)> {
    ensure!(&read::<8>(input)? == MAGIC && word(input)? == VERSION, "bad DMRREC1");
    let flags = word(input)?;
    ensure!(flags & !7 == 0, "unknown archive flags");
    let n = word(input)? as usize;
    let header = read_json(input, n, MAX_HEADER)?;
    ensure!(header.is_object(), "invalid header");
    Ok((flags, header, n))
}

fn payload(input: &mut impl Read, len: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(len as u64).read_to_end(&mut bytes)?;
    ensure!(bytes.len() == len, "short payload");
    Ok(bytes)
}

fn decode(codec: u32, raw: usize, bytes: &[u8]) -> Result<Value> {
    if codec == 0 {
        ensure!(bytes.len() == raw, "bad raw size");
        return Ok(serde_json::from_slice(bytes)?);
    }
    let mut data = Vec::with_capacity(raw + 1);
    let mut decoder = Decompress::new(false);
    let status = decoder.decompress_vec(bytes, &mut data, FlushDecompress::Finish)?;
    ensure!(
        status == Status::StreamEnd && decoder.total_in() == bytes.len() as u64 && data.len() == raw,
        "invalid deflate stream"
    );
    Ok(serde_json::from_slice(&data)?)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryReport {
    pub recovered_segments: u32,
    pub total_ticks: u32,
    pub duration_ms: u64,
    pub discarded_tail_bytes: u64,
    pub incomplete: bool,
}

/// Salvage a contiguous, independently playable prefix. Never seek past bad
/// data looking for a plausible delta. I/O errors are fatal, not truncation.
/// The caller retains ownership of the source, including on success.
pub fn recover_archive(partial_path: &Path, output_path: &Path) -> Result<RecoveryReport> {
    let mut input = File::open(partial_path)?;
    let size = input.metadata()?.len();
    let (flags, header, _) = read_header(&mut input)?;
    let started = number(&header, "started_unix_ms")?;
    if header.get("ended_unix_ms").is_some() {
        number(&header, "ended_unix_ms")?;
    }
    let dir = output_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    let mut writer = ReplayArchiveWriter::new(temp.as_file_mut(), flags, header)?;
    let mut good_end = input.stream_position()?;
    let mut index_bytes = 0usize;
    let mut mob_sizes = std::collections::HashMap::new();
    while size.saturating_sub(good_end) >= 24 {
        let [id, codec, first, last, raw, len] = [
            word(&mut input)?,
            word(&mut input)?,
            word(&mut input)?,
            word(&mut input)?,
            word(&mut input)?,
            word(&mut input)?,
        ];
        let (raw, len) = (raw as usize, len as usize);
        if id as usize != writer.segments.len()
            || codec > 1
            || first > last
            || first < writer.last
            || !(1..=MAX_BODY).contains(&raw)
            || !(1..=MAX_BODY).contains(&len)
            || len as u64 > size - good_end - 24
        {
            break;
        }
        let bytes = payload(&mut input, len)?;
        let Ok(body) = decode(codec, raw, &bytes) else { break };
        if writer.validate(&body).ok() != Some((first, last)) {
            break;
        }
        for mob in body["ticks"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["mobs"].as_array())
            .flatten()
        {
            if let Some(id) = mob["id"].as_u64() {
                let size = serde_json::to_vec(mob)?.len() + 1;
                index_bytes -= mob_sizes.insert(id, size).unwrap_or(0);
                index_bytes += size;
                ensure!(index_bytes <= MAX_INDEX, "mob index too large");
            }
        }
        let markers = writer.markers.len();
        writer.append(&body, first, last, codec, raw, &bytes)?;
        good_end += 24 + len as u64;
        // Bound cumulative metadata independently of the per-body limits.
        index_bytes += serde_json::to_vec(writer.segments.last().unwrap())?.len()
            + serde_json::to_vec(&writer.markers[markers..])?.len()
            - 2;
        ensure!(index_bytes <= MAX_INDEX, "index too large");
    }
    let segments = &writer.segments;
    ensure!(!segments.is_empty(), "no complete keyframe");
    // A crash between sealing and publication can leave a complete archive.
    let mut recovered_z_levels: Option<Vec<Value>> = None;
    let complete = if size - good_end >= FOOTER {
        ReplayArchiveReader::new(&mut input).ok().is_some_and(|mut reader| {
            let ok = reader.index["segments"].as_array().is_some_and(|original| {
                original.len() == segments.len()
                    && original
                        .iter()
                        .zip(segments)
                        .all(|(a, b)| a["byte_len"] == b["byte_len"])
            }) && reader.verify().is_ok();
            if ok {
                if let Some(zl) = reader.index.get("z_levels").and_then(Value::as_array) {
                    if !zl.is_empty() {
                        recovered_z_levels = Some(zl.clone());
                    }
                }
            }
            ok
        })
    } else {
        false
    };
    let duration_ms = if complete {
        number(&writer.header, "ended_unix_ms")?.saturating_sub(started)
    } else {
        // DM world.time is in deciseconds, and may already be nonzero at start.
        let start = segments[0]["start_wt"].as_f64().unwrap();
        let end = segments.last().unwrap()["end_wt"].as_f64().unwrap();
        ((end - start) * 100.).round() as u64
    };
    let report = RecoveryReport {
        recovered_segments: segments.len().try_into()?,
        total_ticks: writer.last,
        duration_ms,
        discarded_tail_bytes: if complete { 0 } else { size - good_end },
        incomplete: !complete,
    };
    if let Some(zl) = recovered_z_levels {
        writer.set_z_levels_json(zl);
    }
    let file = writer.finish(started.checked_add(duration_ms).context("time overflow")?)?;
    file.sync_all()?;
    ReplayArchiveReader::new(file)?.verify()?;
    temp.persist_noclobber(output_path)?;
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    Ok(report)
}

pub struct ReplayArchiveReader<R> {
    input: R,
    pub flags: u32,
    pub header: ReplayArchiveHeader,
    pub index: ReplaySeekIndex,
    pub size: u64,
    digest: [u8; 32],
}
impl<R: Read + Seek> ReplayArchiveReader<R> {
    /// Reads only metadata. Call verify on ingestion or before trusting an untrusted file.
    pub fn new(mut input: R) -> Result<Self> {
        let size = input.seek(SeekFrom::End(0))?;
        ensure!(size >= 20 + FOOTER, "truncated archive");
        input.rewind()?;
        let (flags, header, n) = read_header(&mut input)?;
        input.seek(SeekFrom::Start(size - FOOTER))?;
        let offset = u64::from_le_bytes(read(&mut input)?);
        let len = word(&mut input)?;
        ensure!(
            &read::<8>(&mut input)? == INDEX_MAGIC && offset.checked_add(len.into()) == Some(size - FOOTER),
            "invalid footer"
        );
        let digest = read(&mut input)?;
        input.seek(SeekFrom::Start(offset))?;
        let index = read_json(&mut input, len as usize, MAX_INDEX)?;
        let mut pos = 20 + n as u64;
        let segments = index["segments"].as_array().context("missing seek table")?;
        ensure!(!segments.is_empty(), "empty index");
        for (id, s) in segments.iter().enumerate() {
            let bytes = number(s, "byte_len")?;
            ensure!(
                number(s, "offset")? == pos && bytes >= 24 && number(s, "id")? == id as u64,
                "bad segment entry"
            );
            pos = pos.checked_add(bytes).context("overflow")?;
        }
        ensure!(pos == offset, "invalid index offset");
        Ok(Self {
            input,
            flags,
            header,
            index,
            size,
            digest,
        })
    }
    pub fn verify(&mut self) -> Result<()> {
        ensure!(
            hash(&mut self.input, self.size - 32)? == self.digest,
            "DMRREC1 SHA-256 mismatch"
        );
        Ok(())
    }
    pub fn read_segment(&mut self, id: u32) -> Result<ReplaySegmentBody> {
        let s = self.index["segments"].get(id as usize).context("unknown segment")?;
        let r = &mut self.input;
        r.seek(SeekFrom::Start(number(s, "offset")?))?;
        ensure!(word(r)? == id, "wrong segment");
        let flags = word(r)?;
        let (start, end) = (word(r)?, word(r)?);
        let (raw, len) = (word(r)? as usize, word(r)? as usize);
        ensure!(
            flags <= 1
                && start <= end
                && number(s, "start_tick")? == u64::from(start)
                && number(s, "end_tick")? == u64::from(end),
            "invalid segment prefix"
        );
        ensure!(
            raw <= MAX_BODY && len <= MAX_BODY && len as u64 + 24 == number(s, "byte_len")?,
            "invalid segment length"
        );
        let bytes = payload(r, len)?;
        let body = decode(flags, raw, &bytes)?;
        let ticks = body["ticks"].as_array().context("no ticks")?;
        ensure!(
            tick(ticks.first().context("empty")?)? == start
                && tick(ticks.last().unwrap())? == end
                && body["keyframe"] == s["keyframe"],
            "index mismatch"
        );
        Ok(body)
    }
    pub fn into_inner(self) -> R {
        self.input
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    #[test]
    fn seek_and_verify() {
        let mut w = ReplayArchiveWriter::new(
            Cursor::new(vec![]),
            FLAG_FULL_WORLD,
            json!({"started_unix_ms":1,"ended_unix_ms":0}),
        )
        .unwrap();
        for tick in [0, 20] {
            w.write_segment(&json!({"keyframe":true,"world_time_start":tick,"ticks":[{"tick":tick,"wt":tick,"markers":[{"kind":"bookmark","vis":"public"}]}]})).unwrap();
        }
        let mut bytes = w.finish(1001).unwrap().into_inner();
        let mut r = ReplayArchiveReader::new(Cursor::new(&bytes)).unwrap();
        r.verify().unwrap();
        assert_eq!(r.index["duration_ms"], 1000);
        assert_eq!(r.read_segment(1).unwrap()["ticks"][0]["tick"], 20);
        let i = r.index["segments"][0]["offset"].as_u64().unwrap() as usize;
        bytes[i + 24] ^= 1;
        assert!(ReplayArchiveReader::new(Cursor::new(&bytes)).unwrap().verify().is_err());
        bytes.truncate(bytes.len() - 1);
        assert!(ReplayArchiveReader::new(Cursor::new(bytes)).is_err());
    }

    #[test]
    fn z_levels_roundtrip_and_legacy_archive_backwards_compat() {
        let levels = vec![
            ReplayZLevelMeta {
                z: 1,
                name: "CentCom".into(),
                traits: vec!["Centcom".into()],
                is_station: false,
                recorded: Some(false),
                areas: vec![],
            },
            ReplayZLevelMeta {
                z: 2,
                name: "MetaStation".into(),
                traits: vec!["Station".into()],
                is_station: true,
                recorded: Some(true),
                areas: vec![
                    ReplayAreaMeta {
                        name: "Bridge".into(),
                        min_x: 100,
                        min_y: 110,
                        max_x: 120,
                        max_y: 130,
                        cx: 110,
                        cy: 120,
                        tiles: 256,
                        is_ruin: false,
                    },
                    ReplayAreaMeta {
                        name: "Derelict Shuttle".into(),
                        min_x: 10,
                        min_y: 20,
                        max_x: 24,
                        max_y: 34,
                        cx: 17,
                        cy: 27,
                        tiles: 80,
                        is_ruin: true,
                    },
                ],
            },
        ];

        // 1. Archive with z_levels in header & updated in seek index.
        let mut w = ReplayArchiveWriter::new(
            Cursor::new(vec![]),
            FLAG_FULL_WORLD,
            json!({"started_unix_ms": 100, "ended_unix_ms": 0, "z_levels": z_levels_to_json(&levels)}),
        )
        .unwrap();
        w.write_segment(&json!({"keyframe":true,"world_time_start":0,"ticks":[{"tick":0,"wt":0}]})).unwrap();
        let mut updated = levels.clone();
        updated[0].recorded = Some(true);
        w.set_z_levels(&updated);
        let bytes = w.finish(1100).unwrap().into_inner();
        let mut r = ReplayArchiveReader::new(Cursor::new(&bytes)).unwrap();
        r.verify().unwrap();
        assert_eq!(z_levels_from_json(&r.header["z_levels"]), levels);
        assert_eq!(z_levels_from_json(&r.index["z_levels"]), updated);
        // Verify skip_serializing_if semantics on wire JSON.
        assert!(r.index["z_levels"][0].get("is_station").is_none());
        assert!(r.index["z_levels"][0].get("areas").is_none());
        assert!(r.index["z_levels"][1]["areas"][0].get("is_ruin").is_none());
        assert_eq!(r.index["z_levels"][1]["areas"][1]["is_ruin"], true);

        // 2. Legacy archive without z_levels omits the field cleanly and parses empty.
        let mut legacy = ReplayArchiveWriter::new(
            Cursor::new(vec![]),
            FLAG_FULL_WORLD,
            json!({"started_unix_ms": 100, "ended_unix_ms": 0}),
        )
        .unwrap();
        legacy.write_segment(&json!({"keyframe":true,"world_time_start":0,"ticks":[{"tick":0,"wt":0}]})).unwrap();
        let legacy_bytes = legacy.finish(500).unwrap().into_inner();
        let mut lr = ReplayArchiveReader::new(Cursor::new(&legacy_bytes)).unwrap();
        lr.verify().unwrap();
        assert!(lr.header.get("z_levels").is_none());
        assert!(lr.index.get("z_levels").is_none());
        assert!(z_levels_from_json(&lr.index["z_levels"]).is_empty());
    }

    #[test]
    fn inputs_metadata_and_tick_payload_roundtrip_verify_and_recover() {
        let dir = tempfile::tempdir().unwrap();
        let partial_path = dir.path().join("inputs_roundtrip.dmrec.partial");
        let recovered_path = dir.path().join("inputs_roundtrip.recovered.dmrec");
        let sample_inputs = json!([
            {"t": 500, "kind": "click", "mob_id": 101, "target_id": 501, "button": "right", "shift": false, "ctrl": false, "alt": false, "is_hud": false, "hud_name": "", "target_name": "supply crate"},
            {"t": 600, "kind": "drag", "mob_id": 101, "from_id": 101, "to_id": 502},
            {"t": 700, "kind": "tgui", "mob_id": 101, "window_id": "tgui-window-1", "interface": "CargoConsole", "action": "order"},
            {"t": 800, "kind": "verb", "mob_id": 101, "verb": "swap_hand"}
        ]);

        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .open(&partial_path)
            .unwrap();
        let mut w = ReplayArchiveWriter::new(
            file,
            FLAG_FULL_WORLD,
            json!({
                "round_id": "inputs-test-1",
                "world_name": "TestWorld",
                "map_name": "MetaStation",
                "max_x": 32,
                "max_y": 32,
                "max_z": 1,
                "icon_size": 32,
                "tick_lag": 0.5,
                "record_hz": 2,
                "started_unix_ms": 1700000000000u64,
                "ended_unix_ms": 0,
                "include_inputs": true
            }),
        )
        .unwrap();
        w.write_segment(&json!({
            "keyframe": true,
            "world_time_start": 0.0,
            "ticks": [{"tick": 0, "wt": 0.0, "chunks": [{"z": 1, "cx": 0, "cy": 0, "base": true, "rows": [[1, 1, 1, 0, "floor", {}]]}]}]
        }))
        .unwrap();
        w.write_segment(&json!({
            "keyframe": false,
            "world_time_start": 5.0,
            "ticks": [{"tick": 1, "wt": 5.0, "inputs": sample_inputs}]
        }))
        .unwrap();
        w.finish(1700000001000).unwrap();

        let mut reader = ReplayArchiveReader::new(File::open(&partial_path).unwrap()).unwrap();
        reader.verify().unwrap();
        assert_eq!(reader.flags & !7, 0);
        assert_eq!(reader.header["include_inputs"], true);
        let seg1 = reader.read_segment(1).unwrap();
        assert_eq!(seg1["ticks"][0]["inputs"], sample_inputs);

        // Recovery must preserve sealed segment payloads including `"inputs"` and header `"include_inputs"`.
        let report = recover_archive(&partial_path, &recovered_path).unwrap();
        assert_eq!(report.recovered_segments, 2);
        let mut rec_reader = ReplayArchiveReader::new(File::open(&recovered_path).unwrap()).unwrap();
        rec_reader.verify().unwrap();
        assert_eq!(rec_reader.header["include_inputs"], true);
        assert_eq!(rec_reader.read_segment(1).unwrap()["ticks"][0]["inputs"], sample_inputs);
    }

    #[test]
    fn mob_states_player_hud_and_tgui_params_roundtrip_and_legacy_compat() {
        let states = vec![
            ReplayMobState {
                mob_id: 101,
                health: Some(82.5),
                stat: Some(0),
                combat_mode: Some(true),
                active_hand: Some("right".into()),
                held_items: vec![
                    ReplayHeldItem {
                        id: 501,
                        name: "stun baton".into(),
                        slot: Some("right".into()),
                    },
                    ReplayHeldItem {
                        id: 502,
                        name: "wrench".into(),
                        slot: None,
                    },
                ],
                pulling: Some(601),
                buckled: Some(602),
            },
            ReplayMobState {
                mob_id: 102,
                health: Some(100.0),
                stat: None,
                combat_mode: None,
                active_hand: None,
                held_items: vec![],
                pulling: None,
                buckled: None,
            },
        ];
        let hud = vec![ReplayPlayerHud {
            mob_id: 101,
            items: vec![
                ReplayHudItem {
                    id: 7001,
                    name: "Fireball Spell".into(),
                    screen_loc: "NORTH-1,WEST+1".into(),
                    icon_state: Some("fireball".into()),
                },
                ReplayHudItem {
                    id: 7002,
                    name: "wrench".into(),
                    screen_loc: "CENTER:16,SOUTH:5".into(),
                    icon_state: None,
                },
            ],
        }];

        let states_json = Value::Array(mob_states_to_json(&states));
        let hud_json = Value::Array(player_hud_to_json(&hud));
        assert_eq!(mob_states_from_json(&states_json), states);
        assert_eq!(player_hud_from_json(&hud_json), hud);
        // Verify skip-empty/skip-None wire semantics
        assert!(states_json[1].get("held_items").is_none());
        assert!(states_json[1].get("pulling").is_none());
        assert!(states_json[0]["held_items"][1].get("slot").is_none());
        assert!(hud_json[0]["items"][1].get("icon_state").is_none());

        let tgui_with_params = json!([
            {
                "t": 700,
                "kind": "tgui",
                "mob_id": 101,
                "window_id": "tgui-window-1",
                "interface": "CargoConsole",
                "action": "order",
                "params": {"recipe": "medkit", "amount": 2, "enabled": true}
            }
        ]);

        let mut w = ReplayArchiveWriter::new(
            Cursor::new(vec![]),
            FLAG_FULL_WORLD,
            json!({"started_unix_ms": 1000, "ended_unix_ms": 0, "include_inputs": true}),
        )
        .unwrap();
        w.write_segment(&json!({
            "keyframe": true,
            "world_time_start": 0.0,
            "ticks": [{
                "tick": 0,
                "wt": 0.0,
                "mob_states": states_json,
                "player_hud": hud_json,
                "inputs": tgui_with_params
            }]
        }))
        .unwrap();
        let bytes = w.finish(2000).unwrap().into_inner();
        let mut r = ReplayArchiveReader::new(Cursor::new(&bytes)).unwrap();
        r.verify().unwrap();
        let seg0 = r.read_segment(0).unwrap();
        assert_eq!(mob_states_from_json(&seg0["ticks"][0]["mob_states"]), states);
        assert_eq!(player_hud_from_json(&seg0["ticks"][0]["player_hud"]), hud);
        assert_eq!(seg0["ticks"][0]["inputs"], tgui_with_params);

        // Legacy archive without mob_states / player_hud / inputs parses empty cleanly.
        let mut legacy = ReplayArchiveWriter::new(
            Cursor::new(vec![]),
            FLAG_FULL_WORLD,
            json!({"started_unix_ms": 1000, "ended_unix_ms": 0}),
        )
        .unwrap();
        legacy
            .write_segment(&json!({
                "keyframe": true,
                "world_time_start": 0.0,
                "ticks": [{"tick": 0, "wt": 0.0}]
            }))
            .unwrap();
        let legacy_bytes = legacy.finish(1500).unwrap().into_inner();
        let mut lr = ReplayArchiveReader::new(Cursor::new(&legacy_bytes)).unwrap();
        lr.verify().unwrap();
        let lseg = lr.read_segment(0).unwrap();
        assert!(mob_states_from_json(&lseg["ticks"][0]["mob_states"]).is_empty());
        assert!(player_hud_from_json(&lseg["ticks"][0]["player_hud"]).is_empty());
    }
}
