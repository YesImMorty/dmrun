//! DMRREC1 independent, length-bounded segments. Reads run on the replay worker.
use super::player::{
    MAX_MINIMAP_DIM, PlaneHints, classify_replay_atom_terrain, rasterize_chunk_minimap_cells,
    scan_atom_row_planes,
};
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use ring::digest::{Context, SHA256};
use serde::{
    Deserialize, Serialize,
    de::{self, DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor},
};
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fmt,
    fs::File,
    io::{BufWriter, Read, Seek, SeekFrom, Write},
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc,
    },
    time::Duration,
};

pub use dmrun_client_core::replay_player::{ReplayAreaMeta, ReplayZLevelMeta};

fn is_false(b: &bool) -> bool {
    !*b
}

pub const FULL_WORLD: u32 = 1;
pub const POV_SINGLE_VIEW: u32 = 2;
pub const HAS_ADMIN_TRACK: u32 = 4;
const LIMIT: usize = 256 << 20;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Debug, Serialize, Deserialize, Clone)]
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
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Entry {
    #[serde(alias = "segment_id")]
    pub id: u32,
    pub start_tick: u32,
    pub end_tick: u32,
    pub start_wt: f64,
    pub end_wt: f64,
    pub offset: u64,
    pub byte_len: u64,
    pub keyframe: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub has_base: bool,
}

pub struct DecodedSegment {
    pub from_base: bool,
    pub ticks: Vec<Value>,
}
#[derive(Serialize, Deserialize, Default)]
pub struct Index {
    pub segments: Vec<Entry>,
    pub total_ticks: u32,
    pub duration_ms: u64,
    #[serde(default)]
    pub markers: Vec<Value>,
    #[serde(default)]
    pub mobs: Vec<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub z_levels: Vec<ReplayZLevelMeta>,
}
enum Source {
    Local { file: File, path: PathBuf },
    Remote { url: String, agent: ureq::Agent },
}

fn build_http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(6))
        .timeout_read(Duration::from_secs(12))
        .timeout_write(Duration::from_secs(6))
        .build()
}

