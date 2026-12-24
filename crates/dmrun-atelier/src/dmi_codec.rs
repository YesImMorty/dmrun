//! Lossless BYOND-spec DMI sprite sheet inspector, encoder, and writer.

use std::io::{Read, Write};
use std::path::Path;

use anyhow::{anyhow, ensure, Context, Result};
use dm::dmi::{Frames, Metadata, MAX_DMI_SPRITES, MAX_PNG_DIMENSION, MAX_PNG_METADATA};
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use lodepng::{ChunkPosition, ChunksIter, Encoder, RGBA};
use serde::{Deserialize, Serialize};

use crate::base64;

fn default_tile_size() -> u32 {
    32
}

fn default_one() -> u32 {
    1
}

/// Serializable metadata for a single DMI icon state.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DmiStateDto {
    pub name: String,
    pub dirs: u32,
    pub frames: u32,
    #[serde(default)]
    pub delays: Vec<f32>,
    #[serde(default)]
    pub rewind: bool,
    #[serde(default)]
    pub loop_count: i32,
    #[serde(default)]
    pub movement: bool,
    #[serde(default)]
    pub hotspot: Option<[u32; 2]>,
    #[serde(default)]
    pub first_slot: u32,
}

/// Complete DMI sheet dimensions and state table.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DmiMetaResponse {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub sheet_width: u32,
    pub sheet_height: u32,
    pub cols: u32,
    pub rows: u32,
    pub states: Vec<DmiStateDto>,
}

/// Request payload for saving an edited DMI sprite sheet from base64 PNG pixels.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DmiSaveRequest {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub states: Vec<DmiStateDto>,
    pub png_base64: String,
}

/// Request payload for creating a brand-new blank BYOND `.dmi` file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DmiCreateRequest {
    pub path: String,
    #[serde(default = "default_tile_size")]
    pub width: u32,
    #[serde(default = "default_tile_size")]
    pub height: u32,
    #[serde(default)]
    pub initial_state: String,
    #[serde(default = "default_one")]
    pub dirs: u32,
    #[serde(default = "default_one")]
    pub frames: u32,
}

/// Result returned after saving or creating a `.dmi` file.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DmiSaveResult {
    pub path: String,
    pub bytes_written: usize,
    pub width: u32,
    pub height: u32,
    pub sheet_width: u32,
    pub sheet_height: u32,
    pub state_count: usize,
}

/// Inspect a `.dmi` (or plain `.png`) file on disk and return its structured metadata.
pub fn inspect_dmi(path: &Path, rel_path: &str) -> Result<DmiMetaResponse> {
    let bytes = dm::dmi::read_png(path)
        .with_context(|| format!("failed to read DMI file '{}'", path.display()))?;
    inspect_dmi_bytes(&bytes, rel_path)
}

/// Inspect DMI bytes in memory using `dmrun-lang`'s parser plus hotspot extraction.
pub fn inspect_dmi_bytes(bytes: &[u8], rel_path: &str) -> Result<DmiMetaResponse> {
    let (bitmap, meta) = Metadata::from_bytes(bytes)
        .map_err(|e| anyhow!("invalid DMI/PNG data in '{rel_path}': {e}"))?;
    let sheet_width = u32::try_from(bitmap.width).context("sheet width overflow")?;
    let sheet_height = u32::try_from(bitmap.height).context("sheet height overflow")?;
    let width = meta.width.max(1);
    let height = meta.height.max(1);
    let cols = (sheet_width / width).max(1);
    let rows = (sheet_height / height).max(1);

    let hotspots = extract_description_text(bytes)
        .map(|desc| parse_hotspots(&desc))
        .unwrap_or_default();

    let states = meta
        .states
        .iter()
        .enumerate()
        .map(|(idx, st)| {
            let frames = st.frames.count() as u32;
            let delays = match &st.frames {
                Frames::Delays(d) => d.clone(),
                Frames::One => vec![1.0],
                Frames::Count(n) => vec![1.0; *n],
            };
            DmiStateDto {
                name: st.name.clone(),
                dirs: st.dirs.count() as u32,
                frames,
                delays,
                rewind: st.rewind,
                loop_count: st.loop_ as i32,
                movement: st.movement,
                hotspot: hotspots.get(idx).copied().flatten(),
                first_slot: st.offset as u32,
            }
        })
        .collect();

    Ok(DmiMetaResponse {
        path: rel_path.to_owned(),
        width,
        height,
        sheet_width,
        sheet_height,
        cols,
        rows,
        states,
    })
}

