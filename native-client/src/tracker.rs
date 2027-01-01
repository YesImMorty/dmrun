//! Pure-Rust, zero-dependency Scream Tracker 3 (`.s3m`) and FastTracker 2 (`.xm`)
//! module parsers and real-time stereo `f32` PCM synthesizers (`44.1 kHz`).
//!
//! Designed for safe execution on untrusted BYOND server audio assets:
//! - Strictly bounds-checked binary parsing with checked arithmetic and explicit
//!   caps on channels, patterns, orders, instruments, and total decoded sample frames.
//! - Real-time stereo synthesis with linear sample interpolation, forward and
//!   ping-pong sample loops, volume/panning envelopes, and core tracker effects.
//! - Zero external C/C++ dependencies; compiles cleanly across Linux, macOS, and Windows.

use std::f64::consts::TAU;
use std::sync::Arc;
#[cfg(feature = "audio")]
use std::time::Duration;

pub const TRACKER_SAMPLE_RATE: u32 = 44_100;

const MAX_TRACKER_FILE_BYTES: usize = 64 * 1024 * 1024;
const MAX_CHANNELS: usize = 32;
const MAX_ORDERS: usize = 256;
const MAX_PATTERNS: usize = 256;
const MAX_ROWS_PER_PATTERN: usize = 256;
const MAX_INSTRUMENTS: usize = 256;
const MAX_SAMPLES_PER_INSTRUMENT: usize = 128;
const MAX_SINGLE_SAMPLE_FRAMES: usize = 8 * 1024 * 1024;
const MAX_TOTAL_SAMPLE_FRAMES: usize = 32 * 1024 * 1024;

/// Standard Scream Tracker 3 / Amiga C-4 octave periods (`C` through `B`).
const ST3_OCTAVE_PERIODS: [f64; 12] = [
    1712.0, 1616.0, 1524.0, 1440.0, 1356.0, 1280.0, 1208.0, 1140.0, 1076.0, 1016.0, 960.0, 907.0,
];

/// Returns `true` when `bytes` carry the 17-byte FastTracker 2 `"Extended Module: "` header.
#[inline]
pub fn is_xm_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 17 && &bytes[..17] == b"Extended Module: "
}

/// Returns `true` when `bytes` carry the Scream Tracker 3 `"SCRM"` header signature at offset 44.
#[inline]
pub fn is_s3m_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 48 && &bytes[44..48] == b"SCRM"
}

#[inline]
fn read_u8(bytes: &[u8], offset: usize, ctx: &str) -> Result<u8, String> {
    bytes
        .get(offset)
        .copied()
        .ok_or_else(|| format!("{ctx}: unexpected EOF at byte {offset}"))
}

#[inline]
fn read_u16_le(bytes: &[u8], offset: usize, ctx: &str) -> Result<u16, String> {
    let slice = bytes
        .get(offset..offset + 2)
        .ok_or_else(|| format!("{ctx}: unexpected EOF reading u16 at {offset}"))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

#[inline]
fn read_u32_le(bytes: &[u8], offset: usize, ctx: &str) -> Result<u32, String> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| format!("{ctx}: unexpected EOF reading u32 at {offset}"))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[inline]
fn read_slice<'a>(bytes: &'a [u8], offset: usize, len: usize, ctx: &str) -> Result<&'a [u8], String> {
    let end = offset
        .checked_add(len)
        .ok_or_else(|| format!("{ctx}: offset overflow at {offset}+{len}"))?;
    bytes
        .get(offset..end)
        .ok_or_else(|| format!("{ctx}: truncated slice {offset}..{end} (file len {})", bytes.len()))
}