fn range(agent: &ureq::Agent, url: &str, range: &str, expected: usize) -> Result<(Vec<u8>, u64)> {
    let resp = agent
        .get(url)
        .set("Accept-Encoding", "identity")
        .set("Range", &format!("bytes={range}"))
        .call()?;
    if resp.status() != 206 {
        return Err("Replay server did not honor Range".into());
    }
    let (span, total) = resp
        .header("Content-Range")
        .and_then(|s| s.strip_prefix("bytes "))
        .and_then(|s| s.split_once('/'))
        .ok_or("Missing Content-Range")?;
    let total = total.parse::<u64>()?;
    let valid = if range.starts_with('-') {
        format!(
            "{}-{}",
            total.checked_sub(expected as u64).ok_or("Short archive")?,
            total - 1
        )
    } else {
        range.into()
    };
    if valid != span {
        return Err("Wrong byte range".into());
    }
    let mut bytes = Vec::new();
    resp.into_reader()
        .take(expected as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() != expected {
        return Err("Short range".into());
    }
    Ok((bytes, total))
}
impl Source {
    fn read(&mut self, off: u64, len: u64) -> Result<Vec<u8>> {
        if len == 0 || len > LIMIT as u64 + 24 {
            return Err("Invalid replay range length".into());
        }
        let end = off.checked_add(len - 1).ok_or("Range overflow")?;
        match self {
            Self::Local { file, .. } => {
                file.seek(SeekFrom::Start(off))?;
                let mut v = vec![0; len as usize];
                file.read_exact(&mut v)?;
                Ok(v)
            }
            Self::Remote { url, agent } => {
                Ok(range(agent, url, &format!("{off}-{end}"), len as usize)?.0)
            }
        }
    }
    fn clone_for_bg(&self) -> Result<Self> {
        match self {
            Self::Local { path, .. } => Ok(Self::Local {
                file: File::open(path)?,
                path: path.clone(),
            }),
            Self::Remote { url, .. } => Ok(Self::Remote {
                url: url.clone(),
                agent: build_http_agent(),
            }),
        }
    }
}

/// Fast deflate compression (`Compression::fast()`) for in-memory chunk compaction.
/// Compresses parsed `serde_json::Value` (preserve_order) trees ~50–100× smaller (~8–15 KB
/// per 16×16 chunk) while keeping decompression under ~1 ms on viewport cache misses.
pub(super) fn compress_json_rows(rows: &[Value]) -> Result<Arc<[u8]>> {
    let enc = DeflateEncoder::new(Vec::with_capacity(2048), Compression::fast());
    let mut writer = BufWriter::with_capacity(8192, enc);
    serde_json::to_writer(&mut writer, rows)?;
    let enc = writer.into_inner().map_err(|e| e.into_error())?;
    Ok(Arc::from(enc.finish()?))
}

pub(super) fn decompress_json_rows(deflated: &[u8]) -> Result<Vec<Value>> {
    let mut raw = Vec::with_capacity(deflated.len().saturating_mul(6).max(1024));
    DeflateDecoder::new(deflated).read_to_end(&mut raw)?;
    Ok(serde_json::from_slice(&raw)?)
}

/// Compact deflated base chunk produced off-thread by the base hydrator or on-demand
/// Z-scoped base loader, keeping zero `serde_json::Value` trees cached in `Archive`.
pub(super) struct CompactBaseChunk {
    pub(super) key: (i32, i32, i32),
    pub(super) deflated_rows: Arc<[u8]>,
    pub(super) terrain_counts: [u16; 12],
    pub(super) minimap_cells: Vec<(u16, u16, u8)>,
    pub(super) plane_hints: PlaneHints,
    /// Non-empty only when `strip_mobs == false` (`from_base` keyframe seeding).
    pub(super) mob_rows: Vec<Value>,
}

pub struct HydratedBaseBatch {
    #[allow(dead_code)]
    pub(super) seg_idx: usize,
    #[allow(dead_code)]
    pub(super) target_z: i32,
    pub(super) entries: Vec<CompactBaseChunk>,
    pub(super) discovered_zs: Vec<i32>,
}

struct ParsedBaseSegment {
    discovered_zs: Vec<i32>,
    entries: Vec<((i32, i32, i32), Vec<Value>)>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum BaseBodyField {
    Ticks,
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum BaseTickField {
    Chunks,
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum BaseChunkField {
    Z,
    Cx,
    Cy,
    Base,
    Rows,
    #[serde(other)]
    Other,
}

/// Stream-deserialize a segment JSON body extracting ONLY `base: true` chunks matching
/// `target_z` (or all Z-levels when `target_z` is `None`). Non-chunk fields (`mobs`, `chat`,
/// `sounds`, etc.), non-base chunks, and `rows` belonging to other Z-levels are skipped
/// via `serde::de::IgnoredAny` with zero heap allocations, while still recording every
/// Z-level discovered in the segment.
fn parse_base_segment_for_z(
    raw: &[u8],
    target_z: Option<i32>,
    strip_mobs: bool,
) -> Result<ParsedBaseSegment> {
    struct State {
        target_z: Option<i32>,
        strip_mobs: bool,
        discovered_zs: BTreeSet<i32>,
        entries: Vec<((i32, i32, i32), Vec<Value>)>,
    }

    struct ChunkSeed<'a>(&'a mut State);
    impl<'de> DeserializeSeed<'de> for ChunkSeed<'_> {
        type Value = ();
        fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> std::result::Result<(), D::Error> {
            struct ChunkVisitor<'a>(&'a mut State);
            impl<'de> Visitor<'de> for ChunkVisitor<'_> {
                type Value = ();
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("base chunk object")
                }
                fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<(), A::Error> {
                    let mut z: Option<i32> = None;
                    let mut cx: Option<i32> = None;
                    let mut cy: Option<i32> = None;
                    let mut is_base: Option<bool> = None;
                    let mut rows: Option<Vec<Value>> = None;
                    while let Some(field) = map.next_key::<BaseChunkField>()? {
                        match field {
                            BaseChunkField::Z => {
                                let v: Value = map.next_value()?;
                                z = v.as_i64().map(|n| n as i32);
                            }
                            BaseChunkField::Cx => {
                                let v: Value = map.next_value()?;
                                cx = v.as_i64().map(|n| n as i32);
                            }
                            BaseChunkField::Cy => {
                                let v: Value = map.next_value()?;
                                cy = v.as_i64().map(|n| n as i32);
                            }
                            BaseChunkField::Base => {
                                let v: Value = map.next_value()?;
                                is_base = v.as_bool();
                            }
                            BaseChunkField::Rows => {
                                let skip = is_base == Some(false)
                                    || self
                                        .0
                                        .target_z
                                        .is_some_and(|tz| z.is_some_and(|cz| cz != tz));
                                if skip {
                                    let _ = map.next_value::<IgnoredAny>()?;
                                } else {
                                    rows = map.next_value::<Option<Vec<Value>>>()?;
                                }
                            }
                            BaseChunkField::Other => {
                                let _ = map.next_value::<IgnoredAny>()?;
                            }
                        }
                    }
                    if is_base == Some(true) {
                        if let (Some(z), Some(cx), Some(cy)) = (z, cx, cy) {
                            self.0.discovered_zs.insert(z);
                            if self.0.target_z.is_none_or(|tz| tz == z) {
                                let mut r = rows.unwrap_or_default();
                                if self.0.strip_mobs {
                                    r.retain(|row| row.get(3).and_then(Value::as_i64) != Some(2));
                                }
                                self.0.entries.push(((z, cx, cy), r));
                            }
                        }
                    }
                    Ok(())
                }
            }
            deserializer.deserialize_any(ChunkVisitor(self.0))
        }
    }

    struct ChunksSeed<'a>(&'a mut State);
    impl<'de> DeserializeSeed<'de> for ChunksSeed<'_> {
        type Value = ();
        fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> std::result::Result<(), D::Error> {
            struct ChunksVisitor<'a>(&'a mut State);
            impl<'de> Visitor<'de> for ChunksVisitor<'_> {
                type Value = ();
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("chunks array or null")
                }
                fn visit_unit<E: de::Error>(self) -> std::result::Result<(), E> {
                    Ok(())
                }
                fn visit_none<E: de::Error>(self) -> std::result::Result<(), E> {
                    Ok(())
                }
                fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<(), A::Error> {
                    while seq.next_element_seed(ChunkSeed(self.0))?.is_some() {}
                    Ok(())
                }
            }
            deserializer.deserialize_any(ChunksVisitor(self.0))
        }
    }

    struct TickSeed<'a>(&'a mut State);
    impl<'de> DeserializeSeed<'de> for TickSeed<'_> {
        type Value = ();
        fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> std::result::Result<(), D::Error> {
            struct TickVisitor<'a>(&'a mut State);
            impl<'de> Visitor<'de> for TickVisitor<'_> {
                type Value = ();
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("tick object")
                }
                fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<(), A::Error> {
                    while let Some(field) = map.next_key::<BaseTickField>()? {
                        match field {
                            BaseTickField::Chunks => {
                                map.next_value_seed(ChunksSeed(self.0))?;
                            }
                            BaseTickField::Other => {
                                let _ = map.next_value::<IgnoredAny>()?;
                            }
                        }
                    }
                    Ok(())
                }
            }
            deserializer.deserialize_map(TickVisitor(self.0))
        }
    }

    struct TicksSeed<'a>(&'a mut State);
    impl<'de> DeserializeSeed<'de> for TicksSeed<'_> {
        type Value = ();
        fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> std::result::Result<(), D::Error> {
            struct TicksVisitor<'a>(&'a mut State);
            impl<'de> Visitor<'de> for TicksVisitor<'_> {
                type Value = ();
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("ticks array")
                }
                fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<(), A::Error> {
                    while seq.next_element_seed(TickSeed(self.0))?.is_some() {}
                    Ok(())
                }
            }
            deserializer.deserialize_seq(TicksVisitor(self.0))
        }
    }

    struct BodySeed<'a>(&'a mut State);
    impl<'de> DeserializeSeed<'de> for BodySeed<'_> {
        type Value = ();
        fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> std::result::Result<(), D::Error> {
            struct BodyVisitor<'a>(&'a mut State);
            impl<'de> Visitor<'de> for BodyVisitor<'_> {
                type Value = ();
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("segment body object")
                }
                fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<(), A::Error> {
                    while let Some(field) = map.next_key::<BaseBodyField>()? {
                        match field {
                            BaseBodyField::Ticks => {
                                map.next_value_seed(TicksSeed(self.0))?;
                            }
                            BaseBodyField::Other => {
                                let _ = map.next_value::<IgnoredAny>()?;
                            }
                        }
                    }
                    Ok(())
                }
            }
            deserializer.deserialize_map(BodyVisitor(self.0))
        }
    }

    let mut state = State {
        target_z,
        strip_mobs,
        discovered_zs: BTreeSet::new(),
        entries: Vec::new(),
    };
    let mut de = serde_json::Deserializer::from_slice(raw);
    BodySeed(&mut state).deserialize(&mut de)?;
    Ok(ParsedBaseSegment {
        discovered_zs: state.discovered_zs.into_iter().collect(),
        entries: state.entries,
    })
}