/// Format BYOND-spec `# BEGIN DMI ... # END DMI` metadata text matching `server/src/icons.rs`.
pub fn format_dmi_description(width: u32, height: u32, states: &[DmiStateDto]) -> String {
    let mut meta = format!("# BEGIN DMI\nversion = 4.0\n\twidth = {width}\n\theight = {height}\n");
    for s in states {
        let escaped = dm::dmi::escape_name(&s.name);
        let frames = s.frames.max(1);
        meta.push_str(&format!(
            "state = \"{escaped}\"\n\tdirs = {}\n\tframes = {frames}\n",
            s.dirs
        ));
        if frames > 1 {
            let delays: Vec<String> = (0..frames as usize)
                .map(|i| {
                    let val = s
                        .delays
                        .get(i)
                        .copied()
                        .or_else(|| s.delays.last().copied())
                        .unwrap_or(1.0);
                    format_delay_num(val)
                })
                .collect();
            meta.push_str(&format!("\tdelay = {}\n", delays.join(",")));
        }
        if s.loop_count > 0 {
            meta.push_str(&format!("\tloop = {}\n", s.loop_count));
        }
        if s.rewind {
            meta.push_str("\trewind = 1\n");
        }
        if s.movement {
            meta.push_str("\tmovement = 1\n");
        }
        if let Some([hx, hy]) = s.hotspot {
            meta.push_str(&format!("\thotspot = {hx},{hy},1\n"));
        }
    }
    meta.push_str("# END DMI\n");
    meta
}

/// Encode a lossless BYOND `.dmi` (RGBA PNG with zlib-compressed `zTXt` `Description` right after `IHDR`).
pub fn write_dmi_bytes(
    width: u32,
    height: u32,
    states: &[DmiStateDto],
    rgba_sheet: &[u8],
    sheet_w: u32,
    sheet_h: u32,
) -> Result<Vec<u8>> {
    ensure!(
        (1..=MAX_PNG_DIMENSION as u32).contains(&width)
            && (1..=MAX_PNG_DIMENSION as u32).contains(&height),
        "invalid DMI cell dimensions {width}x{height}"
    );
    ensure!(
        (1..=MAX_PNG_DIMENSION as u32).contains(&sheet_w)
            && (1..=MAX_PNG_DIMENSION as u32).contains(&sheet_h),
        "invalid DMI sheet dimensions {sheet_w}x{sheet_h}"
    );
    ensure!(
        sheet_w.is_multiple_of(width) && sheet_h.is_multiple_of(height),
        "sheet dimensions ({sheet_w}x{sheet_h}) must be multiples of cell size ({width}x{height})"
    );
    let expected_bytes = (sheet_w as usize)
        .checked_mul(sheet_h as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| anyhow!("sheet pixel buffer size overflow"))?;
    ensure!(
        rgba_sheet.len() == expected_bytes,
        "RGBA buffer length mismatch: got {} bytes, expected {expected_bytes} for {sheet_w}x{sheet_h}",
        rgba_sheet.len()
    );

    let capacity_slots = ((sheet_w / width) as usize) * ((sheet_h / height) as usize);
    let mut total_slots = 0usize;
    for s in states {
        ensure!(
            matches!(s.dirs, 1 | 4 | 8),
            "state '{}' has invalid dirs {} (must be 1, 4, or 8)",
            s.name,
            s.dirs
        );
        ensure!(
            s.frames >= 1,
            "state '{}' must have at least 1 frame",
            s.name
        );
        ensure!(
            s.loop_count >= 0,
            "state '{}' loop_count must be non-negative",
            s.name
        );
        for &d in &s.delays {
            ensure!(
                d.is_finite() && d >= 0.0,
                "state '{}' has invalid delay {d}",
                s.name
            );
        }
        let state_slots = (s.dirs as usize)
            .checked_mul(s.frames as usize)
            .ok_or_else(|| anyhow!("sprite slot overflow in state '{}'", s.name))?;
        total_slots = total_slots
            .checked_add(state_slots)
            .ok_or_else(|| anyhow!("total sprite slot overflow"))?;
    }
    ensure!(
        total_slots <= MAX_DMI_SPRITES,
        "DMI sprite slot count {total_slots} exceeds limit {MAX_DMI_SPRITES}"
    );
    ensure!(
        total_slots <= capacity_slots,
        "DMI states require {total_slots} sprite slots but sheet holds only {capacity_slots}"
    );

    let meta = format_dmi_description(width, height, states);
    let mut description = ZlibEncoder::new(b"Description\0\0".to_vec(), Compression::default());
    description
        .write_all(meta.as_bytes())
        .context("failed to compress DMI Description chunk")?;
    let ztxt_payload = description
        .finish()
        .context("failed to finalize DMI Description chunk")?;

    let mut enc = Encoder::new();
    enc.set_auto_convert(false);
    // DreamSeeker requires the Description chunk immediately after IHDR, before IDAT.
    enc.info_png_mut()
        .create_chunk(ChunkPosition::IHDR, b"zTXt", &ztxt_payload)
        .map_err(|e| anyhow!("failed to attach zTXt chunk: {e}"))?;

    let pixels: Vec<RGBA> = rgba_sheet
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| RGBA::new(px[0], px[1], px[2], px[3]))
        .collect();
    enc.encode(&pixels, sheet_w as usize, sheet_h as usize)
        .map_err(|e| anyhow!("failed to encode DMI PNG: {e}"))
}

