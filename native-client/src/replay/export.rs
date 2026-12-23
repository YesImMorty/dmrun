//! Desktop replay clip & modern video exporter.
//!
//! Supports zero-dependency built-in next-gen **AV1** encoding via pure-Rust `rav1e`
//! muxed to either fast-start **MP4** (`muxide`) or **WebM** (pure-Rust EBML `V_AV1`),
//! plus automatic runtime `ffmpeg` detection unlocking hardware/software **AV1**,
//! **H.265 / HEVC**, **VP9**, and **H.264** pipelines, alongside lossless trimmed
//! `.dmrec` clip export.

use super::{
    archive::{Archive, FULL_WORLD, POV_SINGLE_VIEW, ReplayArchiveHeader, Result, encode},
    player::Player,
    recorder,
};
use crate::{
    protocol::{DecodedView, SessionEvent},
    render::{GpuContext, RenderSettings, WgpuCompositor},
    scene::{AssetManager, CameraFollow, DpiScale},
};
use muxide::api::{Muxer, MuxerBuilder, VideoCodec};
use rav1e::prelude::{
    ChromaSamplePosition, ChromaSampling, ColorDescription, ColorPrimaries, Config as Rav1eConfig,
    Context as Rav1eContext, EncoderConfig, EncoderStatus, FrameType, MatrixCoefficients,
    PixelRange, Rational, SpeedSettings, TransferCharacteristics,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File},
    io::{BufWriter, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportFormatInfo {
    pub id: String,
    pub label: String,
    pub ext: String,
    pub backend: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportProgress {
    pub phase: &'static str,
    pub fraction: f64,
    pub tick: u32,
    pub start_tick: u32,
    pub end_tick: u32,
}

#[derive(Debug, Clone)]
pub struct VideoExportRequest {
    pub source_path: String,
    pub start_tick: u32,
    pub end_tick: u32,
    pub speed: f64,
    pub fps: u32,
    pub bitrate_mbps: u32,
    pub watermark: bool,
    pub format_id: String,
    pub camera: [i32; 3],
    pub follow: Option<u64>,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone)]
pub struct ExportFinished {
    pub path: PathBuf,
    pub filename: String,
    pub size: u64,
}

#[derive(Debug, Clone)]
struct FfmpegCaps {
    bin: PathBuf,
    av1: Option<String>,
    hevc: Option<String>,
    vp9: Option<String>,
    h264: Option<String>,
}

fn probe_ffmpeg_caps() -> Option<FfmpegCaps> {
    let candidates: Vec<PathBuf> = [
        std::env::var_os("DMRUN_FFMPEG_PATH").map(PathBuf::from),
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| {
                #[cfg(target_os = "windows")]
                { d.join("ffmpeg.exe") }
                #[cfg(not(target_os = "windows"))]
                { d.join("ffmpeg") }
            }))
            .filter(|p| p.is_file()),
        Some(PathBuf::from("ffmpeg")),
    ]
    .into_iter()
    .flatten()
    .collect();

    for bin in candidates {
        let mut cmd = Command::new(&bin);
        cmd.args(["-hide_banner", "-encoders"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let Ok(out) = cmd.output() else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let has = |name: &str| {
            text.lines().any(|line| {
                line.split_whitespace()
                    .nth(1)
                    .is_some_and(|tok| tok == name)
            })
        };
        let pick = |names: &[&str]| names.iter().find(|&&n| has(n)).map(|&s| s.to_owned());
        let caps = FfmpegCaps {
            bin,
            av1: pick(&["libsvtav1", "av1_nvenc", "av1_qsv", "av1_amf", "libaom-av1"]),
            hevc: pick(&[
                "hevc_nvenc",
                "hevc_qsv",
                "hevc_amf",
                "hevc_videotoolbox",
                "libx265",
            ]),
            vp9: pick(&["libvpx-vp9"]),
            h264: pick(&[
                "h264_nvenc",
                "h264_qsv",
                "h264_amf",
                "h264_videotoolbox",
                "libx264",
            ]),
        };
        if caps.av1.is_some()
            || caps.hevc.is_some()
            || caps.vp9.is_some()
            || caps.h264.is_some()
        {
            return Some(caps);
        }
    }
    None
}

fn ffmpeg_caps() -> Option<&'static FfmpegCaps> {
    static CAPS: OnceLock<Option<FfmpegCaps>> = OnceLock::new();
    CAPS.get_or_init(probe_ffmpeg_caps).as_ref()
}

/// Detect all supported video export formats on this machine.
/// Pure-Rust AV1 (`.mp4` and `.webm`) is always available with zero external tools;
/// when `ffmpeg` is present on PATH, HEVC (H.265), VP9, and H.264 are unlocked too.
pub fn detect_available_formats() -> Vec<ExportFormatInfo> {
    let ff = ffmpeg_caps();
    let mut out = vec![
        ExportFormatInfo {
            id: "av1-mp4".into(),
            label: "MP4 (AV1)".into(),
            ext: "mp4".into(),
            backend: if ff.and_then(|c| c.av1.as_ref()).is_some() {
                "ffmpeg".into()
            } else {
                "builtin-rav1e".into()
            },
        },
        ExportFormatInfo {
            id: "av1-webm".into(),
            label: "WebM (AV1)".into(),
            ext: "webm".into(),
            backend: if ff.and_then(|c| c.av1.as_ref()).is_some() {
                "ffmpeg".into()
            } else {
                "builtin-rav1e".into()
            },
        },
    ];
    if let Some(caps) = ff {
        if caps.hevc.is_some() {
            out.push(ExportFormatInfo {
                id: "hevc-mp4".into(),
                label: "MP4 (H.265/HEVC)".into(),
                ext: "mp4".into(),
                backend: "ffmpeg".into(),
            });
        }
        if caps.vp9.is_some() {
            out.push(ExportFormatInfo {
                id: "vp9-webm".into(),
                label: "WebM (VP9)".into(),
                ext: "webm".into(),
                backend: "ffmpeg".into(),
            });
        }
        if caps.h264.is_some() {
            out.push(ExportFormatInfo {
                id: "h264-mp4".into(),
                label: "MP4 (H.264)".into(),
                ext: "mp4".into(),
                backend: "ffmpeg".into(),
            });
        }
    }
    out
}

pub fn format_clip_filename(round_id: &Value, start_tick: u32, end_tick: u32, ext: &str) -> String {
    let raw = match round_id {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => "clip".into(),
    };
    let mut safe: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    safe = safe.trim_matches('-').chars().take(48).collect();
    if safe.is_empty() {
        safe = "clip".into();
    }
    format!("dmrun-replay-{safe}-{start_tick}-{end_tick}.{ext}")
}