fn pack_compact_base_chunk(
    key: (i32, i32, i32),
    rows: Vec<Value>,
    max_x: i32,
    max_y: i32,
    extract_mobs: bool,
) -> Option<CompactBaseChunk> {
    if rows.is_empty() {
        return None;
    }
    let mut plane_hints = PlaneHints::default();
    let mut terrain_counts = [0u16; 12];
    let mut mob_rows = Vec::new();
    for row in &rows {
        scan_atom_row_planes(row, &mut plane_hints);
        let cls = classify_replay_atom_terrain(row) as usize;
        if cls > 0 && cls < terrain_counts.len() {
            terrain_counts[cls] = terrain_counts[cls].saturating_add(1);
        }
        if extract_mobs && row.get(3).and_then(Value::as_i64) == Some(2) {
            mob_rows.push(row.clone());
        }
    }
    let minimap_cells = if max_x > 0 && max_y > 0 {
        rasterize_chunk_minimap_cells(&rows, max_x, max_y)
    } else {
        Vec::new()
    };
    let deflated_rows = compress_json_rows(&rows).ok()?;
    Some(CompactBaseChunk {
        key,
        deflated_rows,
        terrain_counts,
        minimap_cells,
        plane_hints,
        mob_rows,
    })
}

fn read_segment_raw_bytes(src: &mut Source, e: &Entry) -> Result<Vec<u8>> {
    let b = src.read(e.offset, e.byte_len)?;
    if b.len() < 24 {
        return Err("Truncated segment".into());
    }
    let size = word(&b, 16) as usize;
    if word(&b, 0) != e.id
        || word(&b, 8) != e.start_tick
        || word(&b, 12) != e.end_tick
        || word(&b, 4) > 1
        || size > LIMIT
        || word(&b, 20) as usize != b.len() - 24
    {
        return Err("Invalid segment prefix".into());
    }
    if word(&b, 4) == 1 {
        let mut out = Vec::with_capacity(size);
        let mut decoder = DeflateDecoder::new(&b[24..]);
        (&mut decoder).take(size as u64 + 1).read_to_end(&mut out)?;
        if decoder.total_in() != e.byte_len - 24 {
            return Err("Trailing deflate data".into());
        }
        if out.len() != size {
            return Err("Segment size mismatch".into());
        }
        Ok(out)
    } else {
        let raw = &b[24..];
        if raw.len() != size {
            return Err("Segment size mismatch".into());
        }
        Ok(raw.to_vec())
    }
}

