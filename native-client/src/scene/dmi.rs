use flate2::read::ZlibDecoder;
use std::collections::HashMap;
use std::io::Read;

/// Parsed metadata from a BYOND `.dmi` PNG `zTXt`/`tEXt` `Description` chunk.
#[derive(Debug, Clone, PartialEq)]
pub struct DmiMetadata {
    pub version: String,
    pub width: u32,
    pub height: u32,
    pub states: HashMap<String, DmiState>,
    pub total_frames: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DmiState {
    pub name: String,
    pub dirs: u8,
    pub frames: usize,
    pub delays: Vec<f32>,
    pub rewind: bool,
    pub movement: bool,
    pub loop_count: i32,
    /// Starting atlas frame index (counting `frames * dirs` cells sequentially).
    pub first_frame: usize,
}

impl Default for DmiMetadata {
    fn default() -> Self {
        Self {
            version: "4.0".to_string(),
            width: 32,
            height: 32,
            states: HashMap::new(),
            total_frames: 1,
        }
    }
}

/// Extract and parse BYOND DMI metadata from raw PNG or WebP (`DMId` chunk) bytes.
///
/// - For PNG inputs, scans chunks for `zTXt` (zlib-compressed) or `tEXt` chunks
///   whose keyword is `"Description"`.
/// - For DMRun-optimized lossless WebP inputs (`RIFF....WEBP`), scans RIFF chunks
///   for the custom `DMId` chunk (`[flags: 1=zlib|0=raw][payload]`).
/// Returns `None` if no DMI description chunk is present.
pub fn parse_dmi_from_png(bytes: &[u8]) -> Option<DmiMetadata> {
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return parse_dmi_from_webp(bytes);
    }
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 8 || &bytes[..8] != PNG_SIG {
        return None;
    }

    let mut pos = 8usize;
    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes([
            bytes[pos],
            bytes[pos + 1],
            bytes[pos + 2],
            bytes[pos + 3],
        ]) as usize;
        let chunk_type = &bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start.checked_add(len)?;
        if data_end + 4 > bytes.len() {
            break;
        }
        let data = &bytes[data_start..data_end];

        if chunk_type == b"zTXt" {
            if let Some(nul) = data.iter().position(|&b| b == 0) {
                if &data[..nul] == b"Description" && nul + 2 <= data.len() {
                    let compression_method = data[nul + 1];
                    if compression_method == 0 {
                        let mut decoder = ZlibDecoder::new(&data[nul + 2..]);
                        let mut text = String::new();
                        if decoder.read_to_string(&mut text).is_ok() {
                            return Some(parse_dmi_description(&text));
                        }
                    }
                }
            }
        } else if chunk_type == b"tEXt" {
            if let Some(nul) = data.iter().position(|&b| b == 0) {
                if &data[..nul] == b"Description" {
                    let text = String::from_utf8_lossy(&data[nul + 1..]);
                    return Some(parse_dmi_description(&text));
                }
            }
        } else if chunk_type == b"IEND" {
            break;
        }

        pos = data_end + 4; // skip CRC32
    }

    None
}

/// Extract BYOND DMI metadata from a DMRun Extended WebP (`VP8X + VP8L + DMId`) container.
pub fn parse_dmi_from_webp(webp: &[u8]) -> Option<DmiMetadata> {
    if webp.len() < 12 || &webp[..4] != b"RIFF" || &webp[8..12] != b"WEBP" {
        return None;
    }
    let mut pos = 12usize;
    while pos + 8 <= webp.len() {
        let fourcc = &webp[pos..pos + 4];
        let len = u32::from_le_bytes([
            webp[pos + 4],
            webp[pos + 5],
            webp[pos + 6],
            webp[pos + 7],
        ]) as usize;
        let start = pos + 8;
        let end = start.checked_add(len)?;
        if end > webp.len() {
            break;
        }
        if fourcc == b"DMId" && len >= 2 {
            let data = &webp[start..end];
            match data[0] {
                1 => {
                    let mut decoder = ZlibDecoder::new(&data[1..]);
                    let mut text = String::new();
                    if decoder.read_to_string(&mut text).is_ok() {
                        return Some(parse_dmi_description(&text));
                    }
                }
                0 => {
                    let text = String::from_utf8_lossy(&data[1..]);
                    return Some(parse_dmi_description(&text));
                }
                _ => return None,
            }
        }
        pos = end.checked_add(len & 1)?;
    }
    None
}