fn unique_output_path(dir: &Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("clip");
    let ext = Path::new(filename)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("mp4");
    for n in 1..1000 {
        let p = dir.join(format!("{stem}-{n}.{ext}"));
        if !p.exists() {
            return p;
        }
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    dir.join(format!("{stem}-{ts}.{ext}"))
}

// ============================================================================
// Pure-Rust WebM EBML V_AV1 Muxer (zero external dependencies)
// ============================================================================

fn ebml_vint_size(val: u64) -> Vec<u8> {
    for len in 1..=8u32 {
        let max = (1u64 << (7 * len)) - 2;
        if val <= max {
            let mut out = vec![0u8; len as usize];
            for i in 0..len as usize {
                out[len as usize - 1 - i] = ((val >> (8 * i)) & 0xFF) as u8;
            }
            out[0] |= 1u8 << (8 - len);
            return out;
        }
    }
    vec![0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]
}

fn ebml_uint(id: &[u8], val: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut tmp = val;
    if tmp == 0 {
        bytes.push(0);
    } else {
        while tmp > 0 {
            bytes.push((tmp & 0xFF) as u8);
            tmp >>= 8;
        }
        bytes.reverse();
    }
    let mut out = Vec::with_capacity(id.len() + 1 + bytes.len());
    out.extend_from_slice(id);
    out.extend_from_slice(&ebml_vint_size(bytes.len() as u64));
    out.extend_from_slice(&bytes);
    out
}

fn ebml_bytes(id: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(id.len() + 8 + payload.len());
    out.extend_from_slice(id);
    out.extend_from_slice(&ebml_vint_size(payload.len() as u64));
    out.extend_from_slice(payload);
    out
}

fn ebml_f64(id: &[u8], val: f64) -> Vec<u8> {
    ebml_bytes(id, &val.to_be_bytes())
}

/// Strip leading AV1 Temporal Delimiter OBU (`0x12 0x00`) for WebM SimpleBlock storage
/// and optionally extract the first Sequence Header OBU for `av1C` `configOBUs`.
fn extract_av1_seq_header_obu(data: &[u8]) -> Option<Vec<u8>> {
    let mut i = 0usize;
    while i < data.len() {
        let hdr = data[i];
        let obu_type = (hdr >> 3) & 0x0F;
        let has_ext = (hdr & 0x04) != 0;
        let has_size = (hdr & 0x02) != 0;
        let mut p = i + 1 + usize::from(has_ext);
        if p > data.len() {
            break;
        }
        let payload_len = if has_size {
            let mut val = 0u64;
            let mut shift = 0u32;
            let mut consumed = 0usize;
            for &b in &data[p..data.len().min(p + 8)] {
                consumed += 1;
                val |= u64::from(b & 0x7F) << shift;
                if (b & 0x80) == 0 {
                    break;
                }
                shift += 7;
            }
            p += consumed;
            val as usize
        } else {
            data.len().saturating_sub(p)
        };
        let end = p.saturating_add(payload_len).min(data.len());
        if obu_type == 1 {
            return Some(data[i..end].to_vec());
        }
        i = end;
    }
    None
}

fn strip_temporal_delimiter(data: &[u8]) -> &[u8] {
    if data.len() >= 2 && data[0] == 0x12 && data[1] == 0x00 {
        &data[2..]
    } else {
        data
    }
}

pub struct WebmAv1Muxer<W: Write + Seek> {
    writer: W,
    width: u32,
    height: u32,
    fps: u32,
    av1c_prefix: Vec<u8>,
    header_written: bool,
    duration_offset: u64,
    segment_size_offset: u64,
    segment_data_start: u64,
    cluster_buf: Vec<u8>,
    cluster_start_ms: u64,
    has_cluster: bool,
    last_pts_ms: u64,
    frame_count: u64,
}

impl<W: Write + Seek> WebmAv1Muxer<W> {
    pub fn new(writer: W, width: u32, height: u32, fps: u32, av1c_prefix: Vec<u8>) -> Self {
        Self {
            writer,
            width,
            height,
            fps: fps.max(1),
            av1c_prefix,
            header_written: false,
            duration_offset: 0,
            segment_size_offset: 0,
            segment_data_start: 0,
            cluster_buf: Vec::with_capacity(256 * 1024),
            cluster_start_ms: 0,
            has_cluster: false,
            last_pts_ms: 0,
            frame_count: 0,
        }
    }

    fn write_header(&mut self, first_frame: &[u8]) -> std::io::Result<()> {
        // EBML Header (0x1A45DFA3)
        let mut ebml_body = Vec::new();
        ebml_body.extend_from_slice(&ebml_uint(&[0x42, 0x86], 1)); // EBMLVersion
        ebml_body.extend_from_slice(&ebml_uint(&[0x42, 0xF7], 1)); // EBMLReadVersion
        ebml_body.extend_from_slice(&ebml_uint(&[0x42, 0xF2], 4)); // EBMLMaxIDLength
        ebml_body.extend_from_slice(&ebml_uint(&[0x42, 0xF3], 8)); // EBMLMaxSizeLength
        ebml_body.extend_from_slice(&ebml_bytes(&[0x42, 0x82], b"webm")); // DocType
        ebml_body.extend_from_slice(&ebml_uint(&[0x42, 0x87], 4)); // DocTypeVersion
        ebml_body.extend_from_slice(&ebml_uint(&[0x42, 0x85], 2)); // DocTypeReadVersion
        self.writer.write_all(&ebml_bytes(&[0x1A, 0x45, 0xDF, 0xA3], &ebml_body))?;

        // Segment (0x18538067) with 8-byte reserved VINT size (patched on finish)
        self.writer.write_all(&[0x18, 0x53, 0x80, 0x67])?;
        self.segment_size_offset = self.writer.stream_position()?;
        self.writer
            .write_all(&[0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF])?;
        self.segment_data_start = self.writer.stream_position()?;

        // Info (0x1549A966)
        let mut info_body = Vec::new();
        info_body.extend_from_slice(&ebml_uint(&[0x2A, 0xD7, 0xB1], 1_000_000)); // TimecodeScale = 1ms
        info_body.extend_from_slice(&ebml_bytes(&[0x4D, 0x80], b"DMRun")); // MuxingApp
        info_body.extend_from_slice(&ebml_bytes(&[0x57, 0x41], b"DMRun")); // WritingApp
        let dur_pos_in_info = info_body.len() + 3; // ID (2 bytes: 0x4489) + VINT size (1 byte: 0x88)
        info_body.extend_from_slice(&ebml_f64(&[0x44, 0x89], 0.0)); // Duration (patched on finish)
        let info_elem = ebml_bytes(&[0x15, 0x49, 0xA9, 0x66], &info_body);
        let info_header_len = info_elem.len() - info_body.len();
        let info_start = self.writer.stream_position()?;
        self.duration_offset = info_start + (info_header_len + dur_pos_in_info) as u64;
        self.writer.write_all(&info_elem)?;

        // Tracks (0x1654AE6B) -> TrackEntry (0xAE)
        let mut codec_private = self.av1c_prefix.clone();
        if let Some(seq_obu) = extract_av1_seq_header_obu(first_frame) {
            codec_private.extend_from_slice(&seq_obu);
        }
        let mut video_body = Vec::new();
        video_body.extend_from_slice(&ebml_uint(&[0xB0], u64::from(self.width))); // PixelWidth
        video_body.extend_from_slice(&ebml_uint(&[0xBA], u64::from(self.height))); // PixelHeight
        let mut track_body = Vec::new();
        track_body.extend_from_slice(&ebml_uint(&[0xD7], 1)); // TrackNumber = 1
        track_body.extend_from_slice(&ebml_uint(&[0x73, 0xC5], 1)); // TrackUID = 1
        track_body.extend_from_slice(&ebml_uint(&[0x83], 1)); // TrackType = Video (1)
        track_body.extend_from_slice(&ebml_uint(&[0x23, 0xE3, 0x83], 1_000_000_000 / u64::from(self.fps))); // DefaultDuration
        track_body.extend_from_slice(&ebml_bytes(&[0x86], b"V_AV1")); // CodecID
        if !codec_private.is_empty() {
            track_body.extend_from_slice(&ebml_bytes(&[0x63, 0xA2], &codec_private)); // CodecPrivate (av1C)
        }
        track_body.extend_from_slice(&ebml_bytes(&[0xE0], &video_body)); // Video
        let track_entry = ebml_bytes(&[0xAE], &track_body);
        self.writer.write_all(&ebml_bytes(&[0x16, 0x54, 0xAE, 0x6B], &track_entry))?;

        self.header_written = true;
        Ok(())
    }

    fn flush_cluster(&mut self) -> std::io::Result<()> {
        if !self.has_cluster || self.cluster_buf.is_empty() {
            return Ok(());
        }
        let elem = ebml_bytes(&[0x1F, 0x43, 0xB6, 0x75], &self.cluster_buf);
        self.writer.write_all(&elem)?;
        self.cluster_buf.clear();
        self.has_cluster = false;
        Ok(())
    }

    pub fn write_frame(&mut self, pts_ms: u64, obu_data: &[u8], is_keyframe: bool) -> std::io::Result<()> {
        if !self.header_written {
            self.write_header(obu_data)?;
        }
        let start_new_cluster = !self.has_cluster
            || (is_keyframe && pts_ms > self.cluster_start_ms)
            || pts_ms.saturating_sub(self.cluster_start_ms) >= 30_000;
        if start_new_cluster {
            self.flush_cluster()?;
            self.cluster_start_ms = pts_ms;
            self.cluster_buf
                .extend_from_slice(&ebml_uint(&[0xE7], pts_ms)); // Cluster Timecode
            self.has_cluster = true;
        }
        let rel_ms = pts_ms.saturating_sub(self.cluster_start_ms).min(i16::MAX as u64) as i16;
        let payload = strip_temporal_delimiter(obu_data);
        let mut block = Vec::with_capacity(4 + payload.len());
        block.push(0x81); // TrackNumber VINT = 1
        block.extend_from_slice(&rel_ms.to_be_bytes());
        block.push(if is_keyframe { 0x80 } else { 0x00 }); // Flags: keyframe bit
        block.extend_from_slice(payload);
        self.cluster_buf.extend_from_slice(&ebml_bytes(&[0xA3], &block)); // SimpleBlock
        self.last_pts_ms = pts_ms;
        self.frame_count += 1;
        Ok(())
    }

    pub fn finish(mut self) -> std::io::Result<()> {
        self.flush_cluster()?;
        let end_pos = self.writer.stream_position()?;
        let frame_ms = 1000.0 / f64::from(self.fps);
        let duration_ms = if self.frame_count == 0 {
            0.0
        } else {
            self.last_pts_ms as f64 + frame_ms
        };
        if self.duration_offset > 0 {
            self.writer.seek(SeekFrom::Start(self.duration_offset))?;
            self.writer.write_all(&duration_ms.to_be_bytes())?;
        }
        if self.segment_size_offset > 0 && end_pos >= self.segment_data_start {
            let seg_len = end_pos - self.segment_data_start;
            let mut size_vint = seg_len.to_be_bytes();
            size_vint[0] |= 0x01; // 8-byte VINT marker
            self.writer.seek(SeekFrom::Start(self.segment_size_offset))?;
            self.writer.write_all(&size_vint)?;
        }
        self.writer.seek(SeekFrom::Start(end_pos))?;
        self.writer.flush()?;
        Ok(())
    }
}

// ============================================================================
// Video Encoder Abstraction: Built-in Pure-Rust AV1 (rav1e) + optional ffmpeg
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq)]
enum BuiltinContainer {
    Mp4,
    Webm,
}