/// Decode base64 PNG pixels, rebuild valid BYOND `.dmi` bytes, and atomically write to disk.
pub fn save_dmi_from_png_base64(
    workspace_root: &Path,
    req: &DmiSaveRequest,
) -> Result<DmiSaveResult> {
    let target = crate::resolve_sandboxed_path(workspace_root, &req.path)?;
    let png_bytes = base64::decode_maybe_data_url(&req.png_base64)
        .context("invalid base64 PNG payload")?;
    let bitmap = lodepng::decode32(&png_bytes)
        .map_err(|e| anyhow!("failed to decode PNG pixels: {e}"))?;
    let sheet_w = u32::try_from(bitmap.width).context("sheet width overflow")?;
    let sheet_h = u32::try_from(bitmap.height).context("sheet height overflow")?;
    let mut rgba = Vec::with_capacity(bitmap.buffer.len() * 4);
    for px in &bitmap.buffer {
        rgba.extend_from_slice(&[px.r, px.g, px.b, px.a]);
    }

    let dmi_bytes = write_dmi_bytes(req.width, req.height, &req.states, &rgba, sheet_w, sheet_h)?;
    atomic_write(&target, &dmi_bytes)?;

    Ok(DmiSaveResult {
        path: req.path.clone(),
        bytes_written: dmi_bytes.len(),
        width: req.width,
        height: req.height,
        sheet_width: sheet_w,
        sheet_height: sheet_h,
        state_count: req.states.len(),
    })
}