/// Reserved prefix used inside `DmiMetadata::states` to store `movement = 1` states
/// alongside stationary states of the same name without altering `DmiMetadata` struct layout.
pub const MOVEMENT_STATE_PREFIX: &str = "\0move\0";

/// Parse the textual body of a BYOND DMI `Description` chunk.
pub fn parse_dmi_description(text: &str) -> DmiMetadata {
    let mut meta = DmiMetadata::default();
    let mut current: Option<DmiState> = None;
    let mut next_frame: usize = 0;

    let flush_state = |cur: &mut Option<DmiState>,
                       states: &mut HashMap<String, DmiState>,
                       next_frame: &mut usize| {
        if let Some(mut st) = cur.take() {
            st.dirs = st.dirs.max(1);
            st.frames = st.frames.max(1);
            st.first_frame = *next_frame;
            *next_frame += st.frames * usize::from(st.dirs);
            if st.movement {
                let mkey = format!("{MOVEMENT_STATE_PREFIX}{}", st.name);
                states.entry(mkey).or_insert_with(|| st.clone());
                // Only fall back to the movement state for stationary lookup if no
                // non-movement state exists under the same name.
                states.entry(st.name.clone()).or_insert(st);
            } else if states.get(&st.name).is_none_or(|existing| existing.movement) {
                states.insert(st.name.clone(), st);
            }
        }
    };

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key_raw, val_raw)) = line.split_once('=') else {
            continue;
        };
        let key = key_raw.trim();
        let val = val_raw.trim();

        match key {
            "version" => {
                meta.version = unquote(val);
            }
            "width" => {
                if let Ok(w) = val.parse::<u32>() {
                    meta.width = w.max(1);
                }
            }
            "height" => {
                if let Ok(h) = val.parse::<u32>() {
                    meta.height = h.max(1);
                }
            }
            "state" => {
                flush_state(&mut current, &mut meta.states, &mut next_frame);
                current = Some(DmiState {
                    name: unquote(val),
                    dirs: 1,
                    frames: 1,
                    delays: Vec::new(),
                    rewind: false,
                    movement: false,
                    loop_count: 0,
                    first_frame: 0,
                });
            }
            "dirs" => {
                if let (Some(st), Ok(d)) = (current.as_mut(), val.parse::<u8>()) {
                    st.dirs = d;
                }
            }
            "frames" => {
                if let (Some(st), Ok(f)) = (current.as_mut(), val.parse::<usize>()) {
                    st.frames = f;
                }
            }
            "delay" => {
                if let Some(st) = current.as_mut() {
                    st.delays = val
                        .split(',')
                        .filter_map(|s| s.trim().parse::<f32>().ok())
                        .collect();
                }
            }
            "rewind" => {
                if let Some(st) = current.as_mut() {
                    st.rewind = val == "1" || val.eq_ignore_ascii_case("true");
                }
            }
            "movement" => {
                if let Some(st) = current.as_mut() {
                    st.movement = val == "1" || val.eq_ignore_ascii_case("true");
                }
            }
            "loop" => {
                if let (Some(st), Ok(l)) = (current.as_mut(), val.parse::<i32>()) {
                    st.loop_count = l;
                }
            }
            _ => {}
        }
    }

    flush_state(&mut current, &mut meta.states, &mut next_frame);
    meta.total_frames = next_frame.max(1);
    meta
}

fn unquote(val: &str) -> String {
    let trimmed = val.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        let inner = &trimmed[1..trimmed.len() - 1];
        inner.replace("\\\"", "\"").replace("\\\\", "\\")
    } else {
        trimmed.to_string()
    }
}