enum BuiltinMuxer {
    Mp4(Muxer<BufWriter<File>>),
    Webm(WebmAv1Muxer<BufWriter<File>>),
}

struct BuiltinRav1eEncoder {
    ctx: Rav1eContext<u8>,
    muxer: BuiltinMuxer,
    width: usize,
    height: usize,
    fps: u32,
}

impl BuiltinRav1eEncoder {
    fn new(
        out_path: &Path,
        width: u32,
        height: u32,
        fps: u32,
        bitrate_mbps: u32,
        container: BuiltinContainer,
    ) -> Result<Self> {
        let w = (width & !1).max(2) as usize;
        let h = (height & !1).max(2) as usize;
        let fps = fps.clamp(15, 60);
        let mut enc = EncoderConfig::with_speed_preset(10);
        enc.width = w;
        enc.height = h;
        enc.bit_depth = 8;
        enc.chroma_sampling = ChromaSampling::Cs420;
        enc.chroma_sample_position = ChromaSamplePosition::Unknown;
        enc.pixel_range = PixelRange::Limited;
        enc.color_description = Some(ColorDescription {
            color_primaries: ColorPrimaries::BT709,
            transfer_characteristics: TransferCharacteristics::BT709,
            matrix_coefficients: MatrixCoefficients::BT709,
        });
        enc.time_base = Rational::new(1, u64::from(fps));
        enc.min_key_frame_interval = u64::from(fps);
        enc.max_key_frame_interval = u64::from(fps) * 3;
        enc.low_latency = true;
        enc.speed_settings = SpeedSettings::from_preset(10);
        enc.bitrate = 0; // Constant-quality CQ mode: faster & sharper on SS13 pixel art
        enc.quantizer = match bitrate_mbps {
            0..=6 => 96,
            7..=14 => 72,
            _ => 52,
        };
        enc.tiles = 4;

        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 8))
            .unwrap_or(2);
        let cfg = Rav1eConfig::new().with_encoder_config(enc).with_threads(threads);
        let ctx: Rav1eContext<u8> = cfg
            .new_context()
            .map_err(|e| format!("Failed to initialize AV1 encoder: {e}"))?;

        let file = File::create(out_path)?;
        let writer = BufWriter::with_capacity(256 * 1024, file);
        let muxer = match container {
            BuiltinContainer::Mp4 => {
                let m = MuxerBuilder::new(writer)
                    .video(VideoCodec::Av1, w as u32, h as u32, f64::from(fps))
                    .with_fast_start(true)
                    .build()
                    .map_err(|e| format!("MP4 muxer init failed: {e}"))?;
                BuiltinMuxer::Mp4(m)
            }
            BuiltinContainer::Webm => {
                let av1c = ctx.container_sequence_header();
                BuiltinMuxer::Webm(WebmAv1Muxer::new(writer, w as u32, h as u32, fps, av1c))
            }
        };

        Ok(Self {
            ctx,
            muxer,
            width: w,
            height: h,
            fps,
        })
    }

    fn drain_packets(&mut self) -> Result<()> {
        loop {
            match self.ctx.receive_packet() {
                Ok(pkt) => {
                    let is_key = pkt.frame_type == FrameType::KEY;
                    let pts_secs = pkt.input_frameno as f64 / f64::from(self.fps);
                    match &mut self.muxer {
                        BuiltinMuxer::Mp4(m) => {
                            m.write_video(pts_secs, &pkt.data, is_key)
                                .map_err(|e| format!("MP4 write failed: {e}"))?;
                        }
                        BuiltinMuxer::Webm(m) => {
                            let pts_ms = (pts_secs * 1000.0).round() as u64;
                            m.write_frame(pts_ms, &pkt.data, is_key)?;
                        }
                    }
                }
                Err(EncoderStatus::NeedMoreData | EncoderStatus::Encoded | EncoderStatus::LimitReached) => {
                    break;
                }
                Err(EncoderStatus::EnoughData) => continue,
                Err(e) => return Err(format!("AV1 encode error: {e:?}").into()),
            }
        }
        Ok(())
    }

    fn push_rgba(&mut self, rgba: &[u8], src_w: u32, src_h: u32) -> Result<()> {
        let mut frame = self.ctx.new_frame();
        rgba_to_yuv420_bt709(
            rgba,
            src_w as usize,
            src_h as usize,
            self.width,
            self.height,
            &mut frame,
        );
        self.ctx
            .send_frame(frame)
            .map_err(|e| format!("AV1 send_frame failed: {e:?}"))?;
        self.drain_packets()
    }

    fn finish(mut self) -> Result<()> {
        self.ctx.flush();
        self.drain_packets()?;
        match self.muxer {
            BuiltinMuxer::Mp4(m) => {
                m.finish().map_err(|e| format!("MP4 finish failed: {e}"))?;
            }
            BuiltinMuxer::Webm(m) => {
                m.finish()?;
            }
        }
        Ok(())
    }
}

