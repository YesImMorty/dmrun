//! DMRREC1 independent, length-bounded segments. Reads run on the replay worker.
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use ring::digest::{Context, SHA256};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::PathBuf,
    sync::{
        Arc,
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

pub struct HydratedBaseBatch {
    pub seg_idx: usize,
    pub entries: Vec<((i32, i32, i32), Vec<Value>)>,
}
pub struct Archive {
    src: Source,
    pub header: ReplayArchiveHeader,
    pub index: Index,
    pub flags: u32,
    keys: Vec<usize>,
    base_cache: HashMap<usize, Vec<((i32, i32, i32), Vec<Value>)>>,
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
            base_cache: HashMap::new(),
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
        let b = self.src.read(e.offset, e.byte_len)?;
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
        let mut out = vec![];
        let raw = if word(&b, 4) == 1 {
            let mut decoder = DeflateDecoder::new(&b[24..]);
            (&mut decoder).take(size as u64 + 1).read_to_end(&mut out)?;
            if decoder.total_in() != e.byte_len - 24 {
                return Err("Trailing deflate data".into());
            }
            &out[..]
        } else {
            &b[24..]
        };
        if raw.len() != size {
            return Err("Segment size mismatch".into());
        }
        #[derive(Deserialize)]
        struct Body {
            keyframe: bool,
            #[serde(default)]
            from_base: bool,
            ticks: Vec<Value>,
        }
        let body: Body = serde_json::from_slice(raw)?;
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

    pub fn record_base_segment(
        &mut self,
        idx: usize,
        entries: Vec<((i32, i32, i32), Vec<Value>)>,
    ) {
        self.base_cache.entry(idx).or_insert(entries);
    }

    /// Spawn a dedicated low-priority background thread that decodes remaining `has_base`
    /// segments using its own file handle / keep-alive HTTP agent so playback commands
    /// (`pause`, `follow`, `jump`, `minimap`) are never blocked by base-chunk downloads.
    pub fn spawn_base_hydrator(
        &self,
        cancel: Arc<AtomicBool>,
    ) -> Option<mpsc::Receiver<HydratedBaseBatch>> {
        if self.flags & POV_SINGLE_VIEW != 0 {
            return None;
        }
        let pending: Vec<(usize, Entry)> = self
            .index
            .segments
            .iter()
            .enumerate()
            .filter(|&(i, e)| e.has_base && !self.base_cache.contains_key(&i))
            .map(|(i, e)| (i, e.clone()))
            .collect();
        if pending.is_empty() {
            return None;
        }
        let mut src = self.src.clone_for_bg().ok()?;
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("dmrun-replay-hydrator".into())
            .spawn(move || {
                for (idx, e) in pending {
                    if cancel.load(Relaxed) {
                        break;
                    }
                    let Ok(b) = src.read(e.offset, e.byte_len) else {
                        continue;
                    };
                    if cancel.load(Relaxed) || b.len() < 24 {
                        break;
                    }
                    let size = word(&b, 16) as usize;
                    if word(&b, 0) != e.id
                        || word(&b, 4) > 1
                        || size > LIMIT
                        || word(&b, 20) as usize != b.len() - 24
                    {
                        continue;
                    }
                    let mut out = Vec::new();
                    let raw = if word(&b, 4) == 1 {
                        let mut decoder = DeflateDecoder::new(&b[24..]);
                        if (&mut decoder).take(size as u64 + 1).read_to_end(&mut out).is_err() {
                            continue;
                        }
                        &out[..]
                    } else {
                        &b[24..]
                    };
                    if raw.len() != size {
                        continue;
                    }
                    #[derive(Deserialize)]
                    struct BaseBody {
                        ticks: Vec<Value>,
                    }
                    let Ok(body) = serde_json::from_slice::<BaseBody>(raw) else {
                        continue;
                    };
                    let mut entries = Vec::new();
                    for tick in &body.ticks {
                        if let Some(chunks) = tick.get("chunks").and_then(Value::as_array) {
                            for c in chunks {
                                if c.get("base").and_then(Value::as_bool) != Some(true) {
                                    continue;
                                }
                                let (Some(z), Some(cx), Some(cy)) = (
                                    c.get("z").and_then(Value::as_i64),
                                    c.get("cx").and_then(Value::as_i64),
                                    c.get("cy").and_then(Value::as_i64),
                                ) else {
                                    continue;
                                };
                                let rows = c
                                    .get("rows")
                                    .and_then(Value::as_array)
                                    .cloned()
                                    .unwrap_or_default();
                                entries.push(((z as i32, cx as i32, cy as i32), rows));
                            }
                        }
                    }
                    if tx.send(HydratedBaseBatch { seg_idx: idx, entries }).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(rx)
    }

    pub fn next_uncached_base_segment(&self) -> Option<usize> {
        self.index
            .segments
            .iter()
            .enumerate()
            .find(|&(i, e)| e.has_base && !self.base_cache.contains_key(&i))
            .map(|(i, _)| i)
    }

    pub fn load_base_segment(
        &mut self,
        idx: usize,
    ) -> Result<Option<&[((i32, i32, i32), Vec<Value>)]>> {
        if idx >= self.index.segments.len() || !self.index.segments[idx].has_base {
            return Ok(None);
        }
        if !self.base_cache.contains_key(&idx) {
            let seg = self.segment(idx)?;
            let mut entries = Vec::new();
            for tick in &seg.ticks {
                if let Some(chunks) = tick.get("chunks").and_then(Value::as_array) {
                    for c in chunks {
                        if c.get("base").and_then(Value::as_bool) != Some(true) {
                            continue;
                        }
                        let (Some(z), Some(cx), Some(cy)) = (
                            c.get("z").and_then(Value::as_i64),
                            c.get("cx").and_then(Value::as_i64),
                            c.get("cy").and_then(Value::as_i64),
                        ) else {
                            continue;
                        };
                        let rows = c
                            .get("rows")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default();
                        entries.push(((z as i32, cx as i32, cy as i32), rows));
                    }
                }
            }
            self.base_cache.insert(idx, entries);
        }
        Ok(self.base_cache.get(&idx).map(Vec::as_slice))
    }

    pub fn ensure_base_chunks_up_to(&mut self, before_segment: usize) -> Result<()> {
        let limit = before_segment.min(self.index.segments.len());
        let indices: Vec<usize> = (0..limit)
            .filter(|&i| self.index.segments[i].has_base && !self.base_cache.contains_key(&i))
            .collect();
        for idx in indices {
            let _ = self.load_base_segment(idx)?;
        }
        Ok(())
    }

    pub fn cached_base_rows_for_z(&self, z: i32) -> impl Iterator<Item = &[Value]> {
        self.base_cache
            .values()
            .flat_map(move |entries| {
                entries
                    .iter()
                    .filter(move |((cz, _, _), _)| *cz == z)
                    .map(|(_, rows)| rows.as_slice())
            })
    }

    pub fn base_chunks(&mut self, before_segment: usize) -> Result<Vec<((i32, i32, i32), Vec<Value>)>> {
        let mut out = Vec::new();
        let limit = before_segment.min(self.index.segments.len());
        self.ensure_base_chunks_up_to(limit)?;
        for idx in (0..limit).filter(|&i| self.index.segments[i].has_base) {
            if let Some(cached) = self.base_cache.get(&idx) {
                out.extend(cached.iter().cloned());
            }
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