struct HydratorShared {
    /// Priority-ordered Z-levels currently requested by the player/minimap.
    wanted_zs: Vec<i32>,
    /// `(seg_idx, z)` pairs already hydrated into `Player::backfill_chunks`.
    hydrated_seg_z: HashSet<(usize, i32)>,
    /// `(seg_idx, z)` pairs currently being read on a thread (prevents duplicate reads).
    in_flight_seg_z: HashSet<(usize, i32)>,
    /// Lightweight per-segment Z-level index discovered on first scan (`seg_idx -> sorted Zs`).
    segment_zs: HashMap<usize, Vec<i32>>,
}

struct HydratorControl {
    state: Mutex<HydratorShared>,
    cond: Condvar,
    closed: AtomicBool,
}

impl HydratorControl {
    fn new() -> Self {
        Self {
            state: Mutex::new(HydratorShared {
                wanted_zs: vec![1],
                hydrated_seg_z: HashSet::new(),
                in_flight_seg_z: HashSet::new(),
                segment_zs: HashMap::new(),
            }),
            cond: Condvar::new(),
            closed: AtomicBool::new(false),
        }
    }

    fn next_pending_for_z(
        shared: &HydratorShared,
        base_segments: &[(usize, Entry)],
        z: i32,
    ) -> Option<(usize, Entry)> {
        base_segments
            .iter()
            .find(|(idx, _)| {
                !shared.hydrated_seg_z.contains(&(*idx, z))
                    && !shared.in_flight_seg_z.contains(&(*idx, z))
                    && shared
                        .segment_zs
                        .get(idx)
                        .is_none_or(|zs| zs.contains(&z))
            })
            .cloned()
    }
}

pub struct Archive {
    src: Source,
    pub header: ReplayArchiveHeader,
    pub index: Index,
    pub flags: u32,
    keys: Vec<usize>,
    hydrator_ctrl: Arc<HydratorControl>,
}

impl Drop for Archive {
    fn drop(&mut self) {
        self.hydrator_ctrl.closed.store(true, Relaxed);
        self.hydrator_ctrl.cond.notify_all();
    }
}