/// Convert RGBA8 to BT.709 limited-range YUV420p directly into a `rav1e::Frame<u8>`.
pub(crate) fn rgba_to_yuv420_bt709(
    rgba: &[u8],
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
    frame: &mut rav1e::prelude::Frame<u8>,
) {
    let copy_w = src_w.min(dst_w);
    let copy_h = src_h.min(dst_h);

    let mut y_plane = vec![16u8; dst_w * dst_h];
    let mut u_plane = vec![128u8; (dst_w / 2) * (dst_h / 2)];
    let mut v_plane = vec![128u8; (dst_w / 2) * (dst_h / 2)];

    for y in 0..copy_h {
        let row_src = y * src_w * 4;
        let row_dst = y * dst_w;
        for x in 0..copy_w {
            let p = row_src + x * 4;
            let r = i32::from(rgba[p]);
            let g = i32::from(rgba[p + 1]);
            let b = i32::from(rgba[p + 2]);
            // BT.709 limited range: Y in [16, 235]
            let luma = ((47 * r + 157 * g + 16 * b + 128) >> 8) + 16;
            y_plane[row_dst + x] = luma.clamp(16, 235) as u8;
        }
    }

    let cw = dst_w / 2;
    let ch = dst_h / 2;
    for cy in 0..ch {
        let sy0 = (cy * 2).min(copy_h.saturating_sub(1));
        let sy1 = (cy * 2 + 1).min(copy_h.saturating_sub(1));
        for cx in 0..cw {
            let sx0 = (cx * 2).min(copy_w.saturating_sub(1));
            let sx1 = (cx * 2 + 1).min(copy_w.saturating_sub(1));
            let mut r = 0i32;
            let mut g = 0i32;
            let mut b = 0i32;
            for &(sx, sy) in &[(sx0, sy0), (sx1, sy0), (sx0, sy1), (sx1, sy1)] {
                let p = (sy * src_w + sx) * 4;
                if p + 2 < rgba.len() {
                    r += i32::from(rgba[p]);
                    g += i32::from(rgba[p + 1]);
                    b += i32::from(rgba[p + 2]);
                }
            }
            r >>= 2;
            g >>= 2;
            b >>= 2;
            let u = ((-26 * r - 87 * g + 112 * b + 128) >> 8) + 128;
            let v = ((112 * r - 102 * g - 10 * b + 128) >> 8) + 128;
            u_plane[cy * cw + cx] = u.clamp(16, 240) as u8;
            v_plane[cy * cw + cx] = v.clamp(16, 240) as u8;
        }
    }

    frame.planes[0].copy_from_raw_u8(&y_plane, dst_w, 1);
    frame.planes[1].copy_from_raw_u8(&u_plane, cw, 1);
    frame.planes[2].copy_from_raw_u8(&v_plane, cw, 1);
}

struct FfmpegEncoder {
    child: Child,
    stdin: Option<ChildStdin>,
    width: usize,
    height: usize,
}

impl FfmpegEncoder {
    fn new(
        caps: &FfmpegCaps,
        out_path: &Path,
        width: u32,
        height: u32,
        fps: u32,
        bitrate_mbps: u32,
        format_id: &str,
    ) -> Result<Self> {
        let w = (width & !1).max(2);
        let h = (height & !1).max(2);
        let fps = fps.clamp(15, 60);
        let bitrate = format!("{}M", bitrate_mbps.clamp(1, 40));
        let (codec, is_mp4) = match format_id {
            "av1-mp4" => (
                caps.av1.as_deref().ok_or("ffmpeg AV1 encoder unavailable")?,
                true,
            ),
            "av1-webm" => (
                caps.av1.as_deref().ok_or("ffmpeg AV1 encoder unavailable")?,
                false,
            ),
            "hevc-mp4" => (
                caps.hevc.as_deref().ok_or("ffmpeg HEVC encoder unavailable")?,
                true,
            ),
            "vp9-webm" => (
                caps.vp9.as_deref().ok_or("ffmpeg VP9 encoder unavailable")?,
                false,
            ),
            "h264-mp4" => (
                caps.h264.as_deref().ok_or("ffmpeg H.264 encoder unavailable")?,
                true,
            ),
            other => return Err(format!("Unsupported video format: {other}").into()),
        };

        let mut args: Vec<String> = vec![
            "-y".into(),
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-f".into(),
            "rawvideo".into(),
            "-pix_fmt".into(),
            "rgba".into(),
            "-s".into(),
            format!("{w}x{h}"),
            "-r".into(),
            fps.to_string(),
            "-i".into(),
            "pipe:0".into(),
            "-c:v".into(),
            codec.into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
            "-b:v".into(),
            bitrate,
        ];
        if codec == "libsvtav1" {
            args.extend(["-preset".into(), "8".into(), "-crf".into(), "30".into()]);
        } else if codec == "libx264" || codec == "libx265" {
            args.extend(["-preset".into(), "fast".into()]);
        } else if codec == "libvpx-vp9" {
            args.extend(["-deadline".into(), "realtime".into(), "-cpu-used".into(), "4".into()]);
        }
        if is_mp4 {
            args.extend(["-movflags".into(), "+faststart".into()]);
        }
        if format_id == "hevc-mp4" {
            args.extend(["-tag:v".into(), "hvc1".into()]);
        }
        args.push(out_path.to_string_lossy().into_owned());

        let mut cmd = Command::new(&caps.bin);
        cmd.args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd.spawn().map_err(|e| format!("Failed to spawn ffmpeg: {e}"))?;
        let stdin = child.stdin.take();
        Ok(Self {
            child,
            stdin,
            width: w as usize,
            height: h as usize,
        })
    }

    fn push_rgba(&mut self, rgba: &[u8], src_w: u32, src_h: u32) -> Result<()> {
        let Some(stdin) = self.stdin.as_mut() else {
            return Err("ffmpeg stdin closed".into());
        };
        if src_w as usize == self.width && src_h as usize == self.height {
            stdin.write_all(rgba)?;
        } else {
            let mut buf = vec![0u8; self.width * self.height * 4];
            let cw = (src_w as usize).min(self.width);
            let ch = (src_h as usize).min(self.height);
            for y in 0..ch {
                let s = y * src_w as usize * 4;
                let d = y * self.width * 4;
                buf[d..d + cw * 4].copy_from_slice(&rgba[s..s + cw * 4]);
            }
            stdin.write_all(&buf)?;
        }
        Ok(())
    }

    fn finish(mut self) -> Result<()> {
        drop(self.stdin.take());
        let output = self.child.wait_with_output()?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(format!("ffmpeg exited with {}: {}", output.status, err.trim()).into());
        }
        Ok(())
    }
}

enum VideoEncoder {
    Builtin(Box<BuiltinRav1eEncoder>),
    Ffmpeg(FfmpegEncoder),
}

impl VideoEncoder {
    fn open(
        out_path: &Path,
        width: u32,
        height: u32,
        fps: u32,
        bitrate_mbps: u32,
        format_id: &str,
    ) -> Result<Self> {
        let ff = ffmpeg_caps();
        match format_id {
            "av1-mp4" => {
                if let Some(caps) = ff.filter(|c| c.av1.is_some()) {
                    if let Ok(enc) = FfmpegEncoder::new(caps, out_path, width, height, fps, bitrate_mbps, format_id) {
                        return Ok(Self::Ffmpeg(enc));
                    }
                }
                Ok(Self::Builtin(Box::new(BuiltinRav1eEncoder::new(
                    out_path,
                    width,
                    height,
                    fps,
                    bitrate_mbps,
                    BuiltinContainer::Mp4,
                )?)))
            }
            "av1-webm" => {
                if let Some(caps) = ff.filter(|c| c.av1.is_some()) {
                    if let Ok(enc) = FfmpegEncoder::new(caps, out_path, width, height, fps, bitrate_mbps, format_id) {
                        return Ok(Self::Ffmpeg(enc));
                    }
                }
                Ok(Self::Builtin(Box::new(BuiltinRav1eEncoder::new(
                    out_path,
                    width,
                    height,
                    fps,
                    bitrate_mbps,
                    BuiltinContainer::Webm,
                )?)))
            }
            "hevc-mp4" | "vp9-webm" | "h264-mp4" => {
                let caps = ff.ok_or("ffmpeg is required for this format")?;
                Ok(Self::Ffmpeg(FfmpegEncoder::new(
                    caps,
                    out_path,
                    width,
                    height,
                    fps,
                    bitrate_mbps,
                    format_id,
                )?))
            }
            other => Err(format!("Unsupported video format: {other}").into()),
        }
    }

    fn push_rgba(&mut self, rgba: &[u8], w: u32, h: u32) -> Result<()> {
        match self {
            Self::Builtin(b) => b.push_rgba(rgba, w, h),
            Self::Ffmpeg(f) => f.push_rgba(rgba, w, h),
        }
    }

    fn finish(self) -> Result<()> {
        match self {
            Self::Builtin(b) => b.finish(),
            Self::Ffmpeg(f) => f.finish(),
        }
    }
}