/// Map a BYOND direction bitmask (`1=N, 2=S, 4=E, 8=W, 5=NE, 6=SE, 9=NW, 10=SW`)
/// into a DMI state direction slot (`0..dirs`).
#[inline]
pub fn dir_to_slot(dir: u8, dirs: u8) -> usize {
    if dirs <= 1 {
        return 0;
    }
    if dirs == 4 {
        return match dir {
            1 => 1,         // NORTH
            4 | 5 | 6 => 2, // EAST (and diagonals favoring E)
            8 | 9 | 10 => 3, // WEST (and diagonals favoring W)
            _ => 0,         // SOUTH
        };
    }
    // 8-direction DMI layout: S=0, N=1, E=2, W=3, SE=4, SW=5, NE=6, NW=7
    let slot = match dir {
        2 => 0,  // SOUTH
        1 => 1,  // NORTH
        4 => 2,  // EAST
        8 => 3,  // WEST
        6 => 4,  // SOUTHEAST
        10 => 5, // SOUTHWEST
        5 => 6,  // NORTHEAST
        9 => 7,  // NORTHWEST
        _ => 0,
    };
    slot.min(usize::from(dirs.saturating_sub(1)))
}

/// Resolve a DMI state by name, preferring `movement = 1` states when `moving == true`
/// and falling back to stationary / unnamed `""` states per BYOND semantics.
pub fn lookup_state<'a>(
    meta: &'a DmiMetadata,
    state_name: &str,
    moving: bool,
) -> Option<&'a DmiState> {
    if moving {
        let mut mkey = String::with_capacity(MOVEMENT_STATE_PREFIX.len() + state_name.len());
        mkey.push_str(MOVEMENT_STATE_PREFIX);
        mkey.push_str(state_name);
        if let Some(st) = meta.states.get(&mkey) {
            return Some(st);
        }
        if let Some(st) = meta.states.get(state_name) {
            return Some(st);
        }
        if let Some(st) = meta.states.get(MOVEMENT_STATE_PREFIX) {
            return Some(st);
        }
        return meta.states.get("");
    }
    meta.states
        .get(state_name)
        .or_else(|| meta.states.get(""))
}

/// Select the current animated frame index for a `DmiState` at `time_ds` (deciseconds),
/// honoring finite BYOND `loop = N` (`loop_count > 0`) when `elapsed_ds` is supplied (or
/// falling back to `time_ds`).
pub fn select_frame_index_with_loop(
    state: &DmiState,
    time_ds: f64,
    elapsed_ds: Option<f64>,
) -> usize {
    if state.frames <= 1 {
        return 0;
    }
    let n = state.frames;
    let seq_len = if state.rewind && n > 2 { 2 * n - 2 } else { n };
    let mut total = 0.0f64;
    for i in 0..seq_len {
        let frame_i = if i < n { i } else { 2 * n - 2 - i };
        let d = state.delays.get(frame_i).copied().unwrap_or(1.0).max(0.1) as f64;
        total += d;
    }
    if total <= 0.0 {
        return 0;
    }
    let mut rem = if state.loop_count > 0 {
        let t = elapsed_ds.unwrap_or(time_ds).max(0.0);
        let max_total = total * f64::from(state.loop_count);
        if t >= max_total {
            return if state.rewind { 0 } else { n - 1 };
        }
        t % total
    } else {
        time_ds.rem_euclid(total)
    };
    for i in 0..seq_len {
        let frame_i = if i < n { i } else { 2 * n - 2 - i };
        let d = state.delays.get(frame_i).copied().unwrap_or(1.0).max(0.1) as f64;
        if rem < d {
            return frame_i;
        }
        rem -= d;
    }
    if state.rewind { 0 } else { n - 1 }
}

/// Select the current animated frame index for a `DmiState` at `time_ds` (deciseconds).
pub fn select_frame_index(state: &DmiState, time_ds: f64) -> usize {
    select_frame_index_with_loop(state, time_ds, None)
}

/// Tracks per-atom finite-loop (`loop > 0`) DMI playback start times so animations start at
/// frame 0 when an atom first enters a state and hold on their final frame once completed.
#[derive(Debug, Default, Clone)]
pub struct DmiTimelineTracker {
    started_ds: HashMap<(u64, u64), f64>,
    seen_this_frame: std::collections::HashSet<(u64, u64)>,
}