fn word(bytes: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap())
}
impl Archive {
    pub fn open(path: &str) -> Result<Self> {
        let (mut src, tail, total) = if path.starts_with("http://") || path.starts_with("https://")
        {
            let agent = build_http_agent();
            let (tail, n) = range(&agent, path, "-52", 52)?;
            (
                Source::Remote {
                    url: path.to_owned(),
                    agent,
                },
                tail,
                n,
            )
        } else {
            let mut f = File::open(path)?;
            let n = f.metadata()?.len();
            if n < 72 {
                return Err("Truncated replay".into());
            }
            f.seek(SeekFrom::End(-52))?;
            let mut tail = vec![0; 52];
            f.read_exact(&mut tail)?;
            f.rewind()?;
            let mut hash = Context::new(&SHA256);
            let mut buf = vec![0; 65536];
            let mut reader = (&mut f).take(n - 32);
            loop {
                let count = reader.read(&mut buf)?;
                if count == 0 {
                    break;
                }
                hash.update(&buf[..count]);
            }
            if hash.finish().as_ref() != &tail[20..] {
                return Err("Replay SHA-256 mismatch".into());
            }
            (
                Source::Local {
                    file: f,
                    path: PathBuf::from(path),
                },
                tail,
                n,
            )
        };
        let offset = u64::from_le_bytes(tail[..8].try_into()?);
        let len = word(&tail, 8) as u64;
        if &tail[12..20] != b"DMRIDX1\0"
            || offset.checked_add(len + 52) != Some(total)
            || len > 64 << 20
        {
            return Err("Bad replay footer".into());
        }
        let index: Index = serde_json::from_slice(&src.read(offset, len)?)?;
        let prefix = src.read(0, 20)?;
        let flags = word(&prefix, 12);
        let hlen = word(&prefix, 16) as u64;
        if &prefix[..8] != b"DMRREC1\0"
            || word(&prefix, 8) != 1
            || flags & !7 != 0
            || !matches!(flags & 3, FULL_WORLD | POV_SINGLE_VIEW)
            || hlen > 1 << 20
            || 20 + hlen > offset
        {
            return Err("Invalid DMRREC1 header".into());
        }
        let header: ReplayArchiveHeader = serde_json::from_slice(&src.read(20, hlen)?)?;
        if !(0.01..=1000.).contains(&header.record_hz) || header.tick_lag <= 0. {
            return Err("Invalid replay rate".into());
        }
        let mut keys = vec![];
        let mut next = 20 + hlen;
        for (i, e) in index.segments.iter().enumerate() {
            if e.offset != next
                || e.id as usize != i
                || e.byte_len < 24
                || e.end_tick < e.start_tick
                || i > 0 && e.start_tick < index.segments[i - 1].end_tick
            {
                return Err("Invalid segment index".into());
            }
            next = e
                .offset
                .checked_add(e.byte_len)
                .filter(|&v| v <= offset)
                .ok_or("Segment out of bounds")?;
            if e.keyframe {
                keys.push(i);
            }
        }
        if next != offset || keys.first() != Some(&0) {
            return Err("Missing initial keyframe".into());
        }
        Ok(Self {
            src,
            header,
            index,
            flags,
            keys,
            hydrator_ctrl: Arc::new(HydratorControl::new()),
        })
    }
    pub fn keyframe(&self, tick: u32) -> usize {
        self.keys[self
            .keys
            .partition_point(|&i| self.index.segments[i].start_tick <= tick)
            .saturating_sub(1)]
    }
    pub fn segment(&mut self, i: usize) -> Result<DecodedSegment> {
        let e = self.index.segments.get(i).ok_or("Missing segment")?;
        let raw = read_segment_raw_bytes(&mut self.src, e)?;
        #[derive(Deserialize)]
        struct Body {
            keyframe: bool,
            #[serde(default)]
            from_base: bool,
            ticks: Vec<Value>,
        }
        let body: Body = serde_json::from_slice(&raw)?;
        if body.keyframe != e.keyframe
            || body.ticks.first().is_none_or(|t| t["tick"] != e.start_tick)
            || body.ticks.last().is_none_or(|t| t["tick"] != e.end_tick)
        {
            return Err("Replay index mismatch".into());
        }
        let mut prev = None;
        for t in &body.ticks {
            let n = t["tick"].as_u64().ok_or("Missing tick")?;
            if n < e.start_tick as u64 || n > e.end_tick as u64 || prev.is_some_and(|p| p > n) {
                return Err("Unordered replay ticks".into());
            }
            prev = Some(n);
        }
        Ok(DecodedSegment {
            from_base: body.from_base,
            ticks: body.ticks,
        })
    }

    pub fn is_remote(&self) -> bool {
        matches!(self.src, Source::Remote { .. })
    }

    fn minimap_dims(&self) -> (i32, i32) {
        (
            self.header.max_x.min(MAX_MINIMAP_DIM as u32) as i32,
            self.header.max_y.min(MAX_MINIMAP_DIM as u32) as i32,
        )
    }

    /// Update the priority list of Z-levels the background hydrator should hydrate
    /// (typically `[active_camera_z]` or `[active_camera_z, active_minimap_z]`).
    /// Wakes the sleeping hydrator immediately when new Z-levels need hydration.
    pub fn set_wanted_zs(&self, zs: &[i32]) {
        let mut dedup = Vec::with_capacity(zs.len());
        for &z in zs {
            if z > 0 && !dedup.contains(&z) {
                dedup.push(z);
            }
        }
        if dedup.is_empty() {
            return;
        }
        let mut guard = self.hydrator_ctrl.state.lock().unwrap_or_else(|e| e.into_inner());
        if guard.wanted_zs != dedup {
            guard.wanted_zs = dedup;
            self.hydrator_ctrl.cond.notify_all();
        }
    }