// ============================================================================
// Crisp 5x7 Pixel Watermark (zero font dependencies)
// ============================================================================

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x0E, 0x11, 0x01, 0x06, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        ':' => [0x00, 0x04, 0x04, 0x00, 0x04, 0x04, 0x00],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x04, 0x04, 0x08],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x04],
        '#' => [0x0A, 0x0A, 0x1F, 0x0A, 0x1F, 0x0A, 0x0A],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        '·' => [0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00],
        _ => [0x00; 7],
    }
}

pub(crate) fn draw_rgba_watermark(rgba: &mut [u8], width: u32, height: u32, label: &str) {
    let w = width as usize;
    let h = height as usize;
    if w < 64 || h < 32 || rgba.len() < w * h * 4 {
        return;
    }
    let scale = if w >= 900 { 2usize } else { 1usize };
    let chars: Vec<char> = label.chars().collect();
    let text_w = chars.len() * 6 * scale;
    let text_h = 7 * scale;
    let pad_x = 8 * scale;
    let pad_y = 5 * scale;
    let box_w = text_w + pad_x * 2;
    let box_h = text_h + pad_y * 2;
    let margin = 10;
    let x0 = w.saturating_sub(box_w + margin);
    let y0 = margin;
    let x1 = (x0 + box_w).min(w);
    let y1 = (y0 + box_h).min(h);

    // Semi-transparent dark pill background + warm gold border
    for py in y0..y1 {
        for px in x0..x1 {
            let border = px == x0 || px + 1 == x1 || py == y0 || py + 1 == y1;
            let idx = (py * w + px) * 4;
            if border {
                rgba[idx] = ((u16::from(rgba[idx]) + 234) / 2) as u8;
                rgba[idx + 1] = ((u16::from(rgba[idx + 1]) + 183) / 2) as u8;
                rgba[idx + 2] = ((u16::from(rgba[idx + 2]) + 120) / 2) as u8;
            } else {
                rgba[idx] = ((u16::from(rgba[idx]) * 72 + 11 * 184) >> 8) as u8;
                rgba[idx + 1] = ((u16::from(rgba[idx + 1]) * 72 + 14 * 184) >> 8) as u8;
                rgba[idx + 2] = ((u16::from(rgba[idx + 2]) * 72 + 20 * 184) >> 8) as u8;
            }
            rgba[idx + 3] = 255;
        }
    }

    for (ci, ch) in chars.iter().enumerate() {
        let bits = glyph_5x7(*ch);
        let gx = x0 + pad_x + ci * 6 * scale;
        let gy = y0 + pad_y;
        for (row, &mask) in bits.iter().enumerate() {
            for col in 0..5 {
                if (mask & (1 << (4 - col))) == 0 {
                    continue;
                }
                for sy in 0..scale {
                    for sx in 0..scale {
                        let px = gx + col * scale + sx;
                        let py = gy + row * scale + sy;
                        if px < x1 && py < y1 {
                            let idx = (py * w + px) * 4;
                            rgba[idx] = 246;
                            rgba[idx + 1] = 240;
                            rgba[idx + 2] = 229;
                            rgba[idx + 3] = 255;
                        }
                    }
                }
            }
        }
    }
}