/// Create a brand-new blank transparent BYOND `.dmi` with the requested cell dimensions and state.
pub fn create_blank_dmi(workspace_root: &Path, req: &DmiCreateRequest) -> Result<DmiSaveResult> {
    ensure!(
        matches!(req.dirs, 1 | 4 | 8),
        "invalid dirs {} (must be 1, 4, or 8)",
        req.dirs
    );
    ensure!(req.frames >= 1, "frames must be at least 1");
    ensure!(
        (1..=MAX_PNG_DIMENSION as u32).contains(&req.width)
            && (1..=MAX_PNG_DIMENSION as u32).contains(&req.height),
        "invalid DMI cell dimensions {}x{}",
        req.width,
        req.height
    );

    let target = crate::resolve_sandboxed_path(workspace_root, &req.path)?;
    let total_slots = (req.dirs as usize)
        .checked_mul(req.frames as usize)
        .ok_or_else(|| anyhow!("sprite slot overflow"))?;
    ensure!(
        total_slots <= MAX_DMI_SPRITES,
        "sprite slot count {total_slots} exceeds limit {MAX_DMI_SPRITES}"
    );

    let cols = (total_slots as f64).sqrt().ceil().max(1.0) as u32;
    let rows = (total_slots as u32).div_ceil(cols).max(1);
    let sheet_w = cols
        .checked_mul(req.width)
        .ok_or_else(|| anyhow!("sheet width overflow"))?;
    let sheet_h = rows
        .checked_mul(req.height)
        .ok_or_else(|| anyhow!("sheet height overflow"))?;
    ensure!(
        sheet_w.max(sheet_h) <= MAX_PNG_DIMENSION as u32,
        "blank sheet {sheet_w}x{sheet_h} exceeds {MAX_PNG_DIMENSION} pixels per side"
    );
    let rgba = vec![0u8; (sheet_w as usize) * (sheet_h as usize) * 4];

    let states = vec![DmiStateDto {
        name: req.initial_state.clone(),
        dirs: req.dirs,
        frames: req.frames,
        delays: vec![1.0; req.frames as usize],
        rewind: false,
        loop_count: 0,
        movement: false,
        hotspot: None,
        first_slot: 0,
    }];

    let dmi_bytes = write_dmi_bytes(req.width, req.height, &states, &rgba, sheet_w, sheet_h)?;
    atomic_write(&target, &dmi_bytes)?;

    Ok(DmiSaveResult {
        path: req.path.clone(),
        bytes_written: dmi_bytes.len(),
        width: req.width,
        height: req.height,
        sheet_width: sheet_w,
        sheet_height: sheet_h,
        state_count: states.len(),
    })
}

/// Encode an RGBA pixel buffer as a standard lossless PNG (no DMI metadata chunk).
pub(crate) fn encode_rgba_png(pixels: &[RGBA], width: u32, height: u32) -> Result<Vec<u8>> {
    ensure!(
        pixels.len() == (width as usize) * (height as usize),
        "RGBA pixel count mismatch"
    );
    let mut enc = Encoder::new();
    enc.set_auto_convert(false);
    enc.encode(pixels, width as usize, height as usize)
        .map_err(|e| anyhow!("failed to encode PNG: {e}"))
}

/// Atomically write bytes to `target` using a temp file in the target's parent directory.
pub(crate) fn atomic_write(target: &Path, bytes: &[u8]) -> Result<()> {
    let parent = target
        .parent()
        .ok_or_else(|| anyhow!("target path '{}' has no parent directory", target.display()))?;
    std::fs::create_dir_all(parent)
        .with_context(|| format!("failed to create directory '{}'", parent.display()))?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("failed to create temp file in '{}'", parent.display()))?;
    temp.write_all(bytes)
        .context("failed to write temporary DMI file")?;
    temp.flush().context("failed to flush temporary DMI file")?;
    temp.persist(target)
        .map_err(|e| anyhow!("failed to atomically replace '{}': {}", target.display(), e.error))?;
    Ok(())
}