    /// Mark an evicted Z-level as needing re-hydration if the user switches back to it later.
    pub fn mark_z_evicted(&self, z: i32) {
        let mut guard = self.hydrator_ctrl.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.hydrated_seg_z.retain(|&(_, cz)| cz != z);
        if guard.wanted_zs.contains(&z) {
            self.hydrator_ctrl.cond.notify_all();
        }
    }

    #[cfg(test)]
    pub fn hydrated_segment_count_for_z(&self, z: i32) -> usize {
        let guard = self.hydrator_ctrl.state.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .hydrated_seg_z
            .iter()
            .filter(|&&(_, cz)| cz == z)
            .count()
    }

    #[cfg(test)]
    pub fn discovered_zs_for_segment(&self, seg_idx: usize) -> Option<Vec<i32>> {
        let guard = self.hydrator_ctrl.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.segment_zs.get(&seg_idx).cloned()
    }

    /// Spawn a dedicated low-priority background thread that lazily decodes `has_base`
    /// segments ONLY for the active/requested Z-level(s) (`wanted_zs`), skipping all
    /// other Z-levels with zero `Value` allocations, packing matching chunks into compact
    /// deflated `Arc<[u8]>` buffers, and sleeping on a `Condvar` (0% CPU) once active Zs
    /// are hydrated until the user switches Z-levels or opens a minimap on another Z.
    pub fn spawn_base_hydrator(
        &self,
        cancel: Arc<AtomicBool>,
    ) -> Option<mpsc::Receiver<HydratedBaseBatch>> {
        if self.flags & POV_SINGLE_VIEW != 0 {
            return None;
        }
        let base_segments: Vec<(usize, Entry)> = self
            .index
            .segments
            .iter()
            .enumerate()
            .filter(|&(_, e)| e.has_base)
            .map(|(i, e)| (i, e.clone()))
            .collect();
        if base_segments.is_empty() {
            return None;
        }
        let mut src = self.src.clone_for_bg().ok()?;
        let ctrl = Arc::clone(&self.hydrator_ctrl);
        let (max_x, max_y) = self.minimap_dims();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("dmrun-replay-hydrator".into())
            .spawn(move || {
                loop {
                    if cancel.load(Relaxed) || ctrl.closed.load(Relaxed) {
                        break;
                    }
                    let next_job = {
                        let mut guard = ctrl.state.lock().unwrap_or_else(|e| e.into_inner());
                        let mut found = None;
                        for &z in &guard.wanted_zs {
                            if let Some((idx, entry)) =
                                HydratorControl::next_pending_for_z(&guard, &base_segments, z)
                            {
                                found = Some((idx, entry, z));
                                break;
                            }
                        }
                        if let Some((idx, entry, z)) = found {
                            guard.in_flight_seg_z.insert((idx, z));
                            Some((idx, entry, z))
                        } else {
                            let (g, _) = ctrl
                                .cond
                                .wait_timeout(guard, Duration::from_millis(100))
                                .unwrap_or_else(|e| e.into_inner());
                            drop(g);
                            None
                        }
                    };
                    let Some((idx, e, target_z)) = next_job else {
                        continue;
                    };
                    if cancel.load(Relaxed) || ctrl.closed.load(Relaxed) {
                        let mut guard = ctrl.state.lock().unwrap_or_else(|e| e.into_inner());
                        guard.in_flight_seg_z.remove(&(idx, target_z));
                        break;
                    }
                    let raw = match read_segment_raw_bytes(&mut src, &e) {
                        Ok(raw) => raw,
                        Err(_) => {
                            let mut guard = ctrl.state.lock().unwrap_or_else(|e| e.into_inner());
                            guard.in_flight_seg_z.remove(&(idx, target_z));
                            guard.hydrated_seg_z.insert((idx, target_z));
                            continue;
                        }
                    };
                    if cancel.load(Relaxed) || ctrl.closed.load(Relaxed) {
                        let mut guard = ctrl.state.lock().unwrap_or_else(|e| e.into_inner());
                        guard.in_flight_seg_z.remove(&(idx, target_z));
                        break;
                    }
                    let parsed = match parse_base_segment_for_z(&raw, Some(target_z), true) {
                        Ok(p) => p,
                        Err(_) => {
                            let mut guard = ctrl.state.lock().unwrap_or_else(|e| e.into_inner());
                            guard.in_flight_seg_z.remove(&(idx, target_z));
                            guard.hydrated_seg_z.insert((idx, target_z));
                            continue;
                        }
                    };
                    drop(raw);
                    let mut entries = Vec::with_capacity(parsed.entries.len());
                    for (key, rows) in parsed.entries {
                        if let Some(compact) =
                            pack_compact_base_chunk(key, rows, max_x, max_y, false)
                        {
                            entries.push(compact);
                        }
                    }
                    let discovered_zs = parsed.discovered_zs;
                    {
                        let mut guard = ctrl.state.lock().unwrap_or_else(|e| e.into_inner());
                        guard.in_flight_seg_z.remove(&(idx, target_z));
                        guard.hydrated_seg_z.insert((idx, target_z));
                        guard
                            .segment_zs
                            .entry(idx)
                            .or_insert_with(|| discovered_zs.clone());
                    }
                    if tx
                        .send(HydratedBaseBatch {
                            seg_idx: idx,
                            target_z,
                            entries,
                            discovered_zs,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .ok()?;
        Some(rx)
    }

    pub fn next_unhydrated_base_segment_for_z(&self, target_z: i32) -> Option<usize> {
        let guard = self.hydrator_ctrl.state.lock().unwrap_or_else(|e| e.into_inner());
        self.index
            .segments
            .iter()
            .enumerate()
            .find(|&(i, e)| {
                e.has_base
                    && !guard.hydrated_seg_z.contains(&(i, target_z))
                    && !guard.in_flight_seg_z.contains(&(i, target_z))
                    && guard
                        .segment_zs
                        .get(&i)
                        .is_none_or(|zs| zs.contains(&target_z))
            })
            .map(|(i, _)| i)
    }

    /// Synchronously hydrate one `has_base` segment for `target_z` only (stripping mobs
    /// for static backfill) and compact it directly into deflated chunks.
    pub fn load_compact_base_segment_for_z(
        &mut self,
        idx: usize,
        target_z: i32,
    ) -> Result<Option<HydratedBaseBatch>> {
        if idx >= self.index.segments.len() || !self.index.segments[idx].has_base {
            return Ok(None);
        }
        {
            let mut guard = self.hydrator_ctrl.state.lock().unwrap_or_else(|e| e.into_inner());
            if guard.hydrated_seg_z.contains(&(idx, target_z))
                || guard.in_flight_seg_z.contains(&(idx, target_z))
                || guard
                    .segment_zs
                    .get(&idx)
                    .is_some_and(|zs| !zs.contains(&target_z))
            {
                return Ok(None);
            }
            guard.in_flight_seg_z.insert((idx, target_z));
        }
        let e = self.index.segments[idx].clone();
        let read_res = read_segment_raw_bytes(&mut self.src, &e)
            .and_then(|raw| parse_base_segment_for_z(&raw, Some(target_z), true));
        let parsed = match read_res {
            Ok(p) => p,
            Err(err) => {
                let mut guard = self.hydrator_ctrl.state.lock().unwrap_or_else(|e| e.into_inner());
                guard.in_flight_seg_z.remove(&(idx, target_z));
                return Err(err);
            }
        };
        let (max_x, max_y) = self.minimap_dims();
        let mut entries = Vec::with_capacity(parsed.entries.len());
        for (key, rows) in parsed.entries {
            if let Some(compact) = pack_compact_base_chunk(key, rows, max_x, max_y, false) {
                entries.push(compact);
            }
        }
        let discovered_zs = parsed.discovered_zs;
        {
            let mut guard = self.hydrator_ctrl.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.in_flight_seg_z.remove(&(idx, target_z));
            guard.hydrated_seg_z.insert((idx, target_z));
            guard
                .segment_zs
                .entry(idx)
                .or_insert_with(|| discovered_zs.clone());
        }
        Ok(Some(HydratedBaseBatch {
            seg_idx: idx,
            target_z,
            entries,
            discovered_zs,
        }))
    }

    /// Load all `base: true` chunks on `target_z` from segments `0..before_segment` in
    /// compact deflated form (preserving mobs for `from_base` keyframe reconstruction).
    pub(super) fn load_compact_base_chunks_for_z(
        &mut self,
        before_segment: usize,
        target_z: i32,
    ) -> Result<Vec<CompactBaseChunk>> {
        let limit = before_segment.min(self.index.segments.len());
        let indices: Vec<usize> = {
            let guard = self.hydrator_ctrl.state.lock().unwrap_or_else(|e| e.into_inner());
            (0..limit)
                .filter(|&i| {
                    self.index.segments[i].has_base
                        && guard
                            .segment_zs
                            .get(&i)
                            .is_none_or(|zs| zs.contains(&target_z))
                })
                .collect()
        };
        let (max_x, max_y) = self.minimap_dims();
        let mut out = Vec::new();
        for idx in indices {
            let e = self.index.segments[idx].clone();
            let raw = read_segment_raw_bytes(&mut self.src, &e)?;
            let parsed = parse_base_segment_for_z(&raw, Some(target_z), false)?;
            {
                let mut guard = self.hydrator_ctrl.state.lock().unwrap_or_else(|e| e.into_inner());
                guard
                    .segment_zs
                    .entry(idx)
                    .or_insert_with(|| parsed.discovered_zs.clone());
            }
            for (key, rows) in parsed.entries {
                if let Some(compact) = pack_compact_base_chunk(key, rows, max_x, max_y, true) {
                    out.push(compact);
                }
            }
        }
        Ok(out)
    }

    /// Stream all `base: true` chunks from segments `0..before_segment` without retaining
    /// a multi-GB parsed `Value` cache on `Archive` (used by `.dmrec` clip export).
    pub fn base_chunks(&mut self, before_segment: usize) -> Result<Vec<((i32, i32, i32), Vec<Value>)>> {
        let mut out = Vec::new();
        let limit = before_segment.min(self.index.segments.len());
        for idx in (0..limit).filter(|&i| self.index.segments[i].has_base) {
            let e = self.index.segments[idx].clone();
            let raw = read_segment_raw_bytes(&mut self.src, &e)?;
            let parsed = parse_base_segment_for_z(&raw, None, false)?;
            out.extend(parsed.entries);
        }
        Ok(out)
    }
}

pub fn compress(raw: &[u8]) -> Result<Vec<u8>> {
    let mut z = DeflateEncoder::new(Vec::new(), Compression::default());
    z.write_all(raw)?;
    Ok(z.finish()?)
}
pub fn encode(
    header: &ReplayArchiveHeader,
    flags: u32,
    bodies: impl IntoIterator<Item = Value>,
) -> Result<Vec<u8>> {
    encode_stream(header, flags, bodies.into_iter().map(Ok))
}
pub(super) fn encode_stream(
    header: &ReplayArchiveHeader,
    flags: u32,
    bodies: impl Iterator<Item = Result<Value>>,
) -> Result<Vec<u8>> {
    let mut out = b"DMRREC1\0".to_vec();
    let h = serde_json::to_vec(header)?;
    for n in [1, flags, h.len() as u32] {
        out.extend(n.to_le_bytes());
    }
    out.extend(h);
    let mut index = Index::default();
    if !header.z_levels.is_empty() {
        index.z_levels = header.z_levels.clone();
    }
    for body in bodies {
        let body = body?;
        let ticks = body["ticks"]
            .as_array()
            .filter(|a| !a.is_empty())
            .ok_or("Empty segment")?;
        let (first, last) = (&ticks[0], ticks.last().unwrap());
        let raw = serde_json::to_vec(&body)?;
        let z = compress(&raw)?;
        if raw.len() > LIMIT || z.len() + 24 > LIMIT {
            return Err("Clip segment too large".into());
        }
        let has_base = ticks.iter().any(|t| {
            t.get("chunks")
                .and_then(Value::as_array)
                .is_some_and(|cs| cs.iter().any(|c| c.get("base").and_then(Value::as_bool) == Some(true)))
        });
        let e = Entry {
            id: index.segments.len() as u32,
            start_tick: first["tick"].as_u64().ok_or("tick")?.try_into()?,
            end_tick: last["tick"].as_u64().ok_or("tick")?.try_into()?,
            start_wt: first["wt"].as_f64().unwrap_or_default(),
            end_wt: last["wt"].as_f64().unwrap_or_default(),
            offset: out.len() as u64,
            byte_len: z.len() as u64 + 24,
            keyframe: body["keyframe"] == true,
            has_base,
        };
        for n in [
            e.id,
            1,
            e.start_tick,
            e.end_tick,
            raw.len() as u32,
            z.len() as u32,
        ] {
            out.extend(n.to_le_bytes());
        }
        out.extend(z);
        for t in ticks {
            let tick_num = t["tick"].as_u64().unwrap_or(e.start_tick as u64);
            if let Some(markers) = t.get("markers").and_then(Value::as_array) {
                for m in markers {
                    let mut entry = m.clone();
                    if let Some(obj) = entry.as_object_mut() {
                        obj.entry("tick").or_insert_with(|| Value::from(tick_num));
                    }
                    index.markers.push(entry);
                }
            }
        }
        index.total_ticks = e.end_tick;
        index.segments.push(e);
    }
    if index.segments.is_empty() {
        return Err("No recorded frames".into());
    }
    index.duration_ms = header
        .ended_unix_ms
        .map(|t| t.saturating_sub(header.started_unix_ms))
        .unwrap_or_else(|| (index.total_ticks as f64 * 1000. / header.record_hz) as u64);
    let off = out.len() as u64;
    let bytes = serde_json::to_vec(&index)?;
    out.extend_from_slice(&bytes);
    out.extend(off.to_le_bytes());
    out.extend((bytes.len() as u32).to_le_bytes());
    out.extend(b"DMRIDX1\0");
    let hash = ring::digest::digest(&SHA256, &out);
    out.extend(hash.as_ref());
    Ok(out)
}