fn format_tick_time(tick: u32, first: u32, rate: f64) -> String {
    let secs = ((tick.saturating_sub(first)) as f64 / rate.max(0.01)).floor() as u64;
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

// ============================================================================
// Trimmed .dmrec Clip Exporter (reconstructs startTick keyframe + compact diffs)
// ============================================================================

type RowMap = BTreeMap<u64, (String, Value)>;

fn rows_to_map(rows: &[Value]) -> RowMap {
    let mut map = BTreeMap::new();
    for r in rows {
        if let Some(id) = r.get(0).and_then(Value::as_u64) {
            if let Ok(raw) = serde_json::to_string(r) {
                map.insert(id, (raw, r.clone()));
            }
        }
    }
    map
}

fn apply_chunk_to_map(chunks: &mut HashMap<(i32, i32, i32), RowMap>, c: &Value) {
    let (Some(z), Some(cx), Some(cy)) = (
        c.get("z").and_then(Value::as_i64),
        c.get("cx").and_then(Value::as_i64),
        c.get("cy").and_then(Value::as_i64),
    ) else {
        return;
    };
    let key = (z as i32, cx as i32, cy as i32);
    if let Some(rows) = c.get("rows").and_then(Value::as_array) {
        if rows.is_empty() {
            chunks.remove(&key);
        } else {
            chunks.insert(key, rows_to_map(rows));
        }
        return;
    }
    let entry = chunks.entry(key).or_default();
    if let Some(dels) = c.get("del").and_then(Value::as_array) {
        for id in dels.iter().filter_map(Value::as_u64) {
            entry.remove(&id);
        }
    }
    if let Some(puts) = c.get("put").and_then(Value::as_array) {
        for r in puts {
            if let Some(id) = r.get(0).and_then(Value::as_u64) {
                if let Ok(raw) = serde_json::to_string(r) {
                    entry.insert(id, (raw, r.clone()));
                }
            }
        }
    }
    if entry.is_empty() {
        chunks.remove(&key);
    }
}

fn diff_row_maps(prev: &RowMap, next: &RowMap, z: i32, cx: i32, cy: i32) -> Option<Value> {
    if next.is_empty() {
        return (!prev.is_empty()).then(|| json!({"z": z, "cx": cx, "cy": cy, "rows": []}));
    }
    let mut put = Vec::new();
    let mut del = Vec::new();
    for (id, (raw, val)) in next {
        if prev.get(id).map(|(r, _)| r.as_str()) != Some(raw.as_str()) {
            put.push(val.clone());
        }
    }
    for id in prev.keys() {
        if !next.contains_key(id) {
            del.push(*id);
        }
    }
    if put.is_empty() && del.is_empty() {
        return None;
    }
    let mut obj = serde_json::Map::new();
    obj.insert("z".into(), json!(z));
    obj.insert("cx".into(), json!(cx));
    obj.insert("cy".into(), json!(cy));
    if !put.is_empty() {
        obj.insert("put".into(), Value::Array(put));
    }
    if !del.is_empty() {
        obj.insert("del".into(), json!(del));
    }
    Some(Value::Object(obj))
}

pub fn export_clip_dmrec(
    source_path: &str,
    start_tick: u32,
    end_tick: u32,
    out_dir: &Path,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(ExportProgress),
) -> Result<ExportFinished> {
    let mut archive = Archive::open(source_path)?;
    let first_arch = archive.index.segments[0].start_tick;
    let last_arch = archive.index.segments.last().unwrap().end_tick;
    let start_tick = start_tick.clamp(first_arch, last_arch);
    let end_tick = end_tick.clamp(start_tick, last_arch);
    let span = end_tick.saturating_sub(start_tick).max(1) as f64;

    on_progress(ExportProgress {
        phase: "preparing",
        fraction: 0.0,
        tick: start_tick,
        start_tick,
        end_tick,
    });

    let start_key = archive.keyframe(start_tick);
    let mut end_seg = start_key;
    while end_seg + 1 < archive.index.segments.len()
        && archive.index.segments[end_seg + 1].start_tick <= end_tick
    {
        end_seg += 1;
    }

    let mut out_bodies: Vec<Value> = Vec::new();
    if archive.flags & POV_SINGLE_VIEW != 0 {
        let seg0 = archive.segment(0)?;
        let shared_assets = seg0.ticks.first().and_then(|_| None::<Value>);
        let _ = shared_assets;
        for i in start_key..=end_seg {
            if cancel.load(Relaxed) {
                return Err("Export cancelled".into());
            }
            let seg = archive.segment(i)?;
            let ticks: Vec<Value> = seg
                .ticks
                .into_iter()
                .filter(|t| t["tick"].as_u64().unwrap_or(0) <= u64::from(end_tick))
                .collect();
            if ticks.is_empty() {
                continue;
            }
            let wt = ticks[0]["wt"].as_f64().unwrap_or(0.0);
            let is_key = i == start_key || archive.index.segments[i].keyframe;
            out_bodies.push(json!({
                "keyframe": is_key,
                "world_time_start": wt,
                "ticks": ticks,
            }));
            on_progress(ExportProgress {
                phase: "encoding",
                fraction: (i - start_key + 1) as f64 / (end_seg - start_key + 1).max(1) as f64,
                tick: end_tick,
                start_tick,
                end_tick,
            });
        }
    } else {
        let mut world_chunks: HashMap<(i32, i32, i32), RowMap> = HashMap::new();
        let mut world_mobs: Vec<Value> = Vec::new();
        let mut world_masters: Vec<Value> = Vec::new();
        let mut world_stat: Option<Value> = None;
        let mut world_wt = 0.0f64;
        let mut start_tick_events: Option<Value> = None;

        for i in start_key..=end_seg {
            if cancel.load(Relaxed) {
                return Err("Export cancelled".into());
            }
            if archive.index.segments[i].start_tick > start_tick {
                break;
            }
            let seg = archive.segment(i)?;
            if archive.index.segments[i].keyframe {
                world_chunks.clear();
                if seg.from_base {
                    for (k, rows) in archive.base_chunks(i)? {
                        if !rows.is_empty() {
                            world_chunks.insert(k, rows_to_map(&rows));
                        }
                    }
                }
            }
            for t in seg.ticks {
                let tn = t["tick"].as_u64().unwrap_or(0) as u32;
                if tn > start_tick {
                    break;
                }
                world_wt = t["wt"].as_f64().unwrap_or(world_wt);
                if let Some(ms) = t.get("screen_masters").and_then(Value::as_array) {
                    if !ms.is_empty() {
                        world_masters = ms.clone();
                    }
                }
                if let Some(cs) = t.get("chunks").and_then(Value::as_array) {
                    for c in cs {
                        apply_chunk_to_map(&mut world_chunks, c);
                    }
                }
                if let Some(ms) = t.get("mobs").and_then(Value::as_array) {
                    world_mobs = ms.clone();
                }
                if t.get("statpanels").is_some_and(Value::is_object) {
                    world_stat = t.get("statpanels").cloned();
                }
                if tn == start_tick {
                    start_tick_events = Some(t);
                }
            }
        }

        let mut baseline = world_chunks.clone();
        let mut latest = world_chunks.clone();
        let mut init_chunks: Vec<Value> = Vec::new();
        for (&(z, cx, cy), map) in &latest {
            if map.is_empty() {
                continue;
            }
            let rows: Vec<Value> = map.values().map(|(_, v)| v.clone()).collect();
            init_chunks.push(json!({"z": z, "cx": cx, "cy": cy, "base": true, "rows": rows}));
        }
        let mut init_tick = json!({
            "tick": start_tick,
            "wt": world_wt,
            "chunks": init_chunks,
            "mobs": world_mobs,
        });
        if !world_masters.is_empty() {
            init_tick["screen_masters"] = Value::Array(world_masters);
        }
        if let Some(st) = world_stat {
            init_tick["statpanels"] = st;
        }
        if let Some(ev) = start_tick_events {
            for field in ["chat", "sounds", "flicks", "markers"] {
                if let Some(arr) = ev.get(field).and_then(Value::as_array).filter(|a| !a.is_empty()) {
                    init_tick[field] = Value::Array(arr.clone());
                }
            }
        }
        let init_wt = world_wt;
        let mut last_mobs_json = serde_json::to_string(&world_mobs).unwrap_or_default();
        out_bodies.push(json!({
            "keyframe": true,
            "world_time_start": init_wt,
            "ticks": [init_tick],
        }));

        let mut batch_ticks: Vec<Value> = Vec::new();
        let mut batch_start_wt = init_wt;
        let mut last_key_wt = init_wt;
        let flush_batch = |batch: &mut Vec<Value>, start_wt: f64, bodies: &mut Vec<Value>| {
            if batch.is_empty() {
                return;
            }
            bodies.push(json!({
                "keyframe": false,
                "world_time_start": start_wt,
                "ticks": std::mem::take(batch),
            }));
        };

        for i in start_key..=end_seg {
            if cancel.load(Relaxed) {
                return Err("Export cancelled".into());
            }
            if archive.index.segments[i].end_tick <= start_tick {
                continue;
            }
            let seg = archive.segment(i)?;
            let is_src_key = archive.index.segments[i].keyframe;
            if is_src_key && i > start_key && seg.ticks[0]["tick"].as_u64().unwrap_or(0) as u32 > start_tick {
                world_chunks.clear();
                if seg.from_base {
                    for (k, rows) in archive.base_chunks(i)? {
                        if !rows.is_empty() {
                            world_chunks.insert(k, rows_to_map(&rows));
                        }
                    }
                }
            }
            for (t_idx, t) in seg.ticks.into_iter().enumerate() {
                let tn = t["tick"].as_u64().unwrap_or(0) as u32;
                if tn <= start_tick {
                    continue;
                }
                if tn > end_tick {
                    break;
                }
                world_wt = t["wt"].as_f64().unwrap_or(world_wt);
                let mut touched: HashSet<(i32, i32, i32)> = HashSet::new();
                if let Some(cs) = t.get("chunks").and_then(Value::as_array) {
                    for c in cs {
                        if let (Some(z), Some(cx), Some(cy)) = (
                            c.get("z").and_then(Value::as_i64),
                            c.get("cx").and_then(Value::as_i64),
                            c.get("cy").and_then(Value::as_i64),
                        ) {
                            touched.insert((z as i32, cx as i32, cy as i32));
                        }
                        apply_chunk_to_map(&mut world_chunks, c);
                    }
                }
                if is_src_key && t_idx == 0 {
                    touched.extend(latest.keys().copied());
                    touched.extend(world_chunks.keys().copied());
                }
                if let Some(ms) = t.get("mobs").and_then(Value::as_array) {
                    world_mobs = ms.clone();
                }
                let mobs_json = serde_json::to_string(&world_mobs).unwrap_or_default();
                let mobs_changed = mobs_json != last_mobs_json;

                if (world_wt - last_key_wt) >= 1800.0 {
                    flush_batch(&mut batch_ticks, batch_start_wt, &mut out_bodies);
                    let mut kf_chunks = Vec::new();
                    let all_keys: HashSet<_> = baseline
                        .keys()
                        .chain(world_chunks.keys())
                        .copied()
                        .collect();
                    for key @ (z, cx, cy) in all_keys {
                        let cur = world_chunks.get(&key).cloned().unwrap_or_default();
                        if cur.is_empty() {
                            latest.remove(&key);
                        } else {
                            latest.insert(key, cur.clone());
                        }
                        if let Some(base) = baseline.get(&key) {
                            if let Some(diff) = diff_row_maps(base, &cur, z, cx, cy) {
                                kf_chunks.push(diff);
                            }
                        } else if !cur.is_empty() {
                            baseline.insert(key, cur.clone());
                            let rows: Vec<Value> = cur.values().map(|(_, v)| v.clone()).collect();
                            kf_chunks.push(json!({"z": z, "cx": cx, "cy": cy, "base": true, "rows": rows}));
                        }
                    }
                    last_mobs_json = mobs_json;
                    last_key_wt = world_wt;
                    let mut kf_tick = json!({
                        "tick": tn,
                        "wt": world_wt,
                        "chunks": kf_chunks,
                        "mobs": world_mobs,
                    });
                    for field in ["statpanels", "chat", "sounds", "flicks", "markers"] {
                        if let Some(v) = t.get(field).filter(|v| !v.is_null()) {
                            kf_tick[field] = v.clone();
                        }
                    }
                    out_bodies.push(json!({
                        "keyframe": true,
                        "from_base": true,
                        "world_time_start": world_wt,
                        "ticks": [kf_tick],
                    }));
                } else {
                    let mut delta_chunks = Vec::new();
                    for key @ (z, cx, cy) in touched {
                        let cur = world_chunks.get(&key).cloned().unwrap_or_default();
                        if !baseline.contains_key(&key) && !cur.is_empty() {
                            baseline.insert(key, cur.clone());
                            latest.insert(key, cur.clone());
                            let rows: Vec<Value> = cur.values().map(|(_, v)| v.clone()).collect();
                            delta_chunks.push(json!({"z": z, "cx": cx, "cy": cy, "base": true, "rows": rows}));
                        } else {
                            let prev = latest.get(&key).cloned().unwrap_or_default();
                            if cur.is_empty() {
                                latest.remove(&key);
                            } else {
                                latest.insert(key, cur.clone());
                            }
                            if let Some(diff) = diff_row_maps(&prev, &cur, z, cx, cy) {
                                delta_chunks.push(diff);
                            }
                        }
                    }
                    let mut dt = json!({"tick": tn, "wt": world_wt});
                    if !delta_chunks.is_empty() {
                        dt["chunks"] = Value::Array(delta_chunks);
                    }
                    if mobs_changed {
                        dt["mobs"] = Value::Array(world_mobs.clone());
                        last_mobs_json = mobs_json;
                    }
                    for field in ["statpanels", "chat", "sounds", "flicks", "markers"] {
                        if let Some(v) = t.get(field).filter(|v| !v.is_null()) {
                            dt[field] = v.clone();
                        }
                    }
                    if batch_ticks.is_empty() {
                        batch_start_wt = world_wt;
                    }
                    batch_ticks.push(dt);
                    if batch_ticks.len() >= 30 || (world_wt - batch_start_wt) >= 150.0 {
                        flush_batch(&mut batch_ticks, batch_start_wt, &mut out_bodies);
                    }
                }
                on_progress(ExportProgress {
                    phase: "encoding",
                    fraction: 0.15 + 0.8 * ((tn - start_tick) as f64 / span),
                    tick: tn,
                    start_tick,
                    end_tick,
                });
            }
        }
        flush_batch(&mut batch_ticks, batch_start_wt, &mut out_bodies);
    }

    if cancel.load(Relaxed) {
        return Err("Export cancelled".into());
    }
    on_progress(ExportProgress {
        phase: "finalizing",
        fraction: 0.96,
        tick: end_tick,
        start_tick,
        end_tick,
    });

    let last_wt = out_bodies
        .last()
        .and_then(|b| b["ticks"].as_array()?.last()?["wt"].as_f64())
        .unwrap_or(0.0);
    let first_wt = out_bodies
        .first()
        .and_then(|b| b["ticks"].as_array()?.first()?["wt"].as_f64())
        .unwrap_or(0.0);
    let dur_ms = ((last_wt - first_wt).max(0.0) * 100.0).round() as u64;
    let mut clip_header = ReplayArchiveHeader {
        ended_unix_ms: Some(archive.header.started_unix_ms.saturating_add(dur_ms)),
        ..archive.header.clone()
    };
    if clip_header.z_levels.is_empty() && !archive.index.z_levels.is_empty() {
        clip_header.z_levels = archive.index.z_levels.clone();
    }
    let bytes = encode(&clip_header, archive.flags, out_bodies)?;
    fs::create_dir_all(out_dir)?;
    let filename = format_clip_filename(&archive.header.round_id, start_tick, end_tick, "dmrec");
    let final_path = unique_output_path(out_dir, &filename);
    let final_name = final_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&filename)
        .to_owned();
    let tmp_path = final_path.with_extension("dmrec.tmp");
    fs::write(&tmp_path, &bytes)?;
    fs::rename(&tmp_path, &final_path)?;
    Ok(ExportFinished {
        path: final_path,
        filename: final_name,
        size: bytes.len() as u64,
    })
}