fn format_delay_num(n: f32) -> String {
    if (n.fract()).abs() < 1e-6 {
        format!("{}", n.round() as i64)
    } else {
        let s = format!("{n:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

/// Extract the raw UTF-8 `Description` text from a PNG's `zTXt` or `tEXt` chunk.
fn extract_description_text(bytes: &[u8]) -> Option<String> {
    if bytes.len() <= 33 {
        return None;
    }
    for chunk in ChunksIter::new(&bytes[33..]) {
        let Ok(chunk) = chunk else { return None };
        let name = chunk.name();
        if &name != b"zTXt" && &name != b"tEXt" {
            continue;
        }
        let data = chunk.data();
        let nul = data.iter().position(|&b| b == 0)?;
        if &data[..nul] != b"Description" {
            continue;
        }
        let rest = &data[nul + 1..];
        if &name == b"tEXt" {
            if rest.len() > MAX_PNG_METADATA {
                return None;
            }
            return std::str::from_utf8(rest).ok().map(str::to_owned);
        }
        // zTXt: 1 compression-method byte (0 = deflate/zlib) followed by compressed payload.
        let (&method, compressed) = rest.split_first()?;
        if method != 0 {
            return None;
        }
        let mut out = Vec::new();
        ZlibDecoder::new(compressed)
            .take(MAX_PNG_METADATA as u64 + 1)
            .read_to_end(&mut out)
            .ok()?;
        if out.len() > MAX_PNG_METADATA {
            return None;
        }
        return String::from_utf8(out).ok();
    }
    None
}

/// Parse per-state `hotspot = x,y[,frame]` entries in state declaration order.
fn parse_hotspots(description: &str) -> Vec<Option<[u32; 2]>> {
    let mut out = Vec::new();
    let mut lines = description
        .strip_prefix('\u{feff}')
        .unwrap_or(description)
        .split_inclusive('\n');
    while let Some(raw) = lines.next() {
        let text = raw.trim();
        if text == "# END DMI" {
            break;
        }
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let Some((key, value)) = text.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "state" => {
                // Consume multi-line quoted state names identically to dmrun-lang.
                if let Some((_, rhs)) = raw.split_once('=') {
                    if let Some(mut part) = rhs.trim_start().strip_prefix('"') {
                        while part.trim_end().strip_suffix('"').is_none() {
                            match lines.next() {
                                Some(next) => part = next,
                                None => break,
                            }
                        }
                    }
                }
                out.push(None);
            }
            "hotspot" => {
                if let Some(slot) = out.last_mut() {
                    let mut nums = value.split(',').filter_map(|p| p.trim().parse::<u32>().ok());
                    if let (Some(x), Some(y)) = (nums.next(), nums.next()) {
                        *slot = Some([x, y]);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Extract a single `(width x height)` sprite frame for `icon_state`, `dir`, `frame`.
pub(crate) fn extract_sprite_frame(
    bitmap: &lodepng::Bitmap<RGBA>,
    meta: &Metadata,
    icon_state: &str,
    dir: dm::dmi::Dir,
    frame: u32,
) -> Option<Vec<RGBA>> {
    let state_idx = dm::dmi::StateIndex::from(icon_state);
    let state = meta.get_icon_state(&state_idx)?;
    let clamped_frame = if state.frames.count() == 0 {
        0
    } else {
        frame.min((state.frames.count() - 1) as u32)
    };
    let (rx, ry, rw, rh) = meta.rect_of(bitmap.width as u32, &state_idx, dir, clamped_frame)?;
    let sw = bitmap.width;
    let mut out = vec![RGBA::new(0, 0, 0, 0); (rw as usize) * (rh as usize)];
    for y in 0..rh as usize {
        let src_row = (ry as usize + y) * sw + rx as usize;
        let dst_row = y * rw as usize;
        out[dst_row..dst_row + rw as usize]
            .copy_from_slice(&bitmap.buffer[src_row..src_row + rw as usize]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn dmi_round_trip_multi_state_multi_dir_and_hotspots() {
        let width = 32u32;
        let height = 32u32;
        // State 1: 1 dir * 1 frame = 1 slot
        // State 2: 4 dirs * 3 frames = 12 slots
        // Total: 13 slots -> 4x4 grid = 16 slots -> 128x128 sheet.
        let cols = 4u32;
        let rows = 4u32;
        let sheet_w = cols * width;
        let sheet_h = rows * height;

        let states = vec![
            DmiStateDto {
                name: "idle".to_owned(),
                dirs: 1,
                frames: 1,
                delays: vec![1.0],
                rewind: false,
                loop_count: 0,
                movement: false,
                hotspot: None,
                first_slot: 0,
            },
            DmiStateDto {
                name: "walk_cycle".to_owned(),
                dirs: 4,
                frames: 3,
                delays: vec![2.0, 4.0, 6.0],
                rewind: true,
                loop_count: 3,
                movement: true,
                hotspot: Some([12, 16]),
                first_slot: 1,
            },
        ];

        // Fill every cell with a deterministic distinct RGBA pattern.
        let mut rgba = vec![0u8; (sheet_w * sheet_h * 4) as usize];
        for slot in 0..13u32 {
            let cx = (slot % cols) * width;
            let cy = (slot / cols) * height;
            for y in 0..height {
                for x in 0..width {
                    let idx = (((cy + y) * sheet_w + (cx + x)) * 4) as usize;
                    rgba[idx] = ((slot * 19 + x * 3) & 0xff) as u8;
                    rgba[idx + 1] = ((slot * 37 + y * 5) & 0xff) as u8;
                    rgba[idx + 2] = ((x ^ y ^ slot) & 0xff) as u8;
                    rgba[idx + 3] = if (x + y) % 7 == 0 { 128 } else { 255 };
                }
            }
        }

        let dmi_bytes = write_dmi_bytes(width, height, &states, &rgba, sheet_w, sheet_h).unwrap();

        // Confirm zTXt chunk sits immediately after IHDR and before IDAT.
        let first_chunk_name = ChunksIter::new(&dmi_bytes[33..])
            .next()
            .unwrap()
            .unwrap()
            .name();
        assert_eq!(&first_chunk_name, b"zTXt");

        // 1) Re-parse directly with dmrun-lang (`dm::dmi::Metadata::from_bytes`).
        let (bitmap, lang_meta) = Metadata::from_bytes(&dmi_bytes).unwrap();
        assert_eq!(bitmap.width, sheet_w as usize);
        assert_eq!(bitmap.height, sheet_h as usize);
        assert_eq!(lang_meta.width, 32);
        assert_eq!(lang_meta.height, 32);
        assert_eq!(lang_meta.states.len(), 2);
        assert_eq!(lang_meta.states[0].name, "idle");
        assert_eq!(lang_meta.states[0].dirs, dm::dmi::Dirs::One);
        assert_eq!(lang_meta.states[1].name, "walk_cycle");
        assert_eq!(lang_meta.states[1].dirs, dm::dmi::Dirs::Four);
        assert_eq!(lang_meta.states[1].frames, Frames::Delays(vec![2.0, 4.0, 6.0]));
        assert!(lang_meta.states[1].rewind);
        assert!(lang_meta.states[1].movement);
        assert_eq!(lang_meta.states[1].loop_, 3);
        assert_eq!(lang_meta.states[1].offset, 1);

        // Verify 100% lossless RGBA pixel equality.
        for (i, px) in bitmap.buffer.iter().enumerate() {
            let base = i * 4;
            assert_eq!(
                [px.r, px.g, px.b, px.a],
                [rgba[base], rgba[base + 1], rgba[base + 2], rgba[base + 3]],
                "pixel mismatch at index {i}"
            );
        }

        // 2) Write to disk and re-parse with `inspect_dmi` (verifying hotspot preservation too).
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("icons/test_sheet.dmi");
        atomic_write(&file_path, &dmi_bytes).unwrap();
        let inspected = inspect_dmi(&file_path, "icons/test_sheet.dmi").unwrap();

        assert_eq!(inspected.path, "icons/test_sheet.dmi");
        assert_eq!(inspected.width, 32);
        assert_eq!(inspected.height, 32);
        assert_eq!(inspected.sheet_width, sheet_w);
        assert_eq!(inspected.sheet_height, sheet_h);
        assert_eq!(inspected.cols, cols);
        assert_eq!(inspected.rows, rows);
        assert_eq!(inspected.states, states);
    }

    #[test]
    fn state_names_survive_repeated_saves() {
        let states: Vec<DmiStateDto> = [r#"q"q"#, r"b\b", r#"end\""#]
            .iter()
            .enumerate()
            .map(|(slot, name)| DmiStateDto {
                name: (*name).to_owned(),
                dirs: 1,
                frames: 1,
                delays: vec![1.0],
                rewind: false,
                loop_count: 0,
                movement: false,
                hotspot: None,
                first_slot: slot as u32,
            })
            .collect();
        let rgba = vec![0u8; 3 * 4];
        let mut saved = states.clone();
        for _ in 0..3 {
            let bytes = write_dmi_bytes(1, 1, &saved, &rgba, 3, 1).unwrap();
            saved = inspect_dmi_bytes(&bytes, "quoted.dmi").unwrap().states;
            assert_eq!(saved, states);
        }
    }

    #[test]
    fn create_and_save_dmi_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let created = create_blank_dmi(
            dir.path(),
            &DmiCreateRequest {
                path: "icons/new_item.dmi".to_owned(),
                width: 32,
                height: 32,
                initial_state: "base".to_owned(),
                dirs: 4,
                frames: 2,
            },
        )
        .unwrap();
        assert_eq!(created.width, 32);
        assert_eq!(created.height, 32);
        assert_eq!(created.state_count, 1);

        let meta = inspect_dmi(&dir.path().join("icons/new_item.dmi"), "icons/new_item.dmi").unwrap();
        assert_eq!(meta.states.len(), 1);
        assert_eq!(meta.states[0].name, "base");
        assert_eq!(meta.states[0].dirs, 4);
        assert_eq!(meta.states[0].frames, 2);

        // Now paint a 32x32 red square PNG and save via base64 data URL.
        let red_pixels = vec![RGBA::new(220, 40, 60, 255); 32 * 32];
        let png = encode_rgba_png(&red_pixels, 32, 32).unwrap();
        let data_url = format!("data:image/png;base64,{}", base64::encode(&png));
        let saved = save_dmi_from_png_base64(
            dir.path(),
            &DmiSaveRequest {
                path: "icons/new_item.dmi".to_owned(),
                width: 32,
                height: 32,
                states: vec![DmiStateDto {
                    name: "painted".to_owned(),
                    dirs: 1,
                    frames: 1,
                    delays: vec![1.0],
                    rewind: false,
                    loop_count: 0,
                    movement: false,
                    hotspot: Some([16, 16]),
                    first_slot: 0,
                }],
                png_base64: data_url,
            },
        )
        .unwrap();
        assert_eq!(saved.sheet_width, 32);
        assert_eq!(saved.sheet_height, 32);

        let full = dir.path().join("icons/new_item.dmi");
        let after = inspect_dmi(&full, "icons/new_item.dmi").unwrap();
        assert_eq!(after.states[0].name, "painted");
        assert_eq!(after.states[0].hotspot, Some([16, 16]));
        let (bmp, _) = Metadata::from_file(&full).unwrap();
        assert_eq!(bmp.buffer[0], RGBA::new(220, 40, 60, 255));
    }

    #[test]
    fn blank_dmi_rejects_oversized_sheets_before_allocating() {
        let dir = tempfile::tempdir().unwrap();
        let req = DmiCreateRequest {
            path: "huge.dmi".to_owned(),
            width: MAX_PNG_DIMENSION as u32,
            height: MAX_PNG_DIMENSION as u32,
            initial_state: String::new(),
            dirs: 8,
            frames: 8192,
        };
        let error = create_blank_dmi(dir.path(), &req).unwrap_err().to_string();
        assert!(error.starts_with("blank sheet 4194304x4194304 exceeds"), "{error}");
        assert!(!dir.path().join("huge.dmi").exists());
    }

    #[test]
    fn real_repo_live_qa_sprites_dmi_parses_cleanly() {
        let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        let rel = "tests/native/live_qa_world/sprites.dmi";
        let path = workspace_root.join(rel);
        assert!(path.is_file(), "expected real fixture at {}", path.display());
        let meta = inspect_dmi(&path, rel).unwrap();
        assert!(meta.width > 0 && meta.height > 0);
        assert!(meta.sheet_width >= meta.width && meta.sheet_height >= meta.height);
        assert!(!meta.states.is_empty(), "sprites.dmi should contain icon states");
    }

    #[test]
    fn write_dmi_validates_dimensions_buffer_and_state_constraints() {
        let valid_state = DmiStateDto {
            name: "ok".to_owned(),
            dirs: 1,
            frames: 1,
            delays: vec![1.0],
            rewind: false,
            loop_count: 0,
            movement: false,
            hotspot: None,
            first_slot: 0,
        };
        let sheet = vec![0u8; 32 * 32 * 4];

        // Non-multiple sheet width.
        assert!(write_dmi_bytes(32, 32, std::slice::from_ref(&valid_state), &vec![0u8; 40 * 32 * 4], 40, 32).is_err());
        // Mismatched RGBA length.
        assert!(write_dmi_bytes(32, 32, std::slice::from_ref(&valid_state), &sheet[..16], 32, 32).is_err());
        // Invalid dirs (must be 1, 4, or 8).
        let mut bad_dirs = valid_state.clone();
        bad_dirs.dirs = 3;
        assert!(write_dmi_bytes(32, 32, &[bad_dirs], &sheet, 32, 32).is_err());
        // Slots exceed sheet capacity.
        let mut too_many = valid_state;
        too_many.dirs = 4;
        assert!(write_dmi_bytes(32, 32, &[too_many], &sheet, 32, 32).is_err());
    }
}