#[inline]
fn sample_linear_i16(data: &[i16], pos: f64, loop_mode: LoopMode, loop_start: usize, loop_end: usize) -> f32 {
    if data.is_empty() || !pos.is_finite() || pos < 0.0 {
        return 0.0;
    }
    let idx = (pos as usize).min(data.len() - 1);
    let frac = (pos - (idx as f64)).clamp(0.0, 1.0) as f32;
    let next_idx = if idx + 1 < data.len() {
        match loop_mode {
            LoopMode::Forward if loop_end > loop_start && idx + 1 >= loop_end => loop_start,
            LoopMode::PingPong if loop_end > loop_start && idx + 1 >= loop_end => idx,
            _ => idx + 1,
        }
    } else {
        match loop_mode {
            LoopMode::Forward if loop_end > loop_start => loop_start,
            _ => idx,
        }
    };
    let s0 = f32::from(data[idx]) / 32_768.0;
    let s1 = f32::from(data[next_idx]) / 32_768.0;
    s0 + (s1 - s0) * frac
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum LoopMode {
    #[default]
    None,
    Forward,
    PingPong,
}

#[inline]
fn sine_vibrato(phase: u8) -> f64 {
    let angle = (f64::from(phase & 63) / 64.0) * TAU;
    angle.sin()
}

// ── Scream Tracker 3 (.s3m) ──────────────────────────────────────────────────

#[derive(Debug, Clone)]
struct S3mSample {
    data: Vec<i16>,
    volume: u8,
    c4spd: u32,
    loop_on: bool,
    loop_start: usize,
    loop_end: usize,
}

impl Default for S3mSample {
    fn default() -> Self {
        Self {
            data: Vec::new(),
            volume: 0,
            c4spd: 8363,
            loop_on: false,
            loop_start: 0,
            loop_end: 0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct S3mCell {
    note: u8,       // 255 = none, 254 = cut, else (octave << 4) | semitone
    instrument: u8, // 0 = none, 1..=255
    volume: u8,     // 255 = none, 0..=64
    command: u8,    // 0 = none, 1 = 'A' .. 26 = 'Z'
    info: u8,
}

impl Default for S3mCell {
    fn default() -> Self {
        Self {
            note: 255,
            instrument: 0,
            volume: 255,
            command: 0,
            info: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct S3mModule {
    pub title: String,
    pub channels: usize,
    channel_map: [Option<usize>; MAX_CHANNELS],
    channel_pan: Vec<f32>,
    orders: Vec<u8>,
    patterns: Vec<Vec<S3mCell>>, // each pattern has 64 * self.channels cells
    samples: Vec<S3mSample>,
    global_volume: u8,
    initial_speed: u32,
    initial_tempo: u32,
    master_volume: f32,
    stereo: bool,
}

impl S3mModule {
    /// Parse a Scream Tracker 3 (`.s3m`) binary module with full bounds checking.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 96 {
            return Err("S3M file shorter than 96-byte header".to_string());
        }
        if bytes.len() > MAX_TRACKER_FILE_BYTES {
            return Err(format!("S3M file exceeds {} MiB limit", MAX_TRACKER_FILE_BYTES >> 20));
        }
        if &bytes[44..48] != b"SCRM" {
            return Err("S3M missing 'SCRM' signature at offset 44".to_string());
        }
        if bytes[29] != 0x10 {
            return Err(format!("S3M unsupported module type 0x{:02x}", bytes[29]));
        }

        let title = String::from_utf8_lossy(&bytes[0..28])
            .trim_end_matches('\0')
            .trim()
            .to_string();

        let ord_num = usize::from(read_u16_le(bytes, 32, "S3M header")?);
        let ins_num = usize::from(read_u16_le(bytes, 34, "S3M header")?);
        let pat_num = usize::from(read_u16_le(bytes, 36, "S3M header")?);
        let ffi = read_u16_le(bytes, 42, "S3M header")?;

        if ord_num == 0 || ord_num > MAX_ORDERS {
            return Err(format!("S3M invalid order count {ord_num}"));
        }
        if ins_num > MAX_INSTRUMENTS {
            return Err(format!("S3M invalid instrument count {ins_num}"));
        }
        if pat_num > MAX_PATTERNS {
            return Err(format!("S3M invalid pattern count {pat_num}"));
        }

        let global_volume = bytes[48].min(64);
        let initial_speed = u32::from(if bytes[49] == 0 { 6 } else { bytes[49] });
        let initial_tempo = u32::from(if bytes[50] < 32 { 125 } else { bytes[50] });
        let mv_byte = bytes[51];
        let stereo = (mv_byte & 0x80) != 0;
        let mv_raw = mv_byte & 0x7F;
        let master_volume = f32::from(if mv_raw == 0 { 48 } else { mv_raw.clamp(16, 127) }) / 64.0;
        let default_pan_flag = bytes[53];

        // Map active PCM channels (0..=15) into compact voice indices.
        let mut channel_map = [None; MAX_CHANNELS];
        let mut channel_pan = Vec::new();
        for (raw_ch, &setting) in bytes[64..96].iter().enumerate() {
            if setting & 0x80 != 0 || setting >= 16 {
                continue;
            }
            let idx = channel_pan.len();
            channel_map[raw_ch] = Some(idx);
            let default_p = if !stereo {
                0.5
            } else if setting < 8 {
                0.2
            } else {
                0.8
            };
            channel_pan.push(default_p);
        }
        let channels = channel_pan.len();
        if channels == 0 {
            return Err("S3M module defines zero active PCM channels".to_string());
        }

        let orders = read_slice(bytes, 96, ord_num, "S3M orders")?.to_vec();
        let ins_pp_offset = 96usize
            .checked_add(ord_num)
            .ok_or_else(|| "S3M order table offset overflow".to_string())?;
        let ins_pp_bytes = ins_num
            .checked_mul(2)
            .ok_or_else(|| "S3M instrument parapointer overflow".to_string())?;
        let pat_pp_offset = ins_pp_offset
            .checked_add(ins_pp_bytes)
            .ok_or_else(|| "S3M pattern parapointer offset overflow".to_string())?;
        let pat_pp_bytes = pat_num
            .checked_mul(2)
            .ok_or_else(|| "S3M pattern parapointer overflow".to_string())?;
        let pan_table_offset = pat_pp_offset
            .checked_add(pat_pp_bytes)
            .ok_or_else(|| "S3M pan table offset overflow".to_string())?;

        // Validate table slices exist within file.
        let _ = read_slice(bytes, ins_pp_offset, ins_pp_bytes, "S3M instrument parapointers")?;
        let _ = read_slice(bytes, pat_pp_offset, pat_pp_bytes, "S3M pattern parapointers")?;

        if default_pan_flag == 0xFC && stereo {
            let pan_slice = read_slice(bytes, pan_table_offset, MAX_CHANNELS, "S3M pan table")?;
            for (raw_ch, &p) in pan_slice.iter().enumerate() {
                if let Some(v_idx) = channel_map[raw_ch] {
                    if p & 0x20 != 0 {
                        channel_pan[v_idx] = f32::from(p & 0x0F) / 15.0;
                    }
                }
            }
        }

        // Parse instruments & PCM sample data.
        let signed_pcm = ffi == 1;
        let mut samples = Vec::with_capacity(ins_num);
        let mut total_frames = 0usize;
        for i in 0..ins_num {
            let pp = usize::from(read_u16_le(bytes, ins_pp_offset + i * 2, "S3M ins pp")?);
            if pp == 0 {
                samples.push(S3mSample::default());
                continue;
            }
            let off = pp
                .checked_mul(16)
                .ok_or_else(|| "S3M instrument offset overflow".to_string())?;
            let hdr = read_slice(bytes, off, 80, "S3M instrument header")?;
            let ins_type = hdr[0];
            if ins_type != 1 {
                // Empty slot or AdLib instrument — preserve index alignment as silent slot.
                samples.push(S3mSample::default());
                continue;
            }

            let memseg_hi = usize::from(hdr[13]);
            let memseg_lo = usize::from(u16::from_le_bytes([hdr[14], hdr[15]]));
            let sample_offset = ((memseg_hi << 16) | memseg_lo)
                .checked_mul(16)
                .ok_or_else(|| "S3M sample offset overflow".to_string())?;
            let length = read_u32_le(hdr, 16, "S3M sample len")? as usize;
            let loop_begin = read_u32_le(hdr, 20, "S3M loop begin")? as usize;
            let loop_end = read_u32_le(hdr, 24, "S3M loop end")? as usize;
            let volume = hdr[28].min(64);
            let pack = hdr[30];
            let flags = hdr[31];
            let c4spd = read_u32_le(hdr, 32, "S3M c4spd")?;
            let c4spd = if c4spd == 0 { 8363 } else { c4spd.clamp(1000, 192_000) };

            if pack != 0 {
                return Err(format!("S3M unsupported sample packing mode {pack}"));
            }
            if length > MAX_SINGLE_SAMPLE_FRAMES {
                return Err(format!("S3M sample {i} length {length} exceeds cap"));
            }
            total_frames = total_frames
                .checked_add(length)
                .ok_or_else(|| "S3M total sample count overflow".to_string())?;
            if total_frames > MAX_TOTAL_SAMPLE_FRAMES {
                return Err("S3M total decoded sample frames exceed memory budget".to_string());
            }

            let is_stereo = (flags & 0x02) != 0;
            let is_16bit = (flags & 0x04) != 0;
            let bytes_per_sample = if is_16bit { 2usize } else { 1usize };
            let channel_bytes = length
                .checked_mul(bytes_per_sample)
                .ok_or_else(|| "S3M sample byte size overflow".to_string())?;
            let total_sample_bytes = if is_stereo {
                channel_bytes
                    .checked_mul(2)
                    .ok_or_else(|| "S3M stereo sample size overflow".to_string())?
            } else {
                channel_bytes
            };

            let mut pcm = Vec::with_capacity(length);
            if length > 0 {
                let raw = read_slice(bytes, sample_offset, total_sample_bytes, "S3M sample data")?;
                let decode_frame = |slice: &[u8], idx: usize| -> i16 {
                    if is_16bit {
                        let lo = slice[idx * 2];
                        let hi = slice[idx * 2 + 1];
                        if signed_pcm {
                            i16::from_le_bytes([lo, hi])
                        } else {
                            (u16::from_le_bytes([lo, hi]) ^ 0x8000) as i16
                        }
                    } else {
                        let b = slice[idx];
                        if signed_pcm {
                            i16::from(b as i8) << 8
                        } else {
                            i16::from((b ^ 0x80) as i8) << 8
                        }
                    }
                };
                if is_stereo {
                    let left = &raw[..channel_bytes];
                    let right = &raw[channel_bytes..];
                    for idx in 0..length {
                        let l = i32::from(decode_frame(left, idx));
                        let r = i32::from(decode_frame(right, idx));
                        pcm.push(((l + r) / 2) as i16);
                    }
                } else {
                    for idx in 0..length {
                        pcm.push(decode_frame(raw, idx));
                    }
                }
            }

            let clamped_end = loop_end.min(pcm.len());
            let clamped_start = loop_begin.min(clamped_end);
            let loop_on = (flags & 0x01) != 0 && clamped_end > clamped_start;

            samples.push(S3mSample {
                data: pcm,
                volume,
                c4spd,
                loop_on,
                loop_start: clamped_start,
                loop_end: clamped_end,
            });
        }

        // Unpack patterns (64 rows x active channels).
        let cells_per_pattern = 64usize
            .checked_mul(channels)
            .ok_or_else(|| "S3M pattern cell overflow".to_string())?;
        let mut patterns = Vec::with_capacity(pat_num);
        for p in 0..pat_num {
            let pp = usize::from(read_u16_le(bytes, pat_pp_offset + p * 2, "S3M pat pp")?);
            let mut pat = vec![S3mCell::default(); cells_per_pattern];
            if pp == 0 {
                patterns.push(pat);
                continue;
            }
            let off = pp
                .checked_mul(16)
                .ok_or_else(|| "S3M pattern offset overflow".to_string())?;
            let packed_len = usize::from(read_u16_le(bytes, off, "S3M pattern length")?);
            let data_len = packed_len.saturating_sub(2);
            let data = read_slice(bytes, off + 2, data_len, "S3M pattern payload")?;

            let mut row = 0usize;
            let mut pos = 0usize;
            while row < 64 && pos < data.len() {
                let what = data[pos];
                pos += 1;
                if what == 0 {
                    row += 1;
                    continue;
                }
                let raw_ch = usize::from(what & 0x1F);
                let mut note = 255u8;
                let mut instrument = 0u8;
                let mut volume = 255u8;
                let mut command = 0u8;
                let mut info = 0u8;

                if what & 0x20 != 0 {
                    note = read_u8(data, pos, "S3M packed note")?;
                    instrument = read_u8(data, pos + 1, "S3M packed instrument")?;
                    pos += 2;
                }
                if what & 0x40 != 0 {
                    volume = read_u8(data, pos, "S3M packed volume")?;
                    pos += 1;
                }
                if what & 0x80 != 0 {
                    command = read_u8(data, pos, "S3M packed command")?;
                    info = read_u8(data, pos + 1, "S3M packed info")?;
                    pos += 2;
                }
                if let Some(v_ch) = channel_map[raw_ch] {
                    pat[row * channels + v_ch] = S3mCell {
                        note,
                        instrument,
                        volume,
                        command,
                        info,
                    };
                }
            }
            patterns.push(pat);
        }

        Ok(Self {
            title,
            channels,
            channel_map,
            channel_pan,
            orders,
            patterns,
            samples,
            global_volume,
            initial_speed,
            initial_tempo,
            master_volume,
            stereo,
        })
    }

    /// Estimate linear playback duration in seconds.
    pub fn estimated_duration_secs(&self) -> f64 {
        let mut speed = self.initial_speed.max(1);
        let mut tempo = self.initial_tempo.clamp(32, 255);
        let mut total_secs = 0.0f64;
        let mut order_idx = 0usize;
        let mut start_row = 0usize;
        let mut safety_rows = 0usize;

        while order_idx < self.orders.len() && safety_rows < 32_768 {
            let ord = self.orders[order_idx];
            if ord == 0xFF {
                break;
            }
            if ord == 0xFE {
                order_idx += 1;
                start_row = 0;
                continue;
            }
            let Some(pat) = self.patterns.get(usize::from(ord)) else {
                break;
            };
            let mut next_order = order_idx + 1;
            let mut next_row = 0usize;
            for row in start_row..64 {
                safety_rows += 1;
                let mut broke = false;
                for ch in 0..self.channels {
                    let cell = pat[row * self.channels + ch];
                    match cell.command {
                        1 if cell.info > 0 => speed = u32::from(cell.info), // Axx
                        2 => {
                            // Bxx
                            let target = usize::from(cell.info);
                            if target > order_idx {
                                next_order = target;
                            } else {
                                next_order = self.orders.len();
                            }
                            next_row = 0;
                            broke = true;
                        }
                        3 => {
                            // Cxx
                            let bcd = usize::from(cell.info >> 4) * 10 + usize::from(cell.info & 0x0F);
                            next_row = bcd.min(63);
                            broke = true;
                        }
                        20 if cell.info >= 32 => tempo = u32::from(cell.info), // Txx
                        _ => {}
                    }
                }
                let tick_secs = 2.5 / f64::from(tempo.max(32));
                total_secs += tick_secs * f64::from(speed.max(1));
                if broke {
                    break;
                }
            }
            order_idx = next_order;
            start_row = next_row;
        }
        total_secs
    }

    #[inline]
    pub fn mapped_channels(&self) -> usize {
        self.channel_map.iter().filter(|m| m.is_some()).count()
    }
}

#[derive(Debug, Clone)]
struct S3mVoice {
    sample_idx: Option<usize>,
    pos: f64,
    active: bool,
    period: f64,
    target_period: f64,
    volume: i32,
    pan: f32,
    command: u8,
    info: u8,
    last_vol_slide: u8,
    last_porta: u8,
    last_tone_porta: u8,
    last_vibrato: u8,
    vibrato_phase: u8,
    vibrato_delta: f64,
    arp_semitones: f64,
    delay_cell: Option<S3mCell>,
    delay_tick: u32,
}

impl S3mVoice {
    fn new(pan: f32) -> Self {
        Self {
            sample_idx: None,
            pos: 0.0,
            active: false,
            period: 0.0,
            target_period: 0.0,
            volume: 0,
            pan,
            command: 0,
            info: 0,
            last_vol_slide: 0,
            last_porta: 0,
            last_tone_porta: 0,
            last_vibrato: 0,
            vibrato_phase: 0,
            vibrato_delta: 0.0,
            arp_semitones: 0.0,
            delay_cell: None,
            delay_tick: 0,
        }
    }
}

/// Real-time Scream Tracker 3 (`.s3m`) stereo synthesizer (`f32` PCM @ 44.1 kHz).
#[derive(Debug, Clone)]
pub struct S3mSource {
    module: Arc<S3mModule>,
    voices: Vec<S3mVoice>,
    order_idx: usize,
    row_idx: usize,
    tick_idx: u32,
    speed: u32,
    tempo: u32,
    global_volume: i32,
    samples_per_tick: usize,
    tick_sample_pos: usize,
    repeating: bool,
    finished: bool,
    duration_secs: f64,
    #[cfg(feature = "audio")]
    pending_right: Option<f32>,
}

impl S3mSource {
    pub fn new(module: Arc<S3mModule>, repeating: bool) -> Self {
        let duration_secs = module.estimated_duration_secs();
        let voices = module
            .channel_pan
            .iter()
            .copied()
            .map(S3mVoice::new)
            .collect();
        let speed = module.initial_speed.max(1);
        let tempo = module.initial_tempo.clamp(32, 255);
        let global_volume = i32::from(module.global_volume.min(64));
        let samples_per_tick = Self::tick_samples(tempo);
        let mut src = Self {
            module,
            voices,
            order_idx: 0,
            row_idx: 0,
            tick_idx: 0,
            speed,
            tempo,
            global_volume,
            samples_per_tick,
            tick_sample_pos: 0,
            repeating,
            finished: false,
            duration_secs,
            #[cfg(feature = "audio")]
            pending_right: None,
        };
        src.trigger_current_row();
        src
    }

    #[inline]
    fn tick_samples(tempo: u32) -> usize {
        (((TRACKER_SAMPLE_RATE as f64) * 2.5) / f64::from(tempo.max(32)))
            .round()
            .max(1.0) as usize
    }

    #[inline]
    fn s3m_note_period(note: u8, c4spd: u32) -> Option<f64> {
        if note >= 254 {
            return None;
        }
        let octave = i32::from(note >> 4);
        let semi = usize::from(note & 0x0F);
        if semi >= 12 || octave > 9 {
            return None;
        }
        let period =
            (8363.0 * 16.0 * ST3_OCTAVE_PERIODS[semi]) / (2.0f64.powi(octave) * f64::from(c4spd.max(1)));
        Some(period.clamp(56.0, 27_392.0))
    }

    pub fn total_duration_secs(&self) -> f64 {
        self.duration_secs
    }

    pub fn seek_seconds(&mut self, seconds: f64) {
        if !seconds.is_finite() || seconds <= 0.0 {
            return;
        }
        let target_frames = (seconds * f64::from(TRACKER_SAMPLE_RATE)).round() as usize;
        for _ in 0..target_frames {
            if self.next_stereo_frame().is_none() {
                break;
            }
        }
    }

    pub fn render_stereo_frames(&mut self, frames: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames.saturating_mul(2));
        for _ in 0..frames {
            let Some((l, r)) = self.next_stereo_frame() else {
                break;
            };
            out.push(l);
            out.push(r);
        }
        out
    }

    fn resolve_valid_order(&mut self) -> Option<usize> {
        for _ in 0..=self.module.orders.len() {
            if self.order_idx >= self.module.orders.len() {
                if self.repeating && !self.module.orders.is_empty() {
                    self.order_idx = 0;
                    self.row_idx = 0;
                } else {
                    self.finished = true;
                    return None;
                }
            }
            let ord = self.module.orders[self.order_idx];
            if ord == 0xFF {
                if self.repeating && self.order_idx > 0 {
                    self.order_idx = 0;
                    self.row_idx = 0;
                    continue;
                } else {
                    self.finished = true;
                    return None;
                }
            }
            if ord == 0xFE {
                self.order_idx += 1;
                self.row_idx = 0;
                continue;
            }
            let pat_idx = usize::from(ord);
            if pat_idx < self.module.patterns.len() {
                return Some(pat_idx);
            }
            self.finished = true;
            return None;
        }
        self.finished = true;
        None
    }

    fn apply_cell_trigger(&mut self, ch: usize, cell: S3mCell) {
        let v = &mut self.voices[ch];
        v.vibrato_delta = 0.0;
        v.arp_semitones = 0.0;

        if cell.instrument > 0 {
            let sidx = usize::from(cell.instrument - 1);
            if sidx < self.module.samples.len() {
                v.sample_idx = Some(sidx);
                v.volume = i32::from(self.module.samples[sidx].volume);
            }
        }

        let is_tone_porta = matches!(cell.command, 7 | 12); // G or L
        if cell.note == 254 {
            v.active = false;
            v.volume = 0;
        } else if cell.note < 254 {
            if let Some(sidx) = v.sample_idx {
                let c4spd = self.module.samples[sidx].c4spd;
                if let Some(per) = Self::s3m_note_period(cell.note, c4spd) {
                    if is_tone_porta && v.active && v.period > 0.0 {
                        v.target_period = per;
                    } else {
                        v.period = per;
                        v.target_period = per;
                        v.pos = if cell.command == 15 {
                            f64::from(cell.info) * 256.0
                        } else {
                            0.0
                        };
                        v.active = !self.module.samples[sidx].data.is_empty();
                    }
                }
            }
        }

        if cell.volume <= 64 {
            v.volume = i32::from(cell.volume);
        }

        v.command = cell.command;
        v.info = cell.info;

        match cell.command {
            1 if cell.info > 0 => {
                // Axx: Set speed
                self.speed = u32::from(cell.info);
            }
            4 => {
                // Dxy: Volume slide (tick 0 handles fine slides)
                if cell.info != 0 {
                    v.last_vol_slide = cell.info;
                }
                let val = v.last_vol_slide;
                let x = val >> 4;
                let y = val & 0x0F;
                if y == 0x0F && x > 0 {
                    v.volume = (v.volume + i32::from(x)).clamp(0, 64);
                } else if x == 0x0F && y > 0 {
                    v.volume = (v.volume - i32::from(y)).clamp(0, 64);
                }
            }
            5 => {
                // Exx: Portamento down
                if cell.info != 0 {
                    v.last_porta = cell.info;
                }
                let val = v.last_porta;
                if v.period > 0.0 {
                    if val >= 0xF0 {
                        v.period = (v.period + f64::from(val & 0x0F) * 4.0).min(27_392.0);
                    } else if val >= 0xE0 {
                        v.period = (v.period + f64::from(val & 0x0F)).min(27_392.0);
                    }
                }
            }
            6 => {
                // Fxx: Portamento up
                if cell.info != 0 {
                    v.last_porta = cell.info;
                }
                let val = v.last_porta;
                if v.period > 0.0 {
                    if val >= 0xF0 {
                        v.period = (v.period - f64::from(val & 0x0F) * 4.0).max(56.0);
                    } else if val >= 0xE0 {
                        v.period = (v.period - f64::from(val & 0x0F)).max(56.0);
                    }
                }
            }
            7 if cell.info != 0 => {
                v.last_tone_porta = cell.info;
            }
            8 if cell.info != 0 => {
                v.last_vibrato = cell.info;
            }
            11 | 12 if cell.info != 0 => {
                v.last_vol_slide = cell.info;
            }
            19 => {
                // Sxy: Extended commands
                let sub = cell.info >> 4;
                let arg = cell.info & 0x0F;
                if sub == 0x8 && self.module.stereo {
                    v.pan = f32::from(arg) / 15.0;
                }
            }
            20 if cell.info >= 32 => {
                // Txx: Set tempo/BPM
                self.tempo = u32::from(cell.info);
                self.samples_per_tick = Self::tick_samples(self.tempo);
            }
            22 => {
                // Vxx: Global volume
                self.global_volume = i32::from(cell.info.min(64));
            }
            24 if self.module.stereo => {
                // Xxx: Set panning
                if cell.info <= 0x80 {
                    v.pan = f32::from(cell.info) / 128.0;
                } else if cell.info == 0xA4 {
                    v.pan = 0.5;
                }
            }
            _ => {}
        }
    }

    fn trigger_current_row(&mut self) {
        let Some(pat_idx) = self.resolve_valid_order() else {
            return;
        };
        let num_ch = self.module.channels;
        let row_base = self.row_idx * num_ch;
        for ch in 0..num_ch {
            let cell = self.module.patterns[pat_idx][row_base + ch];
            // Handle SDx note delay.
            if cell.command == 19 && (cell.info >> 4) == 0xD && (cell.info & 0x0F) > 0 {
                let v = &mut self.voices[ch];
                v.delay_cell = Some(cell);
                v.delay_tick = u32::from(cell.info & 0x0F);
                v.command = cell.command;
                v.info = cell.info;
                continue;
            }
            self.voices[ch].delay_cell = None;
            self.apply_cell_trigger(ch, cell);
        }
    }

    fn advance_tick(&mut self) {
        self.tick_idx += 1;
        if self.tick_idx >= self.speed.max(1) {
            self.tick_idx = 0;
            let mut jump_order: Option<usize> = None;
            let mut break_row: Option<usize> = None;
            for v in &self.voices {
                match v.command {
                    2 => jump_order = Some(usize::from(v.info)), // Bxx
                    3 => {
                        // Cxx
                        let bcd = usize::from(v.info >> 4) * 10 + usize::from(v.info & 0x0F);
                        break_row = Some(bcd.min(63));
                    }
                    _ => {}
                }
            }
            if let Some(target_order) = jump_order {
                if !self.repeating && target_order <= self.order_idx {
                    self.finished = true;
                    return;
                }
                self.order_idx = target_order;
                self.row_idx = break_row.unwrap_or(0);
            } else if let Some(target_row) = break_row {
                self.order_idx += 1;
                self.row_idx = target_row;
            } else {
                self.row_idx += 1;
                if self.row_idx >= 64 {
                    self.row_idx = 0;
                    self.order_idx += 1;
                }
            }
            self.trigger_current_row();
            return;
        }

        let tick = self.tick_idx;
        let num_ch = self.voices.len();
        for ch in 0..num_ch {
            if let Some(delayed) = self.voices[ch].delay_cell {
                if tick == self.voices[ch].delay_tick {
                    self.voices[ch].delay_cell = None;
                    self.apply_cell_trigger(ch, delayed);
                    continue;
                }
            }

            let v = &mut self.voices[ch];
            v.vibrato_delta = 0.0;
            v.arp_semitones = 0.0;

            let apply_vol_slide = |v: &mut S3mVoice| {
                let val = v.last_vol_slide;
                let x = val >> 4;
                let y = val & 0x0F;
                if x == 0 {
                    v.volume = (v.volume - i32::from(y)).clamp(0, 64);
                } else if y == 0 {
                    v.volume = (v.volume + i32::from(x)).clamp(0, 64);
                }
            };
            let apply_tone_porta = |v: &mut S3mVoice| {
                if v.period > 0.0 && v.target_period > 0.0 {
                    let step = f64::from(v.last_tone_porta) * 4.0;
                    if v.period < v.target_period {
                        v.period = (v.period + step).min(v.target_period);
                    } else if v.period > v.target_period {
                        v.period = (v.period - step).max(v.target_period);
                    }
                }
            };
            let apply_vibrato = |v: &mut S3mVoice| {
                let speed = v.last_vibrato >> 4;
                let depth = f64::from(v.last_vibrato & 0x0F);
                v.vibrato_delta = sine_vibrato(v.vibrato_phase) * depth * 4.0;
                v.vibrato_phase = v.vibrato_phase.wrapping_add(speed);
            };

            match v.command {
                4 => apply_vol_slide(v),
                5 if v.last_porta < 0xE0 && v.period > 0.0 => {
                    v.period = (v.period + f64::from(v.last_porta) * 4.0).min(27_392.0);
                }
                6 if v.last_porta < 0xE0 && v.period > 0.0 => {
                    v.period = (v.period - f64::from(v.last_porta) * 4.0).max(56.0);
                }
                7 => apply_tone_porta(v),
                8 => apply_vibrato(v),
                10 if v.info != 0 => {
                    // Jxy: Arpeggio
                    let semi = match tick % 3 {
                        1 => f64::from(v.info >> 4),
                        2 => f64::from(v.info & 0x0F),
                        _ => 0.0,
                    };
                    v.arp_semitones = semi;
                }
                11 => {
                    apply_vibrato(v);
                    apply_vol_slide(v);
                }
                12 => {
                    apply_tone_porta(v);
                    apply_vol_slide(v);
                }
                19 => {
                    // SCx: Note cut
                    if (v.info >> 4) == 0xC && tick == u32::from(v.info & 0x0F) {
                        v.volume = 0;
                        v.active = false;
                    }
                }
                20 if v.info < 0x20 => {
                    // T0x / T1x tempo slide
                    if v.info < 0x10 {
                        self.tempo = self.tempo.saturating_sub(u32::from(v.info & 0x0F)).max(32);
                    } else {
                        self.tempo = self.tempo.saturating_add(u32::from(v.info & 0x0F)).min(255);
                    }
                    self.samples_per_tick = Self::tick_samples(self.tempo);
                }
                _ => {}
            }
        }
    }

    pub fn next_stereo_frame(&mut self) -> Option<(f32, f32)> {
        if self.finished {
            return None;
        }
        if self.tick_sample_pos >= self.samples_per_tick {
            self.tick_sample_pos = 0;
            self.advance_tick();
            if self.finished {
                return None;
            }
        }
        self.tick_sample_pos += 1;

        let mut left = 0.0f32;
        let mut right = 0.0f32;
        let gvol = (self.global_volume as f32 / 64.0) * self.module.master_volume;
        let norm = gvol / ((self.module.channels.max(1) as f32).sqrt() * 1.4);

        for v in &mut self.voices {
            if !v.active || v.volume <= 0 || v.period <= 0.0 {
                continue;
            }
            let Some(sidx) = v.sample_idx else {
                continue;
            };
            let sample = &self.module.samples[sidx];
            if sample.data.is_empty() {
                v.active = false;
                continue;
            }
            let loop_mode = if sample.loop_on {
                LoopMode::Forward
            } else {
                LoopMode::None
            };
            if v.pos >= sample.data.len() as f64 {
                if sample.loop_on {
                    let loop_len = (sample.loop_end - sample.loop_start) as f64;
                    v.pos = sample.loop_start as f64 + (v.pos - sample.loop_start as f64) % loop_len;
                } else {
                    v.active = false;
                    continue;
                }
            }

            let s = sample_linear_i16(&sample.data, v.pos, loop_mode, sample.loop_start, sample.loop_end);
            let amp = s * (v.volume as f32 / 64.0) * norm;
            let pan = v.pan.clamp(0.0, 1.0);
            left += amp * (1.0 - pan).sqrt();
            right += amp * pan.sqrt();

            let eff_period = (v.period + v.vibrato_delta).clamp(56.0, 27_392.0);
            let hz = (14_317_056.0 / eff_period) * 2.0f64.powf(v.arp_semitones / 12.0);
            let step = (hz / f64::from(TRACKER_SAMPLE_RATE)).clamp(0.0, 64.0);
            v.pos += step;
            if sample.loop_on && v.pos >= sample.loop_end as f64 {
                let loop_len = (sample.loop_end - sample.loop_start) as f64;
                v.pos = sample.loop_start as f64 + (v.pos - sample.loop_end as f64) % loop_len;
            }
        }

        let out_l = if left.is_finite() { left.clamp(-1.0, 1.0) } else { 0.0 };
        let out_r = if right.is_finite() { right.clamp(-1.0, 1.0) } else { 0.0 };
        Some((out_l, out_r))
    }
}

#[cfg(feature = "audio")]
impl Iterator for S3mSource {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(r) = self.pending_right.take() {
            return Some(r);
        }
        let (l, r) = self.next_stereo_frame()?;
        self.pending_right = Some(r);
        Some(l)
    }
}

#[cfg(feature = "audio")]
impl rodio::Source for S3mSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        2
    }

    fn sample_rate(&self) -> u32 {
        TRACKER_SAMPLE_RATE
    }

    fn total_duration(&self) -> Option<Duration> {
        if self.duration_secs > 0.0 {
            Some(Duration::from_secs_f64(self.duration_secs))
        } else {
            None
        }
    }
}

// ── FastTracker 2 (.xm) ──────────────────────────────────────────────────────

#[derive(Debug, Clone, Default)]
struct XmEnvelope {
    points: Vec<(u16, u16)>,
    sustain_idx: usize,
    loop_start: usize,
    loop_end: usize,
    enabled: bool,
    sustain: bool,
    loop_on: bool,
}

impl XmEnvelope {
    fn eval(&self, tick: u32) -> f32 {
        if !self.enabled || self.points.is_empty() {
            return 64.0;
        }
        if self.points.len() == 1 || tick <= u32::from(self.points[0].0) {
            return f32::from(self.points[0].1.min(64));
        }
        for pair in self.points.windows(2) {
            let (t0, v0) = (u32::from(pair[0].0), f32::from(pair[0].1.min(64)));
            let (t1, v1) = (u32::from(pair[1].0), f32::from(pair[1].1.min(64)));
            if tick <= t1 {
                if t1 <= t0 {
                    return v1;
                }
                let frac = (tick - t0) as f32 / (t1 - t0) as f32;
                return v0 + (v1 - v0) * frac;
            }
        }
        f32::from(self.points.last().unwrap().1.min(64))
    }

    fn advance_tick(&self, tick: u32, key_off: bool) -> u32 {
        if !self.enabled || self.points.is_empty() {
            return tick;
        }
        let sustain_tick = self
            .points
            .get(self.sustain_idx)
            .map_or(u32::MAX, |p| u32::from(p.0));
        if self.sustain && !key_off && tick == sustain_tick {
            return tick;
        }
        let mut next = tick.saturating_add(1);
        if self.loop_on && self.loop_end > self.loop_start {
            if let (Some(ls), Some(le)) = (self.points.get(self.loop_start), self.points.get(self.loop_end)) {
                if next >= u32::from(le.0) {
                    next = u32::from(ls.0);
                }
            }
        }
        next
    }
}

#[derive(Debug, Clone)]
struct XmSample {
    data: Vec<i16>,
    loop_mode: LoopMode,
    loop_start: usize,
    loop_end: usize,
    volume: u8,
    finetune: i8,
    panning: u8,
    relative_note: i8,
}

#[derive(Debug, Clone)]
struct XmInstrument {
    sample_map: [u8; 96],
    samples: Vec<XmSample>,
    vol_env: XmEnvelope,
    pan_env: XmEnvelope,
    volume_fadeout: u16,
}

impl Default for XmInstrument {
    fn default() -> Self {
        Self {
            sample_map: [0; 96],
            samples: Vec::new(),
            vol_env: XmEnvelope::default(),
            pan_env: XmEnvelope::default(),
            volume_fadeout: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct XmCell {
    note: u8,       // 0 = none, 1..=96 = C-0..B-7, 97 = key off
    instrument: u8, // 0 = none, 1..=128
    volume: u8,     // 0 = none, 0x10..=0x50 set vol, 0x60..=0xFF effects
    effect: u8,     // 0..=35
    param: u8,
}

#[derive(Debug, Clone)]
struct XmPattern {
    rows: usize,
    cells: Vec<XmCell>, // rows * channels
}

#[derive(Debug, Clone)]
pub struct XmModule {
    pub title: String,
    pub channels: usize,
    song_length: usize,
    restart_pos: usize,
    linear_freq: bool,
    default_speed: u32,
    default_bpm: u32,
    orders: Vec<u8>,
    patterns: Vec<XmPattern>,
    instruments: Vec<XmInstrument>,
}

impl XmModule {
    /// Parse a FastTracker 2 (`.xm`) module with strict bounds & memory caps.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 80 {
            return Err("XM file shorter than 80-byte header".to_string());
        }
        if bytes.len() > MAX_TRACKER_FILE_BYTES {
            return Err(format!("XM file exceeds {} MiB limit", MAX_TRACKER_FILE_BYTES >> 20));
        }
        if !is_xm_bytes(bytes) {
            return Err("XM missing 'Extended Module: ' header signature".to_string());
        }
        let version = read_u16_le(bytes, 58, "XM version")?;
        if !(0x0102..=0x01FF).contains(&version) {
            return Err(format!("XM unsupported format version 0x{version:04x}"));
        }

        let title = String::from_utf8_lossy(&bytes[17..37])
            .trim_end_matches('\0')
            .trim()
            .to_string();

        let header_size = read_u32_le(bytes, 60, "XM header_size")? as usize;
        if header_size < 20 {
            return Err(format!("XM invalid header size {header_size}"));
        }
        let pattern_start = 60usize
            .checked_add(header_size)
            .ok_or_else(|| "XM header_size overflow".to_string())?;
        if pattern_start > bytes.len() {
            return Err("XM truncated inside main header".to_string());
        }

        let song_length = usize::from(read_u16_le(bytes, 64, "XM song_length")?);
        let restart_pos = usize::from(read_u16_le(bytes, 66, "XM restart_pos")?);
        let num_channels = usize::from(read_u16_le(bytes, 68, "XM channels")?);
        let num_patterns = usize::from(read_u16_le(bytes, 70, "XM patterns")?);
        let num_instruments = usize::from(read_u16_le(bytes, 72, "XM instruments")?);
        let flags = read_u16_le(bytes, 74, "XM flags")?;
        let default_speed = u32::from(read_u16_le(bytes, 76, "XM default_tempo")?);
        let default_bpm = u32::from(read_u16_le(bytes, 78, "XM default_bpm")?);

        if num_channels == 0 || num_channels > MAX_CHANNELS {
            return Err(format!("XM invalid channel count {num_channels}"));
        }
        if song_length == 0 || song_length > MAX_ORDERS {
            return Err(format!("XM invalid song length {song_length}"));
        }
        if num_patterns > MAX_PATTERNS {
            return Err(format!("XM invalid pattern count {num_patterns}"));
        }
        if num_instruments > MAX_INSTRUMENTS {
            return Err(format!("XM invalid instrument count {num_instruments}"));
        }

        let order_table_len = (pattern_start - 80).min(MAX_ORDERS);
        if order_table_len == 0 {
            return Err("XM missing pattern order table".to_string());
        }
        let orders = bytes[80..80 + order_table_len].to_vec();
        let song_length = song_length.min(orders.len());
        let restart_pos = restart_pos.min(song_length.saturating_sub(1));

        // Parse patterns sequentially.
        let mut cursor = pattern_start;
        let mut patterns = Vec::with_capacity(num_patterns);
        for p in 0..num_patterns {
            let pat_hdr_len = read_u32_le(bytes, cursor, "XM pattern header len")? as usize;
            if pat_hdr_len < 9 {
                return Err(format!("XM pattern {p} header size {pat_hdr_len} < 9"));
            }
            let pat_data_start = cursor
                .checked_add(pat_hdr_len)
                .ok_or_else(|| "XM pattern header overflow".to_string())?;
            if pat_data_start > bytes.len() {
                return Err(format!("XM truncated inside pattern {p} header"));
            }
            let rows = usize::from(read_u16_le(bytes, cursor + 5, "XM pattern rows")?);
            let packed_size = usize::from(read_u16_le(bytes, cursor + 7, "XM pattern packed size")?);
            if rows == 0 || rows > MAX_ROWS_PER_PATTERN {
                return Err(format!("XM pattern {p} invalid row count {rows}"));
            }
            let packed = read_slice(bytes, pat_data_start, packed_size, "XM pattern data")?;
            let cell_count = rows
                .checked_mul(num_channels)
                .ok_or_else(|| "XM pattern cell count overflow".to_string())?;
            let mut cells = vec![XmCell::default(); cell_count];

            if packed_size > 0 {
                let mut pos = 0usize;
                for cell in &mut cells {
                    if pos >= packed.len() {
                        break;
                    }
                    let first = packed[pos];
                    pos += 1;
                    if first & 0x80 != 0 {
                        if first & 0x01 != 0 {
                            cell.note = read_u8(packed, pos, "XM note")?;
                            pos += 1;
                        }
                        if first & 0x02 != 0 {
                            cell.instrument = read_u8(packed, pos, "XM instrument")?;
                            pos += 1;
                        }
                        if first & 0x04 != 0 {
                            cell.volume = read_u8(packed, pos, "XM volume")?;
                            pos += 1;
                        }
                        if first & 0x08 != 0 {
                            cell.effect = read_u8(packed, pos, "XM effect")?;
                            pos += 1;
                        }
                        if first & 0x10 != 0 {
                            cell.param = read_u8(packed, pos, "XM param")?;
                            pos += 1;
                        }
                    } else {
                        cell.note = first;
                        cell.instrument = read_u8(packed, pos, "XM unpacked ins")?;
                        cell.volume = read_u8(packed, pos + 1, "XM unpacked vol")?;
                        cell.effect = read_u8(packed, pos + 2, "XM unpacked fx")?;
                        cell.param = read_u8(packed, pos + 3, "XM unpacked param")?;
                        pos += 4;
                    }
                }
            }

            patterns.push(XmPattern { rows, cells });
            cursor = pat_data_start + packed_size;
        }

        // Parse instruments and their delta-encoded 8-bit/16-bit samples.
        let mut instruments = Vec::with_capacity(num_instruments);
        let mut total_frames = 0usize;
        for ins_idx in 0..num_instruments {
            if cursor >= bytes.len() {
                return Err(format!("XM truncated before instrument {ins_idx}"));
            }
            let ins_hdr_size = read_u32_le(bytes, cursor, "XM instrument header size")? as usize;
            if ins_hdr_size < 4 {
                return Err(format!("XM instrument {ins_idx} invalid header size {ins_hdr_size}"));
            }
            let ins_hdr = read_slice(bytes, cursor, ins_hdr_size, "XM instrument header")?;
            let num_samples = if ins_hdr_size >= 29 {
                usize::from(read_u16_le(ins_hdr, 27, "XM num_samples")?)
            } else {
                0
            };
            if num_samples > MAX_SAMPLES_PER_INSTRUMENT {
                return Err(format!(
                    "XM instrument {ins_idx} sample count {num_samples} exceeds cap"
                ));
            }

            let mut inst = XmInstrument::default();
            let mut sample_hdr_size = 40usize;
            if num_samples > 0 {
                if ins_hdr_size < 33 {
                    return Err(format!(
                        "XM instrument {ins_idx} has {num_samples} samples but short header ({ins_hdr_size})"
                    ));
                }
                sample_hdr_size = read_u32_le(ins_hdr, 29, "XM sample_header_size")? as usize;
                if sample_hdr_size < 40 {
                    return Err(format!(
                        "XM instrument {ins_idx} invalid sample header size {sample_hdr_size}"
                    ));
                }
                if ins_hdr_size >= 129 {
                    inst.sample_map.copy_from_slice(&ins_hdr[33..129]);
                }
                if ins_hdr_size >= 241 {
                    let vol_pts = usize::from(ins_hdr[225].min(12));
                    let pan_pts = usize::from(ins_hdr[226].min(12));
                    let mut v_points = Vec::with_capacity(vol_pts);
                    for k in 0..vol_pts {
                        let t = read_u16_le(ins_hdr, 129 + k * 4, "XM vol env tick")?;
                        let v = read_u16_le(ins_hdr, 129 + k * 4 + 2, "XM vol env val")?;
                        v_points.push((t, v));
                    }
                    let mut p_points = Vec::with_capacity(pan_pts);
                    for k in 0..pan_pts {
                        let t = read_u16_le(ins_hdr, 177 + k * 4, "XM pan env tick")?;
                        let v = read_u16_le(ins_hdr, 177 + k * 4 + 2, "XM pan env val")?;
                        p_points.push((t, v));
                    }
                    let vol_type = ins_hdr[233];
                    let pan_type = ins_hdr[234];
                    inst.vol_env = XmEnvelope {
                        points: v_points,
                        sustain_idx: usize::from(ins_hdr[227]),
                        loop_start: usize::from(ins_hdr[228]),
                        loop_end: usize::from(ins_hdr[229]),
                        enabled: (vol_type & 0x01) != 0 && vol_pts > 0,
                        sustain: (vol_type & 0x02) != 0,
                        loop_on: (vol_type & 0x04) != 0,
                    };
                    inst.pan_env = XmEnvelope {
                        points: p_points,
                        sustain_idx: usize::from(ins_hdr[230]),
                        loop_start: usize::from(ins_hdr[231]),
                        loop_end: usize::from(ins_hdr[232]),
                        enabled: (pan_type & 0x01) != 0 && pan_pts > 0,
                        sustain: (pan_type & 0x02) != 0,
                        loop_on: (pan_type & 0x04) != 0,
                    };
                    inst.volume_fadeout = read_u16_le(ins_hdr, 239, "XM fadeout")?;
                }
            }
            cursor += ins_hdr_size;

            if num_samples > 0 {
                struct RawSampleMeta {
                    byte_len: usize,
                    loop_start_bytes: usize,
                    loop_len_bytes: usize,
                    volume: u8,
                    finetune: i8,
                    type_flags: u8,
                    panning: u8,
                    relative_note: i8,
                    reserved: u8,
                }
                let mut metas = Vec::with_capacity(num_samples);
                for _ in 0..num_samples {
                    let sh = read_slice(bytes, cursor, sample_hdr_size, "XM sample header")?;
                    metas.push(RawSampleMeta {
                        byte_len: read_u32_le(sh, 0, "XM sample len")? as usize,
                        loop_start_bytes: read_u32_le(sh, 4, "XM loop start")? as usize,
                        loop_len_bytes: read_u32_le(sh, 8, "XM loop len")? as usize,
                        volume: sh[12].min(64),
                        finetune: sh[13] as i8,
                        type_flags: sh[14],
                        panning: sh[15],
                        relative_note: sh[16] as i8,
                        reserved: sh[17],
                    });
                    cursor += sample_hdr_size;
                }

                for meta in metas {
                    if meta.reserved == 0xAD {
                        return Err("XM ADPCM-compressed samples are not supported".to_string());
                    }
                    let is_16bit = (meta.type_flags & 0x10) != 0;
                    if is_16bit && meta.byte_len % 2 != 0 {
                        return Err("XM 16-bit sample has odd byte length".to_string());
                    }
                    let frames = if is_16bit {
                        meta.byte_len / 2
                    } else {
                        meta.byte_len
                    };
                    if frames > MAX_SINGLE_SAMPLE_FRAMES {
                        return Err(format!("XM sample frame count {frames} exceeds cap"));
                    }
                    total_frames = total_frames
                        .checked_add(frames)
                        .ok_or_else(|| "XM total sample frame count overflow".to_string())?;
                    if total_frames > MAX_TOTAL_SAMPLE_FRAMES {
                        return Err("XM total decoded sample frames exceed memory budget".to_string());
                    }

                    let raw = read_slice(bytes, cursor, meta.byte_len, "XM sample payload")?;
                    cursor += meta.byte_len;

                    let mut pcm = Vec::with_capacity(frames);
                    if is_16bit {
                        let mut acc: i16 = 0;
                        for pair in raw.chunks_exact(2) {
                            let delta = i16::from_le_bytes([pair[0], pair[1]]);
                            acc = acc.wrapping_add(delta);
                            pcm.push(acc);
                        }
                    } else {
                        let mut acc: i8 = 0;
                        for &b in raw {
                            acc = acc.wrapping_add(b as i8);
                            pcm.push(i16::from(acc) << 8);
                        }
                    }

                    let div = if is_16bit { 2 } else { 1 };
                    let ls = (meta.loop_start_bytes / div).min(pcm.len());
                    let ll = (meta.loop_len_bytes / div).min(pcm.len().saturating_sub(ls));
                    let le = ls + ll;
                    let loop_mode = if ll == 0 {
                        LoopMode::None
                    } else {
                        match meta.type_flags & 0x03 {
                            1 => LoopMode::Forward,
                            2 | 3 => LoopMode::PingPong,
                            _ => LoopMode::None,
                        }
                    };

                    inst.samples.push(XmSample {
                        data: pcm,
                        loop_mode,
                        loop_start: ls,
                        loop_end: le,
                        volume: meta.volume,
                        finetune: meta.finetune,
                        panning: meta.panning,
                        relative_note: meta.relative_note,
                    });
                }
            }

            instruments.push(inst);
        }

        Ok(Self {
            title,
            channels: num_channels,
            song_length,
            restart_pos,
            linear_freq: (flags & 0x01) != 0,
            default_speed: if default_speed == 0 { 6 } else { default_speed.min(31) },
            default_bpm: if default_bpm < 32 { 125 } else { default_bpm.min(255) },
            orders,
            patterns,
            instruments,
        })
    }

    /// Estimate linear playback duration in seconds.
    pub fn estimated_duration_secs(&self) -> f64 {
        let mut speed = self.default_speed.max(1);
        let mut bpm = self.default_bpm.clamp(32, 255);
        let mut total_secs = 0.0f64;
        let mut order_idx = 0usize;
        let mut start_row = 0usize;
        let mut safety_rows = 0usize;

        while order_idx < self.song_length && safety_rows < 32_768 {
            let pat_idx = usize::from(self.orders[order_idx]);
            let Some(pat) = self.patterns.get(pat_idx) else {
                break;
            };
            let mut next_order = order_idx + 1;
            let mut next_row = 0usize;
            for row in start_row..pat.rows {
                safety_rows += 1;
                let mut broke = false;
                for ch in 0..self.channels {
                    let cell = pat.cells[row * self.channels + ch];
                    match cell.effect {
                        0xB => {
                            let target = usize::from(cell.param);
                            if target > order_idx {
                                next_order = target;
                            } else {
                                next_order = self.song_length;
                            }
                            next_row = 0;
                            broke = true;
                        }
                        0xD => {
                            let bcd =
                                usize::from(cell.param >> 4) * 10 + usize::from(cell.param & 0x0F);
                            next_row = bcd;
                            broke = true;
                        }
                        0xF if cell.param > 0 => {
                            if cell.param < 32 {
                                speed = u32::from(cell.param);
                            } else {
                                bpm = u32::from(cell.param);
                            }
                        }
                        _ => {}
                    }
                }
                let tick_secs = 2.5 / f64::from(bpm.max(32));
                total_secs += tick_secs * f64::from(speed.max(1));
                if broke {
                    break;
                }
            }
            order_idx = next_order;
            start_row = next_row;
        }
        total_secs
    }
}

#[derive(Debug, Clone)]
struct XmVoice {
    inst_idx: Option<usize>,
    sample_idx: Option<usize>,
    pos: f64,
    forward: bool,
    active: bool,
    key_off: bool,
    period: f64,
    target_period: f64,
    volume: i32,
    pan: f32,
    vol_env_tick: u32,
    pan_env_tick: u32,
    fadeout_vol: i32, // 0..=65536
    volume_col: u8,
    effect: u8,
    param: u8,
    last_porta_up: u8,
    last_porta_down: u8,
    last_tone_porta: u8,
    last_vol_slide: u8,
    last_vibrato: u8,
    vibrato_phase: u8,
    vibrato_delta: f64,
    arp_semitones: f64,
    delay_cell: Option<XmCell>,
    delay_tick: u32,
}

impl Default for XmVoice {
    fn default() -> Self {
        Self {
            inst_idx: None,
            sample_idx: None,
            pos: 0.0,
            forward: true,
            active: false,
            key_off: false,
            period: 0.0,
            target_period: 0.0,
            volume: 0,
            pan: 0.5,
            vol_env_tick: 0,
            pan_env_tick: 0,
            fadeout_vol: 65_536,
            volume_col: 0,
            effect: 0,
            param: 0,
            last_porta_up: 0,
            last_porta_down: 0,
            last_tone_porta: 0,
            last_vol_slide: 0,
            last_vibrato: 0,
            vibrato_phase: 0,
            vibrato_delta: 0.0,
            arp_semitones: 0.0,
            delay_cell: None,
            delay_tick: 0,
        }
    }
}

/// Real-time FastTracker 2 (`.xm`) stereo synthesizer (`f32` PCM @ 44.1 kHz).
#[derive(Debug, Clone)]
pub struct XmSource {
    module: Arc<XmModule>,
    voices: Vec<XmVoice>,
    order_idx: usize,
    row_idx: usize,
    tick_idx: u32,
    speed: u32,
    bpm: u32,
    global_volume: i32,
    last_global_slide: u8,
    samples_per_tick: usize,
    tick_sample_pos: usize,
    repeating: bool,
    finished: bool,
    duration_secs: f64,
    #[cfg(feature = "audio")]
    pending_right: Option<f32>,
}

impl XmSource {
    pub fn new(module: Arc<XmModule>, repeating: bool) -> Self {
        let duration_secs = module.estimated_duration_secs();
        let channels = module.channels;
        let speed = module.default_speed.max(1);
        let bpm = module.default_bpm.clamp(32, 255);
        let samples_per_tick = Self::tick_samples(bpm);
        let mut src = Self {
            module,
            voices: vec![XmVoice::default(); channels],
            order_idx: 0,
            row_idx: 0,
            tick_idx: 0,
            speed,
            bpm,
            global_volume: 64,
            last_global_slide: 0,
            samples_per_tick,
            tick_sample_pos: 0,
            repeating,
            finished: false,
            duration_secs,
            #[cfg(feature = "audio")]
            pending_right: None,
        };
        src.trigger_current_row();
        src
    }

    #[inline]
    fn tick_samples(bpm: u32) -> usize {
        (((TRACKER_SAMPLE_RATE as f64) * 2.5) / f64::from(bpm.max(32)))
            .round()
            .max(1.0) as usize
    }

    #[inline]
    fn xm_note_period(&self, note: u8, sample: &XmSample) -> f64 {
        let real_note = (i32::from(note) - 1) + i32::from(sample.relative_note);
        let real_note = real_note.clamp(-36, 132);
        let ft = f64::from(sample.finetune);
        if self.module.linear_freq {
            (7680.0 - f64::from(real_note) * 64.0 - ft * 0.5).clamp(64.0, 12_000.0)
        } else {
            let semi = real_note.rem_euclid(12) as usize;
            let oct = real_note.div_euclid(12);
            let base = ST3_OCTAVE_PERIODS[semi] * 16.0 / 2.0f64.powi(oct);
            (base * 2.0f64.powf(-ft / (12.0 * 128.0))).clamp(56.0, 27_392.0)
        }
    }

    #[inline]
    fn xm_period_to_hz(&self, period: f64, arp_semitones: f64) -> f64 {
        if self.module.linear_freq {
            let p = (period - arp_semitones * 64.0).clamp(64.0, 12_000.0);
            8363.0 * 2.0f64.powf((4608.0 - p) / 768.0)
        } else {
            let p = period.clamp(56.0, 27_392.0);
            (14_317_056.0 / p) * 2.0f64.powf(arp_semitones / 12.0)
        }
    }

    pub fn total_duration_secs(&self) -> f64 {
        self.duration_secs
    }

    pub fn seek_seconds(&mut self, seconds: f64) {
        if !seconds.is_finite() || seconds <= 0.0 {
            return;
        }
        let target_frames = (seconds * f64::from(TRACKER_SAMPLE_RATE)).round() as usize;
        for _ in 0..target_frames {
            if self.next_stereo_frame().is_none() {
                break;
            }
        }
    }

    pub fn render_stereo_frames(&mut self, frames: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames.saturating_mul(2));
        for _ in 0..frames {
            let Some((l, r)) = self.next_stereo_frame() else {
                break;
            };
            out.push(l);
            out.push(r);
        }
        out
    }

    fn apply_key_off(inst: Option<&XmInstrument>, v: &mut XmVoice) {
        v.key_off = true;
        let has_vol_env = inst.is_some_and(|i| i.vol_env.enabled);
        if !has_vol_env {
            v.volume = 0;
        }
    }

    fn apply_cell_trigger(&mut self, ch: usize, cell: XmCell) {
        let linear = self.module.linear_freq;
        let is_tone_porta =
            matches!(cell.effect, 0x3 | 0x5) || (0xF0..=0xFF).contains(&cell.volume);

        // Resolve instrument change first.
        if cell.instrument > 0 {
            let idx = usize::from(cell.instrument - 1);
            if idx < self.module.instruments.len() {
                self.voices[ch].inst_idx = Some(idx);
            }
        }

        // Resolve note trigger / key-off.
        if cell.note == 97 {
            let inst = self.voices[ch].inst_idx.and_then(|i| self.module.instruments.get(i));
            Self::apply_key_off(inst, &mut self.voices[ch]);
        } else if (1..=96).contains(&cell.note) {
            if let Some(inst_idx) = self.voices[ch].inst_idx {
                if let Some(inst) = self.module.instruments.get(inst_idx) {
                    let sidx = usize::from(inst.sample_map[usize::from(cell.note - 1)]);
                    if let Some(sample) = inst.samples.get(sidx) {
                        let per = self.xm_note_period(cell.note, sample);
                        let v = &mut self.voices[ch];
                        if is_tone_porta && v.active && v.period > 0.0 {
                            v.target_period = per;
                        } else {
                            v.sample_idx = Some(sidx);
                            v.period = per;
                            v.target_period = per;
                            v.pos = if cell.effect == 0x9 {
                                f64::from(cell.param) * 256.0
                            } else {
                                0.0
                            };
                            v.forward = true;
                            v.active = !sample.data.is_empty();
                            v.key_off = false;
                            v.vol_env_tick = 0;
                            v.pan_env_tick = 0;
                            v.fadeout_vol = 65_536;
                            if cell.instrument > 0 || v.volume == 0 {
                                v.volume = i32::from(sample.volume);
                                v.pan = f32::from(sample.panning) / 255.0;
                            }
                        }
                    }
                }
            }
        } else if cell.instrument > 0 {
            // Instrument number without a note resets volume, pan, and envelopes.
            let v = &mut self.voices[ch];
            if let (Some(inst_idx), Some(sidx)) = (v.inst_idx, v.sample_idx) {
                if let Some(sample) = self
                    .module
                    .instruments
                    .get(inst_idx)
                    .and_then(|i| i.samples.get(sidx))
                {
                    v.volume = i32::from(sample.volume);
                    v.pan = f32::from(sample.panning) / 255.0;
                    v.key_off = false;
                    v.vol_env_tick = 0;
                    v.pan_env_tick = 0;
                    v.fadeout_vol = 65_536;
                }
            }
        }

        let v = &mut self.voices[ch];
        v.vibrato_delta = 0.0;
        v.arp_semitones = 0.0;
        v.volume_col = cell.volume;
        v.effect = cell.effect;
        v.param = cell.param;

        // Tick-0 volume column handling.
        match cell.volume {
            0x10..=0x50 => v.volume = i32::from(cell.volume - 0x10),
            0x80..=0x8F => v.volume = (v.volume - i32::from(cell.volume & 0x0F)).clamp(0, 64),
            0x90..=0x9F => v.volume = (v.volume + i32::from(cell.volume & 0x0F)).clamp(0, 64),
            0xC0..=0xCF => v.pan = f32::from(cell.volume & 0x0F) / 15.0,
            0xF0..=0xFF if (cell.volume & 0x0F) != 0 => {
                v.last_tone_porta = (cell.volume & 0x0F) << 4;
            }
            _ => {}
        }

        // Tick-0 effect handling.
        let fine_scale = if linear { 4.0 } else { 4.0 };
        match cell.effect {
            0x1 if cell.param != 0 => v.last_porta_up = cell.param,
            0x2 if cell.param != 0 => v.last_porta_down = cell.param,
            0x3 if cell.param != 0 => v.last_tone_porta = cell.param,
            0x4 if cell.param != 0 => v.last_vibrato = cell.param,
            0x5 | 0x6 | 0xA if cell.param != 0 => v.last_vol_slide = cell.param,
            0x8 => v.pan = f32::from(cell.param) / 255.0,
            0xC => v.volume = i32::from(cell.param.min(64)),
            0xE => {
                let sub = cell.param >> 4;
                let arg = cell.param & 0x0F;
                match sub {
                    0x1 if v.period > 0.0 => {
                        v.period = (v.period - f64::from(arg) * fine_scale).max(56.0);
                    }
                    0x2 if v.period > 0.0 => {
                        v.period = (v.period + f64::from(arg) * fine_scale).min(27_392.0);
                    }
                    0x8 => v.pan = f32::from(arg) / 15.0,
                    0xA => v.volume = (v.volume + i32::from(arg)).clamp(0, 64),
                    0xB => v.volume = (v.volume - i32::from(arg)).clamp(0, 64),
                    0xC if arg == 0 => v.volume = 0,
                    _ => {}
                }
            }
            0xF if cell.param > 0 => {
                if cell.param < 32 {
                    self.speed = u32::from(cell.param);
                } else {
                    self.bpm = u32::from(cell.param);
                    self.samples_per_tick = Self::tick_samples(self.bpm);
                }
            }
            0x10 => {
                // Gxx: Set global volume
                self.global_volume = i32::from(cell.param.min(64));
            }
            0x11 if cell.param != 0 => {
                self.last_global_slide = cell.param;
            }
            0x14 if cell.param == 0 => {
                // K00: Immediate key off
                let inst = v.inst_idx.and_then(|i| self.module.instruments.get(i));
                Self::apply_key_off(inst, v);
            }
            _ => {}
        }
    }

    fn trigger_current_row(&mut self) {
        if self.order_idx >= self.module.song_length {
            if self.repeating && self.module.song_length > 0 {
                self.order_idx = self.module.restart_pos.min(self.module.song_length - 1);
                self.row_idx = 0;
            } else {
                self.finished = true;
                return;
            }
        }
        let pat_idx = usize::from(self.module.orders[self.order_idx]);
        let Some(pat) = self.module.patterns.get(pat_idx) else {
            self.finished = true;
            return;
        };
        if self.row_idx >= pat.rows {
            self.row_idx = 0;
        }
        let num_ch = self.module.channels;
        let row_base = self.row_idx * num_ch;
        for ch in 0..num_ch {
            let cell = self.module.patterns[pat_idx].cells[row_base + ch];
            if cell.effect == 0xE && (cell.param >> 4) == 0xD && (cell.param & 0x0F) > 0 {
                let v = &mut self.voices[ch];
                v.delay_cell = Some(cell);
                v.delay_tick = u32::from(cell.param & 0x0F);
                v.effect = cell.effect;
                v.param = cell.param;
                continue;
            }
            self.voices[ch].delay_cell = None;
            self.apply_cell_trigger(ch, cell);
        }
    }

    fn advance_tick(&mut self) {
        // Advance envelopes & fadeouts on every tick.
        for v in &mut self.voices {
            if !v.active {
                continue;
            }
            if let Some(inst) = v.inst_idx.and_then(|i| self.module.instruments.get(i)) {
                v.vol_env_tick = inst.vol_env.advance_tick(v.vol_env_tick, v.key_off);
                v.pan_env_tick = inst.pan_env.advance_tick(v.pan_env_tick, v.key_off);
                if v.key_off {
                    v.fadeout_vol = (v.fadeout_vol - i32::from(inst.volume_fadeout)).max(0);
                    if v.fadeout_vol == 0 {
                        v.active = false;
                    }
                }
            }
        }

        self.tick_idx += 1;
        if self.tick_idx >= self.speed.max(1) {
            self.tick_idx = 0;
            let mut jump_order: Option<usize> = None;
            let mut break_row: Option<usize> = None;
            for v in &self.voices {
                match v.effect {
                    0xB => jump_order = Some(usize::from(v.param)),
                    0xD => {
                        let bcd = usize::from(v.param >> 4) * 10 + usize::from(v.param & 0x0F);
                        break_row = Some(bcd);
                    }
                    _ => {}
                }
            }
            if let Some(target_order) = jump_order {
                if !self.repeating && target_order <= self.order_idx {
                    self.finished = true;
                    return;
                }
                self.order_idx = target_order;
                self.row_idx = break_row.unwrap_or(0);
            } else if let Some(target_row) = break_row {
                self.order_idx += 1;
                self.row_idx = target_row;
            } else {
                let pat_rows = self
                    .module
                    .orders
                    .get(self.order_idx)
                    .and_then(|&p| self.module.patterns.get(usize::from(p)))
                    .map_or(64, |p| p.rows);
                self.row_idx += 1;
                if self.row_idx >= pat_rows {
                    self.row_idx = 0;
                    self.order_idx += 1;
                }
            }
            self.trigger_current_row();
            return;
        }

        let tick = self.tick_idx;
        let num_ch = self.voices.len();
        for ch in 0..num_ch {
            if let Some(delayed) = self.voices[ch].delay_cell {
                if tick == self.voices[ch].delay_tick {
                    self.voices[ch].delay_cell = None;
                    self.apply_cell_trigger(ch, delayed);
                    continue;
                }
            }

            let v = &mut self.voices[ch];
            v.vibrato_delta = 0.0;
            v.arp_semitones = 0.0;

            // Volume column per-tick slides.
            match v.volume_col {
                0x60..=0x6F => v.volume = (v.volume - i32::from(v.volume_col & 0x0F)).clamp(0, 64),
                0x70..=0x7F => v.volume = (v.volume + i32::from(v.volume_col & 0x0F)).clamp(0, 64),
                0xD0..=0xDF => v.pan = (v.pan - f32::from(v.volume_col & 0x0F) / 255.0).clamp(0.0, 1.0),
                0xE0..=0xEF => v.pan = (v.pan + f32::from(v.volume_col & 0x0F) / 255.0).clamp(0.0, 1.0),
                0xF0..=0xFF if v.period > 0.0 && v.target_period > 0.0 => {
                    let step = f64::from(v.last_tone_porta) * 4.0;
                    if v.period < v.target_period {
                        v.period = (v.period + step).min(v.target_period);
                    } else if v.period > v.target_period {
                        v.period = (v.period - step).max(v.target_period);
                    }
                }
                _ => {}
            }

            let apply_vol_slide = |v: &mut XmVoice| {
                let up = i32::from(v.last_vol_slide >> 4);
                let down = i32::from(v.last_vol_slide & 0x0F);
                v.volume = (v.volume + up - down).clamp(0, 64);
            };
            let apply_tone_porta = |v: &mut XmVoice| {
                if v.period > 0.0 && v.target_period > 0.0 {
                    let step = f64::from(v.last_tone_porta) * 4.0;
                    if v.period < v.target_period {
                        v.period = (v.period + step).min(v.target_period);
                    } else if v.period > v.target_period {
                        v.period = (v.period - step).max(v.target_period);
                    }
                }
            };
            let apply_vibrato = |v: &mut XmVoice| {
                let speed = v.last_vibrato >> 4;
                let depth = f64::from(v.last_vibrato & 0x0F);
                v.vibrato_delta = sine_vibrato(v.vibrato_phase) * depth * 4.0;
                v.vibrato_phase = v.vibrato_phase.wrapping_add(speed);
            };

            match v.effect {
                0x0 if v.param != 0 => {
                    v.arp_semitones = match tick % 3 {
                        1 => f64::from(v.param >> 4),
                        2 => f64::from(v.param & 0x0F),
                        _ => 0.0,
                    };
                }
                0x1 if v.period > 0.0 => {
                    v.period = (v.period - f64::from(v.last_porta_up) * 4.0).max(56.0);
                }
                0x2 if v.period > 0.0 => {
                    v.period = (v.period + f64::from(v.last_porta_down) * 4.0).min(27_392.0);
                }
                0x3 => apply_tone_porta(v),
                0x4 => apply_vibrato(v),
                0x5 => {
                    apply_tone_porta(v);
                    apply_vol_slide(v);
                }
                0x6 => {
                    apply_vibrato(v);
                    apply_vol_slide(v);
                }
                0xA => apply_vol_slide(v),
                0xE if (v.param >> 4) == 0xC && tick == u32::from(v.param & 0x0F) => {
                    v.volume = 0;
                }
                0x11 => {
                    // Hxy: Global volume slide
                    let up = i32::from(self.last_global_slide >> 4);
                    let down = i32::from(self.last_global_slide & 0x0F);
                    self.global_volume = (self.global_volume + up - down).clamp(0, 64);
                }
                0x14 if tick == u32::from(v.param) => {
                    let inst = v.inst_idx.and_then(|i| self.module.instruments.get(i));
                    Self::apply_key_off(inst, v);
                }
                _ => {}
            }
        }
    }

    pub fn next_stereo_frame(&mut self) -> Option<(f32, f32)> {
        if self.finished {
            return None;
        }
        if self.tick_sample_pos >= self.samples_per_tick {
            self.tick_sample_pos = 0;
            self.advance_tick();
            if self.finished {
                return None;
            }
        }
        self.tick_sample_pos += 1;

        let mut left = 0.0f32;
        let mut right = 0.0f32;
        let gvol = self.global_volume as f32 / 64.0;
        let norm = gvol / ((self.module.channels.max(1) as f32).sqrt() * 1.4);

        for idx in 0..self.voices.len() {
            let (inst_idx, sample_idx, active, volume, period, vibrato_delta, arp_semi) = {
                let v = &self.voices[idx];
                (
                    v.inst_idx,
                    v.sample_idx,
                    v.active,
                    v.volume,
                    v.period,
                    v.vibrato_delta,
                    v.arp_semitones,
                )
            };
            if !active || volume <= 0 || period <= 0.0 {
                continue;
            }
            let (Some(ii), Some(si)) = (inst_idx, sample_idx) else {
                continue;
            };
            let inst = &self.module.instruments[ii];
            let Some(sample) = inst.samples.get(si) else {
                continue;
            };
            if sample.data.is_empty() {
                self.voices[idx].active = false;
                continue;
            }

            let hz = self.xm_period_to_hz(period + vibrato_delta, arp_semi);
            let step = (hz / f64::from(TRACKER_SAMPLE_RATE)).clamp(0.0, 64.0);

            let v = &mut self.voices[idx];
            if v.pos >= sample.data.len() as f64 {
                match sample.loop_mode {
                    LoopMode::Forward if sample.loop_end > sample.loop_start => {
                        let loop_len = (sample.loop_end - sample.loop_start) as f64;
                        v.pos = sample.loop_start as f64 + (v.pos - sample.loop_start as f64) % loop_len;
                    }
                    LoopMode::PingPong if sample.loop_end > sample.loop_start => {
                        v.pos = (sample.loop_end - 1) as f64;
                        v.forward = false;
                    }
                    _ => {
                        v.active = false;
                        continue;
                    }
                }
            }

            let s = sample_linear_i16(
                &sample.data,
                v.pos,
                sample.loop_mode,
                sample.loop_start,
                sample.loop_end,
            );
            let env_vol = inst.vol_env.eval(v.vol_env_tick) / 64.0;
            let fade = (v.fadeout_vol as f32) / 65_536.0;
            let amp = s * (v.volume as f32 / 64.0) * env_vol * fade * norm;

            let pan = if inst.pan_env.enabled {
                let p_env = (inst.pan_env.eval(v.pan_env_tick) - 32.0) / 32.0;
                (v.pan + p_env * (0.5 - (v.pan - 0.5).abs())).clamp(0.0, 1.0)
            } else {
                v.pan.clamp(0.0, 1.0)
            };
            left += amp * (1.0 - pan).sqrt();
            right += amp * pan.sqrt();

            // Advance playback cursor with forward or ping-pong loop handling.
            if v.forward {
                v.pos += step;
                match sample.loop_mode {
                    LoopMode::Forward if sample.loop_end > sample.loop_start => {
                        if v.pos >= sample.loop_end as f64 {
                            let loop_len = (sample.loop_end - sample.loop_start) as f64;
                            v.pos =
                                sample.loop_start as f64 + (v.pos - sample.loop_end as f64) % loop_len;
                        }
                    }
                    LoopMode::PingPong if sample.loop_end > sample.loop_start => {
                        if v.pos >= sample.loop_end as f64 {
                            let overshoot = v.pos - sample.loop_end as f64;
                            v.pos = ((sample.loop_end as f64) - 1.0 - overshoot)
                                .max(sample.loop_start as f64);
                            v.forward = false;
                        }
                    }
                    _ => {
                        if v.pos >= sample.data.len() as f64 {
                            v.active = false;
                        }
                    }
                }
            } else {
                v.pos -= step;
                if v.pos <= sample.loop_start as f64 {
                    let overshoot = sample.loop_start as f64 - v.pos;
                    v.pos = (sample.loop_start as f64 + overshoot)
                        .min((sample.loop_end.saturating_sub(1)) as f64);
                    v.forward = true;
                }
            }
        }

        let out_l = if left.is_finite() { left.clamp(-1.0, 1.0) } else { 0.0 };
        let out_r = if right.is_finite() { right.clamp(-1.0, 1.0) } else { 0.0 };
        Some((out_l, out_r))
    }
}

#[cfg(feature = "audio")]
impl Iterator for XmSource {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(r) = self.pending_right.take() {
            return Some(r);
        }
        let (l, r) = self.next_stereo_frame()?;
        self.pending_right = Some(r);
        Some(l)
    }
}