// ============================================================================
// Offline GPU Replay Video Exporter
// ============================================================================

fn wait_for_view_assets(assets: &AssetManager, cancel: &AtomicBool, max_wait: Duration) {
    let deadline = Instant::now() + max_wait;
    while assets.in_flight_count() > 0 && Instant::now() < deadline && !cancel.load(Relaxed) {
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub fn export_clip_video(
    req: VideoExportRequest,
    assets: AssetManager,
    render_settings: RenderSettings,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(ExportProgress),
) -> Result<ExportFinished> {
    let mut player = Player::open(&req.source_path)?;
    let first_arch = player.archive.index.segments[0].start_tick;
    let last_arch = player.last();
    let start_tick = req.start_tick.clamp(first_arch, last_arch);
    let end_tick = req.end_tick.clamp(start_tick, last_arch);
    let rate = player.tick_rate();
    let speed = req.speed.clamp(0.25, 8.0);
    let fps = req.fps.clamp(15, 60);
    let width = (req.width & !1).clamp(320, 1920);
    let height = (req.height & !1).clamp(240, 1440);

    let ext = match req.format_id.as_str() {
        "av1-webm" | "vp9-webm" => "webm",
        _ => "mp4",
    };

    on_progress(ExportProgress {
        phase: "preparing",
        fraction: 0.05,
        tick: start_tick,
        start_tick,
        end_tick,
    });

    if (player.archive.flags & FULL_WORLD) != 0 {
        player.camera = req.camera;
        player.follow = req.follow;
    }

    let gpu = GpuContext::initialize_headless()
        .map_err(|e| format!("Failed to initialize GPU for offline video export: {e}"))?;
    let mut compositor = WgpuCompositor::new_for_gpu(&gpu, width, height);
    let mut camera = CameraFollow::new(render_settings.smooth_camera);
    let mut current_view: Option<std::sync::Arc<DecodedView>> = None;
    let mut view_rev = 0u64;

    // Seek to start_tick and warm up textures/assets before encoding frame 0.
    let init_events = player.seek(start_tick)?;
    for ev in init_events {
        if let SessionEvent::View(v) = ev {
            if let Some(wt) = v.wt {
                camera.sync_clock(wt, 0.0);
            }
            camera.on_view(&v, 0.0);
            current_view = Some(v);
            view_rev += 1;
        }
    }
    if let Some(view) = current_view.as_deref() {
        // Trigger initial asset requests via a warmup pass.
        let mut enc = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("dmrun_export_warmup"),
            });
        compositor.notify_view_revision(view_rev);
        compositor.render_scene_with_extras(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            Some(view),
            &camera,
            &assets,
            &render_settings,
            DpiScale::new(1.0),
            0.0,
            view.wt.unwrap_or(0.0),
            None,
        );
        gpu.queue.submit(Some(enc.finish()));
        gpu.device.poll(wgpu::Maintain::Wait);
        wait_for_view_assets(&assets, cancel, Duration::from_millis(800));
    }

    let out_dir = recorder::directory()?;
    fs::create_dir_all(&out_dir)?;
    let filename = format_clip_filename(&player.archive.header.round_id, start_tick, end_tick, ext);
    let final_path = unique_output_path(&out_dir, &filename);
    let final_name = final_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&filename)
        .to_owned();
    let tmp_path = final_path.with_extension(format!("{ext}.tmp"));

    let mut encoder = VideoEncoder::open(
        &tmp_path,
        width,
        height,
        fps,
        req.bitrate_mbps,
        &req.format_id,
    )?;

    let span_ticks = f64::from(end_tick.saturating_sub(start_tick));
    let clip_secs = (span_ticks / rate.max(0.01)) / speed;
    let total_frames = ((clip_secs * f64::from(fps)).ceil() as u64).max(1);
    let mut last_tick = start_tick;

    let encode_result: Result<()> = (|| {
        for frame_idx in 0..total_frames {
            if cancel.load(Relaxed) {
                return Err("Export cancelled".into());
            }
            let video_sec = frame_idx as f64 / f64::from(fps);
            let sim_sec = video_sec * speed;
            let now_ms = video_sec * 1000.0;
            let target_tick = (start_tick + (sim_sec * rate).floor() as u32).min(end_tick);
            if target_tick > last_tick {
                let events = player.seek_forward(target_tick)?;
                for ev in events {
                    if let SessionEvent::View(v) = ev {
                        if let Some(wt) = v.wt {
                            camera.sync_clock(wt, now_ms);
                        }
                        let prev_atoms = current_view
                            .as_ref()
                            .map_or(&[][..], |pv| pv.atoms.as_slice());
                        camera.on_view_with_edge_forget_and_prev(prev_atoms, &v, now_ms, &[]);
                        current_view = Some(v);
                        view_rev += 1;
                    }
                }
                last_tick = target_tick;
                if assets.in_flight_count() > 0 {
                    wait_for_view_assets(&assets, cancel, Duration::from_millis(250));
                }
            }

            let time_ds = current_view
                .as_ref()
                .and_then(|v| v.wt)
                .unwrap_or(0.0)
                + (sim_sec * 10.0) % 10.0;
            let mut enc = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("dmrun_export_frame"),
                });
            compositor.notify_view_revision(view_rev);
            compositor.render_scene_with_extras(
                &gpu.device,
                &gpu.queue,
                &mut enc,
                current_view.as_deref(),
                &camera,
                &assets,
                &render_settings,
                DpiScale::new(1.0),
                now_ms,
                time_ds,
                None,
            );
            gpu.queue.submit(Some(enc.finish()));
            gpu.device.poll(wgpu::Maintain::Wait);

            let (rw, rh, mut pixels) = compositor
                .readback_output_rgba(&gpu.device, &gpu.queue)
                .map_err(|e| format!("GPU frame readback failed: {e}"))?;

            if req.watermark {
                let ts = format_tick_time(last_tick, first_arch, rate);
                let label = if (player.archive.flags & FULL_WORLD) != 0 {
                    format!(
                        "{ts} · #{last_tick} · {},{} Z{}",
                        player.camera[0], player.camera[1], player.camera[2]
                    )
                } else {
                    format!("{ts} · #{last_tick}")
                };
                draw_rgba_watermark(&mut pixels, rw, rh, &label);
            }

            encoder.push_rgba(&pixels, rw, rh)?;
            if frame_idx % 4 == 0 || frame_idx + 1 == total_frames {
                on_progress(ExportProgress {
                    phase: "recording",
                    fraction: (frame_idx + 1) as f64 / total_frames as f64,
                    tick: last_tick,
                    start_tick,
                    end_tick,
                });
            }
        }
        on_progress(ExportProgress {
            phase: "finalizing",
            fraction: 0.99,
            tick: end_tick,
            start_tick,
            end_tick,
        });
        encoder.finish()
    })();

    if let Err(e) = encode_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }

    fs::rename(&tmp_path, &final_path)?;
    let size = fs::metadata(&final_path)?.len();
    Ok(ExportFinished {
        path: final_path,
        filename: final_name,
        size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_rgba(w: u32, h: u32, frame: u32) -> Vec<u8> {
        let mut buf = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                buf[i] = ((x + frame * 11) % 256) as u8;
                buf[i + 1] = ((y + frame * 7) % 256) as u8;
                buf[i + 2] = ((x ^ y) % 256) as u8;
                buf[i + 3] = 255;
            }
        }
        buf
    }

    #[test]
    fn builtin_rav1e_encodes_valid_av1_mp4_and_webm() {
        let dir = std::env::temp_dir().join(format!(
            "dmrun_av1_export_test_{}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();

        // 1. Built-in AV1 -> MP4 (fast-start ftyp/moov/av01/mdat)
        let mp4_path = dir.join("clip.mp4");
        let mut mp4_enc = BuiltinRav1eEncoder::new(&mp4_path, 160, 120, 30, 4, BuiltinContainer::Mp4).unwrap();
        for f in 0..6 {
            let mut px = synthetic_rgba(160, 120, f);
            draw_rgba_watermark(&mut px, 160, 120, "00:01 · #12 · 10,20 Z1");
            mp4_enc.push_rgba(&px, 160, 120).unwrap();
        }
        mp4_enc.finish().unwrap();
        let mp4_bytes = fs::read(&mp4_path).unwrap();
        assert!(mp4_bytes.len() > 256, "MP4 too small: {}", mp4_bytes.len());
        assert_eq!(&mp4_bytes[4..8], b"ftyp");
        assert!(mp4_bytes.windows(4).any(|w| w == b"moov"));
        assert!(mp4_bytes.windows(4).any(|w| w == b"av01"));

        // 2. Built-in AV1 -> WebM (EBML + webm + V_AV1 + Cluster)
        let webm_path = dir.join("clip.webm");
        let mut webm_enc = BuiltinRav1eEncoder::new(&webm_path, 160, 120, 30, 4, BuiltinContainer::Webm).unwrap();
        for f in 0..6 {
            let px = synthetic_rgba(160, 120, f);
            webm_enc.push_rgba(&px, 160, 120).unwrap();
        }
        webm_enc.finish().unwrap();
        let webm_bytes = fs::read(&webm_path).unwrap();
        assert!(webm_bytes.len() > 256, "WebM too small: {}", webm_bytes.len());
        assert_eq!(&webm_bytes[0..4], &[0x1A, 0x45, 0xDF, 0xA3]);
        assert!(webm_bytes.windows(4).any(|w| w == b"webm"));
        assert!(webm_bytes.windows(5).any(|w| w == b"V_AV1"));
        assert!(webm_bytes.windows(4).any(|w| w == [0x1F, 0x43, 0xB6, 0x75]));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_clip_dmrec_reconstructs_from_base_and_verifies_sha256() {
        let dir = std::env::temp_dir().join(format!(
            "dmrun_clip_dmrec_test_{}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("source.dmrec");
        let hdr = ReplayArchiveHeader {
            round_id: json!("r-99"),
            world_name: "World".into(),
            map_name: "Station".into(),
            max_x: 32,
            max_y: 32,
            max_z: 2,
            icon_size: 32,
            tick_lag: 0.5,
            record_hz: 2.0,
            started_unix_ms: 1700000000000,
            ended_unix_ms: Some(1700000010000),
            asset_base_url: None,
            asset_hash: None,
            z_levels: Vec::new(),
        };
        let src_bytes = encode(
            &hdr,
            FULL_WORLD,
            [
                json!({
                    "keyframe": true,
                    "world_time_start": 0.0,
                    "ticks": [{"tick": 0, "wt": 0.0, "chunks": [{"z":1,"cx":0,"cy":0,"base":true,"rows":[[1,5,5,1,"floor",{}],[2,6,5,1,"mob",{}]]}]}]
                }),
                json!({
                    "keyframe": false,
                    "world_time_start": 5.0,
                    "ticks": [
                        {"tick": 1, "wt": 5.0, "chunks": [{"z":1,"cx":0,"cy":0,"put":[[2,7,5,1,"mob",{}]]}]},
                        {"tick": 2, "wt": 10.0, "chunks": [{"z":1,"cx":0,"cy":0,"put":[[3,8,5,1,"box",{}]]}]}
                    ]
                }),
                json!({
                    "keyframe": true,
                    "from_base": true,
                    "world_time_start": 15.0,
                    "ticks": [{"tick": 3, "wt": 15.0, "chunks": [{"z":1,"cx":0,"cy":0,"del":[2],"put":[[3,8,5,1,"box",{}]]}]}]
                }),
            ],
        )
        .unwrap();
        fs::write(&src, src_bytes).unwrap();

        let cancel = AtomicBool::new(false);
        let out = export_clip_dmrec(src.to_str().unwrap(), 2, 3, &dir, &cancel, |_| {}).unwrap();
        let mut p = Player::open(out.path.to_str().unwrap()).unwrap();
        assert_eq!(p.archive.index.segments[0].start_tick, 2);
        assert_eq!(p.last(), 3);
        p.camera = [6, 5, 1];
        let at2 = p.seek(2).unwrap();
        let v2 = at2
            .iter()
            .find_map(|e| match e {
                SessionEvent::View(v) => Some(v),
                _ => None,
            })
            .unwrap();
        let mut ids2: Vec<u64> = v2.atoms.iter().map(|a| a.id).collect();
        ids2.sort();
        assert_eq!(ids2, vec![1, 2, 3]);

        let at3 = p.seek(3).unwrap();
        let v3 = at3
            .iter()
            .find_map(|e| match e {
                SessionEvent::View(v) => Some(v),
                _ => None,
            })
            .unwrap();
        let mut ids3: Vec<u64> = v3.atoms.iter().map(|a| a.id).collect();
        ids3.sort();
        assert_eq!(ids3, vec![1, 3]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detect_available_formats_always_exposes_builtin_av1_mp4_and_webm() {
        let fmts = detect_available_formats();
        assert!(fmts.iter().any(|f| f.id == "av1-mp4"));
        assert!(fmts.iter().any(|f| f.id == "av1-webm"));
    }
}