impl DmiTimelineTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.started_ds.clear();
        self.seen_this_frame.clear();
    }

    /// Begin a new frame so unseen finite-loop entries can be pruned on `end_frame_prune`.
    pub fn begin_frame(&mut self) {
        self.seen_this_frame.clear();
    }

    /// Return elapsed deciseconds since `(atom_id, icon, state)` first began playing.
    pub fn elapsed_ds(&mut self, atom_id: u64, icon: &str, state: &str, now_ds: f64) -> f64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (icon, state).hash(&mut h);
        let key = (atom_id, h.finish());
        self.seen_this_frame.insert(key);
        let start = *self.started_ds.entry(key).or_insert(now_ds);
        (now_ds - start).max(0.0)
    }

    /// Remove timelines not observed during the current frame (so re-entering a state restarts at frame 0).
    pub fn end_frame_prune(&mut self) {
        let seen = &self.seen_this_frame;
        self.started_ds.retain(|k, _| seen.contains(k));
    }

    /// Prune entries whose atom IDs are no longer active.
    pub fn retain_atoms(&mut self, mut keep: impl FnMut(u64) -> bool) {
        self.started_ds.retain(|(id, _), _| keep(*id));
    }
}

/// Extended UV lookup supporting BYOND `movement = 1` states and finite `loop > 0` playback.
#[allow(clippy::too_many_arguments)]
pub fn try_frame_uv_rect_ext(
    meta: &DmiMetadata,
    sheet_w: u32,
    sheet_h: u32,
    state_name: &str,
    dir: u8,
    time_ds: f64,
    elapsed_ds: Option<f64>,
    moving: bool,
) -> Option<([f32; 4], [f32; 2])> {
    let sw = sheet_w.max(1);
    let sh = sheet_h.max(1);
    if meta.states.is_empty() {
        return Some(([0.0, 0.0, 1.0, 1.0], [sw as f32, sh as f32]));
    }
    let st = lookup_state(meta, state_name, moving)?;

    let icon_w = meta.width.max(1);
    let icon_h = meta.height.max(1);
    let cols = (sw / icon_w).max(1) as usize;
    let d = dir_to_slot(dir, st.dirs);
    let f = select_frame_index_with_loop(st, time_ds, elapsed_ds);
    let slot = st.first_frame + f * usize::from(st.dirs.max(1)) + d;

    let col = (slot % cols) as u32;
    let row = (slot / cols) as u32;
    let x0 = (col * icon_w) as f32;
    let y0 = (row * icon_h) as f32;
    let sw_f = sw as f32;
    let sh_f = sh as f32;
    Some((
        [
            x0 / sw_f,
            y0 / sh_f,
            (x0 + icon_w as f32) / sw_f,
            (y0 + icon_h as f32) / sh_f,
        ],
        [icon_w as f32, icon_h as f32],
    ))
}

/// Compute normalized UV rectangle `[u0, v0, u1, v1]` for a sprite state/dir/time inside an atlas.
///
/// Honors BYOND DMI missing-state semantics: if the sheet carries DMI state metadata
/// (`!meta.states.is_empty()`) and neither `state_name` nor the default unnamed `""` state exists,
/// returns `None` (invisible in BYOND — never silently draws slot 0!). Plain non-DMI images
/// (`meta.states.is_empty()`) return the full image frame `[0, 0, 1, 1]`.
pub fn try_frame_uv_rect(
    meta: &DmiMetadata,
    sheet_w: u32,
    sheet_h: u32,
    state_name: &str,
    dir: u8,
    time_ds: f64,
) -> Option<([f32; 4], [f32; 2])> {
    try_frame_uv_rect_ext(meta, sheet_w, sheet_h, state_name, dir, time_ds, None, false)
}