#[cfg(feature = "audio")]
impl rodio::Source for XmSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        2
    }

    fn sample_rate(&self) -> u32 {
        TRACKER_SAMPLE_RATE
    }

    fn total_duration(&self) -> Option<Duration> {
        if self.duration_secs > 0.0 {
            Some(Duration::from_secs_f64(self.duration_secs))
        } else {
            None
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Build a valid minimal Scream Tracker 3 (`.s3m`) binary module with an
    /// 8-bit unsigned looped square-wave sample and a triggered C-4 note.
    pub(crate) fn build_minimal_s3m() -> Vec<u8> {
        // Layout aligned to 16-byte paragraphs:
        // 0..96: header
        // 96..98: 2 orders ([0, 0xFF])
        // 98..100: 1 instrument parapointer (pp = 8 -> offset 128)
        // 100..102: 1 pattern parapointer (pp = 14 -> offset 224)
        // 128..208: 80-byte instrument header (sample data pp = 16 -> offset 256)
        // 224..240: packed pattern 0
        // 256..320: 64-byte unsigned 8-bit PCM sample
        let mut buf = vec![0u8; 320];
        buf[0..10].copy_from_slice(b"DMRUN S3M\0");
        buf[28] = 0x1A;
        buf[29] = 0x10; // ST3 module
        buf[32..34].copy_from_slice(&2u16.to_le_bytes()); // ord_num = 2
        buf[34..36].copy_from_slice(&1u16.to_le_bytes()); // ins_num = 1
        buf[36..38].copy_from_slice(&1u16.to_le_bytes()); // pat_num = 1
        buf[42..44].copy_from_slice(&2u16.to_le_bytes()); // ffi = 2 (unsigned PCM)
        buf[44..48].copy_from_slice(b"SCRM");
        buf[48] = 64; // global vol
        buf[49] = 6; // initial speed
        buf[50] = 125; // initial tempo
        buf[51] = 0xB0; // stereo=1, master_vol=48
        buf[53] = 0; // no custom pan table
        buf[64..96].fill(0xFF);
        buf[64] = 0; // ch 0 left PCM
        buf[65] = 8; // ch 1 right PCM

        // Orders & parapointers
        buf[96] = 0;
        buf[97] = 0xFF;
        buf[98..100].copy_from_slice(&8u16.to_le_bytes()); // ins 0 -> 128
        buf[100..102].copy_from_slice(&14u16.to_le_bytes()); // pat 0 -> 224

        // Instrument 0 at offset 128
        let ins = 128;
        buf[ins] = 1; // PCM sample
        buf[ins + 13] = 0; // memseg hi
        buf[ins + 14..ins + 16].copy_from_slice(&16u16.to_le_bytes()); // sample -> 256
        buf[ins + 16..ins + 20].copy_from_slice(&64u32.to_le_bytes()); // length = 64
        buf[ins + 20..ins + 24].copy_from_slice(&0u32.to_le_bytes()); // loop begin
        buf[ins + 24..ins + 28].copy_from_slice(&64u32.to_le_bytes()); // loop end
        buf[ins + 28] = 64; // volume
        buf[ins + 31] = 0x01; // loop enabled, 8-bit mono
        buf[ins + 32..ins + 36].copy_from_slice(&8363u32.to_le_bytes()); // c4spd
        buf[ins + 76..ins + 80].copy_from_slice(b"SCRS");

        // Packed Pattern 0 at offset 224:
        // Row 0, ch 0: note C-4 (0x40), ins 1, vol 64; Row 0, ch 1: note G-4 (0x47), ins 1
        // Then row-end markers.
        let pat_bytes: [u8; 10] = [
            0x20 | 0x40 | 0x00, // ch 0 + note/ins + vol
            0x40,               // C-4
            1,                  // instrument 1
            64,                 // vol 64
            0x20 | 0x01,        // ch 1 + note/ins
            0x47,               // G-4
            1,                  // instrument 1
            0x00,               // end row 0
            0x00,               // end row 1
            0x00,               // end row 2
        ];
        let pat = 224;
        buf[pat..pat + 2].copy_from_slice(&((pat_bytes.len() + 2) as u16).to_le_bytes());
        buf[pat + 2..pat + 2 + pat_bytes.len()].copy_from_slice(&pat_bytes);

        // Unsigned 8-bit square wave at offset 256 (0xC0 / 0x40 around 0x80 center)
        for i in 0..64 {
            buf[256 + i] = if i < 32 { 0xE0 } else { 0x20 };
        }
        buf
    }

    /// Build a valid minimal FastTracker 2 (`.xm`) module with a 16-bit delta-encoded
    /// ping-pong looped sample, linear frequency table, and triggered notes.
    pub(crate) fn build_minimal_xm(linear_freq: bool, is_16bit: bool) -> Vec<u8> {
        let mut buf = Vec::new();
        // Main header (60 + 276 = 336 bytes)
        buf.extend_from_slice(b"Extended Module: ");
        let mut title = [0u8; 20];
        title[..8].copy_from_slice(b"DMRUN XM");
        buf.extend_from_slice(&title);
        buf.push(0x1A);
        buf.extend_from_slice(&[b' '; 20]); // tracker name
        buf.extend_from_slice(&0x0104u16.to_le_bytes()); // version 1.04
        buf.extend_from_slice(&276u32.to_le_bytes()); // header size (20 + 256 orders)
        buf.extend_from_slice(&1u16.to_le_bytes()); // song_length = 1
        buf.extend_from_slice(&0u16.to_le_bytes()); // restart_pos = 0
        buf.extend_from_slice(&2u16.to_le_bytes()); // 2 channels
        buf.extend_from_slice(&1u16.to_le_bytes()); // 1 pattern
        buf.extend_from_slice(&1u16.to_le_bytes()); // 1 instrument
        buf.extend_from_slice(&(u16::from(linear_freq)).to_le_bytes()); // flags
        buf.extend_from_slice(&6u16.to_le_bytes()); // default speed = 6
        buf.extend_from_slice(&125u16.to_le_bytes()); // default bpm = 125
        let mut orders = [0u8; 256];
        orders[0] = 0;
        buf.extend_from_slice(&orders);

        // Pattern 0 (16 rows x 2 channels, packed):
        // Row 0 ch 0: C-4 (note 49), ins 1, vol 0x50 (64)
        // Row 0 ch 1: E-4 (note 53), ins 1, pan effect 0x8C0
        let packed = vec![
            0x80 | 0x01 | 0x02 | 0x04,
            49,
            1,
            0x50,
            0x80 | 0x01 | 0x02 | 0x08 | 0x10,
            53,
            1,
            0x08,
            0xC0,
        ];
        buf.extend_from_slice(&9u32.to_le_bytes()); // pattern header len
        buf.push(0); // packing type
        buf.extend_from_slice(&16u16.to_le_bytes()); // 16 rows
        buf.extend_from_slice(&(packed.len() as u16).to_le_bytes());
        buf.extend_from_slice(&packed);

        // Instrument 0 (243-byte header + 1 sample header of 40 bytes + delta PCM)
        let mut ins_hdr = vec![0u8; 243];
        ins_hdr[0..4].copy_from_slice(&243u32.to_le_bytes());
        ins_hdr[4..12].copy_from_slice(b"LeadWave");
        ins_hdr[27..29].copy_from_slice(&1u16.to_le_bytes()); // 1 sample
        ins_hdr[29..33].copy_from_slice(&40u32.to_le_bytes()); // sample header size
        // Volume envelope: 2 points (tick 0 -> 64, tick 12 -> 48), enabled
        ins_hdr[129..131].copy_from_slice(&0u16.to_le_bytes());
        ins_hdr[131..133].copy_from_slice(&64u16.to_le_bytes());
        ins_hdr[133..135].copy_from_slice(&12u16.to_le_bytes());
        ins_hdr[135..137].copy_from_slice(&48u16.to_le_bytes());
        ins_hdr[225] = 2; // vol_points
        ins_hdr[233] = 0x01; // vol env enabled
        ins_hdr[239..241].copy_from_slice(&256u16.to_le_bytes()); // fadeout
        buf.extend_from_slice(&ins_hdr);

        // Build 64-frame triangle waveform and delta-encode it (8-bit or 16-bit).
        let frames = 64usize;
        let sample_bytes = if is_16bit { frames * 2 } else { frames };
        let mut sh = vec![0u8; 40];
        sh[0..4].copy_from_slice(&(sample_bytes as u32).to_le_bytes());
        sh[4..8].copy_from_slice(&0u32.to_le_bytes()); // loop start
        sh[8..12].copy_from_slice(&(sample_bytes as u32).to_le_bytes()); // loop len
        sh[12] = 64; // volume
        sh[13] = 0; // finetune
        // Ping-pong loop (2) + optional 16-bit flag (0x10)
        sh[14] = 0x02 | if is_16bit { 0x10 } else { 0x00 };
        sh[15] = 128; // center pan
        sh[16] = 0; // relative note
        buf.extend_from_slice(&sh);

        if is_16bit {
            let mut prev = 0i16;
            for i in 0..frames {
                let phase = (i as f64 / frames as f64) * TAU;
                let target = (phase.sin() * 22_000.0).round() as i16;
                let delta = target.wrapping_sub(prev);
                prev = target;
                buf.extend_from_slice(&delta.to_le_bytes());
            }
        } else {
            let mut prev = 0i8;
            for i in 0..frames {
                let phase = (i as f64 / frames as f64) * TAU;
                let target = (phase.sin() * 100.0).round() as i8;
                let delta = target.wrapping_sub(prev);
                prev = target;
                buf.push(delta as u8);
            }
        }
        buf
    }

    #[test]
    fn s3m_valid_module_synthesizes_finite_audible_stereo_pcm() {
        let bytes = build_minimal_s3m();
        assert!(is_s3m_bytes(&bytes));
        assert!(!is_xm_bytes(&bytes));

        let module = Arc::new(S3mModule::parse(&bytes).expect("S3M parses cleanly"));
        assert_eq!(module.title, "DMRUN S3M");
        assert_eq!(module.channels, 2);
        assert_eq!(module.mapped_channels(), 2);
        assert!(module.estimated_duration_secs() > 5.0);

        let mut src = S3mSource::new(Arc::clone(&module), false);
        let frames = src.render_stereo_frames(2048);
        assert_eq!(frames.len(), 4096);
        assert!(frames.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        let peak_l = frames.iter().step_by(2).fold(0.0f32, |m, &s| m.max(s.abs()));
        let peak_r = frames
            .iter()
            .skip(1)
            .step_by(2)
            .fold(0.0f32, |m, &s| m.max(s.abs()));
        assert!(peak_l > 0.05 && peak_r > 0.05, "expected stereo S3M audio (L={peak_l}, R={peak_r})");

        // Seek & looping produce finite samples without panicking.
        let mut looped = S3mSource::new(module, true);
        looped.seek_seconds(0.25);
        let (l, r) = looped.next_stereo_frame().expect("looped S3M frame");
        assert!(l.is_finite() && r.is_finite());
    }

    #[test]
    fn xm_linear_and_amiga_8bit_and_16bit_synthesize_finite_audible_stereo_pcm() {
        for (linear, is_16bit) in [(true, true), (true, false), (false, true), (false, false)] {
            let bytes = build_minimal_xm(linear, is_16bit);
            assert!(is_xm_bytes(&bytes));
            assert!(!is_s3m_bytes(&bytes));

            let module = Arc::new(
                XmModule::parse(&bytes)
                    .expect("XM parses cleanly across linear/amiga and 8/16-bit"),
            );
            assert_eq!(module.title, "DMRUN XM");
            assert_eq!(module.channels, 2);
            assert!(module.estimated_duration_secs() > 1.0);

            let mut src = XmSource::new(Arc::clone(&module), false);
            let frames = src.render_stereo_frames(2048);
            assert_eq!(frames.len(), 4096);
            assert!(frames.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
            let peak = frames.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
            assert!(
                peak > 0.05,
                "expected audible XM output (linear={linear}, 16bit={is_16bit}, peak={peak})"
            );

            let mut looped = XmSource::new(module, true);
            looped.seek_seconds(0.1);
            let (l, r) = looped.next_stereo_frame().expect("looped XM frame");
            assert!(l.is_finite() && r.is_finite());
        }
    }

    #[test]
    fn malformed_truncated_and_oversized_s3m_and_xm_fail_gracefully_without_panics() {
        // 1) Empty, tiny, and wrong-magic buffers
        for bad in [&[][..], b"short", b"Extended Module: truncated", &[0u8; 100]] {
            assert!(S3mModule::parse(bad).is_err());
            assert!(XmModule::parse(bad).is_err());
        }

        // 2) Truncated S3M at every prefix length
        let valid_s3m = build_minimal_s3m();
        for len in [0, 44, 48, 95, 96, 128, 200, 260, valid_s3m.len() - 1] {
            assert!(
                S3mModule::parse(&valid_s3m[..len]).is_err(),
                "S3M prefix len {len} must fail gracefully"
            );
        }

        // 3) S3M claiming huge 1 GiB sample length must be rejected before allocating
        let mut huge_s3m = valid_s3m.clone();
        huge_s3m[128 + 16..128 + 20].copy_from_slice(&(u32::MAX / 2).to_le_bytes());
        assert!(S3mModule::parse(&huge_s3m).is_err());

        // 4) S3M with out-of-bounds parapointer
        let mut bad_pp_s3m = valid_s3m;
        bad_pp_s3m[98..100].copy_from_slice(&0xFFFFu16.to_le_bytes());
        assert!(S3mModule::parse(&bad_pp_s3m).is_err());

        // 5) Truncated XM at key boundaries
        let valid_xm = build_minimal_xm(true, true);
        for len in [0, 17, 60, 79, 80, 336, valid_xm.len() - 10, valid_xm.len() - 1] {
            assert!(
                XmModule::parse(&valid_xm[..len]).is_err(),
                "XM prefix len {len} must fail gracefully"
            );
        }

        // 6) XM claiming huge sample length or bogus channel/instrument counts -> Err, no OOM!
        let mut huge_channels_xm = valid_xm.clone();
        huge_channels_xm[68..70].copy_from_slice(&500u16.to_le_bytes());
        assert!(XmModule::parse(&huge_channels_xm).is_err());

        let mut huge_hdr_xm = valid_xm.clone();
        huge_hdr_xm[60..64].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(XmModule::parse(&huge_hdr_xm).is_err());

        let mut bad_ver_xm = valid_xm;
        bad_ver_xm[58..60].copy_from_slice(&0x0001u16.to_le_bytes());
        assert!(XmModule::parse(&bad_ver_xm).is_err());
    }
}