/// Compute normalized UV rectangle `[u0, v0, u1, v1]` for a sprite state/dir/time inside an atlas,
/// falling back to the top-left cell if the state is missing.
pub fn frame_uv_rect(
    meta: &DmiMetadata,
    sheet_w: u32,
    sheet_h: u32,
    state_name: &str,
    dir: u8,
    time_ds: f64,
) -> ([f32; 4], [f32; 2]) {
    try_frame_uv_rect(meta, sheet_w, sheet_h, state_name, dir, time_ds).unwrap_or_else(|| {
        let icon_w = meta.width.max(1);
        let icon_h = meta.height.max(1);
        let sw = sheet_w.max(1) as f32;
        let sh = sheet_h.max(1) as f32;
        (
            [0.0, 0.0, (icon_w as f32 / sw).min(1.0), (icon_h as f32 / sh).min(1.0)],
            [icon_w as f32, icon_h as f32],
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dmi_movement_state_and_finite_loop_playback() {
        let desc = "\
# BEGIN DMI
version = 4.0
\twidth = 32
\theight = 32
state = \"walk\"
\tdirs = 1
\tframes = 2
\tdelay = 2,2
state = \"walk\"
\tdirs = 1
\tframes = 3
\tdelay = 1,1,1
\tmovement = 1
state = \"explode\"
\tdirs = 1
\tframes = 3
\tdelay = 2,2,2
\tloop = 2
# END DMI
";
        let meta = parse_dmi_description(desc);

        let idle = lookup_state(&meta, "walk", false).expect("idle walk state");
        let moving = lookup_state(&meta, "walk", true).expect("movement=1 walk state");
        assert_eq!(idle.frames, 2);
        assert_eq!(moving.frames, 3);
        assert_eq!(moving.first_frame, 2);

        let exp = lookup_state(&meta, "explode", false).expect("explode state");
        assert_eq!(exp.loop_count, 2);
        // Loop 1: t=0..2 -> f0, t=2..4 -> f1, t=4..6 -> f2
        assert_eq!(select_frame_index_with_loop(exp, 0.0, Some(0.5)), 0);
        assert_eq!(select_frame_index_with_loop(exp, 0.0, Some(2.5)), 1);
        assert_eq!(select_frame_index_with_loop(exp, 0.0, Some(4.5)), 2);
        // Loop 2 wraps back to f0 at elapsed=6.5, then clamps to final frame (2) at >= 12.0!
        assert_eq!(select_frame_index_with_loop(exp, 0.0, Some(6.5)), 0);
        assert_eq!(select_frame_index_with_loop(exp, 0.0, Some(15.0)), 2);

        let mut tracker = DmiTimelineTracker::new();
        tracker.begin_frame();
        assert_eq!(tracker.elapsed_ds(1, "fx.dmi", "explode", 10.0), 0.0);
        tracker.end_frame_prune();
        tracker.begin_frame();
        assert_eq!(tracker.elapsed_ds(1, "fx.dmi", "explode", 14.5), 4.5);
        tracker.end_frame_prune();
        // Skip atom 1 for a frame -> pruned -> restarts at 0.0 on re-entry!
        tracker.begin_frame();
        tracker.end_frame_prune();
        tracker.begin_frame();
        assert_eq!(tracker.elapsed_ds(1, "fx.dmi", "explode", 20.0), 0.0);
    }

    #[test]
    fn parses_dmid_metadata_chunk_from_webp_container() {
        use flate2::{Compression, write::ZlibEncoder};
        use std::io::Write;

        let desc = "# BEGIN DMI\nversion = 4.0\n\twidth = 32\n\theight = 32\nstate = \"reishi-grow4\"\n\tdirs = 1\n\tframes = 2\n\tdelay = 1,2\n# END DMI\n";
        let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
        z.write_all(desc.as_bytes()).unwrap();
        let compressed = z.finish().unwrap();

        let mut body = Vec::new();
        body.extend_from_slice(b"WEBP");
        // Dummy VP8X chunk (10 bytes)
        body.extend_from_slice(b"VP8X");
        body.extend_from_slice(&10u32.to_le_bytes());
        body.extend_from_slice(&[0x10, 0, 0, 0, 31, 0, 0, 31, 0, 0]);
        // DMId chunk (flag=1 + zlib payload)
        let dmid_len = 1 + compressed.len();
        body.extend_from_slice(b"DMId");
        body.extend_from_slice(&(dmid_len as u32).to_le_bytes());
        body.push(1);
        body.extend_from_slice(&compressed);
        if dmid_len & 1 == 1 {
            body.push(0);
        }

        let mut webp = Vec::new();
        webp.extend_from_slice(b"RIFF");
        webp.extend_from_slice(&(body.len() as u32).to_le_bytes());
        webp.extend_from_slice(&body);

        let meta = parse_dmi_from_png(&webp).expect("should parse DMId from WebP");
        assert_eq!(meta.width, 32);
        assert_eq!(meta.height, 32);
        let st = meta.states.get("reishi-grow4").expect("reishi-grow4 state");
        assert_eq!(st.frames, 2);
        assert_eq!(st.delays, vec![1.0, 2.0]);
    }
}
