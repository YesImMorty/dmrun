use crate::protocol::{DecodedView, HttpClient, ServerEndpoint, SoundCue, SoundQueryState};
use crate::scene::assets::{DiskCache, RscManifest, rsc_manifest_path_hash};
use lru::LruCache;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::f32::consts::PI;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

#[cfg(feature = "audio")]
mod output;
#[cfg(test)]
mod recovery_tests;

/// BYOND sound status flags & mixer math re-exported from `dmrun-client-core`
/// so Native and Web WASM never diverge on `SOUND_STREAM = 4` vs `SOUND_UPDATE = 16`.
pub use dmrun_client_core::audio_math::{
    AudioBus, SOUND_MUTE, SOUND_PAUSED, SOUND_STREAM, SOUND_UPDATE, playback_rate_of,
};

/// Bounded in-memory sound cache budget (48 MiB combined across raw streams & decoded PCM clips).
const MAX_SOUND_CACHE_BYTES: usize = 48 * 1024 * 1024;
const MAX_SOUND_CACHE_ENTRIES: usize = 512;
/// Maximum compressed file size eligible for off-thread eager PCM decoding (256 KiB).
#[cfg_attr(not(feature = "audio"), allow(dead_code))]
const MAX_PCM_COMPRESSED_BYTES: usize = 256 * 1024;
/// Maximum decoded `f32` PCM buffer size cached per short SFX clip (2 MiB = 524,288 samples).
#[cfg_attr(not(feature = "audio"), allow(dead_code))]
const MAX_PCM_DECODED_BYTES: usize = 2 * 1024 * 1024;
#[cfg_attr(not(feature = "audio"), allow(dead_code))]
const MAX_PCM_DECODED_SAMPLES: usize = MAX_PCM_DECODED_BYTES / std::mem::size_of::<f32>();
/// Bounded persistent on-disk audio cache budget (`<cache_dir>/dmrun-audio/`, 256 MiB).
pub const MAX_AUDIO_DISK_CACHE_BYTES: u64 = 256 * 1024 * 1024;
/// Maximum concurrent audio HTTP downloads so sound bursts don't open dozens of TCP sockets.
const MAX_CONCURRENT_AUDIO_HTTP: usize = 4;

pub use acoustics::{
    CLEAR_LOWPASS_HZ, DOUBLE_WALL_LOWPASS_HZ, HEAVY_WALL_LOWPASS_HZ, SINGLE_WALL_LOWPASS_HZ,
    VACUUM_LOWPASS_HZ,
};
use dmrun_client_core::acoustics;

fn default_true() -> bool {
    true
}

fn default_occlusion_strength() -> f32 {
    acoustics::AcousticSettings::default().occlusion_strength
}

fn default_reverb_amount() -> f32 {
    acoustics::AcousticSettings::default().reverb_amount
}

/// Behavior for game audio when the desktop window loses focus or is minimized.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackgroundAudio {
    /// Keep full volume in the background (`100%`).
    Off,
    /// Duck audio to `25%` in the background (default, matching Web `sound.ts`).
    #[default]
    Duck,
    /// Mute audio (`0%`) while unfocused or minimized.
    Mute,
}

impl BackgroundAudio {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Duck => "duck",
            Self::Mute => "mute",
        }
    }

    pub fn parse_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" => Some(Self::Off),
            "duck" => Some(Self::Duck),
            "mute" => Some(Self::Mute),
            _ => None,
        }
    }

    /// Gain multiplier applied for the current window focus state (`1.0` when focused).
    #[inline]
    pub fn focus_gain(self, focused: bool) -> f32 {
        if focused {
            1.0
        } else {
            match self {
                Self::Off => 1.0,
                Self::Duck => 0.25,
                Self::Mute => 0.0,
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AcousticHud {
    #[default]
    Off,
    Minimal,
    Accessibility,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct AcousticPulseMsg {
    pub sector: u8,
    pub intensity: u8,
    pub diffusion: u8,
    pub category: &'static str,
    pub duration_ms: u32,
}

const PULSE_WINDOW: Duration = Duration::from_millis(100);

/// One fixed merge window per direction. Keep the strongest cue and never
/// extend the deadline, even for a continuous stream of footsteps.
#[derive(Default)]
struct AcousticPulses {
    merging: [Option<(Instant, AcousticPulseMsg)>; 8],
    ready: [Option<AcousticPulseMsg>; 8],
}

impl AcousticPulses {
    #[cfg(any(feature = "audio", test))]
    fn played(
        &mut self,
        now: Instant,
        cue: &SoundCue,
        bus: AudioBus,
        sink_gain: f32,
        params: SpatialAcousticParams,
        mode: AcousticHud,
    ) {
        let gain = sink_gain * params.gain;
        let (dx, dy) = (cue.x, if cue.y != 0. { cue.y } else { cue.z });
        if mode == AcousticHud::Off
            || bus != AudioBus::Sfx
            || !gain.is_finite()
            || gain < 0.03
            || cue.status & (SOUND_MUTE | SOUND_PAUSED | SOUND_UPDATE) != 0
            || !dx.is_finite()
            || !dy.is_finite()
            || (dx == 0. && dy == 0.)
        {
            return;
        }
        let Some(file) = cue.file.as_deref().filter(|f| !f.is_empty()) else {
            return;
        };
        if file.split(['/', '\\', '_', '.', '-']).any(|part| {
            [
                "ui",
                "interface",
                "tgui",
                "button",
                "buttons",
                "hud",
                "music",
                "lobby",
            ]
            .iter()
            .any(|k| part.eq_ignore_ascii_case(k))
        }) {
            return;
        }
        let has = |key| contains_ascii_case_insensitive(file, key);
        let category = match cue.category.as_deref() {
            Some("ui" | "music" | "ambience") => return,
            Some("alarm") => "alarm",
            Some("footstep") => "footstep",
            Some("impact") => "impact",
            Some("sfx") => "sfx",
            _ if has("alarm") || has("siren") => "alarm",
            _ if has("footstep") || has("steps/") || has("step_") => "footstep",
            _ if has("impact") || has("crash") || has("smash") => "impact",
            _ => "sfx",
        };
        let duration_ms = match category {
            "alarm" => 900,
            "footstep" => 350,
            _ => 600,
        };
        let sector = ((dx.atan2(dy) / (PI / 4.)).round() as i32).rem_euclid(8) as usize;
        let msg = AcousticPulseMsg {
            sector: sector as u8,
            intensity: (gain.clamp(0., 1.) * 255.).round() as u8,
            diffusion: (params.walls_occluded.min(8) * 24 + 63 * u32::from(params.in_vacuum)) as u8,
            category,
            duration_ms,
        };
        let slot = &mut self.merging[sector];
        if let Some((start, prev)) = slot {
            if now.saturating_duration_since(*start) < PULSE_WINDOW {
                if msg.intensity > prev.intensity {
                    prev.category = msg.category;
                }
                prev.intensity = prev.intensity.max(msg.intensity);
                prev.diffusion = prev.diffusion.max(msg.diffusion);
                prev.duration_ms = prev.duration_ms.max(msg.duration_ms);
                return;
            }
            self.ready[sector] = Some(*prev);
        }
        *slot = Some((now, msg));
    }

    fn drain(&mut self, now: Instant, mut send: impl FnMut(AcousticPulseMsg)) {
        for (ready, slot) in self.ready.iter_mut().zip(&mut self.merging) {
            if let Some(msg) = ready.take() {
                send(msg);
            }
            if slot.is_some_and(|(at, _)| now.saturating_duration_since(at) >= PULSE_WINDOW) {
                send(slot.take().unwrap().1);
            }
        }
    }
}

/// 4-bus mixer & 3A spatial acoustics configuration controlled from the Settings & Telemetry drawer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioMixerConfig {
    #[serde(default, alias = "acousticHud")]
    pub acoustic_hud: AcousticHud,
    pub master: f32,
    pub music: f32,
    pub sfx: f32,
    pub ambience: f32,
    pub muted: bool,
    /// Auto-duck / mute policy when the desktop window is unfocused or minimized.
    #[serde(default, alias = "backgroundAudio", alias = "background")]
    pub background_audio: BackgroundAudio,
    /// Enable 3A voxel/wall-occlusion spatial acoustics (low-pass muffle, vacuum drop, hallway reverb).
    #[serde(default = "default_true")]
    pub spatial_acoustics: bool,
    /// Wall occlusion intensity (`0.0` = off, `1.0` = full physical muffle).
    #[serde(default = "default_occlusion_strength")]
    pub occlusion_strength: f32,
    /// Indoor hallway reverb wet amount (`0.0..=1.0`).
    #[serde(default = "default_reverb_amount")]
    pub reverb_amount: f32,
}

/// Convenience alias for `AudioMixerConfig`.
pub type AudioConfig = AudioMixerConfig;

impl Default for AudioMixerConfig {
    fn default() -> Self {
        Self {
            acoustic_hud: AcousticHud::Off,
            master: 0.85,
            music: 0.70,
            sfx: 0.90,
            ambience: 0.65,
            muted: false,
            background_audio: BackgroundAudio::Duck,
            spatial_acoustics: true,
            occlusion_strength: default_occlusion_strength(),
            reverb_amount: default_reverb_amount(),
        }
    }
}

impl AudioMixerConfig {
    pub fn effective_gain(&self, bus: AudioBus, cue_volume: f32) -> f32 {
        if self.muted {
            return 0.0;
        }
        let bus_gain = match bus {
            AudioBus::Music => self.music,
            AudioBus::Sfx => self.sfx,
            AudioBus::Ambience => self.ambience,
        };
        (self.master * bus_gain * (cue_volume / 100.0)).clamp(0.0, 1.0)
    }

    pub fn effective_gain_with_focus(
        &self,
        bus: AudioBus,
        cue_volume: f32,
        window_focused: bool,
    ) -> f32 {
        let bg = self.background_audio.focus_gain(window_focused);
        if bg <= 0.0 {
            return 0.0;
        }
        (self.effective_gain(bus, cue_volume) * bg).clamp(0.0, 1.0)
    }
}

/// Classify a BYOND `SoundCue` into one of our three mixer sub-buses via `dmrun-client-core`.
pub fn classify_sound_bus(cue: &SoundCue) -> AudioBus {
    dmrun_client_core::audio_math::classify_sound_bus_from_meta(
        cue.channel,
        cue.file.as_deref(),
        cue.repeat,
        cue.volume,
    )
}

// ── Spatial Acoustics Engine (2D Voxel Wall-Occlusion + Vacuum + Reverb) ─────

/// Computed per-sound spatial acoustic parameters from 2D grid raycasting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpatialAcousticParams {
    /// Combined distance + wall-occlusion + vacuum gain multiplier (`0.0..=1.0`).
    pub gain: f32,
    /// Stereo pan (`-1.0` full left .. `+1.0` full right).
    pub pan: f32,
    /// Low-pass filter cutoff frequency in Hz (`260 Hz` .. `22_000 Hz`).
    pub lowpass_cutoff_hz: f32,
    /// Indoor hallway reverb wet/dry mix (`0.0..=0.65`, `0.0` in vacuum).
    pub reverb_mix: f32,
    /// Air-conduction multiplier (`1.0` pressurized indoor, `<= 0.18` in space/vacuum).
    pub vacuum_attenuation: f32,
    /// Number of opaque wall tiles traversed between listener and source.
    pub walls_occluded: u32,
    /// True when listener, source, or acoustic path intersects space/vacuum.
    pub in_vacuum: bool,
}

impl Default for SpatialAcousticParams {
    fn default() -> Self {
        Self::clear()
    }
}

impl SpatialAcousticParams {
    pub fn clear() -> Self {
        Self {
            gain: 1.0,
            pan: 0.0,
            lowpass_cutoff_hz: CLEAR_LOWPASS_HZ,
            reverb_mix: 0.0,
            vacuum_attenuation: 1.0,
            walls_occluded: 0,
            in_vacuum: false,
        }
    }
}

/// Live spatial acoustic telemetry surfaced in the Settings & Telemetry drawer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AcousticTelemetry {
    pub last_params: SpatialAcousticParams,
    pub occluded_cues_total: u64,
    pub vacuum_cues_total: u64,
    pub spatial_cues_total: u64,
    pub listener_in_vacuum: bool,
}

impl Default for AcousticTelemetry {
    fn default() -> Self {
        Self {
            last_params: SpatialAcousticParams::clear(),
            occluded_cues_total: 0,
            vacuum_cues_total: 0,
            spatial_cues_total: 0,
            listener_in_vacuum: false,
        }
    }
}

/// Visible tile opacity & vacuum grid built from the latest authoritative `DecodedView`
/// for real-time 2D acoustic raycasting.
#[derive(Debug, Clone)]
pub struct AcousticGrid {
    pub cx: i32,
    pub cy: i32,
    pub rx: i32,
    pub ry: i32,
    grid: acoustics::AcousticGrid,
}

impl std::ops::Deref for AcousticGrid {
    type Target = acoustics::AcousticGrid;
    fn deref(&self) -> &Self::Target {
        &self.grid
    }
}
impl std::ops::DerefMut for AcousticGrid {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.grid
    }
}

impl AcousticGrid {
    pub fn new(cx: i32, cy: i32, rx: i32, ry: i32) -> Self {
        Self {
            cx,
            cy,
            rx,
            ry,
            grid: acoustics::AcousticGrid::new(cx, cy, rx, ry),
        }
    }

    pub fn from_view(view: &DecodedView) -> Self {
        Self::from_view_with_sig(view).0
    }

    /// Build both `AcousticGrid` and its `AcousticGridSignature` in a single pass over `view.atoms`.
    fn from_view_with_sig(view: &DecodedView) -> (Self, AcousticGridSignature) {
        const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
        const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

        #[inline]
        fn mix_bytes(mut h: u64, bytes: &[u8]) -> u64 {
            for &b in bytes {
                h ^= u64::from(b);
                h = h.wrapping_mul(FNV_PRIME);
            }
            h ^= 0xFF;
            h.wrapping_mul(FNV_PRIME)
        }

        let (cx, cy, rx, ry) = (view.cx, view.cy, view.rx, view.ry);
        let mut grid = acoustics::AcousticGrid::from_masks(
            cx,
            cy,
            rx,
            ry,
            view.sight_turf_opaque.as_deref(),
            view.sight_opaque.as_deref(),
            None,
        );

        let cols = (2 * i64::from(rx) + 1).max(1) as usize;
        let rows = (2 * i64::from(ry) + 1).max(1) as usize;
        let expected_hex = cols.saturating_mul(rows).div_ceil(4);
        let effective_opaque = view
            .sight_turf_opaque
            .as_deref()
            .filter(|h| h.len() == expected_hex)
            .or(view.sight_opaque.as_deref());
        let (sight_opaque_len, sight_opaque_hash) = match effective_opaque {
            Some(hex) => (hex.len(), mix_bytes(FNV_OFFSET, hex.as_bytes())),
            None => (0, 0),
        };

        let mut tile_count = 0usize;
        let mut turf_hash = FNV_OFFSET;
        // The wire view supplies space as ordinary turf appearances.
        for atom in &view.atoms {
            if atom.rank != 0 {
                continue;
            }
            tile_count += 1;
            let name = atom.name.as_ref();
            let icon = atom.app.i.as_deref().unwrap_or("");
            let state = atom.app.s.as_deref().unwrap_or("");
            turf_hash = mix_bytes(turf_hash, &atom.x.to_le_bytes());
            turf_hash = mix_bytes(turf_hash, &atom.y.to_le_bytes());
            turf_hash = mix_bytes(turf_hash, name.as_bytes());
            turf_hash = mix_bytes(turf_hash, icon.as_bytes());
            turf_hash = mix_bytes(turf_hash, state.as_bytes());

            if is_space_turf(name, icon, state) {
                grid.set_vacuum(atom.x, atom.y, true);
            } else if is_opaque_wall_turf(name, icon, state) {
                grid.set_opaque(atom.x, atom.y, true);
            }
        }
        let sig = AcousticGridSignature {
            cx,
            cy,
            rx,
            ry,
            sight_opaque_len,
            sight_opaque_hash,
            tile_count,
            turf_hash,
        };
        (
            Self {
                cx,
                cy,
                rx,
                ry,
                grid,
            },
            sig,
        )
    }
}

/// Compact fingerprint of a `DecodedView`'s acoustic layout `(cx, cy, rx, ry, sight_opaque,
/// tile_count, turf_hash)` used to skip redundant `AcousticGrid::from_view` rebuilds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AcousticGridSignature {
    cx: i32,
    cy: i32,
    rx: i32,
    ry: i32,
    sight_opaque_len: usize,
    sight_opaque_hash: u64,
    tile_count: usize,
    turf_hash: u64,
}

impl AcousticGridSignature {
    fn from_view(view: &DecodedView) -> Self {
        const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
        const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

        #[inline]
        fn mix_bytes(mut h: u64, bytes: &[u8]) -> u64 {
            for &b in bytes {
                h ^= u64::from(b);
                h = h.wrapping_mul(FNV_PRIME);
            }
            h ^= 0xFF;
            h.wrapping_mul(FNV_PRIME)
        }

        let cols = (2 * i64::from(view.rx) + 1).max(1) as usize;
        let rows = (2 * i64::from(view.ry) + 1).max(1) as usize;
        let expected_hex = cols.saturating_mul(rows).div_ceil(4);
        let effective_opaque = view
            .sight_turf_opaque
            .as_deref()
            .filter(|h| h.len() == expected_hex)
            .or(view.sight_opaque.as_deref());
        let (sight_opaque_len, sight_opaque_hash) = match effective_opaque {
            Some(hex) => (hex.len(), mix_bytes(FNV_OFFSET, hex.as_bytes())),
            None => (0, 0),
        };

        let mut tile_count = 0usize;
        let mut turf_hash = FNV_OFFSET;
        for atom in &view.atoms {
            if atom.rank != 0 {
                continue;
            }
            tile_count += 1;
            turf_hash = mix_bytes(turf_hash, &atom.x.to_le_bytes());
            turf_hash = mix_bytes(turf_hash, &atom.y.to_le_bytes());
            turf_hash = mix_bytes(turf_hash, atom.name.as_bytes());
            turf_hash = mix_bytes(turf_hash, atom.app.i.as_deref().unwrap_or("").as_bytes());
            turf_hash = mix_bytes(turf_hash, atom.app.s.as_deref().unwrap_or("").as_bytes());
        }

        Self {
            cx: view.cx,
            cy: view.cy,
            rx: view.rx,
            ry: view.ry,
            sight_opaque_len,
            sight_opaque_hash,
            tile_count,
            turf_hash,
        }
    }
}

/// Zero-allocation ASCII case-insensitive substring check (`needle_lower` must be lowercase ASCII).
#[inline]
fn contains_ascii_case_insensitive(haystack: &str, needle_lower: &str) -> bool {
    let n = needle_lower.as_bytes();
    if n.is_empty() {
        return true;
    }
    let h = haystack.as_bytes();
    if n.len() > h.len() {
        return false;
    }
    let first = n[0];
    let limit = h.len() - n.len();
    for i in 0..=limit {
        if h[i].to_ascii_lowercase() == first
            && h[i + 1..i + n.len()]
                .iter()
                .zip(&n[1..])
                .all(|(&hb, &nb)| hb.to_ascii_lowercase() == nb)
        {
            return true;
        }
    }
    false
}

/// Zero-allocation ASCII case-insensitive prefix check (`prefix_lower` must be lowercase ASCII).
#[inline]
fn starts_with_ascii_case_insensitive(haystack: &str, prefix_lower: &str) -> bool {
    let p = prefix_lower.as_bytes();
    let h = haystack.as_bytes();
    h.len() >= p.len() && h[..p.len()].eq_ignore_ascii_case(p)
}

fn is_space_turf(name: &str, icon: &str, state: &str) -> bool {
    name.eq_ignore_ascii_case("space")
        || contains_ascii_case_insensitive(name, "open space")
        || contains_ascii_case_insensitive(name, "vacuum")
        || contains_ascii_case_insensitive(icon, "space.dmi")
        || state.eq_ignore_ascii_case("space")
        || starts_with_ascii_case_insensitive(state, "space_")
}

fn is_opaque_wall_turf(name: &str, icon: &str, state: &str) -> bool {
    if contains_ascii_case_insensitive(name, "floor")
        || contains_ascii_case_insensitive(name, "plating")
        || contains_ascii_case_insensitive(name, "carpet")
    {
        return false;
    }
    contains_ascii_case_insensitive(name, "wall")
        || contains_ascii_case_insensitive(name, "rock")
        || contains_ascii_case_insensitive(icon, "/walls")
        || contains_ascii_case_insensitive(icon, "rwall")
        || starts_with_ascii_case_insensitive(state, "wall")
        || starts_with_ascii_case_insensitive(state, "rwall")
}

/// Compute 3A spatial acoustic parameters by raycasting `(listener_x, listener_y) -> (source_x, source_y)`
/// through the visible `AcousticGrid`.
pub fn compute_spatial_acoustics(
    grid: &AcousticGrid,
    listener_x: i32,
    listener_y: i32,
    source_x: i32,
    source_y: i32,
    falloff: f32,
    config: &AudioMixerConfig,
) -> SpatialAcousticParams {
    let listener = (listener_x, listener_y);
    let source = (source_x, source_y);
    let settings = acoustics::AcousticSettings {
        occlusion_strength: config.occlusion_strength,
        reverb_amount: config.reverb_amount,
    };
    let result = acoustics::compute_with_settings(grid, listener, source, falloff, settings);
    // Native exposes signed pan to the mixer and supports BYOND cue overrides.
    let pan = (result.pan_r.atan2(result.pan_l) / std::f32::consts::FRAC_PI_4 - 1.).clamp(-1., 1.);
    if !config.spatial_acoustics {
        return SpatialAcousticParams {
            pan,
            ..SpatialAcousticParams::clear()
        };
    }

    // The core returns combined gain. Only disambiguate vacuum from heavy
    // walls for telemetry on paths at or below the vacuum cutoff.
    let in_vacuum = result.lowpass_cutoff_hz <= VACUUM_LOWPASS_HZ
        && grid
            .raycast_occlusion(listener_x, listener_y, source_x, source_y)
            .1;
    let vacuum_attenuation = if in_vacuum {
        let adjacent = source_x.abs_diff(listener_x) <= 1 && source_y.abs_diff(listener_y) <= 1;
        let transmission = if adjacent { 0.18 } else { 0.04 };
        1. - settings.occlusion_strength.clamp(0., 1.) * (1. - transmission)
    } else {
        1.
    };
    SpatialAcousticParams {
        gain: result.occlusion_gain,
        pan,
        lowpass_cutoff_hz: result.lowpass_cutoff_hz,
        reverb_mix: result.reverb_mix,
        vacuum_attenuation,
        walls_occluded: result.wall_hits,
        in_vacuum,
    }
}

/// Evaluate spatial acoustics for a BYOND `SoundCue` against an optional `AcousticGrid`.
/// Non-positional music/UI cues (`x == 0 && y == 0 && z == 0`) remain unoccluded.
pub fn compute_cue_acoustics(
    grid: Option<&AcousticGrid>,
    cue: &SoundCue,
    config: &AudioMixerConfig,
) -> SpatialAcousticParams {
    let bus = classify_sound_bus(cue);
    let is_positional = cue.x != 0.0 || cue.y != 0.0 || cue.z != 0.0;
    let explicit_pan = cue.pan.clamp(-100.0, 100.0) / 100.0;

    if bus == AudioBus::Music || !is_positional {
        return SpatialAcousticParams {
            pan: explicit_pan,
            ..SpatialAcousticParams::clear()
        };
    }

    let Some(grid) = grid else {
        let rel_x = cue.x;
        let rel_y = if cue.y != 0.0 { cue.y } else { cue.z };
        let dist = rel_x.hypot(rel_y);
        let pan = if explicit_pan != 0.0 {
            explicit_pan
        } else if dist > 0.001 {
            (rel_x / (dist + 1.5)).clamp(-1.0, 1.0)
        } else {
            0.0
        };
        return SpatialAcousticParams {
            pan,
            ..SpatialAcousticParams::clear()
        };
    };

    // In SS13/BYOND `playsound_local`, relative horizontal offset is `x` and vertical/depth
    // tile offset is passed in either `y` or `z`.
    let rel_x = cue.x.round() as i32;
    let rel_y = (if cue.y != 0.0 { cue.y } else { cue.z }).round() as i32;
    let mut params = compute_spatial_acoustics(
        grid,
        grid.cx,
        grid.cy,
        grid.cx.saturating_add(rel_x),
        grid.cy.saturating_add(rel_y),
        cue.falloff,
        config,
    );
    if explicit_pan != 0.0 {
        params.pan = explicit_pan;
    }
    params
}

// ── Pure-Rust Spatial DSP Filter (Biquad Low-Pass + Hallway Reverb + Pan) ────

/// 2nd-order Butterworth Biquad low-pass filter (Direct Form II Transposed).
#[derive(Debug, Clone)]
pub struct BiquadLowPass {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
    bypass: bool,
}

impl BiquadLowPass {
    pub fn new(sample_rate: f32, cutoff_hz: f32) -> Self {
        let mut f = Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
            bypass: true,
        };
        f.set_cutoff(sample_rate, cutoff_hz);
        f
    }

    pub fn set_cutoff(&mut self, sample_rate: f32, cutoff_hz: f32) {
        if !sample_rate.is_finite() || !cutoff_hz.is_finite() {
            self.bypass = true;
            self.reset();
            return;
        }
        let sr = sample_rate.max(8_000.0);
        if cutoff_hz >= sr * 0.45 {
            self.bypass = true;
            return;
        }
        self.bypass = false;
        let fc = cutoff_hz.clamp(60.0, sr * 0.45);
        let w0 = 2.0 * PI * fc / sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * std::f32::consts::FRAC_1_SQRT_2);

        let a0 = 1.0 + alpha;
        self.b0 = ((1.0 - cos_w0) * 0.5) / a0;
        self.b1 = (1.0 - cos_w0) / a0;
        self.b2 = self.b0;
        self.a1 = (-2.0 * cos_w0) / a0;
        self.a2 = (1.0 - alpha) / a0;
    }

    #[inline]
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let x = if x.is_finite() { x } else { 0.0 };
        if self.bypass {
            return x;
        }
        let y = self.b0 * x + self.z1;
        let z1 = self.b1 * x - self.a1 * y + self.z2;
        let z2 = self.b2 * x - self.a2 * y;
        if !y.is_finite() || !z1.is_finite() || !z2.is_finite() {
            self.reset();
            return 0.0;
        }
        self.z1 = z1;
        self.z2 = z2;
        y
    }
}

/// Lightweight dual-comb stereo feedback diffuser for indoor hallway reverb.
#[derive(Debug, Clone)]
struct HallwayReverb {
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    idx_l: usize,
    idx_r: usize,
    feedback: f32,
}

impl HallwayReverb {
    fn new(sample_rate: u32) -> Self {
        let sr = sample_rate.max(8_000) as usize;
        // Prime-ish ~23 ms & ~31 ms delay lengths for metallic corridor ambience.
        let len_l = ((sr * 23) / 1000).max(64);
        let len_r = ((sr * 31) / 1000).max(89);
        Self {
            buf_l: vec![0.0; len_l],
            buf_r: vec![0.0; len_r],
            idx_l: 0,
            idx_r: 0,
            feedback: 0.42,
        }
    }

    fn reset(&mut self) {
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.idx_l = 0;
        self.idx_r = 0;
    }

    #[inline]
    fn process_stereo(&mut self, l: f32, r: f32, mix: f32) -> (f32, f32) {
        let l = if l.is_finite() { l } else { 0.0 };
        let r = if r.is_finite() { r } else { 0.0 };
        if !mix.is_finite() || mix <= 0.001 {
            return (l, r);
        }
        let mix = mix.clamp(0.0, 1.0);
        let delayed_l = self.buf_l[self.idx_l];
        let delayed_r = self.buf_r[self.idx_r];
        // Cross-feed slightly for natural corridor stereo width.
        let next_l = l + (delayed_l * 0.7 + delayed_r * 0.3) * self.feedback;
        let next_r = r + (delayed_r * 0.7 + delayed_l * 0.3) * self.feedback;
        let dry = 1.0 - mix * 0.4;
        let out_l = l * dry + delayed_l * mix;
        let out_r = r * dry + delayed_r * mix;
        if !next_l.is_finite() || !next_r.is_finite() || !out_l.is_finite() || !out_r.is_finite() {
            self.reset();
            return (0.0, 0.0);
        }
        self.buf_l[self.idx_l] = next_l;
        self.buf_r[self.idx_r] = next_r;
        self.idx_l = (self.idx_l + 1) % self.buf_l.len();
        self.idx_r = (self.idx_r + 1) % self.buf_r.len();
        (out_l, out_r)
    }
}

/// Pure-Rust real-time spatial acoustics DSP processor (works in both headless tests
/// and native `rodio` playback streams).
#[derive(Debug, Clone)]
pub struct SpatialDspProcessor {
    sample_rate: u32,
    params: SpatialAcousticParams,
    lpf_l: BiquadLowPass,
    lpf_r: BiquadLowPass,
    /// Lazily allocated ONLY when `reverb_mix > 0.001` so dry cues avoid the ~9.5 KiB
    /// delay-line heap allocation per voice.
    reverb: Option<HallwayReverb>,
    pan: [f32; 2],
}

impl SpatialDspProcessor {
    pub fn new(sample_rate: u32, params: SpatialAcousticParams) -> Self {
        let sr = sample_rate.max(8_000);
        let sr_f = sr as f32;
        let reverb = (params.reverb_mix.is_finite() && params.reverb_mix > 0.001)
            .then(|| HallwayReverb::new(sr));
        Self {
            sample_rate: sr,
            params,
            lpf_l: BiquadLowPass::new(sr_f, params.lowpass_cutoff_hz),
            lpf_r: BiquadLowPass::new(sr_f, params.lowpass_cutoff_hz),
            reverb,
            pan: Self::pan_gains(params.pan),
        }
    }

    pub fn set_params(&mut self, params: SpatialAcousticParams) {
        self.params = params;
        self.pan = Self::pan_gains(params.pan);
        let sr_f = self.sample_rate as f32;
        self.lpf_l.set_cutoff(sr_f, params.lowpass_cutoff_hz);
        self.lpf_r.set_cutoff(sr_f, params.lowpass_cutoff_hz);
        if params.reverb_mix.is_finite() && params.reverb_mix > 0.001 && self.reverb.is_none() {
            self.reverb = Some(HallwayReverb::new(self.sample_rate));
        }
    }

    fn pan_gains(pan: f32) -> [f32; 2] {
        let pan = if pan.is_finite() {
            pan.clamp(-1., 1.)
        } else {
            0.0
        };
        let (r, l) = ((pan + 1.) * 0.25 * PI).sin_cos();
        [l * std::f32::consts::SQRT_2, r * std::f32::consts::SQRT_2]
    }

    pub fn params(&self) -> SpatialAcousticParams {
        self.params
    }

    /// Process one stereo sample pair `(left, right)` through low-pass occlusion,
    /// hallway reverb, constant-power stereo panning, and gain attenuation.
    /// Non-finite samples are sanitized so one corrupt frame can never poison
    /// `DynamicMixer` into permanent silence.
    #[inline]
    pub fn process_stereo(&mut self, left: f32, right: f32) -> (f32, f32) {
        let left = if left.is_finite() { left } else { 0.0 };
        let right = if right.is_finite() { right } else { 0.0 };
        let (fl, fr) = if self.params.lowpass_cutoff_hz >= CLEAR_LOWPASS_HZ {
            (left, right)
        } else {
            (self.lpf_l.process(left), self.lpf_r.process(right))
        };
        let (rl, rr) = if self.params.reverb_mix.is_finite() && self.params.reverb_mix > 0.001 {
            let sr = self.sample_rate;
            self.reverb
                .get_or_insert_with(|| HallwayReverb::new(sr))
                .process_stereo(fl, fr, self.params.reverb_mix)
        } else {
            (fl, fr)
        };
        let [pan_l, pan_r] = self.pan;
        let g = if self.params.gain.is_finite() {
            self.params.gain.max(0.0)
        } else {
            0.0
        };
        let out_l = rl * pan_l * g;
        let out_r = rr * pan_r * g;
        (
            if out_l.is_finite() {
                out_l.clamp(-1.0, 1.0)
            } else {
                0.0
            },
            if out_r.is_finite() {
                out_r.clamp(-1.0, 1.0)
            } else {
                0.0
            },
        )
    }

    /// Process an interleaved stereo buffer `[L0, R0, L1, R1, ...]` in place.
    pub fn process_interleaved_stereo(&mut self, samples: &mut [f32]) {
        for frame in samples.chunks_exact_mut(2) {
            let (l, r) = self.process_stereo(frame[0], frame[1]);
            frame[0] = l;
            frame[1] = r;
        }
    }
}

#[cfg(feature = "audio")]
const NO_SEEK_BITS: u64 = u64::MAX;

/// Shared real-time spatial DSP control updated in-place by `SOUND_UPDATE` packets
/// and polled lock-free on the audio thread via an atomic generation counter.
#[derive(Debug)]
pub struct LiveSpatialControl {
    generation: AtomicU64,
    #[cfg(feature = "audio")]
    seek_bits: AtomicU64,
    params: parking_lot::RwLock<SpatialAcousticParams>,
}

impl LiveSpatialControl {
    pub fn new(initial: SpatialAcousticParams) -> Self {
        Self {
            generation: AtomicU64::new(1),
            #[cfg(feature = "audio")]
            seek_bits: AtomicU64::new(NO_SEEK_BITS),
            params: parking_lot::RwLock::new(initial),
        }
    }

    pub fn set_params(&self, params: SpatialAcousticParams) {
        *self.params.write() = params;
        self.generation.fetch_add(1, Ordering::Release);
    }

    pub fn params(&self) -> SpatialAcousticParams {
        *self.params.read()
    }

    #[inline]
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }
}

#[inline]
fn finite_nonneg_offset(offset: f32) -> f64 {
    if offset.is_finite() && offset > 0.0 {
        f64::from(offset).min(3600.0)
    } else {
        0.0
    }
}

/// Immutable decoded `f32` PCM clip cached in RAM for zero-copy, zero-Symphonia SFX replay.
#[derive(Clone, Debug)]
#[cfg_attr(not(feature = "audio"), allow(dead_code))]
struct DecodedPcmClip {
    samples: Arc<[f32]>,
    channels: u16,
    sample_rate: u32,
    duration_secs: f64,
}

impl DecodedPcmClip {
    #[inline]
    #[cfg_attr(not(feature = "audio"), allow(dead_code))]
    fn byte_len(&self) -> usize {
        self.samples.len() * std::mem::size_of::<f32>()
    }
}

/// Zero-copy `rodio::Source<Item = f32>` streaming directly out of an `Arc<DecodedPcmClip>`.
#[cfg_attr(not(feature = "audio"), allow(dead_code))]
struct PcmClipSource {
    clip: Arc<DecodedPcmClip>,
    cursor: usize,
    repeating: bool,
}

#[cfg_attr(not(feature = "audio"), allow(dead_code))]
impl PcmClipSource {
    #[cfg(test)]
    fn new(clip: Arc<DecodedPcmClip>) -> Self {
        Self {
            clip,
            cursor: 0,
            repeating: false,
        }
    }

    fn with_offset_and_repeat(clip: Arc<DecodedPcmClip>, offset_secs: f64, repeating: bool) -> Self {
        let channels = usize::from(clip.channels.max(1));
        let frames =
            (offset_secs.max(0.0) * f64::from(clip.sample_rate.max(1))).round() as usize;
        let cursor = frames.saturating_mul(channels).min(clip.samples.len());
        Self {
            clip,
            cursor,
            repeating,
        }
    }
}

impl Iterator for PcmClipSource {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.cursor >= self.clip.samples.len() {
            if self.repeating && !self.clip.samples.is_empty() {
                self.cursor = 0;
            } else {
                return None;
            }
        }
        let sample = self.clip.samples[self.cursor];
        self.cursor += 1;
        Some(sample)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        if self.repeating && !self.clip.samples.is_empty() {
            (0, None)
        } else {
            let rem = self.clip.samples.len().saturating_sub(self.cursor);
            (rem, Some(rem))
        }
    }
}

#[cfg(feature = "audio")]
impl rodio::Source for PcmClipSource {
    #[inline]
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    #[inline]
    fn channels(&self) -> u16 {
        self.clip.channels
    }

    #[inline]
    fn sample_rate(&self) -> u32 {
        self.clip.sample_rate
    }

    #[inline]
    fn total_duration(&self) -> Option<Duration> {
        if self.repeating {
            None
        } else if self.clip.duration_secs > 0.0 {
            Some(Duration::from_secs_f64(self.clip.duration_secs))
        } else {
            None
        }
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        let channels = usize::from(self.clip.channels.max(1));
        let frames = (pos.as_secs_f64().max(0.0) * f64::from(self.clip.sample_rate.max(1)))
            .round() as usize;
        self.cursor = frames.saturating_mul(channels).min(self.clip.samples.len());
        Ok(())
    }
}

#[inline]
fn is_standard_midi(file_key: &str, bytes: &[u8]) -> bool {
    dmrun_client_core::midi::is_midi_path(file_key)
        || dmrun_client_core::midi::is_midi_bytes(bytes)
}

/// Decode a Standard MIDI File (`.mid`/`.midi`) into a [`DecodedPcmClip`] via the shared
/// pure-Rust General MIDI synthesizer in `dmrun-client-core`.
fn decode_midi_pcm_clip(bytes: &[u8]) -> Result<DecodedPcmClip, String> {
    let pcm = dmrun_client_core::midi::decode_midi_pcm(
        bytes,
        dmrun_client_core::audio_math::DEFAULT_SAMPLE_RATE,
    )?;
    let channels = pcm.channels.max(1);
    let sample_rate = pcm.sample_rate.max(8_000);
    let frames = pcm.samples.len() / usize::from(channels);
    let duration_secs = frames as f64 / f64::from(sample_rate);
    Ok(DecodedPcmClip {
        samples: Arc::from(pcm.samples),
        channels,
        sample_rate,
        duration_secs,
    })
}

/// Decode a Standard MIDI File (`.mid`/`.midi`) into a [`DecodedPcmClip`] only when its
/// fast header/event duration estimate fits within the eager PCM cache budget (`<= 2 MiB`
/// stereo `f32` PCM, ~5.94 s @ 44.1 kHz). Longer MIDI tracks return `Ok(None)` in < 1 ms
/// without running full polyphonic synthesis.
#[cfg_attr(not(any(feature = "audio", test)), allow(dead_code))]
fn decode_short_midi_pcm_clip(bytes: &[u8]) -> Result<Option<DecodedPcmClip>, String> {
    if bytes.is_empty() || bytes.len() > MAX_PCM_COMPRESSED_BYTES {
        return Ok(None);
    }
    let max_short_secs = (MAX_PCM_DECODED_SAMPLES as f32)
        / (2.0 * dmrun_client_core::audio_math::DEFAULT_SAMPLE_RATE as f32);
    if dmrun_client_core::midi::estimate_midi_duration_secs(bytes)
        .is_some_and(|secs| secs > max_short_secs)
    {
        return Ok(None);
    }
    let clip = decode_midi_pcm_clip(bytes)?;
    if clip.samples.len() <= MAX_PCM_DECODED_SAMPLES && !clip.samples.is_empty() {
        Ok(Some(clip))
    } else {
        Ok(None)
    }
}

#[cfg(feature = "audio")]
#[inline]
fn is_ogg_audio(file_key: &str, bytes: &[u8]) -> bool {
    sound_extension(file_key) == "ogg" || bytes.starts_with(b"OggS")
}

#[cfg(feature = "audio")]
fn decode_rodio_safe<T: AsRef<[u8]> + Send + Sync + 'static>(
    bytes: T,
) -> Result<rodio::Decoder<std::io::Cursor<T>>, String> {
    let cursor = std::io::Cursor::new(bytes);
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rodio::Decoder::new(cursor))) {
        Ok(Ok(decoder)) => Ok(decoder),
        Ok(Err(e)) => Err(format!("{e}")),
        Err(_) => Err("audio decoder panicked while probing stream".to_string()),
    }
}

/// Off-thread helper that eagerly decodes short SFX (`<= 256 KiB` compressed and `<= 2 MiB`
/// decoded `f32` PCM) into a reusable [`DecodedPcmClip`]. Returns `Ok(None)` for longer tracks
/// so they remain streamed on demand without inflating RAM.
#[cfg(feature = "audio")]
fn decode_pcm_clip_if_short<T: AsRef<[u8]> + Send + Sync + 'static>(
    bytes: T,
) -> Result<Option<DecodedPcmClip>, String> {
    use rodio::Source;
    let raw_len = bytes.as_ref().len();
    if raw_len == 0 || raw_len > MAX_PCM_COMPRESSED_BYTES {
        return Ok(None);
    }
    if dmrun_client_core::midi::is_midi_bytes(bytes.as_ref()) {
        return decode_short_midi_pcm_clip(bytes.as_ref());
    }
    let decoder = decode_rodio_safe(bytes)?;
    let channels = decoder.channels().max(1);
    let sample_rate = decoder.sample_rate().max(8_000);
    let mut samples = Vec::new();
    let mut iter = decoder.convert_samples::<f32>();
    let exceeded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        for s in &mut iter {
            if samples.len() >= MAX_PCM_DECODED_SAMPLES {
                return true;
            }
            samples.push(s);
        }
        false
    }))
    .map_err(|_| "audio decoder panicked while decoding PCM clip".to_string())?;
    if exceeded || samples.is_empty() {
        return Ok(None);
    }
    let frames = samples.len() / usize::from(channels);
    let duration_secs = frames as f64 / f64::from(sample_rate);
    Ok(Some(DecodedPcmClip {
        samples: Arc::from(samples),
        channels,
        sample_rate,
        duration_secs,
    }))
}

#[cfg(feature = "audio")]
fn try_seek_decoder_safe<T: AsRef<[u8]> + Send + Sync + 'static>(
    decoder: &mut rodio::Decoder<std::io::Cursor<T>>,
    pos: Duration,
    allow_seek: bool,
) -> bool {
    use rodio::Source;
    if !allow_seek {
        return false;
    }
    matches!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decoder.try_seek(pos))),
        Ok(Ok(()))
    )
}

/// Optional `rodio::Source` adapter wrapping any `f32` audio source through `SpatialDspProcessor`
/// with live `SOUND_UPDATE` parameter updates (pan, lowpass cutoff, occlusion/distance gain, reverb).
#[cfg(feature = "audio")]
pub struct SpatialRodioSource<S> {
    inner: S,
    channels: u16,
    sample_rate: u32,
    dsp: SpatialDspProcessor,
    control: Arc<LiveSpatialControl>,
    last_gen: u64,
    pending_right: Option<f32>,
    allow_seek: bool,
}

#[cfg(feature = "audio")]
impl<S: rodio::Source<Item = f32>> SpatialRodioSource<S> {
    pub fn new(inner: S, params: SpatialAcousticParams) -> Self {
        Self::with_control(inner, Arc::new(LiveSpatialControl::new(params)))
    }

    pub fn with_control(inner: S, control: Arc<LiveSpatialControl>) -> Self {
        Self::with_control_seekable(inner, control, true)
    }

    pub fn with_control_seekable(
        inner: S,
        control: Arc<LiveSpatialControl>,
        allow_seek: bool,
    ) -> Self {
        let channels = inner.channels().max(1);
        let sample_rate = inner.sample_rate().max(8_000);
        let initial = control.params();
        let last_gen = control.generation();
        Self {
            inner,
            channels,
            sample_rate,
            dsp: SpatialDspProcessor::new(sample_rate, initial),
            control,
            last_gen,
            pending_right: None,
            allow_seek,
        }
    }

    #[inline]
    fn sync_live_params(&mut self) {
        let current_gen = self.control.generation();
        if current_gen != self.last_gen {
            self.last_gen = current_gen;
            self.dsp.set_params(self.control.params());
            let seek = self.control.seek_bits.swap(NO_SEEK_BITS, Ordering::Relaxed);
            if seek != NO_SEEK_BITS {
                let _ =
                    rodio::Source::try_seek(self, Duration::from_secs_f64(f64::from_bits(seek)));
            }
        }
    }
}

#[cfg(feature = "audio")]
impl<S: rodio::Source<Item = f32>> Iterator for SpatialRodioSource<S> {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(r) = self.pending_right.take() {
            return Some(r);
        }
        self.sync_live_params();
        let left = self.inner.next()?;
        let right = if self.channels >= 2 {
            let r = self.inner.next().unwrap_or(left);
            for _ in 2..self.channels {
                let _ = self.inner.next();
            }
            r
        } else {
            left
        };
        let (out_l, out_r) = self.dsp.process_stereo(left, right);
        self.pending_right = Some(out_r);
        Some(out_l)
    }
}

#[cfg(feature = "audio")]
impl<S: rodio::Source<Item = f32>> rodio::Source for SpatialRodioSource<S> {
    fn current_frame_len(&self) -> Option<usize> {
        self.inner.current_frame_len()
    }

    fn channels(&self) -> u16 {
        2
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        self.pending_right = None;
        if !self.allow_seek {
            return Err(rodio::source::SeekError::NotSupported {
                underlying_source: "SpatialRodioSource(ogg-unseekable)",
            });
        }
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.inner.try_seek(pos))) {
            Ok(res) => res,
            Err(_) => Err(rodio::source::SeekError::NotSupported {
                underlying_source: "SpatialRodioSource(panic-guarded)",
            }),
        }
    }
}

// ── Pure-Rust ProTracker (.mod) Decoder & Synthesizer ────────────────────────

const MOD_SAMPLE_RATE: u32 = 44_100;
const AMIGA_PAULA_CLOCK: f64 = 7_093_789.2;

#[derive(Debug, Clone)]
struct ModSample {
    data: Vec<i8>,
    volume: u8,
    repeat_start: usize,
    repeat_len: usize,
}

#[derive(Debug, Clone, Copy, Default)]
struct ModCell {
    sample: u8,
    period: u16,
    effect: u8,
    param: u8,
}

#[derive(Debug, Clone)]
pub struct ProTrackerModule {
    pub title: String,
    pub channels: usize,
    song_len: usize,
    orders: [u8; 128],
    patterns: Vec<Vec<ModCell>>,
    samples: Vec<ModSample>,
}

impl ProTrackerModule {
    /// Parse a standard 31-sample Amiga ProTracker `.mod` file (`M.K.`, `M!K!`, `FLT4`,
    /// `4CHN`, `6CHN`, `8CHN`, `FLT8`).
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 1084 {
            return Err("MOD file shorter than 1084-byte ProTracker header".to_string());
        }
        let magic = &bytes[1080..1084];
        let channels: usize = match magic {
            b"M.K." | b"M!K!" | b"FLT4" | b"4CHN" => 4,
            b"6CHN" => 6,
            b"8CHN" | b"FLT8" => 8,
            _ => {
                return Err(format!(
                    "Unsupported MOD magic {:?}",
                    String::from_utf8_lossy(magic)
                ));
            }
        };

        let title = String::from_utf8_lossy(&bytes[0..20])
            .trim_end_matches('\0')
            .trim()
            .to_string();

        let mut sample_headers = Vec::with_capacity(31);
        for i in 0..31 {
            let base = 20 + i * 30;
            let len_words = u16::from_be_bytes([bytes[base + 22], bytes[base + 23]]) as usize;
            let volume = bytes[base + 25].min(64);
            let rep_start_words =
                u16::from_be_bytes([bytes[base + 26], bytes[base + 27]]) as usize;
            let rep_len_words = u16::from_be_bytes([bytes[base + 28], bytes[base + 29]]) as usize;
            sample_headers.push((
                len_words * 2,
                volume,
                rep_start_words * 2,
                rep_len_words * 2,
            ));
        }

        let song_len = (bytes[950] as usize).clamp(1, 128);
        let mut orders = [0u8; 128];
        orders.copy_from_slice(&bytes[952..1080]);
        let max_pat = orders.iter().copied().max().unwrap_or(0) as usize;
        let num_patterns = max_pat + 1;

        let cells_per_pattern = 64 * channels;
        let pattern_bytes = num_patterns
            .checked_mul(cells_per_pattern * 4)
            .ok_or_else(|| "MOD pattern size overflow".to_string())?;
        let sample_data_offset = 1084usize
            .checked_add(pattern_bytes)
            .ok_or_else(|| "MOD offset overflow".to_string())?;
        if bytes.len() < sample_data_offset {
            return Err(format!(
                "MOD file truncated in pattern table (need {sample_data_offset} bytes, got {})",
                bytes.len()
            ));
        }

        let mut patterns = Vec::with_capacity(num_patterns);
        let mut cursor = 1084usize;
        for _ in 0..num_patterns {
            let mut pat = Vec::with_capacity(cells_per_pattern);
            for _ in 0..cells_per_pattern {
                let b0 = bytes[cursor];
                let b1 = bytes[cursor + 1];
                let b2 = bytes[cursor + 2];
                let b3 = bytes[cursor + 3];
                cursor += 4;
                pat.push(ModCell {
                    sample: (b0 & 0xF0) | (b2 >> 4),
                    period: (u16::from(b0 & 0x0F) << 8) | u16::from(b1),
                    effect: b2 & 0x0F,
                    param: b3,
                });
            }
            patterns.push(pat);
        }

        let mut samples = Vec::with_capacity(31);
        for (byte_len, volume, rep_start, rep_len) in sample_headers {
            let avail = bytes.len().saturating_sub(cursor).min(byte_len);
            let data: Vec<i8> = bytes[cursor..cursor + avail]
                .iter()
                .map(|&b| b as i8)
                .collect();
            cursor = cursor.saturating_add(byte_len);
            let clamped_start = rep_start.min(data.len());
            let clamped_len = if rep_len > 2 && clamped_start < data.len() {
                rep_len.min(data.len() - clamped_start)
            } else {
                0
            };
            samples.push(ModSample {
                data,
                volume,
                repeat_start: clamped_start,
                repeat_len: clamped_len,
            });
        }

        Ok(Self {
            title,
            channels,
            song_len,
            orders,
            patterns,
            samples,
        })
    }

    /// Estimate full linear song duration in seconds (default 6 ticks/row @ 125 BPM).
    pub fn estimated_duration_secs(&self) -> f64 {
        let mut speed: u32 = 6;
        let mut bpm: u32 = 125;
        let mut total_secs = 0.0f64;
        let mut order_idx = 0usize;
        let mut start_row = 0usize;
        let mut safety_rows = 0usize;

        while order_idx < self.song_len && safety_rows < 32_768 {
            let pat_idx = self.orders[order_idx] as usize;
            let Some(pat) = self.patterns.get(pat_idx) else {
                break;
            };
            let mut next_order = order_idx + 1;
            let mut next_row = 0usize;
            for row in start_row..64 {
                safety_rows += 1;
                let mut broke = false;
                for ch in 0..self.channels {
                    let cell = pat[row * self.channels + ch];
                    match cell.effect {
                        0xF if cell.param > 0 => {
                            if cell.param < 32 {
                                speed = u32::from(cell.param);
                            } else {
                                bpm = u32::from(cell.param);
                            }
                        }
                        0xB => {
                            let target = cell.param as usize;
                            if target > order_idx {
                                next_order = target;
                            } else {
                                next_order = self.song_len; // backward jump terminates linear duration
                            }
                            next_row = 0;
                            broke = true;
                        }
                        0xD => {
                            let bcd = ((cell.param >> 4) as usize) * 10 + ((cell.param & 0x0F) as usize);
                            next_row = bcd.min(63);
                            broke = true;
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

#[derive(Debug, Clone, Default)]
struct ModVoice {
    sample_idx: Option<usize>,
    pos: f64,
    period: u16,
    volume: i32,
    effect: u8,
    param: u8,
}

/// Pure-Rust real-time ProTracker `.mod` stereo synthesizer (`f32` PCM @ 44.1 kHz).
#[derive(Debug, Clone)]
pub struct ProTrackerSource {
    module: Arc<ProTrackerModule>,
    voices: Vec<ModVoice>,
    order_idx: usize,
    row_idx: usize,
    tick_idx: u32,
    speed: u32,
    bpm: u32,
    samples_per_tick: usize,
    tick_sample_pos: usize,
    repeating: bool,
    finished: bool,
    duration_secs: f64,
    #[cfg(feature = "audio")]
    pending_right: Option<f32>,
}

impl ProTrackerSource {
    pub fn new(module: Arc<ProTrackerModule>, repeating: bool) -> Self {
        let duration_secs = module.estimated_duration_secs();
        let channels = module.channels;
        let mut src = Self {
            module,
            voices: vec![ModVoice::default(); channels],
            order_idx: 0,
            row_idx: 0,
            tick_idx: 0,
            speed: 6,
            bpm: 125,
            samples_per_tick: ((MOD_SAMPLE_RATE as f64) * 2.5 / 125.0).round() as usize,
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

    pub fn total_duration_secs(&self) -> f64 {
        self.duration_secs
    }

    /// Fast-forward the synthesizer to `seconds` (supports `sound.offset`).
    pub fn seek_seconds(&mut self, seconds: f64) {
        if seconds <= 0.0 {
            return;
        }
        let target_frames = (seconds * f64::from(MOD_SAMPLE_RATE)).round() as usize;
        for _ in 0..target_frames {
            if self.next_stereo_frame().is_none() {
                break;
            }
        }
    }

    /// Render `frames` interleaved stereo `[L, R, L, R, ...]` samples into a `Vec<f32>`.
    pub fn render_stereo_frames(&mut self, frames: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames * 2);
        for _ in 0..frames {
            let Some((l, r)) = self.next_stereo_frame() else {
                break;
            };
            out.push(l);
            out.push(r);
        }
        out
    }

    fn recompute_tick_len(&mut self) {
        self.samples_per_tick =
            (((MOD_SAMPLE_RATE as f64) * 2.5) / f64::from(self.bpm.max(32))).round().max(1.0)
                as usize;
    }

    fn trigger_current_row(&mut self) {
        if self.order_idx >= self.module.song_len {
            if self.repeating {
                self.order_idx = 0;
                self.row_idx = 0;
            } else {
                self.finished = true;
                return;
            }
        }
        let pat_idx = self.module.orders[self.order_idx] as usize;
        let num_channels = self.module.channels;
        if pat_idx >= self.module.patterns.len() {
            self.finished = true;
            return;
        }
        let row_base = self.row_idx * num_channels;
        let mut bpm_changed = false;
        for ch in 0..num_channels {
            let cell = self.module.patterns[pat_idx][row_base + ch];
            let v = &mut self.voices[ch];
            if cell.sample > 0 && (cell.sample as usize) <= self.module.samples.len() {
                let sidx = (cell.sample - 1) as usize;
                v.sample_idx = Some(sidx);
                v.volume = i32::from(self.module.samples[sidx].volume);
            }
            if cell.period > 0 {
                v.period = cell.period;
                v.pos = 0.0;
            }
            v.effect = cell.effect;
            v.param = cell.param;

            match cell.effect {
                0xC => {
                    v.volume = i32::from(cell.param.min(64));
                }
                0xF if cell.param > 0 => {
                    if cell.param < 32 {
                        self.speed = u32::from(cell.param);
                    } else {
                        self.bpm = u32::from(cell.param);
                        bpm_changed = true;
                    }
                }
                _ => {}
            }
        }
        if bpm_changed {
            self.recompute_tick_len();
        }
    }

    fn advance_tick(&mut self) {
        self.tick_idx += 1;
        if self.tick_idx >= self.speed.max(1) {
            self.tick_idx = 0;
            // Apply row-end jump / pattern break effects (0xB / 0xD).
            let mut jump_order: Option<usize> = None;
            let mut break_row: Option<usize> = None;
            for v in &self.voices {
                match v.effect {
                    0xB => jump_order = Some(v.param as usize),
                    0xD => {
                        let bcd = ((v.param >> 4) as usize) * 10 + ((v.param & 0x0F) as usize);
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
        } else {
            // Non-zero tick effects: portamento up/down (0x1/0x2), volume slide (0xA).
            for v in &mut self.voices {
                match v.effect {
                    0x1 if v.period > 0 => {
                        v.period = v.period.saturating_sub(u16::from(v.param)).max(113);
                    }
                    0x2 if v.period > 0 => {
                        v.period = v.period.saturating_add(u16::from(v.param)).min(856);
                    }
                    0xA => {
                        let up = i32::from(v.param >> 4);
                        let down = i32::from(v.param & 0x0F);
                        v.volume = (v.volume + up - down).clamp(0, 64);
                    }
                    _ => {}
                }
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
        let norm = 1.0 / (self.module.channels.max(1) as f32 * 0.65);

        for (ch_idx, v) in self.voices.iter_mut().enumerate() {
            let Some(sidx) = v.sample_idx else {
                continue;
            };
            if v.period == 0 || v.volume <= 0 {
                continue;
            }
            let sample = &self.module.samples[sidx];
            if sample.data.is_empty() {
                continue;
            }
            let mut idx = v.pos as usize;
            if idx >= sample.data.len() {
                if sample.repeat_len > 2 {
                    let loop_end = sample.repeat_start + sample.repeat_len;
                    while v.pos >= loop_end as f64 {
                        v.pos -= sample.repeat_len as f64;
                    }
                    idx = (v.pos as usize).min(sample.data.len() - 1);
                } else {
                    continue;
                }
            }
            let s0 = f32::from(sample.data[idx]) / 128.0;
            let amp = s0 * (v.volume as f32 / 64.0) * norm;

            // Classic Amiga LRRL channel stereo spread with pleasant crossfeed (75% / 25%).
            let is_left = matches!(ch_idx % 4, 0 | 3);
            if is_left {
                left += amp * 0.78;
                right += amp * 0.22;
            } else {
                left += amp * 0.22;
                right += amp * 0.78;
            }

            let step = (AMIGA_PAULA_CLOCK / (f64::from(v.period) * 2.0)) / f64::from(MOD_SAMPLE_RATE);
            v.pos += step;
            if sample.repeat_len > 2 {
                let loop_end = (sample.repeat_start + sample.repeat_len) as f64;
                if v.pos >= loop_end {
                    v.pos = sample.repeat_start as f64 + (v.pos - loop_end) % (sample.repeat_len as f64);
                }
            }
        }

        Some((left.clamp(-1.0, 1.0), right.clamp(-1.0, 1.0)))
    }
}

#[cfg(feature = "audio")]
impl Iterator for ProTrackerSource {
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
impl rodio::Source for ProTrackerSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        2
    }

    fn sample_rate(&self) -> u32 {
        MOD_SAMPLE_RATE
    }

    fn total_duration(&self) -> Option<Duration> {
        if self.duration_secs > 0.0 {
            Some(Duration::from_secs_f64(self.duration_secs))
        } else {
            None
        }
    }
}

/// Unified real-time pure-Rust tracker synthesizer supporting ProTracker (`.mod`),
/// Scream Tracker 3 (`.s3m`), and FastTracker 2 (`.xm`) modules.
#[derive(Debug, Clone)]
pub enum TrackerSource {
    Mod(ProTrackerSource),
    S3m(crate::tracker::S3mSource),
    Xm(crate::tracker::XmSource),
}

impl TrackerSource {
    pub fn parse(file_key: &str, bytes: &[u8], repeating: bool) -> Result<Self, String> {
        let ext = sound_extension(file_key);
        if crate::tracker::is_xm_bytes(bytes) || ext == "xm" {
            let module = crate::tracker::XmModule::parse(bytes)?;
            return Ok(Self::Xm(crate::tracker::XmSource::new(
                Arc::new(module),
                repeating,
            )));
        }
        if crate::tracker::is_s3m_bytes(bytes) || ext == "s3m" {
            let module = crate::tracker::S3mModule::parse(bytes)?;
            return Ok(Self::S3m(crate::tracker::S3mSource::new(
                Arc::new(module),
                repeating,
            )));
        }
        let module = ProTrackerModule::parse(bytes)?;
        Ok(Self::Mod(ProTrackerSource::new(Arc::new(module), repeating)))
    }

    pub fn total_duration_secs(&self) -> f64 {
        match self {
            Self::Mod(s) => s.total_duration_secs(),
            Self::S3m(s) => s.total_duration_secs(),
            Self::Xm(s) => s.total_duration_secs(),
        }
    }

    pub fn seek_seconds(&mut self, seconds: f64) {
        match self {
            Self::Mod(s) => s.seek_seconds(seconds),
            Self::S3m(s) => s.seek_seconds(seconds),
            Self::Xm(s) => s.seek_seconds(seconds),
        }
    }

    pub fn next_stereo_frame(&mut self) -> Option<(f32, f32)> {
        match self {
            Self::Mod(s) => s.next_stereo_frame(),
            Self::S3m(s) => s.next_stereo_frame(),
            Self::Xm(s) => s.next_stereo_frame(),
        }
    }

    pub fn render_stereo_frames(&mut self, frames: usize) -> Vec<f32> {
        match self {
            Self::Mod(s) => s.render_stereo_frames(frames),
            Self::S3m(s) => s.render_stereo_frames(frames),
            Self::Xm(s) => s.render_stereo_frames(frames),
        }
    }
}

#[cfg(feature = "audio")]
impl Iterator for TrackerSource {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Mod(s) => s.next(),
            Self::S3m(s) => s.next(),
            Self::Xm(s) => s.next(),
        }
    }
}

#[cfg(feature = "audio")]
impl rodio::Source for TrackerSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        2
    }

    fn sample_rate(&self) -> u32 {
        MOD_SAMPLE_RATE
    }

    fn total_duration(&self) -> Option<Duration> {
        let dur = self.total_duration_secs();
        (dur > 0.0).then(|| Duration::from_secs_f64(dur))
    }
}

// ── Active Channel & AudioHost ───────────────────────────────────────────────

/// Active logical sound channel tracked by `AudioHost`.
#[derive(Debug, Clone)]
pub struct ActiveChannel {
    pub channel: i32,
    pub file: String,
    pub bus: AudioBus,
    pub base_volume: f32,
    pub effective_gain: f32,
    pub pan: f32,
    pub repeating: bool,
    pub muted: bool,
    pub paused: bool,
    pub sample_rate: u32,
    pub playback_rate: f32,
    pub position_secs: f64,
    pub duration_secs: Option<f64>,
    pub mark: Instant,
    pub cue: SoundCue,
    pub acoustics: SpatialAcousticParams,
    pub dsp_control: Arc<LiveSpatialControl>,
}

impl ActiveChannel {
    /// Checkpoint media position at rate 1 before mutating rate, pause, or offset.
    fn sync_position(&mut self, now: Instant) {
        if !self.paused {
            let elapsed = now.saturating_duration_since(self.mark).as_secs_f64();
            self.position_secs += elapsed * f64::from(self.playback_rate.max(0.05));
            if let Some(dur) = self.duration_secs {
                if dur > 0.0 {
                    if self.repeating {
                        self.position_secs %= dur;
                    } else {
                        self.position_secs = self.position_secs.min(dur);
                    }
                }
            }
        }
        self.mark = now;
    }

    /// Current media position in seconds at rate 1.
    pub fn current_media_position(&self, now: Instant) -> f64 {
        let mut pos = if self.paused {
            self.position_secs
        } else {
            self.position_secs
                + now.saturating_duration_since(self.mark).as_secs_f64()
                    * f64::from(self.playback_rate.max(0.05))
        };
        if let Some(dur) = self.duration_secs {
            if dur > 0.0 {
                if self.repeating {
                    pos %= dur;
                } else {
                    pos = pos.min(dur);
                }
            }
        }
        pos.max(0.0)
    }
}

#[derive(Debug, Clone)]
#[cfg_attr(not(feature = "audio"), allow(dead_code))]
struct PendingSoundCue {
    chan_id: i32,
    seq: u64,
    cue: SoundCue,
    bus: AudioBus,
    dsp_control: Arc<LiveSpatialControl>,
}

#[derive(Clone)]
enum CachedSoundEntry {
    Raw(Arc<[u8]>),
    #[cfg(feature = "audio")]
    Pcm(Arc<DecodedPcmClip>),
}

impl CachedSoundEntry {
    #[inline]
    fn byte_len(&self) -> usize {
        match self {
            Self::Raw(bytes) => bytes.len(),
            #[cfg(feature = "audio")]
            Self::Pcm(clip) => clip.byte_len(),
        }
    }
}

struct FetchedSound {
    key: String,
    from_disk: bool,
    cached_ver: Option<u64>,
    payload: Result<CachedSoundEntry, String>,
}

/// Thread-safe handle allowing background `/rsc-manifest` sync tasks to publish validated
/// server resource versions directly to `AudioHost`.
#[derive(Clone, Default)]
pub struct AudioManifestHandle {
    state: Arc<RwLock<AudioManifestState>>,
}

#[derive(Default)]
struct AudioManifestState {
    base_url: Option<String>,
    generation: u64,
    manifest: Option<Arc<RscManifest>>,
    invalidated_hashes: HashSet<u64>,
}

impl AudioManifestHandle {
    pub fn apply(&self, base_url: &str, manifest: Arc<RscManifest>) {
        let mut guard = self.state.write();
        guard.base_url = Some(base_url.to_string());
        guard.manifest = Some(manifest);
        guard.invalidated_hashes.clear();
        guard.generation = guard.generation.wrapping_add(1);
    }

    fn expected_ver(&self, base_url: &str, rel_path: &str) -> Option<u64> {
        let guard = self.state.read();
        if guard.base_url.as_deref() != Some(base_url) {
            return None;
        }
        let ph = rsc_manifest_path_hash(rel_path);
        if guard.invalidated_hashes.contains(&ph) {
            return None;
        }
        guard.manifest.as_ref()?.version_for_hash(ph)
    }

    fn clear_all(&self) {
        let mut guard = self.state.write();
        guard.manifest = None;
        guard.invalidated_hashes.clear();
        guard.generation = guard.generation.wrapping_add(1);
    }

    fn invalidate_paths(&self, paths: &[String]) {
        let mut guard = self.state.write();
        for p in paths {
            guard.invalidated_hashes.insert(rsc_manifest_path_hash(p));
        }
        guard.generation = guard.generation.wrapping_add(1);
    }
}

#[cfg(feature = "audio")]
struct PreparedRodioStream {
    decoder: rodio::Decoder<std::io::Cursor<Arc<[u8]>>>,
    sample_rate: u32,
    duration_secs: Option<f64>,
    effective_offset: f64,
    seek_done: bool,
    is_ogg: bool,
}

#[cfg(feature = "audio")]
enum PreparedAudio {
    Stream(PreparedRodioStream),
    Tracker(Box<TrackerSource>, f64),
    Pcm(Arc<DecodedPcmClip>),
}
#[cfg(feature = "audio")]
struct DecodedStreamReady {
    pending: PendingSoundCue,
    file_key: String,
    result: Result<PreparedAudio, String>,
}

fn prepare_fetched_entry(key: &str, bytes: Vec<u8>) -> Result<CachedSoundEntry, String> {
    if bytes.is_empty() {
        return Err("empty audio resource".to_string());
    }
    let arc: Arc<[u8]> = Arc::from(bytes);
    #[cfg(feature = "audio")]
    if is_standard_midi(key, arc.as_ref()) {
        if let Some(clip) = decode_short_midi_pcm_clip(arc.as_ref())? {
            return Ok(CachedSoundEntry::Pcm(Arc::new(clip)));
        }
        return Ok(CachedSoundEntry::Raw(arc));
    }
    #[cfg(feature = "audio")]
    if !is_supported_tracker_module(key, arc.as_ref()) && arc.len() <= MAX_PCM_COMPRESSED_BYTES {
        match decode_pcm_clip_if_short(Arc::clone(&arc)) {
            Ok(Some(clip)) => return Ok(CachedSoundEntry::Pcm(Arc::new(clip))),
            Ok(None) => return Ok(CachedSoundEntry::Raw(arc)),
            Err(err) => return Err(err),
        }
    }
    #[cfg(not(feature = "audio"))]
    let _ = key;
    Ok(CachedSoundEntry::Raw(arc))
}

// `playback_rate_of` is re-exported directly from `dmrun_client_core::audio_math`.

fn normalize_sound_path(raw: &str) -> String {
    raw.trim()
        .replace('\\', "/")
        .trim_start_matches('/')
        .to_string()
}

fn sound_extension(path: &str) -> String {
    let base = path.split(['?', '#']).next().unwrap_or(path);
    base.rsplit('.')
        .next()
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

fn is_supported_tracker_module(path: &str, bytes: &[u8]) -> bool {
    matches!(sound_extension(path).as_str(), "mod" | "xm" | "s3m")
        || crate::tracker::is_xm_bytes(bytes)
        || crate::tracker::is_s3m_bytes(bytes)
}

fn is_unsupported_tracker_module(path: &str) -> bool {
    matches!(sound_extension(path).as_str(), "it" | "oxm")
}

/// Cross-platform audio engine trait (`rodio` + `symphonia` when compiled with `--features audio`,
/// zero-dependency state-tracking mixer + pure-Rust spatial DSP in headless / default builds).
pub trait AudioEngine: Send {
    fn handle_cue(&mut self, cue: &SoundCue, mixer: &AudioMixerConfig);
    fn update_mixer(&mut self, mixer: &AudioMixerConfig);
    fn stop_all(&mut self);
    fn active_channels(&self) -> usize;
    fn backend_name(&self) -> &'static str;
    fn query_active_channels(&self) -> Vec<SoundQueryState> {
        Vec::new()
    }
}

/// Default audio host bridging DMRun `SoundCue` packets to native desktop audio
/// with async `/rsc/<file>` fetching, 48 MiB unified bounded RAM cache (off-thread decoded PCM
/// clips + streaming tracks), 4-bus mixing, live `SOUND_UPDATE` spatial DSP updates,
/// `offset`/`wait` queueing, `SoundQuery`, pure-Rust ProTracker `.mod` playback, and 3A voxel
const EPHEMERAL_CHANNEL_BASE: i32 = 10_000;
/// Maximum concurrent ephemeral channel-0 software voices (increased in BYOND 516.1690).
const MAX_EPHEMERAL_VOICES: usize = 64;
const EPHEMERAL_COALESCE_WINDOW: Duration = Duration::from_millis(35);

/// Returns `true` when an ephemeral channel-0 cue is completely dry, centered, unoccluded,
/// non-positional, and unity-gain, allowing direct `rodio` playback without wrapping in
/// `SpatialRodioSource` (explicit non-zero BYOND channels stay wrapped for live `SOUND_UPDATE`).
#[cfg(any(feature = "audio", test))]
#[inline]
fn can_bypass_spatial_dsp(cue: &SoundCue, params: SpatialAcousticParams) -> bool {
    let is_spatial = cue.x != 0.0 || cue.y != 0.0 || cue.z != 0.0;
    cue.channel == 0
        && !is_spatial
        && params.pan.abs() < 1e-3
        && params.lowpass_cutoff_hz >= CLEAR_LOWPASS_HZ
        && params.reverb_mix <= 0.001
        && (params.gain - 1.0).abs() < 1e-4
}

/// wall-occlusion spatial acoustics.
pub struct AudioHost {
    pulses: AcousticPulses,
    channels: HashMap<i32, ActiveChannel>,
    channel_queues: HashMap<i32, VecDeque<SoundCue>>,
    known_durations: HashMap<String, (f64, u32)>,
    logged_unsupported_trackers: HashSet<String>,
    next_ephemeral_channel: i32,
    recent_ephemeral_plays: HashMap<(String, i32, i32, i32), Instant>,
    acoustic_grid: Option<AcousticGrid>,
    last_acoustic_grid_sig: Option<AcousticGridSignature>,
    pending_acoustic_view: Option<Arc<DecodedView>>,
    acoustic_grid_dirty: bool,
    telemetry: AcousticTelemetry,

    // Async `/rsc/` fetching, bounded 48 MiB unified LRU RAM cache, and persistent 256 MiB disk cache
    rt: Option<tokio::runtime::Handle>,
    endpoint: Option<ServerEndpoint>,
    last_http_base: Option<String>,
    http: HttpClient,
    http_sem: Arc<Semaphore>,
    disk_cache: Option<Arc<DiskCache>>,
    rsc_manifest: AudioManifestHandle,
    last_manifest_gen: u64,
    sound_cache: LruCache<String, CachedSoundEntry>,
    sound_cache_meta: HashMap<String, (bool, Option<u64>)>,
    sound_cache_bytes: usize,
    in_flight: HashSet<String>,
    failed_files: HashMap<String, Instant>,
    pending_cues: HashMap<String, Vec<PendingSoundCue>>,
    channel_seq: HashMap<i32, u64>,
    next_seq: u64,
    fetch_tx: mpsc::Sender<FetchedSound>,
    fetch_rx: mpsc::Receiver<FetchedSound>,
    #[cfg(feature = "audio")]
    decode_tx: mpsc::Sender<DecodedStreamReady>,
    #[cfg(feature = "audio")]
    decode_rx: mpsc::Receiver<DecodedStreamReady>,
    fetched_cues_played: u64,
    cache_hits: u64,
    window_focused: bool,
    focus_gain_current: f32,
    focus_gain_target: f32,
    last_focus_ramp: Instant,

    #[cfg(feature = "audio")]
    output: output::Output,
    #[cfg(feature = "audio")]
    sinks: HashMap<i32, rodio::Sink>,
}

impl Default for AudioHost {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioHost {
    pub fn new() -> Self {
        let disk_cache =
            DiskCache::default_for_subdir("dmrun-audio", MAX_AUDIO_DISK_CACHE_BYTES).map(Arc::new);
        Self::with_disk_cache_inner(disk_cache)
    }

    /// Construct an `AudioHost` backed by an explicit persistent disk cache directory and byte
    /// budget (or `None` to disable disk caching).
    pub fn with_disk_cache_dir(cache_dir: Option<PathBuf>, max_disk_bytes: u64) -> Self {
        let disk_cache = cache_dir.map(|dir| Arc::new(DiskCache::new(dir, max_disk_bytes)));
        Self::with_disk_cache_inner(disk_cache)
    }

    /// Hot-swap the persistent on-disk audio cache directory (or disable it with `None`).
    /// Bumps the previous `DiskCache`'s invalidation epoch so in-flight HTTP downloads drop
    /// stale writes to the old directory cleanly.
    pub fn set_disk_cache_dir(&mut self, cache_dir: Option<PathBuf>, max_disk_bytes: u64) {
        let next = cache_dir.map(|dir| Arc::new(DiskCache::new(dir, max_disk_bytes)));
        if let Some(old) = std::mem::replace(&mut self.disk_cache, next) {
            old.bump_invalidation_epoch();
        }
        if let (Some(dc), Some(rt)) = (&self.disk_cache, &self.rt) {
            dc.maybe_schedule_prune(rt, true);
        }
    }

    /// Currently configured on-disk audio cache directory, if enabled.
    pub fn disk_cache_dir(&self) -> Option<PathBuf> {
        self.disk_cache.as_ref().map(|dc| dc.root().to_path_buf())
    }

    fn with_disk_cache_inner(disk_cache: Option<Arc<DiskCache>>) -> Self {
        let (fetch_tx, fetch_rx) = mpsc::channel();
        #[cfg(feature = "audio")]
        let (decode_tx, decode_rx) = mpsc::channel();
        Self {
            pulses: AcousticPulses::default(),
            channels: HashMap::new(),
            channel_queues: HashMap::new(),
            known_durations: HashMap::new(),
            logged_unsupported_trackers: HashSet::new(),
            next_ephemeral_channel: EPHEMERAL_CHANNEL_BASE,
            recent_ephemeral_plays: HashMap::new(),
            acoustic_grid: None,
            last_acoustic_grid_sig: None,
            pending_acoustic_view: None,
            acoustic_grid_dirty: false,
            telemetry: AcousticTelemetry::default(),
            rt: None,
            endpoint: None,
            last_http_base: None,
            http: HttpClient::new(),
            http_sem: Arc::new(Semaphore::new(MAX_CONCURRENT_AUDIO_HTTP)),
            disk_cache,
            rsc_manifest: AudioManifestHandle::default(),
            last_manifest_gen: 0,
            sound_cache: LruCache::new(NonZeroUsize::new(MAX_SOUND_CACHE_ENTRIES).unwrap()),
            sound_cache_meta: HashMap::new(),
            sound_cache_bytes: 0,
            in_flight: HashSet::new(),
            failed_files: HashMap::new(),
            pending_cues: HashMap::new(),
            channel_seq: HashMap::new(),
            next_seq: 1,
            fetch_tx,
            fetch_rx,
            #[cfg(feature = "audio")]
            decode_tx,
            #[cfg(feature = "audio")]
            decode_rx,
            fetched_cues_played: 0,
            cache_hits: 0,
            window_focused: true,
            focus_gain_current: 1.0,
            focus_gain_target: 1.0,
            last_focus_ramp: Instant::now(),
            #[cfg(feature = "audio")]
            output: output::Output::new(),
            #[cfg(feature = "audio")]
            sinks: HashMap::new(),
        }
    }

    pub fn manifest_handle(&self) -> AudioManifestHandle {
        self.rsc_manifest.clone()
    }

    /// Invalidate specific sound paths (e.g. on `ServerPacket::ReloadAssets`).
    /// When `paths` is empty, invalidates every cached sound for the active server.
    pub fn invalidate_paths(&mut self, paths: &[String]) {
        if paths.is_empty() {
            self.invalidate_all();
            return;
        }
        self.rsc_manifest.invalidate_paths(paths);
        for raw in paths {
            let key = normalize_sound_path(raw);
            if let Some(prev) = self.sound_cache.pop(&key) {
                self.sound_cache_bytes = self.sound_cache_bytes.saturating_sub(prev.byte_len());
            }
            self.sound_cache_meta.remove(&key);
            self.failed_files.remove(&key);
            self.known_durations.remove(&key);
            if let (Some(dc), Some(base)) = (&self.disk_cache, self.last_http_base.as_deref()) {
                dc.remove(base, "audio_rsc", &key);
                dc.remove(base, "audio_cache", &key);
            }
        }
    }

    /// Invalidate all in-memory and active-server disk-cached audio files.
    pub fn invalidate_all(&mut self) {
        self.rsc_manifest.clear_all();
        self.sound_cache.clear();
        self.sound_cache_meta.clear();
        self.sound_cache_bytes = 0;
        self.failed_files.clear();
        self.known_durations.clear();
        if let (Some(dc), Some(base)) = (&self.disk_cache, self.last_http_base.as_deref()) {
            dc.remove_server(base);
        }
    }

    /// Clear all in-memory and persistent on-disk audio caches across all servers.
    pub fn clear_all_caches(&mut self) {
        self.rsc_manifest.clear_all();
        self.sound_cache.clear();
        self.sound_cache_meta.clear();
        self.sound_cache_bytes = 0;
        self.failed_files.clear();
        self.known_durations.clear();
        if let Some(dc) = &self.disk_cache {
            dc.clear_all();
        }
    }

    fn reconcile_manifest(&mut self) {
        let (manifest_gen, base, manifest) = {
            let guard = self.rsc_manifest.state.read();
            if guard.generation == self.last_manifest_gen {
                return;
            }
            (
                guard.generation,
                guard.base_url.clone(),
                guard.manifest.clone(),
            )
        };
        self.last_manifest_gen = manifest_gen;
        let (Some(base), Some(manifest)) = (base, manifest) else {
            return;
        };
        if self.last_http_base.as_deref() != Some(base.as_str()) {
            return;
        }
        let mut stale = Vec::new();
        for (key, (from_disk, cached_ver)) in &mut self.sound_cache_meta {
            if key.starts_with("cache/") {
                continue;
            }
            let Some(expected) = manifest.version_for(key) else {
                continue;
            };
            if *cached_ver == Some(expected) {
                continue;
            }
            if !*from_disk && cached_ver.is_none() {
                *cached_ver = Some(expected);
            } else {
                stale.push(key.clone());
            }
        }
        for key in stale {
            if let Some(prev) = self.sound_cache.pop(&key) {
                self.sound_cache_bytes = self.sound_cache_bytes.saturating_sub(prev.byte_len());
            }
            self.sound_cache_meta.remove(&key);
            self.failed_files.remove(&key);
            if let Some(dc) = &self.disk_cache {
                dc.remove(&base, "audio_rsc", &key);
            }
        }
    }

    /// Attach the connected DMRun server endpoint and Tokio runtime so incoming `SoundCue`
    /// packets automatically fetch `/rsc/<file>` asynchronously (checking persistent disk cache
    /// first) and play through `rodio`.
    pub fn attach_endpoint(&mut self, rt: &tokio::runtime::Handle, endpoint: ServerEndpoint) {
        let changed = self
            .last_http_base
            .as_deref()
            .is_some_and(|prev| prev != endpoint.http_base);
        if changed {
            self.sound_cache.clear();
            self.sound_cache_meta.clear();
            self.sound_cache_bytes = 0;
            self.known_durations.clear();
            self.rsc_manifest.clear_all();
        }
        if let Some(dc) = &self.disk_cache {
            dc.maybe_schedule_prune(rt, true);
        }
        self.last_http_base = Some(endpoint.http_base.clone());
        self.rt = Some(rt.clone());
        self.endpoint = Some(endpoint);
        self.in_flight.clear();
        self.failed_files.clear();
        self.logged_unsupported_trackers.clear();
        self.pending_cues.clear();
        self.channel_seq.clear();
        self.recent_ephemeral_plays.clear();
        // Late HTTP completions belong to the old endpoint, even for matching file keys.
        (self.fetch_tx, self.fetch_rx) = mpsc::channel();
        #[cfg(feature = "audio")]
        while self.decode_rx.try_recv().is_ok() {}
    }

    /// Detach from the server and immediately stop all playing & pending sounds.
    pub fn detach(&mut self) {
        self.endpoint = None;
        self.rt = None;
        self.stop_all();
        self.acoustic_grid = None;
        self.last_acoustic_grid_sig = None;
        self.pending_acoustic_view = None;
        self.acoustic_grid_dirty = false;
        self.in_flight.clear();
        self.failed_files.clear();
        self.logged_unsupported_trackers.clear();
        self.pending_cues.clear();
        self.channel_seq.clear();
        self.recent_ephemeral_plays.clear();
        // Late HTTP completions belong to the old endpoint, even for matching file keys.
        (self.fetch_tx, self.fetch_rx) = mpsc::channel();
        #[cfg(feature = "audio")]
        while self.decode_rx.try_recv().is_ok() {}
    }

    /// Record known media duration and sample rate for a sound path (used by `SoundQuery`).
    pub fn register_known_duration(&mut self, file: &str, duration_secs: f64, sample_rate: u32) {
        let key = normalize_sound_path(file);
        if !key.is_empty() && duration_secs > 0.0 {
            self.known_durations
                .insert(key.clone(), (duration_secs, sample_rate.max(8_000)));
            for ch in self.channels.values_mut() {
                if normalize_sound_path(&ch.file) == key {
                    ch.duration_secs = Some(duration_secs);
                    ch.sample_rate = sample_rate.max(8_000);
                }
            }
        }
    }

    /// Return the number of queued `wait=true` cues currently waiting on `channel`.
    pub fn queued_wait_count(&self, channel: i32) -> usize {
        self.channel_queues.get(&channel).map_or(0, VecDeque::len)
    }

    /// Return active BYOND sound channel metadata matching `client.SoundQuery()` wire format
    /// (`client/src/sound.ts::SoundState` & `server/src/natives/dispatch_method.rs`).
    pub fn query_active_channels(&self) -> Vec<SoundQueryState> {
        let now = Instant::now();
        let mut keys: Vec<i32> = self.channels.keys().copied().collect();
        keys.sort_unstable();
        keys.into_iter()
            .filter_map(|chan_id| {
                let ch = self.channels.get(&chan_id)?;
                let rate = f64::from(ch.playback_rate.max(0.05));
                let pos = ch.current_media_position(now);
                let dur = ch.duration_secs.unwrap_or(0.0);
                let offset = if dur > 0.0 {
                    if ch.repeating {
                        (pos % dur) / rate
                    } else {
                        pos.min(dur) / rate
                    }
                } else {
                    pos / rate
                };
                let len = if dur > 0.0 { dur / rate } else { 0.0 };
                let wait = self.queued_wait_seconds(chan_id);
                let status = if ch.paused { SOUND_PAUSED } else { 0 };
                Some(SoundQueryState {
                    file: ch.file.clone(),
                    channel: chan_id,
                    repeat: i32::from(ch.repeating),
                    status,
                    offset,
                    len,
                    wait,
                })
            })
            .collect()
    }

    fn queued_wait_seconds(&self, channel: i32) -> f64 {
        let Some(queue) = self.channel_queues.get(&channel) else {
            return 0.0;
        };
        let mut total = 0.0f64;
        for cue in queue {
            if let Some(file) = cue.file.as_deref() {
                let key = normalize_sound_path(file);
                if let Some(&(dur, sr)) = self.known_durations.get(&key) {
                    let rate = f64::from(playback_rate_of(cue.frequency, sr).max(0.05));
                    total += dur / rate;
                }
            }
        }
        total
    }

    /// Advance a channel whose current sound has finished playing: starts the next
    /// queued `wait` cue if one exists, or removes the channel otherwise.
    pub fn advance_channel_finished(&mut self, chan_id: i32, mixer: &AudioMixerConfig) -> bool {
        #[cfg(feature = "audio")]
        self.sinks.remove(&chan_id);
        // Skip unavailable wait cues iteratively. A burst of failures must
        // neither recurse nor leave a logical channel with no possible sink.
        let next = loop {
            let Some(next) = self
                .channel_queues
                .get_mut(&chan_id)
                .and_then(VecDeque::pop_front)
            else {
                break None;
            };
            let key = normalize_sound_path(next.file.as_deref().unwrap_or(""));
            if !self.fetch_backoff(&key) {
                break Some(next);
            }
        };
        if let Some(mut next_cue) = next {
            if self
                .channel_queues
                .get(&chan_id)
                .is_some_and(VecDeque::is_empty)
            {
                self.channel_queues.remove(&chan_id);
            }
            next_cue.channel = chan_id;
            next_cue.wait = false;
            self.ensure_acoustic_grid();
            let acoustics = compute_cue_acoustics(self.acoustic_grid.as_ref(), &next_cue, mixer);
            self.start_channel_cue(&next_cue, mixer, acoustics);
            return true;
        }
        self.channels.remove(&chan_id);
        self.channel_seq.remove(&chan_id);
        self.channel_queues.remove(&chan_id);
        false
    }

    pub fn cached_sound_count(&self) -> usize {
        self.sound_cache.len()
    }

    pub fn cached_sound_bytes(&self) -> usize {
        self.sound_cache_bytes
    }

    pub fn fetched_cues_played(&self) -> u64 {
        self.fetched_cues_played
    }

    pub fn cache_hits(&self) -> u64 {
        self.cache_hits
    }

    pub fn in_flight_count(&self) -> usize {
        self.in_flight.len()
    }

    fn insert_cache_entry(&mut self, key: String, entry: CachedSoundEntry) -> CachedSoundEntry {
        let len = entry.byte_len();
        if len > MAX_SOUND_CACHE_BYTES {
            return entry;
        }
        if let Some(prev) = self.sound_cache.pop(&key) {
            self.sound_cache_bytes = self.sound_cache_bytes.saturating_sub(prev.byte_len());
        }
        while self.sound_cache_bytes.saturating_add(len) > MAX_SOUND_CACHE_BYTES {
            let Some((evicted_key, evicted)) = self.sound_cache.pop_lru() else {
                break;
            };
            self.sound_cache_meta.remove(&evicted_key);
            self.sound_cache_bytes = self.sound_cache_bytes.saturating_sub(evicted.byte_len());
        }
        if let Some((_, evicted)) = self.sound_cache.push(key, entry.clone()) {
            self.sound_cache_bytes = self.sound_cache_bytes.saturating_sub(evicted.byte_len());
        }
        self.sound_cache_bytes = self.sound_cache_bytes.saturating_add(len);
        entry
    }

    fn fetch_backoff(&mut self, key: &str) -> bool {
        let Some(deadline) = self.failed_files.get(key) else {
            return false;
        };
        if *deadline > Instant::now() {
            return true;
        }
        self.failed_files.remove(key);
        false
    }

    /// Warm the audio cache in response to server `preload` hints
    /// (`load_resource()` / `client.Export("##action=load_rsc", file)`).
    pub fn preload_file(&mut self, raw_file: &str) {
        let key = normalize_sound_path(raw_file);
        if key.is_empty() || is_unsupported_tracker_module(&key) {
            return;
        }
        if matches!(
            sound_extension(&key).as_str(),
            "ogg" | "wav" | "mp3" | "flac" | "m4a" | "aac" | "opus" | "webm" | "mid" | "midi" | "mod" | "xm" | "s3m"
        ) {
            self.enqueue_prefetch(key);
        }
    }

    fn enqueue_prefetch(&mut self, file_key: String) {
        if file_key.is_empty()
            || self.sound_cache.contains(&file_key)
            || self.fetch_backoff(&file_key)
        {
            return;
        }
        let (Some(rt), Some(ep)) = (self.rt.as_ref(), self.endpoint.as_ref()) else {
            return;
        };
        if self.in_flight.insert(file_key.clone()) {
            let http = self.http.clone();
            let ep = ep.clone();
            let key = file_key;
            let tx = self.fetch_tx.clone();
            let sem = Arc::clone(&self.http_sem);
            let disk = self.disk_cache.clone();
            let disk_epoch = disk.as_ref().map(|dc| dc.invalidation_epoch());
            let manifest_handle = self.rsc_manifest.clone();
            let rt_handle = rt.clone();
            rt.spawn(async move {
                let (is_cache_ep, cache_subpath) = match key.strip_prefix("cache/") {
                    Some(rest) => (true, rest.to_string()),
                    None => (false, key.clone()),
                };
                let disk_kind = if is_cache_ep { "audio_cache" } else { "audio_rsc" };
                let expected_ver = if is_cache_ep {
                    None
                } else {
                    manifest_handle.expected_ver(&ep.http_base, &cache_subpath)
                };

                // 1. Check persistent on-disk audio cache and decode short SFX off-thread before
                //    acquiring an HTTP concurrency permit.
                if let Some(dc) = disk.clone() {
                    let base = ep.http_base.clone();
                    let sub = cache_subpath.clone();
                    let key_disk = key.clone();
                    if let Ok(Some((payload, cached_ver))) = tokio::task::spawn_blocking(move || {
                        dc.get_with_version(&base, disk_kind, &sub, is_cache_ep, expected_ver)
                            .map(|(bytes, ver)| (prepare_fetched_entry(&key_disk, bytes), ver))
                    })
                    .await
                    {
                        let _ = tx.send(FetchedSound {
                            key,
                            from_disk: true,
                            cached_ver,
                            payload,
                        });
                        return;
                    }
                }

                // 2. Cap concurrent audio HTTP downloads via Semaphore, persist to disk, and
                //    decode short SFX clips into PCM off the main render thread.
                let Ok(permit) = sem.acquire_owned().await else {
                    return;
                };
                tokio::task::spawn_blocking(move || {
                    let bytes = if is_cache_ep {
                        http.fetch_cache(&ep, &cache_subpath)
                    } else {
                        http.fetch_audio(&ep, &key)
                    };
                    // Release the HTTP concurrency slot immediately after the network read so
                    // disk cache writes and audio/MIDI decoding never starve pending downloads.
                    drop(permit);
                    let write_ver = if is_cache_ep {
                        None
                    } else {
                        manifest_handle.expected_ver(&ep.http_base, &cache_subpath)
                    };
                    if let (Ok(raw), Some(dc)) = (bytes.as_ref(), disk.as_ref()) {
                        if disk_epoch == Some(dc.invalidation_epoch())
                            && dc.put_with_version(
                                &ep.http_base,
                                disk_kind,
                                &cache_subpath,
                                is_cache_ep,
                                write_ver,
                                raw,
                            )
                        {
                            dc.maybe_schedule_prune(&rt_handle, false);
                        }
                    }
                    let payload = bytes.and_then(|raw| prepare_fetched_entry(&key, raw));
                    let _ = tx.send(FetchedSound {
                        key,
                        from_disk: false,
                        cached_ver: write_ver,
                        payload,
                    });
                });
            });
        }
    }

    /// Notify the audio engine of OS window focus changes so background ducking/muting ramps
    /// smoothly without audible clicks when Alt-Tabbing or minimizing the game window.
    pub fn set_window_focused(&mut self, focused: bool, mixer: &AudioMixerConfig) {
        self.window_focused = focused;
        let target = mixer.background_audio.focus_gain(focused);
        self.focus_gain_target = target;
        self.last_focus_ramp = Instant::now();
        #[cfg(feature = "audio")]
        let has_live_sinks = !self.sinks.is_empty();
        #[cfg(not(feature = "audio"))]
        let has_live_sinks = false;
        if !has_live_sinks {
            self.focus_gain_current = target;
            self.apply_channel_volumes(mixer);
        }
    }

    pub fn is_window_focused(&self) -> bool {
        self.window_focused
    }

    pub fn focus_gain_current(&self) -> f32 {
        self.focus_gain_current
    }

    pub fn focus_gain_target(&self) -> f32 {
        self.focus_gain_target
    }

    #[inline]
    fn effective_channel_gain(&self, mixer: &AudioMixerConfig, bus: AudioBus, cue_volume: f32) -> f32 {
        (mixer.effective_gain(bus, cue_volume) * self.focus_gain_current).clamp(0.0, 1.0)
    }

    fn apply_channel_volumes(&mut self, mixer: &AudioMixerConfig) {
        let focus_gain = self.focus_gain_current;
        for ch in self.channels.values_mut() {
            let bus_gain = if ch.muted {
                0.0
            } else {
                (mixer.effective_gain(ch.bus, ch.base_volume) * focus_gain).clamp(0.0, 1.0)
            };
            ch.effective_gain = (bus_gain * ch.acoustics.gain).clamp(0.0, 1.0);
            #[cfg(feature = "audio")]
            if let Some(sink) = self.sinks.get(&ch.channel) {
                sink.set_volume(bus_gain);
            }
        }
    }

    fn step_focus_gain_ramp(&mut self, mixer: &AudioMixerConfig) {
        let target = mixer.background_audio.focus_gain(self.window_focused);
        self.focus_gain_target = target;
        let diff = target - self.focus_gain_current;
        if diff.abs() <= 1e-4 {
            self.last_focus_ramp = Instant::now();
            return;
        }
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_focus_ramp)
            .as_secs_f32()
            .clamp(0.0, 0.25);
        self.last_focus_ramp = now;
        // ~90 ms smooth slew prevents abrupt volume pops when Alt-Tabbing or minimizing.
        const RAMP_SECS: f32 = 0.09;
        let max_delta = (dt / RAMP_SECS).max(0.05);
        if diff.abs() <= max_delta {
            self.focus_gain_current = target;
        } else {
            self.focus_gain_current =
                (self.focus_gain_current + diff.signum() * max_delta).clamp(0.0, 1.0);
        }
        self.apply_channel_volumes(mixer);
    }

    /// Drain completed background `/rsc/<file>` HTTP fetches and off-thread stream decodes,
    /// cache entries in our 48 MiB unified LRU cache, start playback for still-live pending cues,
    /// and advance finished channels into their queued `wait` successors.
    pub fn poll_playback(&mut self, mixer: &AudioMixerConfig) {
        self.reconcile_manifest();
        self.step_focus_gain_ramp(mixer);
        #[cfg(feature = "audio")]
        self.poll_output(mixer, Instant::now());
        while let Ok(fetched) = self.fetch_rx.try_recv() {
            self.in_flight.remove(&fetched.key);
            let queued = self.pending_cues.remove(&fetched.key).unwrap_or_default();
            match fetched.payload {
                Ok(entry) => {
                    self.sound_cache_meta
                        .insert(fetched.key.clone(), (fetched.from_disk, fetched.cached_ver));
                    let cached = self.insert_cache_entry(fetched.key.clone(), entry);
                    for pending in queued {
                        if self.channel_seq.get(&pending.chan_id) != Some(&pending.seq) {
                            continue;
                        }
                        let Some(ch) = self.channels.get(&pending.chan_id) else {
                            continue;
                        };
                        // SOUND_UPDATE can arrive during the fetch, including mute or pause.
                        let mut pending = pending;
                        pending.cue = ch.cue.clone();
                        pending.cue.file = Some(ch.file.clone());
                        self.dispatch_cached_entry(&pending, cached.clone(), mixer);
                    }
                }
                Err(err) => {
                    tracing::debug!("Sound fetch/decode failed ({}): {err}", fetched.key);
                    self.failed_files
                        .insert(fetched.key, Instant::now() + Duration::from_secs(5));
                    for pending in queued {
                        if self.channel_seq.get(&pending.chan_id) == Some(&pending.seq) {
                            self.advance_channel_finished(pending.chan_id, mixer);
                        }
                    }
                }
            }
        }

        // Attach long streaming tracks decoded off the main render thread.
        #[cfg(feature = "audio")]
        while let Ok(ready) = self.decode_rx.try_recv() {
            if self.channel_seq.get(&ready.pending.chan_id) != Some(&ready.pending.seq) {
                continue;
            }
            let Some(ch) = self.channels.get(&ready.pending.chan_id) else {
                continue;
            };
            match ready.result {
                Ok(prepared) => {
                    let mut pending = ready.pending;
                    let offset = pending.cue.offset;
                    pending.cue = ch.cue.clone();
                    pending.cue.file = Some(ch.file.clone());
                    pending.cue.offset = offset;
                    match prepared {
                        PreparedAudio::Stream(stream) => {
                            self.attach_prepared_stream(&pending, &ready.file_key, stream, mixer)
                        }
                        PreparedAudio::Tracker(source, offset) => {
                            let dur = source.total_duration_secs();
                            if dur > 0. {
                                self.register_known_duration(&ready.file_key, dur, MOD_SAMPLE_RATE);
                            }
                            self.play_tracker_module(&pending, *source, offset, mixer);
                        }
                        PreparedAudio::Pcm(clip) => {
                            self.attach_pcm_clip(&pending, clip, mixer);
                        }
                    }
                }
                Err(err) => {
                    tracing::debug!("Failed decoding audio stream '{}': {err}", ready.file_key);
                    self.advance_channel_finished(ready.pending.chan_id, mixer);
                }
            }
        }

        // Advance any finished `rodio` sinks (both explicit channels with `wait` queues and ephemeral sinks).
        #[cfg(feature = "audio")]
        {
            let mut finished_channels = Vec::new();
            for (&chan_id, sink) in &self.sinks {
                if sink.empty() {
                    finished_channels.push(chan_id);
                }
            }
            for chan_id in finished_channels {
                self.advance_channel_finished(chan_id, mixer);
            }
        }

        // In headless builds (or when audio hardware is unavailable), advance non-repeating
        // channels whose known duration has elapsed so `wait` queues still progress cleanly.
        #[cfg(feature = "audio")]
        let unavailable = !self.output.ready();
        #[cfg(not(feature = "audio"))]
        let unavailable = true;
        if unavailable {
            let now = Instant::now();
            let finished: Vec<i32> = self
                .channels
                .iter()
                .filter_map(|(&chan_id, ch)| {
                    if ch.repeating || ch.paused {
                        return None;
                    }
                    let dur = ch.duration_secs?;
                    if dur > 0.0 && ch.current_media_position(now) >= dur {
                        Some(chan_id)
                    } else {
                        None
                    }
                })
                .collect();
            for chan_id in finished {
                self.advance_channel_finished(chan_id, mixer);
            }
        }
    }

    #[cfg(feature = "audio")]
    fn poll_output(&mut self, mixer: &AudioMixerConfig, now: Instant) {
        let audible = !mixer.muted && mixer.master > 0.0 && self.focus_gain_target > 0.0;
        let wanted = audible && (!self.channels.is_empty() || self.output.needs_hot_reopen());
        let restored = self.output.poll(now, wanted, !self.sinks.is_empty());
        if !self.output.ready() {
            self.sinks.clear();
        } else if restored {
            self.restore_output(mixer, now);
        }
    }

    #[cfg(feature = "audio")]
    fn restore_output(&mut self, mixer: &AudioMixerConfig, now: Instant) {
        // Only restore channels still owned by this session. A new sequence
        // revokes outstanding stream decoders from the previous device.
        let ids: Vec<_> = self.channel_seq.keys().copied().collect();
        for id in ids {
            let Some(ch) = self.channels.get(&id) else {
                continue;
            };
            let key = normalize_sound_path(&ch.file);
            if self.pending_cues.get(&key).is_some_and(|queue| {
                queue
                    .iter()
                    .any(|cue| cue.chan_id == id && cue.seq == self.channel_seq[&id])
            }) {
                continue;
            }
            let position = ch.current_media_position(now);
            if !ch.paused && !ch.repeating && ch.duration_secs.is_some_and(|d| position >= d) {
                self.advance_channel_finished(id, mixer);
                continue;
            }
            let mut cue = ch.cue.clone();
            cue.file = Some(ch.file.clone());
            cue.offset = position as f32;
            let seq = self.next_seq;
            self.next_seq = self.next_seq.wrapping_add(1).max(1);
            self.channel_seq.insert(id, seq);
            let pending = PendingSoundCue {
                chan_id: id,
                seq,
                cue,
                bus: ch.bus,
                dsp_control: Arc::clone(&ch.dsp_control),
            };
            pending
                .dsp_control
                .seek_bits
                .store(NO_SEEK_BITS, Ordering::Relaxed);
            if let Some(entry) = self.sound_cache.get(&key).cloned() {
                self.dispatch_cached_entry(&pending, entry, mixer);
            } else if (ch.repeating || ch.paused)
                && !is_unsupported_tracker_module(&key)
                && self.endpoint.is_some()
                && !self.fetch_backoff(&key)
            {
                // Long-running loops may have fallen out of the bounded LRU.
                if let Some(ch) = self.channels.get_mut(&id) {
                    ch.cue.offset = pending.cue.offset;
                }
                self.pending_cues
                    .entry(key.clone())
                    .or_default()
                    .push(pending);
                self.enqueue_prefetch(key);
            } else {
                self.advance_channel_finished(id, mixer);
            }
        }
    }

    fn dispatch_cached_entry(
        &mut self,
        pending: &PendingSoundCue,
        entry: CachedSoundEntry,
        mixer: &AudioMixerConfig,
    ) {
        match entry {
            #[cfg(feature = "audio")]
            CachedSoundEntry::Pcm(clip) => self.play_pcm_clip(pending, clip, mixer),
            CachedSoundEntry::Raw(bytes) => self.dispatch_raw_stream_playback(pending, bytes, mixer),
        }
    }

    #[cfg(feature = "audio")]
    fn play_pcm_clip(
        &mut self,
        pending: &PendingSoundCue,
        clip: Arc<DecodedPcmClip>,
        mixer: &AudioMixerConfig,
    ) {
        self.fetched_cues_played = self.fetched_cues_played.saturating_add(1);
        self.attach_pcm_clip(pending, clip, mixer);
    }

    #[cfg(feature = "audio")]
    fn attach_pcm_clip(
        &mut self,
        pending: &PendingSoundCue,
        clip: Arc<DecodedPcmClip>,
        mixer: &AudioMixerConfig,
    ) {
        let file_name = pending.cue.file.as_deref().unwrap_or("");
        let file_key = normalize_sound_path(file_name);
        if clip.duration_secs > 0.0 {
            self.register_known_duration(&file_key, clip.duration_secs, clip.sample_rate);
        }

        if !self.output.ready() {
            return;
        }

        let raw_offset = finite_nonneg_offset(pending.cue.offset);
        let effective_offset = if clip.duration_secs > 0.0 {
            if pending.cue.repeat != 0 {
                raw_offset % clip.duration_secs
            } else if raw_offset >= clip.duration_secs {
                self.advance_channel_finished(pending.chan_id, mixer);
                return;
            } else {
                raw_offset
            }
        } else {
            raw_offset
        };

        let Some(sink) = self.output.sink() else {
            return;
        };

        let muted = (pending.cue.status & SOUND_MUTE) != 0;
        let paused = (pending.cue.status & SOUND_PAUSED) != 0;
        let sink_vol = if muted {
            0.0
        } else {
            self.effective_channel_gain(mixer, pending.bus, pending.cue.volume)
        };
        sink.set_volume(sink_vol);
        let speed = playback_rate_of(pending.cue.frequency, clip.sample_rate);
        if (speed - 1.0).abs() > 1e-3 {
            sink.set_speed(speed);
        }

        let pcm_source = PcmClipSource::with_offset_and_repeat(
            Arc::clone(&clip),
            effective_offset,
            pending.cue.repeat != 0,
        );
        if can_bypass_spatial_dsp(&pending.cue, pending.dsp_control.params()) {
            sink.append(pcm_source);
        } else {
            let spatial = SpatialRodioSource::with_control_seekable(
                pcm_source,
                Arc::clone(&pending.dsp_control),
                true,
            );
            sink.append(spatial);
        }
        if paused {
            sink.pause();
        }
        if let Some(ch) = self.channels.get_mut(&pending.chan_id) {
            ch.sample_rate = clip.sample_rate;
            ch.playback_rate = speed;
            ch.position_secs = effective_offset;
            ch.mark = Instant::now();
            if clip.duration_secs > 0.0 {
                ch.duration_secs = Some(clip.duration_secs);
            }
        }
        self.sinks.insert(pending.chan_id, sink);
        self.pulses.played(
            Instant::now(),
            &pending.cue,
            pending.bus,
            sink_vol,
            pending.dsp_control.params(),
            mixer.acoustic_hud,
        );
    }

    fn dispatch_raw_stream_playback(
        &mut self,
        pending: &PendingSoundCue,
        bytes: Arc<[u8]>,
        mixer: &AudioMixerConfig,
    ) {
        self.fetched_cues_played = self.fetched_cues_played.saturating_add(1);
        let file_name = pending.cue.file.as_deref().unwrap_or("");
        let file_key = normalize_sound_path(file_name);

        // Pure-Rust tracker (`.mod`/`.xm`/`.s3m`) & Standard MIDI `.mid`/`.midi` paths work
        // unconditionally for duration probing & audio playback.
        #[cfg(not(feature = "audio"))]
        if is_supported_tracker_module(&file_key, bytes.as_ref()) {
            match TrackerSource::parse(&file_key, bytes.as_ref(), pending.cue.repeat != 0) {
                Ok(tracker) => {
                    let dur = tracker.total_duration_secs();
                    if dur > 0.0 {
                        self.register_known_duration(&file_key, dur, MOD_SAMPLE_RATE);
                    }
                    return;
                }
                Err(e) => {
                    tracing::warn!("Failed parsing tracker module '{file_name}': {e}");
                    return;
                }
            }
        }
        #[cfg(not(feature = "audio"))]
        if is_standard_midi(&file_key, bytes.as_ref()) {
            match decode_midi_pcm_clip(bytes.as_ref()) {
                Ok(clip) => {
                    if clip.duration_secs > 0.0 {
                        self.register_known_duration(&file_key, clip.duration_secs, clip.sample_rate);
                    }
                    return;
                }
                Err(e) => {
                    tracing::warn!("Failed decoding MIDI '{file_name}': {e}");
                    return;
                }
            }
        }

        #[cfg(not(feature = "audio"))]
        {
            let _ = (pending, bytes, mixer);
        }
        #[cfg(feature = "audio")]
        {
            let _ = mixer;
            if !self.output.ready() {
                return;
            }
            // Offload Symphonia container probing & seek onto a background worker thread so
            // the main render loop NEVER stalls on long music/ambience decode startup.
            let tx = self.decode_tx.clone();
            let pending_owned = pending.clone();
            let key_owned = file_key;
            let work = move || {
                use rodio::Source;
                let is_ogg = is_ogg_audio(&key_owned, bytes.as_ref());
                let result = if is_supported_tracker_module(&key_owned, bytes.as_ref()) {
                    let repeat = pending_owned.cue.repeat != 0;
                    TrackerSource::parse(&key_owned, &bytes, repeat).map(|mut tracker| {
                        let duration = tracker.total_duration_secs();
                        let mut offset = finite_nonneg_offset(pending_owned.cue.offset);
                        if repeat && duration > 0. {
                            offset %= duration;
                        }
                        if offset > 0.001 {
                            tracker.seek_seconds(offset);
                        }
                        PreparedAudio::Tracker(Box::new(tracker), offset)
                    })
                } else if is_standard_midi(&key_owned, bytes.as_ref()) {
                    decode_midi_pcm_clip(bytes.as_ref())
                        .map(|clip| PreparedAudio::Pcm(Arc::new(clip)))
                } else {
                    decode_rodio_safe(bytes)
                        .map(|mut decoder| {
                            let sample_rate = decoder.sample_rate();
                            let duration_secs = decoder.total_duration().map(|d| d.as_secs_f64());
                            let raw_offset = finite_nonneg_offset(pending_owned.cue.offset);
                            let effective_offset = match duration_secs {
                                Some(dur) if dur > 0.0 && pending_owned.cue.repeat != 0 => {
                                    raw_offset % dur
                                }
                                _ => raw_offset,
                            };
                            let seek_done = if effective_offset > 0.001
                                && duration_secs
                                    .is_none_or(|dur| dur <= 0.0 || effective_offset < dur)
                            {
                                try_seek_decoder_safe(
                                    &mut decoder,
                                    Duration::from_secs_f64(effective_offset),
                                    !is_ogg,
                                )
                            } else {
                                true
                            };
                            PreparedRodioStream {
                                decoder,
                                sample_rate,
                                duration_secs,
                                effective_offset,
                                seek_done,
                                is_ogg,
                            }
                        })
                        .map(PreparedAudio::Stream)
                };
                let _ = tx.send(DecodedStreamReady {
                    pending: pending_owned,
                    file_key: key_owned,
                    result,
                });
            };
            if let Some(rt) = self.rt.as_ref() {
                rt.spawn_blocking(work);
            } else {
                let _ = std::thread::Builder::new()
                    .name("dmrun-audio-dec".to_string())
                    .spawn(work);
            }
        }
    }

    #[cfg(feature = "audio")]
    fn attach_prepared_stream(
        &mut self,
        pending: &PendingSoundCue,
        file_key: &str,
        prepared: PreparedRodioStream,
        mixer: &AudioMixerConfig,
    ) {
        use rodio::Source;
        if !self.output.ready() {
            return;
        }
        let PreparedRodioStream {
            decoder,
            sample_rate,
            duration_secs,
            effective_offset,
            seek_done,
            is_ogg,
        } = prepared;
        if let Some(dur) = duration_secs {
            self.register_known_duration(file_key, dur, sample_rate);
        }
        if let Some(dur) = duration_secs {
            if dur > 0.0 && pending.cue.repeat == 0 && effective_offset >= dur {
                self.advance_channel_finished(pending.chan_id, mixer);
                return;
            }
        }

        let Some(sink) = self.output.sink() else {
            return;
        };

        let muted = (pending.cue.status & SOUND_MUTE) != 0;
        let paused = (pending.cue.status & SOUND_PAUSED) != 0;
        let sink_vol = if muted {
            0.0
        } else {
            self.effective_channel_gain(mixer, pending.bus, pending.cue.volume)
        };
        sink.set_volume(sink_vol);
        let speed = playback_rate_of(pending.cue.frequency, sample_rate);
        if (speed - 1.0).abs() > 1e-3 {
            sink.set_speed(speed);
        }

        let bypass = can_bypass_spatial_dsp(&pending.cue, pending.dsp_control.params());
        let control = Arc::clone(&pending.dsp_control);
        if !seek_done && effective_offset > 0.001 {
            let skipped = decoder
                .convert_samples::<f32>()
                .skip_duration(Duration::from_secs_f64(effective_offset));
            if bypass {
                if pending.cue.repeat != 0 {
                    sink.append(skipped.repeat_infinite());
                } else {
                    sink.append(skipped);
                }
            } else {
                let spatial = SpatialRodioSource::with_control_seekable(skipped, control, !is_ogg);
                if pending.cue.repeat != 0 {
                    sink.append(spatial.repeat_infinite());
                } else {
                    sink.append(spatial);
                }
            }
        } else {
            let converted = decoder.convert_samples::<f32>();
            if bypass {
                if pending.cue.repeat != 0 {
                    sink.append(converted.repeat_infinite());
                } else {
                    sink.append(converted);
                }
            } else {
                let spatial = SpatialRodioSource::with_control_seekable(converted, control, !is_ogg);
                if pending.cue.repeat != 0 {
                    sink.append(spatial.repeat_infinite());
                } else {
                    sink.append(spatial);
                }
            }
        }

        if paused {
            sink.pause();
        }
        if let Some(ch) = self.channels.get_mut(&pending.chan_id) {
            ch.sample_rate = sample_rate;
            ch.playback_rate = speed;
            ch.position_secs = effective_offset;
            ch.mark = Instant::now();
            if let Some(dur) = duration_secs {
                ch.duration_secs = Some(dur);
            }
        }
        self.sinks.insert(pending.chan_id, sink);
        self.pulses.played(
            Instant::now(),
            &pending.cue,
            pending.bus,
            sink_vol,
            pending.dsp_control.params(),
            mixer.acoustic_hud,
        );
    }

    #[cfg(feature = "audio")]
    fn play_tracker_module(
        &mut self,
        pending: &PendingSoundCue,
        tracker: TrackerSource,
        effective_offset: f64,
        mixer: &AudioMixerConfig,
    ) {
        if !self.output.ready() {
            return;
        }
        let dur = tracker.total_duration_secs();
        let bypass = can_bypass_spatial_dsp(&pending.cue, pending.dsp_control.params());
        let Some(sink) = self.output.sink() else {
            return;
        };
        let muted = (pending.cue.status & SOUND_MUTE) != 0;
        let paused = (pending.cue.status & SOUND_PAUSED) != 0;
        let sink_vol = if muted {
            0.0
        } else {
            self.effective_channel_gain(mixer, pending.bus, pending.cue.volume)
        };
        sink.set_volume(sink_vol);
        let speed = playback_rate_of(pending.cue.frequency, MOD_SAMPLE_RATE);
        if (speed - 1.0).abs() > 1e-3 {
            sink.set_speed(speed);
        }
        if bypass {
            sink.append(tracker);
        } else {
            let spatial =
                SpatialRodioSource::with_control(tracker, Arc::clone(&pending.dsp_control));
            sink.append(spatial);
        }
        if paused {
            sink.pause();
        }
        if let Some(ch) = self.channels.get_mut(&pending.chan_id) {
            ch.sample_rate = MOD_SAMPLE_RATE;
            ch.playback_rate = speed;
            ch.position_secs = effective_offset;
            ch.duration_secs = (dur > 0.0).then_some(dur);
            ch.mark = Instant::now();
        }
        self.sinks.insert(pending.chan_id, sink);
        self.pulses.played(
            Instant::now(),
            &pending.cue,
            pending.bus,
            sink_vol,
            pending.dsp_control.params(),
            mixer.acoustic_hud,
        );
    }

    pub fn drain_acoustic_pulses(
        &mut self,
        mixer: &AudioMixerConfig,
        send: impl FnMut(AcousticPulseMsg),
    ) {
        if mixer.muted
            || mixer.acoustic_hud == AcousticHud::Off
            || mixer.sfx <= 0.
            || mixer.master <= 0.
        {
            self.pulses = AcousticPulses::default();
        } else {
            self.pulses.drain(Instant::now(), send);
        }
    }

    pub fn active_channel_list(&self) -> Vec<&ActiveChannel> {
        self.channels.values().collect()
    }

    /// Record the latest `Arc<DecodedView>` for lazy `AcousticGrid` reconstruction.
    ///
    /// Does O(1) work at 20 Hz (zero turf scanning or hashing) until a spatial `SoundCue`
    /// actually needs acoustic evaluation.
    pub fn set_acoustic_view(&mut self, view: Arc<DecodedView>) {
        self.pending_acoustic_view = Some(view);
        self.acoustic_grid_dirty = true;
    }

    /// Materialize the pending `AcousticGrid` lazily right before spatial cue evaluation.
    #[inline]
    fn ensure_acoustic_grid(&mut self) {
        if !self.acoustic_grid_dirty {
            return;
        }
        self.acoustic_grid_dirty = false;
        if let Some(view) = self.pending_acoustic_view.take() {
            self.update_acoustic_grid(&view);
        }
    }

    /// Update the visible wall-opacity & vacuum grid from the latest `DecodedView`,
    /// checking `(cx, cy, rx, ry)` mismatch before scanning turfs and skipping redundant
    /// rebuilds when the acoustic layout signature is unchanged.
    pub fn update_acoustic_grid(&mut self, view: &DecodedView) {
        self.pending_acoustic_view = None;
        self.acoustic_grid_dirty = false;
        // Fast-path: when viewport bounds `(cx, cy, rx, ry)` match the previous grid,
        // verify the layout signature before rebuilding. When the camera moved, skip the
        // pre-scan entirely and build `(grid, sig)` in a single pass over `view.atoms`.
        let same_bounds = self.acoustic_grid.is_some()
            && self.last_acoustic_grid_sig.is_some_and(|prev| {
                prev.cx == view.cx
                    && prev.cy == view.cy
                    && prev.rx == view.rx
                    && prev.ry == view.ry
            });
        if same_bounds {
            let sig = AcousticGridSignature::from_view(view);
            if self.last_acoustic_grid_sig == Some(sig) {
                return;
            }
            let grid = AcousticGrid::from_view(view);
            self.telemetry.listener_in_vacuum = grid.is_vacuum(grid.cx, grid.cy);
            self.acoustic_grid = Some(grid);
            self.last_acoustic_grid_sig = Some(sig);
            return;
        }
        let (grid, sig) = AcousticGrid::from_view_with_sig(view);
        self.telemetry.listener_in_vacuum = grid.is_vacuum(grid.cx, grid.cy);
        self.acoustic_grid = Some(grid);
        self.last_acoustic_grid_sig = Some(sig);
    }

    /// Supply an explicit `AcousticGrid` (useful for tests or custom occlusion sources).
    pub fn set_acoustic_grid(&mut self, grid: AcousticGrid) {
        self.telemetry.listener_in_vacuum = grid.is_vacuum(grid.cx, grid.cy);
        self.acoustic_grid = Some(grid);
        self.last_acoustic_grid_sig = None;
        self.pending_acoustic_view = None;
        self.acoustic_grid_dirty = false;
    }

    pub fn acoustic_grid(&self) -> Option<&AcousticGrid> {
        self.acoustic_grid.as_ref()
    }

    pub fn acoustic_telemetry(&self) -> AcousticTelemetry {
        self.telemetry
    }

    /// Handle an incoming `SoundCue` with full spatial acoustics evaluation, live `SOUND_UPDATE`
    /// DSP mutations, `offset` seek, `wait` channel serialization, async `/rsc/` fetching +
    /// 64 MiB LRU caching, and live `rodio` / ProTracker `.mod` playback.
    pub fn handle_spatial_cue(
        &mut self,
        cue: &SoundCue,
        mixer: &AudioMixerConfig,
    ) -> SpatialAcousticParams {
        let is_update = (cue.status & SOUND_UPDATE) != 0;
        let is_stop = cue.file.as_deref().is_none_or(str::is_empty) && !is_update;
        if is_stop {
            if cue.channel == 0 {
                self.channels.clear();
                self.channel_queues.clear();
                self.channel_seq.clear();
                self.pending_cues.clear();
                self.recent_ephemeral_plays.clear();
                #[cfg(feature = "audio")]
                self.sinks.clear();
            } else {
                self.channels.remove(&cue.channel);
                self.channel_queues.remove(&cue.channel);
                self.channel_seq.remove(&cue.channel);
                #[cfg(feature = "audio")]
                self.sinks.remove(&cue.channel);
            }
            return SpatialAcousticParams::clear();
        }

        let is_spatial_cue =
            classify_sound_bus(cue) != AudioBus::Music && (cue.x != 0.0 || cue.y != 0.0 || cue.z != 0.0);
        if is_spatial_cue || is_update {
            self.ensure_acoustic_grid();
        }
        let acoustics = compute_cue_acoustics(self.acoustic_grid.as_ref(), cue, mixer);
        if cue.x != 0.0 || cue.y != 0.0 || cue.z != 0.0 {
            self.telemetry.last_params = acoustics;
            self.telemetry.spatial_cues_total += 1;
            if acoustics.walls_occluded > 0 {
                self.telemetry.occluded_cues_total += 1;
            }
            if acoustics.in_vacuum {
                self.telemetry.vacuum_cues_total += 1;
            }
        }

        if is_update {
            let now = Instant::now();
            let muted = (cue.status & SOUND_MUTE) != 0;
            let paused = (cue.status & SOUND_PAUSED) != 0;
            let target_ids: Vec<i32> = if cue.channel != 0 {
                vec![cue.channel]
            } else if cue.file.as_deref().is_none_or(str::is_empty) {
                self.channels.keys().copied().collect()
            } else {
                Vec::new()
            };
            let is_deser = cue.present_fields.is_deserialized();
            let has_volume = !is_deser || cue.present_fields.has_volume();
            let has_pan = if is_deser {
                cue.present_fields.has_pan()
            } else {
                cue.pan != 0.0
            };
            let has_repeat = if is_deser {
                cue.present_fields.has_repeat()
            } else {
                cue.repeat != 0
            };
            let has_pos = if is_deser {
                cue.present_fields.has_pos()
            } else {
                cue.x != 0.0 || cue.y != 0.0 || cue.z != 0.0
            };
            let has_falloff = if is_deser {
                cue.present_fields.has_falloff()
            } else {
                cue.falloff > 0.0
            };
            let has_environment = if is_deser {
                cue.present_fields.has_environment() && cue.environment >= 0
            } else {
                cue.environment != 0
            };
            let safe_offset = finite_nonneg_offset(cue.offset);
            let has_offset = if is_deser {
                cue.present_fields.has_offset()
            } else {
                safe_offset > 0.0
            };
            let has_positive_freq = cue.frequency.is_finite() && cue.frequency > 0.0;
            let mut last_updated_acoustics = None;

            for ch_id in target_ids {
                if let Some(ch) = self.channels.get_mut(&ch_id) {
                    ch.sync_position(now);
                    let mut merged_cue = ch.cue.clone();
                    if has_volume {
                        merged_cue.volume = cue.volume;
                    }
                    if has_pan {
                        merged_cue.pan = cue.pan;
                    }
                    // BYOND SOUND_UPDATE: omitted, 0, negative, or non-finite frequency
                    // preserves the channel's existing playback frequency/pitch.
                    if has_positive_freq {
                        merged_cue.frequency = cue.frequency;
                    }
                    merged_cue.status = cue.status;
                    if has_repeat {
                        merged_cue.repeat = cue.repeat;
                    }
                    if has_pos {
                        merged_cue.x = cue.x;
                        merged_cue.y = cue.y;
                        merged_cue.z = cue.z;
                    }
                    if has_falloff {
                        merged_cue.falloff = cue.falloff;
                    }
                    if has_environment {
                        merged_cue.environment = cue.environment;
                    }
                    if let Some(f) = cue.file.as_deref().filter(|s| !s.is_empty()) {
                        merged_cue.file = Some(f.to_string());
                    }
                    let updated_acoustics =
                        compute_cue_acoustics(self.acoustic_grid.as_ref(), &merged_cue, mixer);
                    last_updated_acoustics = Some(updated_acoustics);

                    let rate = playback_rate_of(merged_cue.frequency, ch.sample_rate);
                    let merged_volume = merged_cue.volume;
                    let merged_repeating = merged_cue.repeat != 0;

                    ch.cue = merged_cue;
                    ch.base_volume = merged_volume;
                    ch.acoustics = updated_acoustics;
                    ch.muted = muted;
                    ch.paused = paused;
                    ch.repeating = merged_repeating;
                    ch.playback_rate = rate;
                    if has_offset {
                        ch.position_secs = safe_offset;
                        ch.cue.offset = safe_offset as f32;
                        ch.mark = now;
                        // Sink::try_seek waits for the callback. A lost device
                        // may never acknowledge it, blocking the game thread.
                        #[cfg(feature = "audio")]
                        if self.sinks.contains_key(&ch_id) {
                            ch.dsp_control
                                .seek_bits
                                .store(safe_offset.to_bits(), Ordering::Relaxed);
                        }
                    }

                    // Push live pan, lowpass cutoff, distance/wall/vacuum gain, and reverb
                    // directly into the running `SpatialRodioSource`!
                    ch.dsp_control.set_params(updated_acoustics);

                    let focus_gain = self.focus_gain_current;
                    let bus_gain = if muted {
                        0.0
                    } else {
                        (mixer.effective_gain(ch.bus, ch.base_volume) * focus_gain).clamp(0.0, 1.0)
                    };
                    ch.effective_gain = (bus_gain * updated_acoustics.gain).clamp(0.0, 1.0);
                    ch.pan = updated_acoustics.pan;

                    #[cfg(feature = "audio")]
                    if let Some(sink) = self.sinks.get(&ch_id) {
                        sink.set_volume(bus_gain);
                        sink.set_speed(rate);
                        if paused {
                            sink.pause();
                        } else {
                            sink.play();
                        }
                    }
                }
            }
            return last_updated_acoustics.unwrap_or(acoustics);
        }

        // BYOND `wait=true` on an explicit active channel serializes behind the playing cue
        // instead of cutting it off!
        if cue.wait && cue.channel != 0 && self.channels.contains_key(&cue.channel) {
            self.channel_queues
                .entry(cue.channel)
                .or_default()
                .push_back(cue.clone());
            if let Some(raw_file) = cue.file.as_deref() {
                let key = normalize_sound_path(raw_file);
                if !is_unsupported_tracker_module(&key) {
                    self.enqueue_prefetch(key);
                }
            }
            return acoustics;
        }

        self.start_channel_cue(cue, mixer, acoustics)
    }

    fn start_channel_cue(
        &mut self,
        cue: &SoundCue,
        mixer: &AudioMixerConfig,
        acoustics: SpatialAcousticParams,
    ) -> SpatialAcousticParams {
        let raw_file = cue.file.clone().unwrap_or_default();
        let file_key = normalize_sound_path(&raw_file);

        // Ephemeral channel-0 burst coalescing (35 ms window at identical quantized position)
        // + 64-voice polyphony cap (BYOND 516.1690+: higher priority wins, stealing the
        // lowest-priority, then quietest, then oldest ephemeral voice; lower-priority cues
        // never steal from higher-priority active voices).
        // Explicit BYOND channels (`channel != 0`) are never coalesced or stolen.
        if cue.channel == 0 && !file_key.is_empty() {
            let now = Instant::now();
            let coalesce_key = (
                file_key.clone(),
                cue.x.round() as i32,
                cue.y.round() as i32,
                cue.z.round() as i32,
            );
            let recently_played = self
                .recent_ephemeral_plays
                .get(&coalesce_key)
                .is_some_and(|t| now.saturating_duration_since(*t) < EPHEMERAL_COALESCE_WINDOW);
            if recently_played
                && self.channels.iter().any(|(&k, ch)| {
                    k >= EPHEMERAL_CHANNEL_BASE && normalize_sound_path(&ch.file) == file_key
                })
            {
                return acoustics;
            }
            if self.recent_ephemeral_plays.len() > 64 {
                self.recent_ephemeral_plays
                    .retain(|_, t| now.saturating_duration_since(*t) < EPHEMERAL_COALESCE_WINDOW);
            }
            self.recent_ephemeral_plays.insert(coalesce_key, now);

            while self
                .channels
                .keys()
                .filter(|&&k| k >= EPHEMERAL_CHANNEL_BASE)
                .count()
                >= MAX_EPHEMERAL_VOICES
            {
                let Some((&victim, victim_priority)) = self
                    .channels
                    .iter()
                    .filter(|&(&k, _)| k >= EPHEMERAL_CHANNEL_BASE)
                    .min_by_key(|&(&k, ch)| {
                        (ch.cue.priority, (ch.effective_gain * 20.0).round() as i32, k)
                    })
                    .map(|(k, ch)| (k, ch.cue.priority))
                else {
                    break;
                };
                // BYOND 516.1690: higher priority (0..=255) may steal from equal/lower priority,
                // never the inverse.
                if victim_priority > cue.priority {
                    return acoustics;
                }
                self.channels.remove(&victim);
                self.channel_seq.remove(&victim);
                self.channel_queues.remove(&victim);
                #[cfg(feature = "audio")]
                self.sinks.remove(&victim);
            }
        }

        let bus = classify_sound_bus(cue);
        let chan_id = if cue.channel != 0 {
            cue.channel
        } else {
            let id = self.next_ephemeral_channel;
            self.next_ephemeral_channel += 1;
            id
        };

        let muted = (cue.status & SOUND_MUTE) != 0;
        let paused = (cue.status & SOUND_PAUSED) != 0;
        let bus_gain = if muted {
            0.0
        } else {
            self.effective_channel_gain(mixer, bus, cue.volume)
        };
        let effective_gain = (bus_gain * acoustics.gain).clamp(0.0, 1.0);
        let (known_dur, known_sr) = self
            .known_durations
            .get(&file_key)
            .copied()
            .map(|(d, sr)| (Some(d), sr))
            .unwrap_or((None, 44_100));
        let playback_rate = playback_rate_of(cue.frequency, known_sr);
        let dsp_control = Arc::new(LiveSpatialControl::new(acoustics));
        let start_offset = finite_nonneg_offset(cue.offset);
        let clamped_offset = match known_dur {
            Some(dur) if dur > 0.0 && cue.repeat != 0 => start_offset % dur,
            Some(dur) if dur > 0.0 => start_offset.min(dur),
            _ => start_offset,
        };

        let entry = ActiveChannel {
            channel: chan_id,
            file: raw_file.clone(),
            bus,
            base_volume: cue.volume,
            effective_gain,
            pan: acoustics.pan,
            repeating: cue.repeat != 0,
            muted,
            paused,
            sample_rate: known_sr,
            playback_rate,
            position_secs: clamped_offset,
            duration_secs: known_dur,
            mark: Instant::now(),
            cue: cue.clone(),
            acoustics,
            dsp_control: Arc::clone(&dsp_control),
        };
        self.channels.insert(chan_id, entry);

        // Replace any previously playing sink on this channel and bump its sequence generation.
        // Note: any previously queued `wait` cues on `chan_id` are preserved (matching BYOND/Web).
        #[cfg(feature = "audio")]
        self.sinks.remove(&chan_id);
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        self.channel_seq.insert(chan_id, seq);

        if is_unsupported_tracker_module(&file_key) {
            if self.logged_unsupported_trackers.insert(file_key.clone()) {
                let ext = sound_extension(&file_key);
                tracing::warn!(
                    "Tracker module '{raw_file}' uses unsupported format '.{ext}'; \
                     native pure-Rust decoder supports '.mod', '.xm', and '.s3m' — skipping audio synthesis"
                );
            }
        } else if !file_key.is_empty() {
            let pending = PendingSoundCue {
                chan_id,
                seq,
                cue: cue.clone(),
                bus,
                dsp_control,
            };
            if let Some(cached) = self.sound_cache.get(&file_key).cloned() {
                self.cache_hits = self.cache_hits.saturating_add(1);
                self.dispatch_cached_entry(&pending, cached, mixer);
            } else if self.fetch_backoff(&file_key) {
                self.advance_channel_finished(chan_id, mixer);
            } else if self.rt.is_some() && self.endpoint.is_some() {
                self.pending_cues
                    .entry(file_key.clone())
                    .or_default()
                    .push(pending);
                self.enqueue_prefetch(file_key);
            }
        }

        // Keep ephemeral sound history bounded even for empty-file cues.
        if self.channels.len() > 128 {
            if let Some(&oldest_ephemeral) = self
                .channels
                .keys()
                .filter(|&&k| k >= EPHEMERAL_CHANNEL_BASE)
                .min()
            {
                self.channels.remove(&oldest_ephemeral);
                self.channel_seq.remove(&oldest_ephemeral);
                self.channel_queues.remove(&oldest_ephemeral);
                #[cfg(feature = "audio")]
                self.sinks.remove(&oldest_ephemeral);
            }
        }
        acoustics
    }

    /// Decode and play raw audio file bytes through `rodio` + `SpatialRodioSource` when
    /// built with `--features audio`.
    #[cfg(feature = "audio")]
    pub fn play_audio_bytes(
        &mut self,
        bytes: Vec<u8>,
        cue: &SoundCue,
        mixer: &AudioMixerConfig,
    ) -> Result<SpatialAcousticParams, String> {
        use rodio::Source;
        let prev_ephemeral = self.next_ephemeral_channel;
        let acoustics = self.handle_spatial_cue(cue, mixer);
        if cue.channel == 0 && self.next_ephemeral_channel == prev_ephemeral {
            return Ok(acoustics);
        }
        if !self.output.ready() {
            return Ok(acoustics);
        }
        let chan_id = if cue.channel != 0 {
            cue.channel
        } else {
            self.next_ephemeral_channel - 1
        };
        let control = self
            .channels
            .get(&chan_id)
            .map(|c| Arc::clone(&c.dsp_control))
            .unwrap_or_else(|| Arc::new(LiveSpatialControl::new(acoustics)));

        let file_key = normalize_sound_path(cue.file.as_deref().unwrap_or(""));
        if is_supported_tracker_module(&file_key, &bytes) {
            let pending = PendingSoundCue {
                chan_id,
                seq: *self.channel_seq.get(&chan_id).unwrap_or(&0),
                cue: cue.clone(),
                bus: classify_sound_bus(cue),
                dsp_control: control,
            };
            self.dispatch_raw_stream_playback(&pending, bytes.into(), mixer);
            return Ok(acoustics);
        }
        if is_standard_midi(&file_key, &bytes) {
            let clip = Arc::new(
                decode_midi_pcm_clip(&bytes)
                    .map_err(|e| format!("failed to decode MIDI bytes: {e}"))?,
            );
            let pending = PendingSoundCue {
                chan_id,
                seq: *self.channel_seq.get(&chan_id).unwrap_or(&0),
                cue: cue.clone(),
                bus: classify_sound_bus(cue),
                dsp_control: control,
            };
            self.attach_pcm_clip(&pending, clip, mixer);
            return Ok(acoustics);
        }

        let is_ogg = is_ogg_audio(&file_key, &bytes);
        let mut decoder =
            decode_rodio_safe(bytes).map_err(|e| format!("failed to decode audio bytes: {e}"))?;
        let sample_rate = decoder.sample_rate();
        let duration_secs = decoder.total_duration().map(|d| d.as_secs_f64());
        if let Some(dur) = duration_secs {
            self.register_known_duration(&file_key, dur, sample_rate);
        }
        let offset = finite_nonneg_offset(cue.offset);
        let seek_ok = if offset > 0.001 {
            try_seek_decoder_safe(&mut decoder, Duration::from_secs_f64(offset), !is_ogg)
        } else {
            true
        };
        let sink = self.output.sink().ok_or("audio device lost")?;
        let bus = classify_sound_bus(cue);
        let muted = (cue.status & SOUND_MUTE) != 0;
        let paused = (cue.status & SOUND_PAUSED) != 0;
        let sink_gain = if muted {
            0.0
        } else {
            self.effective_channel_gain(mixer, bus, cue.volume)
        };
        sink.set_volume(sink_gain);
        let speed = playback_rate_of(cue.frequency, sample_rate);
        if (speed - 1.0).abs() > 1e-3 {
            sink.set_speed(speed);
        }
        let bypass = can_bypass_spatial_dsp(cue, acoustics);
        if !seek_ok && offset > 0.001 {
            let skipped = decoder
                .convert_samples::<f32>()
                .skip_duration(Duration::from_secs_f64(offset));
            if bypass {
                if cue.repeat != 0 {
                    sink.append(skipped.repeat_infinite());
                } else {
                    sink.append(skipped);
                }
            } else {
                let spatial = SpatialRodioSource::with_control_seekable(skipped, control, !is_ogg);
                if cue.repeat != 0 {
                    sink.append(spatial.repeat_infinite());
                } else {
                    sink.append(spatial);
                }
            }
        } else {
            let converted = decoder.convert_samples::<f32>();
            if bypass {
                if cue.repeat != 0 {
                    sink.append(converted.repeat_infinite());
                } else {
                    sink.append(converted);
                }
            } else {
                let spatial = SpatialRodioSource::with_control_seekable(converted, control, !is_ogg);
                if cue.repeat != 0 {
                    sink.append(spatial.repeat_infinite());
                } else {
                    sink.append(spatial);
                }
            }
        }
        if paused {
            sink.pause();
        }
        if let Some(ch) = self.channels.get_mut(&chan_id) {
            ch.sample_rate = sample_rate;
            ch.playback_rate = speed;
            ch.position_secs = offset;
            ch.mark = Instant::now();
            if let Some(dur) = duration_secs {
                ch.duration_secs = Some(dur);
            }
        }
        if cue.channel != 0 {
            self.sinks.insert(cue.channel, sink);
        } else {
            sink.detach();
        }
        self.pulses.played(
            Instant::now(),
            cue,
            bus,
            sink_gain,
            acoustics,
            mixer.acoustic_hud,
        );
        Ok(acoustics)
    }
}

impl AudioEngine for AudioHost {
    fn handle_cue(&mut self, cue: &SoundCue, mixer: &AudioMixerConfig) {
        let _ = self.handle_spatial_cue(cue, mixer);
    }

    fn update_mixer(&mut self, mixer: &AudioMixerConfig) {
        let target = mixer.background_audio.focus_gain(self.window_focused);
        self.focus_gain_target = target;
        #[cfg(feature = "audio")]
        let has_live_sinks = !self.sinks.is_empty();
        #[cfg(not(feature = "audio"))]
        let has_live_sinks = false;
        if !has_live_sinks {
            self.focus_gain_current = target;
        }
        let focus_gain = self.focus_gain_current;
        if self.channels.values().any(|ch| {
            classify_sound_bus(&ch.cue) != AudioBus::Music
                && (ch.cue.x != 0.0 || ch.cue.y != 0.0 || ch.cue.z != 0.0)
        }) {
            self.ensure_acoustic_grid();
        }
        let grid = self.acoustic_grid.as_ref();
        for ch in self.channels.values_mut() {
            let updated_acoustics = compute_cue_acoustics(grid, &ch.cue, mixer);
            ch.acoustics = updated_acoustics;
            ch.pan = updated_acoustics.pan;
            ch.dsp_control.set_params(updated_acoustics);
            let bus_gain = if ch.muted {
                0.0
            } else {
                (mixer.effective_gain(ch.bus, ch.base_volume) * focus_gain).clamp(0.0, 1.0)
            };
            ch.effective_gain = (bus_gain * ch.acoustics.gain).clamp(0.0, 1.0);
            #[cfg(feature = "audio")]
            if let Some(sink) = self.sinks.get(&ch.channel) {
                sink.set_volume(bus_gain);
            }
        }
    }

    fn stop_all(&mut self) {
        self.pulses = AcousticPulses::default();
        self.channels.clear();
        self.channel_queues.clear();
        self.channel_seq.clear();
        self.pending_cues.clear();
        self.recent_ephemeral_plays.clear();
        #[cfg(feature = "audio")]
        self.sinks.clear();
    }

    fn active_channels(&self) -> usize {
        self.channels.len()
    }

    fn backend_name(&self) -> &'static str {
        #[cfg(feature = "audio")]
        {
            if self.output.ready() {
                return "Rodio + Symphonia + Tracker MOD/XM/S3M (3A Spatial DSP)";
            }
        }
        if cfg!(feature = "audio") {
            "Audio output unavailable (retry pending)"
        } else {
            "Software Spatial DSP Mixer + Tracker MOD/XM/S3M (audio feature off)"
        }
    }

    fn query_active_channels(&self) -> Vec<SoundQueryState> {
        AudioHost::query_active_channels(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acoustic_pulses_compass_merge_and_diffusion() {
        let now = Instant::now();
        let mut pulses = AcousticPulses::default();
        for (x, y) in [
            (0., 1.),
            (1., 1.),
            (1., 0.),
            (1., -1.),
            (0., -1.),
            (-1., -1.),
            (-1., 0.),
            (-1., 1.),
        ] {
            let mut cue = SoundCue {
                file: Some("sound/footsteps/metal.ogg".into()),
                x,
                y,
                ..Default::default()
            };
            pulses.played(
                now,
                &cue,
                AudioBus::Sfx,
                0.4,
                SpatialAcousticParams::clear(),
                AcousticHud::Minimal,
            );
            cue.file = Some("private/ALARM.ogg".into());
            pulses.played(
                now + Duration::from_millis(99),
                &cue,
                AudioBus::Sfx,
                0.8,
                SpatialAcousticParams::clear(),
                AcousticHud::Minimal,
            );
        }
        let mut result = Vec::new();
        pulses.drain(now + PULSE_WINDOW, |p| result.push(p));
        assert_eq!(result.len(), 8);
        for (i, p) in result.iter().enumerate() {
            assert_eq!(p.sector, i as u8);
            assert_eq!(p.intensity, 204);
            assert_eq!(p.category, "alarm");
            assert_eq!(p.diffusion, 0);
        }
        let cue = SoundCue {
            file: Some("sound/impact.ogg".into()),
            z: -1.,
            ..Default::default()
        };
        for walls in 0..=9 {
            for vacuum in [false, true] {
                let params = SpatialAcousticParams {
                    walls_occluded: walls,
                    in_vacuum: vacuum,
                    ..Default::default()
                };
                pulses.played(
                    now,
                    &cue,
                    AudioBus::Sfx,
                    0.03,
                    params,
                    AcousticHud::Accessibility,
                );
                pulses.drain(now + PULSE_WINDOW, |p| result.push(p));
                let p = result.last().unwrap();
                assert_eq!((p.sector, p.category), (4, "impact"));
                assert_eq!(p.diffusion, walls.min(8) as u8 * 24 + 63 * u8::from(vacuum));
            }
        }
    }

    #[test]
    fn acoustic_pulses_require_audible_positional_playback() {
        let mut pulses = AcousticPulses::default();
        let now = Instant::now();
        let cue = SoundCue {
            file: Some("sound/footstep.ogg".into()),
            x: 1.,
            volume: 100.,
            ..Default::default()
        };
        pulses.played(
            now,
            &SoundCue {
                category: Some("ui".into()),
                ..cue.clone()
            },
            AudioBus::Sfx,
            1.,
            SpatialAcousticParams::clear(),
            AcousticHud::Minimal,
        );
        for (bus, gain, status, x, mode, file) in [
            (
                AudioBus::Music,
                1.,
                0,
                1.,
                AcousticHud::Minimal,
                "alarm.ogg",
            ),
            (
                AudioBus::Ambience,
                1.,
                0,
                1.,
                AcousticHud::Minimal,
                "area.ogg",
            ),
            (
                AudioBus::Sfx,
                1.,
                0,
                1.,
                AcousticHud::Minimal,
                "sound/UI/alert.ogg",
            ),
            (AudioBus::Sfx, 1., 0, 0., AcousticHud::Minimal, "alarm.ogg"),
            (AudioBus::Sfx, 1., 0, 1., AcousticHud::Off, "impact.ogg"),
            (
                AudioBus::Sfx,
                0.029,
                0,
                1.,
                AcousticHud::Minimal,
                "footstep.ogg",
            ),
            (
                AudioBus::Sfx,
                1.,
                SOUND_MUTE,
                1.,
                AcousticHud::Minimal,
                "alarm.ogg",
            ),
            (
                AudioBus::Sfx,
                1.,
                SOUND_PAUSED,
                1.,
                AcousticHud::Minimal,
                "alarm.ogg",
            ),
            (
                AudioBus::Sfx,
                1.,
                SOUND_UPDATE,
                1.,
                AcousticHud::Minimal,
                "alarm.ogg",
            ),
        ] {
            pulses.played(
                now,
                &SoundCue {
                    file: Some(file.into()),
                    x,
                    status,
                    ..Default::default()
                },
                bus,
                gain,
                SpatialAcousticParams::clear(),
                mode,
            );
        }
        pulses.drain(now + PULSE_WINDOW, |_| panic!("ineligible pulse"));
        let mut host = AudioHost::with_disk_cache_dir(None, 0);
        let mixer = AudioMixerConfig {
            acoustic_hud: AcousticHud::Minimal,
            ..Default::default()
        };
        host.handle_cue(&cue, &mixer);
        host.pulses.drain(Instant::now() + PULSE_WINDOW, |_| {
            panic!("uncached cue never played")
        });
    }

    fn build_minimal_protracker_mod() -> Vec<u8> {
        let mut bytes = vec![0u8; 1084 + 64 * 4 * 4 + 64];
        bytes[0..9].copy_from_slice(b"DMRUN MOD");
        // Sample 1 header at offset 20: length = 32 words (64 bytes), vol = 64, loop = 0..64.
        let base = 20;
        bytes[base + 22..base + 24].copy_from_slice(&32u16.to_be_bytes());
        bytes[base + 25] = 64; // max volume
        bytes[base + 26..base + 28].copy_from_slice(&0u16.to_be_bytes()); // repeat start
        bytes[base + 28..base + 30].copy_from_slice(&32u16.to_be_bytes()); // repeat len (words)
        // Song length = 1 pattern, order[0] = 0, magic = "M.K."
        bytes[950] = 1;
        bytes[952] = 0;
        bytes[1080..1084].copy_from_slice(b"M.K.");
        // Pattern 0, row 0, channel 0: sample 1, period 428 (C-2), effect 0
        let p0 = 1084;
        let period: u16 = 428;
        bytes[p0] = (period >> 8) as u8;
        bytes[p0 + 1] = (period & 0xFF) as u8;
        bytes[p0 + 2] = 1 << 4; // sample 1 low nibble
        bytes[p0 + 3] = 0;
        // Sample 1 PCM: simple signed square/sine wave of 64 bytes
        let sample_off = 1084 + 64 * 4 * 4;
        for i in 0..64 {
            let v = if i < 32 { 96i8 } else { -96i8 };
            bytes[sample_off + i] = v as u8;
        }
        bytes
    }

    #[test]
    fn live_sound_update_mutates_spatial_dsp_rate_pause_and_offset() {
        let mut host = AudioHost::new();
        let mut grid = AcousticGrid::new(10, 10, 7, 7);
        grid.set_opaque(12, 10, true); // wall between listener (10,10) and source (14,10)
        host.set_acoustic_grid(grid);
        let mixer = AudioMixerConfig::default();

        // Start sound behind a wall on the right (x = +4)
        let start = SoundCue {
            file: Some("sound/effects/alarm.ogg".into()),
            channel: 7,
            volume: 80.0,
            x: 4.0,
            y: 0.0,
            falloff: 2.0,
            offset: 2.5,
            ..Default::default()
        };
        host.register_known_duration("sound/effects/alarm.ogg", 20.0, 44_100);
        let p0 = host.handle_spatial_cue(&start, &mixer);
        assert_eq!(p0.walls_occluded, 1);
        assert!(p0.lowpass_cutoff_hz < 2_000.0);
        assert!(p0.pan > 0.3);

        let ch0 = host.active_channel_list()[0];
        let ctrl = Arc::clone(&ch0.dsp_control);
        let gen_before = ctrl.generation();
        assert!((ch0.position_secs - 2.5).abs() < 0.01);

        // Now move source to unoccluded left side (x = -2), double speed, pause, and seek!
        let update = SoundCue {
            file: None,
            channel: 7,
            volume: 60.0,
            x: -2.0,
            y: 0.0,
            falloff: 2.0,
            frequency: 2.0,
            offset: 6.0,
            status: SOUND_UPDATE | SOUND_PAUSED,
            ..Default::default()
        };
        host.handle_spatial_cue(&update, &mixer);

        assert!(ctrl.generation() > gen_before);
        let live_params = ctrl.params();
        assert_eq!(live_params.walls_occluded, 0);
        assert!(live_params.lowpass_cutoff_hz >= CLEAR_LOWPASS_HZ - 1.0);
        assert!(live_params.pan < -0.2);

        let queried = host.query_active_channels();
        assert_eq!(queried.len(), 1);
        assert_eq!(queried[0].channel, 7);
        assert_eq!(queried[0].status, SOUND_PAUSED);
        // offset=6.0 media secs at rate=2.0 -> 3.0 secs at current frequency; len=20/2=10.0!
        assert!((queried[0].offset - 3.0).abs() < 0.05);
        assert!((queried[0].len - 10.0).abs() < 0.05);
    }

    #[test]
    fn volume_only_sound_update_preserves_pitch_loop_pan_and_spatial_state() {
        let mut host = AudioHost::with_disk_cache_dir(None, 0);
        let mut grid = AcousticGrid::new(10, 10, 7, 7);
        grid.set_opaque(12, 10, true); // wall between listener (10,10) and source (14,10)
        host.set_acoustic_grid(grid);
        let mixer = AudioMixerConfig::default();

        host.register_known_duration("sound/runtime/instruments/piano/c4.ogg", 10.0, 44_100);
        let start: SoundCue = serde_json::from_str(
            r#"{
                "t": "sound",
                "file": "sound/runtime/instruments/piano/c4.ogg",
                "channel": 100,
                "volume": 80,
                "frequency": 1.122462,
                "repeat": 1,
                "pan": 25,
                "x": 4,
                "y": 0,
                "z": 1,
                "falloff": 3,
                "environment": 2
            }"#,
        )
        .expect("start SoundCue deserializes");
        let p0 = host.handle_spatial_cue(&start, &mixer);
        assert_eq!(p0.walls_occluded, 1);

        // Same-tick SS13 process_decay() volume-only SOUND_UPDATE omits frequency, repeat, pan, x/y/z, falloff.
        let decay_raw = r#"{"t":"sound","file":"","channel":100,"volume":48,"status":16}"#;
        let decay: SoundCue = serde_json::from_str(decay_raw).expect("decay SoundCue deserializes");
        // Serializing back (e.g. for POV replays) must not synthesize omitted zero fields.
        let reserialized = serde_json::to_value(&decay).unwrap();
        assert!(reserialized.get("frequency").is_none());
        assert!(reserialized.get("pan").is_none());
        assert!(reserialized.get("repeat").is_none());
        assert!(reserialized.get("x").is_none());
        assert!(reserialized.get("falloff").is_none());

        let p1 = host.handle_spatial_cue(&decay, &mixer);
        assert_eq!(p1.walls_occluded, 1);

        let ch = host.channels.get(&100).expect("channel 100 active");
        assert!((ch.base_volume - 48.0).abs() < 1e-4);
        assert!((ch.cue.volume - 48.0).abs() < 1e-4);
        assert!((ch.cue.frequency - 1.122462).abs() < 1e-6);
        assert!((ch.playback_rate - 1.122462).abs() < 1e-5);
        assert!(ch.repeating);
        assert_eq!(ch.cue.repeat, 1);
        assert!((ch.cue.pan - 25.0).abs() < 1e-4);
        assert!((ch.pan - 0.25).abs() < 1e-4);
        assert!((ch.cue.x - 4.0).abs() < 1e-4);
        assert!((ch.cue.y - 0.0).abs() < 1e-4);
        assert!((ch.cue.z - 1.0).abs() < 1e-4);
        assert!((ch.cue.falloff - 3.0).abs() < 1e-4);
        assert_eq!(ch.cue.environment, 2);
        assert_eq!(ch.dsp_control.params().walls_occluded, 1);

        let q = host.query_active_channels();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].repeat, 1);
        assert!((q[0].len - (10.0 / 1.122462)).abs() < 0.05);

        // Pause-only SOUND_UPDATE omitting volume preserves volume + pitch + spatial state.
        let pause_only: SoundCue =
            serde_json::from_str(r#"{"file":"","channel":100,"status":18}"#).unwrap();
        host.handle_spatial_cue(&pause_only, &mixer);
        let ch = host.channels.get(&100).unwrap();
        assert!(ch.paused);
        assert!((ch.base_volume - 48.0).abs() < 1e-4);
        assert!((ch.playback_rate - 1.122462).abs() < 1e-5);
        assert!(ch.repeating);

        // BYOND bridge volume-only update carries default `environment: -1`, which must preserve `environment: 2`.
        let byond_decay: SoundCue = serde_json::from_str(
            r#"{"file":"","channel":100,"volume":32,"environment":-1,"status":16}"#,
        )
        .unwrap();
        host.handle_spatial_cue(&byond_decay, &mixer);
        let ch = host.channels.get(&100).unwrap();
        assert!(!ch.paused);
        assert!((ch.base_volume - 32.0).abs() < 1e-4);
        assert_eq!(ch.cue.environment, 2);
        assert!((ch.playback_rate - 1.122462).abs() < 1e-5);

        // Explicit JSON updates still mutate spatial coordinates, falloff, pan, and repeat.
        let move_and_stop_loop: SoundCue = serde_json::from_str(
            r#"{"file":"","channel":100,"status":16,"x":-2,"falloff":2,"pan":0,"repeat":0}"#,
        )
        .unwrap();
        host.handle_spatial_cue(&move_and_stop_loop, &mixer);
        let ch = host.channels.get(&100).unwrap();
        assert!(!ch.repeating);
        assert_eq!(ch.cue.repeat, 0);
        assert!((ch.cue.pan - 0.0).abs() < 1e-4);
        assert!((ch.cue.x - (-2.0)).abs() < 1e-4);
        assert!((ch.cue.y - 0.0).abs() < 1e-4);
        assert!((ch.cue.z - 0.0).abs() < 1e-4);
        assert!((ch.cue.falloff - 2.0).abs() < 1e-4);
        assert_eq!(ch.dsp_control.params().walls_occluded, 0);
        assert!((ch.playback_rate - 1.122462).abs() < 1e-5);
    }

    #[test]
    fn volume_only_sound_update_while_pending_fetch_preserves_pitch_and_spatial_state() {
        let mut host = AudioHost::with_disk_cache_dir(None, 0);
        let mixer = AudioMixerConfig::default();

        let path = "sound/runtime/instruments/piano/c4.mid";
        let start: SoundCue = serde_json::from_str(&format!(
            r#"{{
                "t": "sound",
                "file": "{path}",
                "channel": 101,
                "volume": 75,
                "frequency": 1.259921,
                "repeat": 1,
                "pan": -30,
                "x": 3,
                "falloff": 2
            }}"#
        ))
        .unwrap();
        host.handle_cue(&start, &mixer);

        // Simulate in-flight HTTP fetch waiting in `pending_cues`.
        host.pending_cues.insert(
            path.into(),
            vec![PendingSoundCue {
                chan_id: 101,
                seq: host.channel_seq[&101],
                cue: start.clone(),
                bus: AudioBus::Sfx,
                dsp_control: Arc::clone(&host.channels[&101].dsp_control),
            }],
        );

        // Same-tick decay update arrives BEFORE the fetch completes.
        let decay: SoundCue =
            serde_json::from_str(r#"{"file":"","channel":101,"volume":60,"status":16}"#).unwrap();
        host.handle_cue(&decay, &mixer);

        // Fetch completes and poll_playback copies `ch.cue` onto `pending.cue` and dispatches.
        let entry = prepare_fetched_entry(path, build_minimal_harmonica_midi()).unwrap();
        host.fetch_tx
            .send(FetchedSound {
                key: path.into(),
                from_disk: false,
                cached_ver: None,
                payload: Ok(entry),
            })
            .unwrap();
        host.poll_playback(&mixer);

        assert_eq!(host.fetched_cues_played(), 1);
        let ch = host.channels.get(&101).expect("channel 101 active");
        assert!((ch.base_volume - 60.0).abs() < 1e-4);
        assert!((ch.cue.frequency - 1.259921).abs() < 1e-6);
        assert!((ch.playback_rate - 1.259921).abs() < 1e-5);
        assert!(ch.repeating);
        assert!((ch.cue.pan - (-30.0)).abs() < 1e-4);
        assert!((ch.cue.x - 3.0).abs() < 1e-4);
        assert!((ch.cue.falloff - 2.0).abs() < 1e-4);

        let dur = ch.duration_secs.expect("MIDI duration registered");
        let q = host.query_active_channels();
        assert_eq!(q.len(), 1);
        assert!((q[0].len - (dur / 1.259921)).abs() < 0.02);
    }

    #[test]
    fn sound_update_frequency_zero_preserves_pitch_while_positive_updates_rate() {
        let mut host = AudioHost::with_disk_cache_dir(None, 0);
        let mixer = AudioMixerConfig::default();
        host.register_known_duration("sound/runtime/instruments/piano/c4.ogg", 12.0, 44_100);

        let start: SoundCue = serde_json::from_str(
            r#"{"file":"sound/runtime/instruments/piano/c4.ogg","channel":102,"volume":80,"frequency":1.122462}"#,
        )
        .unwrap();
        host.handle_cue(&start, &mixer);
        assert!((host.channels[&102].playback_rate - 1.122462).abs() < 1e-5);

        #[cfg(feature = "audio")]
        {
            let (sink, _queue) = rodio::Sink::new_idle();
            sink.set_speed(host.channels[&102].playback_rate);
            host.sinks.insert(102, sink);
        }

        // Explicit frequency: 0.0 in JSON must preserve existing pitch.
        let zero_freq: SoundCue = serde_json::from_str(
            r#"{"file":"","channel":102,"volume":55,"frequency":0.0,"status":16}"#,
        )
        .unwrap();
        host.handle_cue(&zero_freq, &mixer);
        assert!((host.channels[&102].cue.frequency - 1.122462).abs() < 1e-6);
        assert!((host.channels[&102].playback_rate - 1.122462).abs() < 1e-5);
        assert!((host.channels[&102].base_volume - 55.0).abs() < 1e-4);
        #[cfg(feature = "audio")]
        assert!((host.sinks[&102].speed() - 1.122462).abs() < 1e-5);

        // Negative and non-finite frequencies also preserve existing pitch.
        for bad_freq in [-1.5_f32, f32::NAN, f32::INFINITY] {
            host.handle_cue(
                &SoundCue {
                    channel: 102,
                    volume: 50.0,
                    frequency: bad_freq,
                    status: SOUND_UPDATE,
                    ..Default::default()
                },
                &mixer,
            );
            assert!((host.channels[&102].cue.frequency - 1.122462).abs() < 1e-6);
            assert!((host.channels[&102].playback_rate - 1.122462).abs() < 1e-5);
        }

        // Explicit positive frequencies (1.0, 1.5, 22050.0 Hz) update playback rate normally.
        for (freq, expected_rate, expected_len) in [
            (1.0_f32, 1.0_f32, 12.0_f64),
            (1.5_f32, 1.5_f32, 8.0_f64),
            (22_050.0_f32, 0.5_f32, 24.0_f64),
        ] {
            let upd: SoundCue = serde_json::from_str(&format!(
                r#"{{"file":"","channel":102,"frequency":{freq},"status":16}}"#
            ))
            .unwrap();
            host.handle_cue(&upd, &mixer);
            assert!((host.channels[&102].cue.frequency - freq).abs() < 1e-4);
            assert!((host.channels[&102].playback_rate - expected_rate).abs() < 1e-5);
            #[cfg(feature = "audio")]
            assert!((host.sinks[&102].speed() - expected_rate).abs() < 1e-5);
            let q = host.query_active_channels();
            assert!((q[0].len - expected_len).abs() < 0.05);
        }
    }

    #[test]
    fn wait_queues_on_same_channel_and_reports_soundquery_wait_time() {
        let mut host = AudioHost::new();
        let mixer = AudioMixerConfig::default();
        host.register_known_duration("sound/vox/one.ogg", 4.0, 44_100);
        host.register_known_duration("sound/vox/two.ogg", 6.0, 44_100);
        host.register_known_duration("sound/vox/three.ogg", 2.0, 44_100);

        host.handle_cue(
            &SoundCue {
                file: Some("sound/vox/one.ogg".into()),
                channel: 42,
                volume: 100.0,
                ..Default::default()
            },
            &mixer,
        );
        host.handle_cue(
            &SoundCue {
                file: Some("sound/vox/two.ogg".into()),
                channel: 42,
                volume: 100.0,
                wait: true,
                frequency: 2.0, // 6s / 2 = 3s effective wait
                ..Default::default()
            },
            &mixer,
        );
        host.handle_cue(
            &SoundCue {
                file: Some("sound/vox/three.ogg".into()),
                channel: 42,
                volume: 100.0,
                wait: true,
                ..Default::default()
            },
            &mixer,
        );

        assert_eq!(host.queued_wait_count(42), 2);
        let q = host.query_active_channels();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].file, "sound/vox/one.ogg");
        assert!((q[0].wait - 5.0).abs() < 0.05); // 3.0 + 2.0

        // Finishing first cue advances cleanly to second cue!
        assert!(host.advance_channel_finished(42, &mixer));
        assert_eq!(host.queued_wait_count(42), 1);
        assert_eq!(host.query_active_channels()[0].file, "sound/vox/two.ogg");

        // Explicit stop clears active channel AND remaining wait queue.
        host.handle_cue(
            &SoundCue {
                file: None,
                channel: 42,
                ..Default::default()
            },
            &mixer,
        );
        assert_eq!(host.active_channels(), 0);
        assert_eq!(host.queued_wait_count(42), 0);
    }

    #[test]
    fn pure_rust_protracker_mod_parses_and_synthesizes_audio() {
        let mod_bytes = build_minimal_protracker_mod();
        let module = Arc::new(ProTrackerModule::parse(&mod_bytes).expect("MOD parses"));
        assert_eq!(module.title, "DMRUN MOD");
        assert_eq!(module.channels, 4);
        assert!(module.estimated_duration_secs() > 5.0);

        let mut src = ProTrackerSource::new(Arc::clone(&module), false);
        let frames = src.render_stereo_frames(1024);
        assert_eq!(frames.len(), 2048);
        let peak = frames.iter().fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(peak > 0.1, "expected audible MOD waveform, peak={peak}");

        // Seek advances deterministically without panic.
        let mut src2 = ProTrackerSource::new(module, true);
        src2.seek_seconds(0.5);
        assert!(src2.next_stereo_frame().is_some());
    }

    #[test]
    fn audio_host_supports_xm_and_s3m_tracker_modules_end_to_end() {
        let s3m_bytes = crate::tracker::tests::build_minimal_s3m();
        let xm_bytes = crate::tracker::tests::build_minimal_xm(true, true);

        assert!(!is_unsupported_tracker_module("sound/music/lobby.s3m"));
        assert!(!is_unsupported_tracker_module("sound/music/lobby.xm"));
        assert!(is_unsupported_tracker_module("sound/music/lobby.it"));
        assert!(is_supported_tracker_module("sound/music/lobby.s3m", &[]));
        assert!(is_supported_tracker_module("sound/music/lobby.xm", &[]));
        assert!(is_supported_tracker_module("cache/opaque", &s3m_bytes));
        assert!(is_supported_tracker_module("cache/opaque", &xm_bytes));

        // Both `.s3m` and `.xm` decode via unified TrackerSource and synthesize audible stereo PCM.
        for (path, bytes) in [
            ("sound/music/title.s3m", s3m_bytes.as_slice()),
            ("sound/music/title.xm", xm_bytes.as_slice()),
        ] {
            let mut src = TrackerSource::parse(path, bytes, false).expect("tracker parses");
            assert!(src.total_duration_secs() > 1.0);
            let pcm = src.render_stereo_frames(1024);
            assert_eq!(pcm.len(), 2048);
            assert!(pcm.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
            let peak = pcm.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
            assert!(peak > 0.05, "expected audible tracker PCM for {path}, peak={peak}");
        }

        // Malformed `.xm`/`.s3m` fail gracefully with Err without panicking.
        assert!(TrackerSource::parse("sound/music/broken.xm", b"bad", false).is_err());
        assert!(TrackerSource::parse("sound/music/broken.s3m", b"bad", false).is_err());

        // End-to-end AudioHost dispatch registers known durations for SoundQuery.
        let mut host = AudioHost::with_disk_cache_dir(None, 0);
        let mixer = AudioMixerConfig::default();
        for (chan, path, bytes) in [
            (21, "sound/music/lobby.s3m", s3m_bytes),
            (22, "sound/music/lobby.xm", xm_bytes),
        ] {
            let cue = SoundCue {
                file: Some(path.into()),
                channel: chan,
                volume: 80.0,
                ..Default::default()
            };
            host.handle_cue(&cue, &mixer);
            let entry = prepare_fetched_entry(path, bytes).expect("tracker entry prepares");
            let pending = PendingSoundCue {
                chan_id: chan,
                seq: host.channel_seq[&chan],
                cue,
                bus: AudioBus::Music,
                dsp_control: Arc::clone(&host.channels[&chan].dsp_control),
            };
            host.dispatch_cached_entry(&pending, entry, &mixer);
        }
        let queried = host.query_active_channels();
        assert_eq!(queried.len(), 2);
        assert!(queried.iter().all(|q| q.len > 1.0));
    }

    #[test]
    fn finite_offset_guards_nan_inf_and_negative() {
        assert_eq!(finite_nonneg_offset(-5.0), 0.0);
        assert_eq!(finite_nonneg_offset(f32::NAN), 0.0);
        assert_eq!(finite_nonneg_offset(f32::INFINITY), 0.0);
        assert_eq!(finite_nonneg_offset(12.5), 12.5);
        assert_eq!(finite_nonneg_offset(99_999.0), 3600.0);
    }

    #[cfg(feature = "audio")]
    #[test]
    fn spatial_rodio_source_guards_panicking_and_ogg_seeks() {
        use rodio::Source;

        struct PanickingSeekSource;
        impl Iterator for PanickingSeekSource {
            type Item = f32;
            fn next(&mut self) -> Option<f32> {
                Some(0.25)
            }
        }
        impl Source for PanickingSeekSource {
            fn current_frame_len(&self) -> Option<usize> {
                None
            }
            fn channels(&self) -> u16 {
                2
            }
            fn sample_rate(&self) -> u32 {
                44_100
            }
            fn total_duration(&self) -> Option<Duration> {
                None
            }
            fn try_seek(&mut self, _pos: Duration) -> Result<(), rodio::source::SeekError> {
                panic!("simulated symphonia-format-ogg phys_byte_range_end unwrap");
            }
        }

        // OGG streams (`allow_seek = false`) reject seek cleanly without touching inner `try_seek`.
        let mut ogg_wrapped = SpatialRodioSource::with_control_seekable(
            PanickingSeekSource,
            Arc::new(LiveSpatialControl::new(SpatialAcousticParams::clear())),
            false,
        );
        assert!(ogg_wrapped.try_seek(Duration::from_secs(3)).is_err());

        // Even when `allow_seek = true`, a panicking inner codec is caught cleanly as `Err`.
        let mut guarded = SpatialRodioSource::with_control_seekable(
            PanickingSeekSource,
            Arc::new(LiveSpatialControl::new(SpatialAcousticParams::clear())),
            true,
        );
        assert!(guarded.try_seek(Duration::from_secs(3)).is_err());

        // Magic bytes & extension detection for OGG streams.
        assert!(is_ogg_audio("sound/ambience/ambiatm1.ogg", b""));
        assert!(is_ogg_audio("sound/ambience/unknown.bin", b"OggS\x00\x02"));
        assert!(!is_ogg_audio("sound/effects/click.wav", b"RIFF"));

        // Corrupt/truncated OGG stream never panics `decode_rodio_safe`.
        assert!(decode_rodio_safe(b"OggS\x00\x02\x00\x00".to_vec()).is_err());
    }

    #[test]
    fn audio_host_persists_rsc_tracks_to_disk_and_avoids_redownload_across_restarts() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicBool, AtomicUsize};

        let rt = tokio::runtime::Runtime::new().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mod_bytes = build_minimal_protracker_mod();

        let http_hits = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let hits_srv = Arc::clone(&http_hits);
        let stop_srv = Arc::clone(&stop);
        let payload_srv = mod_bytes.clone();

        listener.set_nonblocking(true).unwrap();
        let srv_thread = std::thread::spawn(move || {
            while !stop_srv.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        hits_srv.fetch_add(1, Ordering::SeqCst);
                        let mut reader = BufReader::new(stream.try_clone().unwrap());
                        let mut line = String::new();
                        let _ = reader.read_line(&mut line);
                        loop {
                            let mut h = String::new();
                            if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                                break;
                            }
                        }
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            payload_srv.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(&payload_srv);
                        let _ = stream.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let cache_dir = std::env::temp_dir().join(format!(
            "dmrun_test_audio_disk_cache_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&cache_dir);

        let ep = ServerEndpoint {
            http_base: format!("http://127.0.0.1:{port}/"),
            ws_base: format!("ws://127.0.0.1:{port}/"),
            ws_port_override: None,
            display_host: format!("127.0.0.1:{port}"),
            secure: false,
        };
        let mixer = AudioMixerConfig::default();
        let cue = SoundCue {
            file: Some("sound/music/lobby_theme.mod".into()),
            channel: 1,
            volume: 80.0,
            ..Default::default()
        };

        // 1. First launch fetches track over HTTP once and persists it to disk.
        let mut host1 = AudioHost::with_disk_cache_dir(
            Some(cache_dir.clone()),
            MAX_AUDIO_DISK_CACHE_BYTES,
        );
        host1.attach_endpoint(rt.handle(), ep.clone());
        host1.handle_cue(&cue, &mixer);
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && host1.cached_sound_count() == 0 {
            host1.poll_playback(&mixer);
            std::thread::sleep(Duration::from_millis(15));
        }
        assert_eq!(host1.cached_sound_count(), 1);
        assert_eq!(http_hits.load(Ordering::SeqCst), 1);

        // 2. Fresh AudioHost (cold restart) serves the exact same track from disk with ZERO HTTP!
        let mut host2 = AudioHost::with_disk_cache_dir(
            Some(cache_dir.clone()),
            MAX_AUDIO_DISK_CACHE_BYTES,
        );
        host2.attach_endpoint(rt.handle(), ep);
        host2.handle_cue(&cue, &mixer);
        let deadline2 = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline2 && host2.cached_sound_count() == 0 {
            host2.poll_playback(&mixer);
            std::thread::sleep(Duration::from_millis(15));
        }
        assert_eq!(host2.cached_sound_count(), 1);
        assert_eq!(host2.cached_sound_bytes(), mod_bytes.len());
        assert_eq!(
            http_hits.load(Ordering::SeqCst),
            1,
            "cold AudioHost must load lobby track from disk cache with zero HTTP traffic"
        );

        stop.store(true, Ordering::Relaxed);
        let _ = srv_thread.join();
        let _ = std::fs::remove_dir_all(&cache_dir);
    }

    #[test]
    fn contains_ascii_case_insensitive_and_turf_classifiers_match_exact_semantics() {
        assert!(contains_ascii_case_insensitive("Reinforced Wall", "wall"));
        assert!(contains_ascii_case_insensitive("OPEN SPACE", "open space"));
        assert!(contains_ascii_case_insensitive("icons/turf/SPACE.DMI", "space.dmi"));
        assert!(contains_ascii_case_insensitive("anything", ""));
        assert!(!contains_ascii_case_insensitive("short", "longer_needle"));
        assert!(!contains_ascii_case_insensitive("steel floor", "wall"));

        assert!(is_space_turf("Space", "", ""));
        assert!(is_space_turf("Open Space", "", ""));
        assert!(is_space_turf("Deep Vacuum", "", ""));
        assert!(is_space_turf("tile", "icons/turf/SPACE.dmi", ""));
        assert!(is_space_turf("tile", "", "SPACE_1"));
        assert!(!is_space_turf("steel floor", "icons/turf/floors.dmi", "floor"));

        assert!(is_opaque_wall_turf("Reinforced Wall", "", ""));
        assert!(is_opaque_wall_turf("Asteroid Rock", "", ""));
        assert!(is_opaque_wall_turf("hull", "icons/turf/WALLS/wall.dmi", ""));
        assert!(is_opaque_wall_turf("hull", "", "RWALL_0"));
        assert!(!is_opaque_wall_turf("wall floor", "", ""));
        assert!(!is_opaque_wall_turf("wall plating", "", ""));
        assert!(!is_opaque_wall_turf("wall carpet", "", ""));
    }

    #[cfg(feature = "audio")]
    fn synthesize_pcm16_wav(sample_rate: u32, channels: u16, frames: usize) -> Vec<u8> {
        let bits_per_sample: u16 = 16;
        let block_align = channels * (bits_per_sample / 8);
        let byte_rate = sample_rate * u32::from(block_align);
        let data_bytes = (frames * usize::from(block_align)) as u32;
        let riff_size = 36 + data_bytes;

        let mut wav = Vec::with_capacity((44 + data_bytes) as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&riff_size.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes()); // PCM fmt chunk size
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM format
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&byte_rate.to_le_bytes());
        wav.extend_from_slice(&block_align.to_le_bytes());
        wav.extend_from_slice(&bits_per_sample.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());

        for f in 0..frames {
            let t = (f as f32) / (sample_rate as f32);
            let sample = (2.0 * PI * 440.0 * t).sin();
            let q = (sample * 16_000.0).round() as i16;
            for _ in 0..channels {
                wav.extend_from_slice(&q.to_le_bytes());
            }
        }
        wav
    }

    #[cfg(feature = "audio")]
    #[test]
    fn decoded_pcm_clip_and_pcm_clip_source_roundtrip_zero_copy() {
        use rodio::Source;

        let sample_rate = 22_050u32;
        let channels = 2u16;
        let frames = 2_205usize; // exactly 0.1 s
        let wav = synthesize_pcm16_wav(sample_rate, channels, frames);
        let clip = Arc::new(
            decode_pcm_clip_if_short(Arc::<[u8]>::from(wav))
                .expect("WAV decodes cleanly")
                .expect("short WAV fits PCM clip cache"),
        );

        assert_eq!(clip.channels, channels);
        assert_eq!(clip.sample_rate, sample_rate);
        assert_eq!(clip.samples.len(), frames * usize::from(channels));
        assert!((clip.duration_secs - 0.1).abs() < 1e-4);

        // Two independent PcmClipSource readers share the exact same Arc<[f32]> buffer (zero copy!).
        let src_a = PcmClipSource::new(Arc::clone(&clip));
        let src_b = PcmClipSource::new(Arc::clone(&clip));
        assert!(Arc::ptr_eq(&src_a.clip.samples, &src_b.clip.samples));
        assert_eq!(src_a.channels(), channels);
        assert_eq!(src_a.sample_rate(), sample_rate);
        let dur = src_a.total_duration().expect("duration reported");
        assert!((dur.as_secs_f64() - 0.1).abs() < 1e-4);

        let collected_a: Vec<f32> = src_a.collect();
        let collected_b: Vec<f32> = src_b.collect();
        assert_eq!(collected_a.len(), frames * usize::from(channels));
        assert_eq!(collected_a, collected_b);
        let peak = collected_a.iter().fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(peak > 0.2, "expected audible sine waveform, peak={peak}");

        // Seek works in O(1) without error and produces the exact tail length.
        let mut seek_src = PcmClipSource::new(Arc::clone(&clip));
        seek_src.try_seek(Duration::from_millis(50)).unwrap();
        let tail_samples: Vec<f32> = seek_src.collect();
        let expected_half = (frames / 2) * usize::from(channels);
        assert!(
            tail_samples.len().abs_diff(expected_half) <= usize::from(channels),
            "expected ~{expected_half} samples after 50ms seek, got {}",
            tail_samples.len()
        );
    }

    #[test]
    fn spatial_dsp_uses_shared_equal_power_pan_and_occlusion() {
        let mut grid = AcousticGrid::new(0, 0, 5, 5);
        grid.set_opaque(1, 0, true);
        grid.set_vacuum(-2, 0, true);
        let mixer = AudioMixerConfig::default();
        for (x, y) in [(0, 0), (5, 1), (-3, 0), (0, 4)] {
            let params = compute_spatial_acoustics(&grid, 0, 0, x, y, 1., &mixer);
            let expected = acoustics::compute_spatial_acoustics(&grid, (0, 0), (x, y), 1.);
            let dsp = SpatialDspProcessor::new(44100, params);
            assert!((dsp.pan[0] - expected.pan_l).abs() < 1e-6);
            assert!((dsp.pan[1] - expected.pan_r).abs() < 1e-6);
            assert_eq!(params.gain, expected.occlusion_gain);
            assert_eq!(params.reverb_mix, expected.reverb_mix);
            assert_eq!(params.lowpass_cutoff_hz, expected.lowpass_cutoff_hz);
            assert_eq!(params.in_vacuum, x < 0);
        }
    }

    #[test]
    fn dsp_filters_sanitize_non_finite_samples_without_poisoning_state() {
        let mut lpf = BiquadLowPass::new(44_100.0, 900.0);
        assert!(lpf.process(f32::NAN).is_finite());
        assert!(lpf.process(f32::INFINITY).is_finite());
        assert!(lpf.process(f32::NEG_INFINITY).is_finite());
        // Corrupt internal state directly and verify reset recovers cleanly.
        lpf.z1 = f32::NAN;
        assert_eq!(lpf.process(0.5), 0.0);
        let recovered = lpf.process(0.5);
        assert!(recovered.is_finite() && recovered > 0.0);

        let mut reverb = HallwayReverb::new(44_100);
        let (l, r) = reverb.process_stereo(f32::NAN, f32::INFINITY, 0.35);
        assert!(l.is_finite() && r.is_finite());
        let idx = reverb.idx_l;
        reverb.buf_l[idx] = f32::NAN;
        let (l, r) = reverb.process_stereo(0.25, 0.25, 0.35);
        assert_eq!((l, r), (0.0, 0.0));
        let (l2, r2) = reverb.process_stereo(0.5, 0.5, 0.35);
        assert!(l2.is_finite() && r2.is_finite() && l2 > 0.0 && r2 > 0.0);

        let params = SpatialAcousticParams {
            lowpass_cutoff_hz: 900.0,
            reverb_mix: 0.35,
            gain: 0.8,
            pan: 0.0,
            ..Default::default()
        };
        let mut dsp = SpatialDspProcessor::new(44_100, params);
        for (l, r) in [
            (f32::NAN, 0.5),
            (f32::INFINITY, f32::NEG_INFINITY),
            (0.5, f32::NAN),
        ] {
            let (ol, or) = dsp.process_stereo(l, r);
            assert!(ol.is_finite() && or.is_finite());
        }
        let mut max_out = 0.0f32;
        for _ in 0..64 {
            let (ol, or) = dsp.process_stereo(0.5, 0.5);
            assert!(ol.is_finite() && or.is_finite());
            max_out = max_out.max(ol.abs()).max(or.abs());
        }
        assert!(max_out > 0.1, "DSP must recover after NaN/Inf inputs");
    }

    #[test]
    fn acoustic_grid_signature_memoizes_unchanged_views_and_invalidates_on_turf_change() {
        use crate::protocol::{App, AtomRow};

        let make_turf = |id: u64, x: i32, y: i32, name: &str| AtomRow {
            id,
            x,
            y,
            rank: 0,
            name: name.into(),
            app: Arc::new(App::default()),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        };
        let make_view = |wall_name: &str| DecodedView {
            is_delta: false,
            mob_id: None,
            eye_id: None,
            eye_step: None,
            eye_pixel: [0.0, 0.0],
            client_anim: None,
            eye_glide: None,
            eye_mount: None,
            sight_shade: None,
            sight_opaque: None,
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
            sight_turf_opaque: None,
            sight_flags: 0,
            cx: 10,
            cy: 10,
            cz: None,
            rx: 2,
            ry: 2,
            wt: None,
            tl: 0.5,
            pipeline: true,
            atoms: vec![
                make_turf(1, 10, 10, "Steel Floor"),
                make_turf(2, 11, 10, wall_name),
            ],
            screen: Vec::new(),
        };

        let mut host = AudioHost::new();
        let v_wall = make_view("Reinforced Wall");
        host.update_acoustic_grid(&v_wall);
        assert!(host.acoustic_grid().unwrap().is_opaque(11, 10));
        let sig1 = host.last_acoustic_grid_sig;

        // Identical view keeps exact cached signature without rebuilding.
        host.update_acoustic_grid(&v_wall);
        assert_eq!(host.last_acoustic_grid_sig, sig1);

        // Destroying wall changes turf_hash and rebuilds AcousticGrid cleanly.
        let v_open = make_view("Steel Floor");
        host.update_acoustic_grid(&v_open);
        assert_ne!(host.last_acoustic_grid_sig, sig1);
        assert!(!host.acoustic_grid().unwrap().is_opaque(11, 10));
    }

    #[test]
    fn acoustic_grid_ignores_smoke_and_occludes_solid_turf_walls() {
        // 3x3 grid centered at (10,10): (9..=11, 9..=11).
        // bit 5 -> (11,10) = smoke (sight_opaque=1, sight_turf_opaque=0)
        // bit 3 -> (9,10)  = solid wall (sight_opaque=1, sight_turf_opaque=1)
        let mut view = DecodedView {
            is_delta: false,
            mob_id: None,
            eye_id: None,
            eye_step: None,
            eye_pixel: [0.0, 0.0],
            client_anim: None,
            eye_glide: None,
            eye_mount: None,
            sight_shade: None,
            sight_opaque: Some("820".into()),
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
            sight_turf_opaque: Some("800".into()),
            sight_flags: 0,
            cx: 10,
            cy: 10,
            cz: None,
            rx: 1,
            ry: 1,
            wt: None,
            tl: 0.5,
            pipeline: true,
            atoms: Vec::new(),
            screen: Vec::new(),
        };

        let grid = AcousticGrid::from_view(&view);
        assert!(!grid.is_opaque(11, 10), "smoke must not act as acoustic wall");
        assert!(grid.is_opaque(9, 10), "solid turf wall must occlude sound");
        assert_eq!(grid.raycast_occlusion(10, 10, 12, 10).0, 0);
        assert_eq!(grid.raycast_occlusion(10, 10, 8, 10).0, 1);

        // Signature must remain unchanged when only smoke (`sight_opaque`) changes,
        // and invalidate when `sight_turf_opaque` changes.
        let sig_before = AcousticGridSignature::from_view(&view);
        view.sight_opaque = Some("860".into());
        assert_eq!(AcousticGridSignature::from_view(&view), sig_before);
        view.sight_turf_opaque = Some("820".into());
        assert_ne!(AcousticGridSignature::from_view(&view), sig_before);

        // Legacy fallback when `sight_turf_opaque` is None.
        view.sight_opaque = Some("820".into());
        view.sight_turf_opaque = None;
        let legacy_grid = AcousticGrid::from_view(&view);
        assert!(legacy_grid.is_opaque(11, 10));
        assert!(legacy_grid.is_opaque(9, 10));
    }

    #[cfg(feature = "audio")]
    #[test]
    fn unified_audio_cache_enforces_48_mib_budget_across_pcm_and_raw_entries() {
        assert_eq!(MAX_SOUND_CACHE_BYTES, 48 * 1024 * 1024);
        let mut host = AudioHost::with_disk_cache_dir(None, 0);

        let make_pcm = |byte_size: usize| {
            let sample_count = byte_size / std::mem::size_of::<f32>();
            CachedSoundEntry::Pcm(Arc::new(DecodedPcmClip {
                samples: Arc::from(vec![0.1f32; sample_count]),
                channels: 2,
                sample_rate: 44_100,
                duration_secs: (sample_count / 2) as f64 / 44_100.0,
            }))
        };

        // Insert 20 MiB raw + 20 MiB PCM = 40 MiB (fits under 48 MiB).
        host.insert_cache_entry(
            "sound/music/long.ogg".into(),
            CachedSoundEntry::Raw(Arc::from(vec![0u8; 20 * 1024 * 1024])),
        );
        host.insert_cache_entry("sound/sfx/gun1.ogg".into(), make_pcm(20 * 1024 * 1024));
        assert_eq!(host.cached_sound_count(), 2);
        assert_eq!(host.cached_sound_bytes(), 40 * 1024 * 1024);

        // Insert another 12 MiB PCM -> pushes over 48 MiB -> evicts oldest (long.ogg) cleanly!
        host.insert_cache_entry("sound/sfx/gun2.ogg".into(), make_pcm(12 * 1024 * 1024));
        assert!(host.cached_sound_bytes() <= MAX_SOUND_CACHE_BYTES);
        assert_eq!(host.cached_sound_bytes(), 32 * 1024 * 1024);
        assert_eq!(host.cached_sound_count(), 2);
        assert!(!host.sound_cache.contains("sound/music/long.ogg"));
        assert!(host.sound_cache.contains("sound/sfx/gun1.ogg"));
        assert!(host.sound_cache.contains("sound/sfx/gun2.ogg"));
    }

    #[test]
    fn background_audio_focus_gain_ducks_mutes_and_restores_cleanly() {
        assert_eq!(BackgroundAudio::default(), BackgroundAudio::Duck);
        assert!((BackgroundAudio::Duck.focus_gain(true) - 1.0).abs() < 1e-6);
        assert!((BackgroundAudio::Duck.focus_gain(false) - 0.25).abs() < 1e-6);
        assert!((BackgroundAudio::Mute.focus_gain(false) - 0.0).abs() < 1e-6);
        assert!((BackgroundAudio::Off.focus_gain(false) - 1.0).abs() < 1e-6);
        assert_eq!(
            BackgroundAudio::parse_str("duck"),
            Some(BackgroundAudio::Duck)
        );
        assert_eq!(
            BackgroundAudio::parse_str("mute"),
            Some(BackgroundAudio::Mute)
        );
        assert_eq!(
            BackgroundAudio::parse_str("off"),
            Some(BackgroundAudio::Off)
        );

        let mut mixer = AudioMixerConfig {
            master: 1.0,
            sfx: 1.0,
            background_audio: BackgroundAudio::Duck,
            ..AudioMixerConfig::default()
        };
        assert!((mixer.effective_gain_with_focus(AudioBus::Sfx, 100.0, true) - 1.0).abs() < 1e-6);
        assert!((mixer.effective_gain_with_focus(AudioBus::Sfx, 100.0, false) - 0.25).abs() < 1e-6);

        let mut host = AudioHost::with_disk_cache_dir(None, 0);
        let cue = SoundCue {
            file: Some("sound/weapons/laser.ogg".into()),
            channel: 42,
            volume: 100.0,
            ..SoundCue::default()
        };
        host.handle_cue(&cue, &mixer);
        assert!((host.channels.get(&42).unwrap().effective_gain - 1.0).abs() < 1e-4);

        // Losing window focus ducks to 25%.
        host.set_window_focused(false, &mixer);
        assert!(!host.is_window_focused());
        assert!((host.focus_gain_target() - 0.25).abs() < 1e-6);
        assert!((host.channels.get(&42).unwrap().effective_gain - 0.25).abs() < 1e-4);

        // Switching policy to Mute while unfocused drops active gain to 0%.
        mixer.background_audio = BackgroundAudio::Mute;
        host.update_mixer(&mixer);
        assert!((host.channels.get(&42).unwrap().effective_gain - 0.0).abs() < 1e-6);

        // Switching policy to Off restores 100% even while unfocused.
        mixer.background_audio = BackgroundAudio::Off;
        host.update_mixer(&mixer);
        assert!((host.channels.get(&42).unwrap().effective_gain - 1.0).abs() < 1e-4);

        // Refocusing restores 100% under Duck policy.
        mixer.background_audio = BackgroundAudio::Duck;
        host.set_window_focused(true, &mixer);
        assert!(host.is_window_focused());
        assert!((host.channels.get(&42).unwrap().effective_gain - 1.0).abs() < 1e-4);
    }

    #[test]
    fn acoustic_grid_builds_lazily_only_on_spatial_cue_and_tracks_viewport_moves() {
        let mk_view_with_wall = |cx: i32, cy: i32| DecodedView {
            is_delta: false,
            mob_id: None,
            eye_id: None,
            eye_step: None,
            eye_pixel: [0.0, 0.0],
            client_anim: None,
            eye_glide: None,
            eye_mount: None,
            sight_shade: None,
            sight_opaque: Some("800".into()),
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
            // 3x3 grid centered at (cx, cy): bit 3 -> (cx-1, cy) is a solid turf wall.
            sight_turf_opaque: Some("800".into()),
            sight_flags: 0,
            cx,
            cy,
            cz: Some(1),
            rx: 1,
            ry: 1,
            wt: None,
            tl: 0.5,
            pipeline: true,
            atoms: Vec::new(),
            screen: Vec::new(),
        };

        let mut host = AudioHost::with_disk_cache_dir(None, 0);
        let mixer = AudioMixerConfig::default();

        // 20 Hz view updates must NOT eagerly scan turfs when no spatial cue is active.
        host.set_acoustic_view(Arc::new(mk_view_with_wall(10, 10)));
        assert!(host.acoustic_grid().is_none());

        // Non-positional UI/music cues must also keep AcousticGrid unbuilt.
        let non_spatial = SoundCue {
            file: Some("sound/music/title.ogg".into()),
            channel: 1,
            volume: 80.0,
            ..SoundCue::default()
        };
        host.handle_cue(&non_spatial, &mixer);
        assert!(host.acoustic_grid().is_none());

        // A spatial cue at (-2, 0) behind the wall at x=9 triggers lazy build & detects occlusion.
        let spatial = SoundCue {
            file: Some("sound/weapons/laser.ogg".into()),
            channel: 2,
            volume: 100.0,
            x: -2.0,
            y: 0.0,
            z: 0.0,
            ..SoundCue::default()
        };
        let params = host.handle_spatial_cue(&spatial, &mixer);
        assert!(host.acoustic_grid().is_some());
        assert_eq!(host.acoustic_grid().unwrap().cx, 10);
        assert!(params.walls_occluded >= 1);

        // Moving the viewport marks dirty lazily; next spatial cue rebuilds to new (cx, cy).
        host.set_acoustic_view(Arc::new(mk_view_with_wall(20, 20)));
        assert_eq!(host.acoustic_grid().unwrap().cx, 10);
        let _ = host.handle_spatial_cue(&spatial, &mixer);
        assert_eq!(host.acoustic_grid().unwrap().cx, 20);
    }

    fn build_minimal_harmonica_midi() -> Vec<u8> {
        // Format-1 MIDI mirroring real SS13 instrument files:
        // Track 0: tempo 120 BPM + GM Program 22 (Harmonica) + 20s trailing EOT
        // Track 1: NoteOn Db6 (85) vel=100 -> NoteOff after 142 ticks (~0.37s)
        let t0: [u8; 38] = [
            0x00, 0xFF, 0x58, 0x04, 0x04, 0x02, 0x18, 0x08,
            0x00, 0xFF, 0x51, 0x03, 0x07, 0xA1, 0x20,
            0x00, 0xFF, 0x03, 0x0B, b'T', b'e', b'm', b'p', b'o', b' ', b'T', b'r', b'a', b'c', b'k',
            0x00, 0xC0, 0x16,
            0xBC, 0x00, 0xFF, 0x2F, 0x00,
        ];
        let t1: [u8; 32] = [
            0x00, 0xFF, 0x03, 0x0E, b'N', b'e', b'w', b' ', b'I', b'n', b's', b't', b'r', b'u', b'm', b'e', b'n', b't',
            0x0B, 0x90, 0x55, 0x64,
            0x81, 0x0E, 0x80, 0x55, 0x00,
            0xBA, 0x67, 0xFF, 0x2F, 0x00,
        ];
        let mut out = Vec::new();
        out.extend_from_slice(b"MThd");
        out.extend_from_slice(&6u32.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&2u16.to_be_bytes());
        out.extend_from_slice(&192u16.to_be_bytes());
        out.extend_from_slice(b"MTrk");
        out.extend_from_slice(&(t0.len() as u32).to_be_bytes());
        out.extend_from_slice(&t0);
        out.extend_from_slice(b"MTrk");
        out.extend_from_slice(&(t1.len() as u32).to_be_bytes());
        out.extend_from_slice(&t1);
        out
    }

    #[test]
    fn standard_midi_decodes_to_pcm_clip_and_integrates_with_audio_host() {
        let midi_bytes = build_minimal_harmonica_midi();
        assert!(is_standard_midi("sound/runtime/instruments/harmonica/Db6.mid", &[]));
        assert!(is_standard_midi("cache/opaque_blob", &midi_bytes));
        assert!(!is_standard_midi("sound/effects/beep.ogg", b"OggS\x00\x02"));

        let clip = Arc::new(decode_midi_pcm_clip(&midi_bytes).expect("MIDI decodes to PCM clip"));
        assert_eq!(clip.channels, 2);
        assert_eq!(clip.sample_rate, 44_100);
        assert!(
            clip.duration_secs > 0.45 && clip.duration_secs < 1.2,
            "trimmed duration should be ~0.55s, got {}s",
            clip.duration_secs
        );
        assert!(
            clip.samples.len() <= MAX_PCM_DECODED_SAMPLES,
            "short MIDI clip must fit eager PCM cache budget"
        );
        let peak = clip.samples.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
        assert!(peak > 0.15 && peak <= 1.0, "unexpected MIDI PCM peak={peak}");

        // Zero-copy PcmClipSource streams the decoded MIDI buffer identically to WAV/OGG clips.
        let src = PcmClipSource::new(Arc::clone(&clip));
        assert_eq!(src.count(), clip.samples.len());

        // End-to-end AudioHost fetch dispatch registers duration & caches cleanly.
        let mut host = AudioHost::with_disk_cache_dir(None, 0);
        let mixer = AudioMixerConfig::default();
        let cue = SoundCue {
            file: Some("sound/runtime/instruments/harmonica/Db6.mid".into()),
            channel: 15,
            volume: 90.0,
            ..Default::default()
        };
        host.handle_cue(&cue, &mixer);
        let entry = prepare_fetched_entry(
            "sound/runtime/instruments/harmonica/Db6.mid",
            midi_bytes,
        )
        .expect("MIDI entry prepares");
        let pending = PendingSoundCue {
            chan_id: 15,
            seq: host.channel_seq[&15],
            cue: cue.clone(),
            bus: AudioBus::Sfx,
            dsp_control: Arc::clone(&host.channels[&15].dsp_control),
        };
        host.dispatch_cached_entry(&pending, entry, &mixer);
        let q = host.query_active_channels();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].file, "sound/runtime/instruments/harmonica/Db6.mid");
        assert!(q[0].len > 0.45 && q[0].len < 1.2, "SoundQuery len={}", q[0].len);

        // Short MIDI decodes via `decode_short_midi_pcm_clip`, while long MIDI (> 5.94 s)
        // short-circuits via `estimate_midi_duration_secs` and returns `Ok(None)` without synthesis.
        let short_opt = decode_short_midi_pcm_clip(&build_minimal_harmonica_midi())
            .expect("short MIDI decodes");
        assert!(short_opt.is_some(), "short MIDI should decode to PCM clip");

        let mut long_trk = Vec::new();
        long_trk.extend_from_slice(&[0x00, 0x90, 60, 100]);
        // 4608 ticks @ 192 TPQN, 120 BPM = 12.0 seconds (VLQ: 0xA4, 0x00).
        long_trk.extend_from_slice(&[0xA4, 0x00, 0x80, 60, 0, 0x00, 0xFF, 0x2F, 0x00]);
        let mut long_mid = Vec::new();
        long_mid.extend_from_slice(b"MThd");
        long_mid.extend_from_slice(&6u32.to_be_bytes());
        long_mid.extend_from_slice(&0u16.to_be_bytes());
        long_mid.extend_from_slice(&1u16.to_be_bytes());
        long_mid.extend_from_slice(&192u16.to_be_bytes());
        long_mid.extend_from_slice(b"MTrk");
        long_mid.extend_from_slice(&(long_trk.len() as u32).to_be_bytes());
        long_mid.extend_from_slice(&long_trk);
        assert!(
            decode_short_midi_pcm_clip(&long_mid)
                .expect("long MIDI fast-rejects without error")
                .is_none(),
            "long MIDI (> 5.94 s) must return Ok(None) without synthesizing PCM"
        );
        let long_entry = prepare_fetched_entry("sound/music/long_bgm.mid", long_mid)
            .expect("long MIDI prepares without synthesis");
        assert!(
            matches!(long_entry, CachedSoundEntry::Raw(_)),
            "long MIDI (> 5.94 s) must stay Raw without synthesizing PCM"
        );
    }

    #[test]
    fn spatial_dsp_processor_allocates_reverb_lazily_and_bypasses_dry_cues() {
        let dry = SpatialAcousticParams::clear();
        let mut dsp = SpatialDspProcessor::new(44_100, dry);
        assert!(
            dsp.reverb.is_none(),
            "dry SpatialDspProcessor must not eagerly allocate HallwayReverb"
        );
        let (l, r) = dsp.process_stereo(0.5, -0.25);
        assert!((l - 0.5).abs() < 1e-5 && (r + 0.25).abs() < 1e-5);
        assert!(
            dsp.reverb.is_none(),
            "processing dry samples must keep reverb unallocated"
        );

        // Switching to wet reverb lazily allocates HallwayReverb and colors output.
        let mut wet = dry;
        wet.reverb_mix = 0.25;
        dsp.set_params(wet);
        assert!(
            dsp.reverb.is_some(),
            "enabling reverb_mix > 0.001 must lazily allocate HallwayReverb"
        );

        let dry_cue = SoundCue {
            file: Some("sound/weapons/shot.wav".into()),
            channel: 0,
            volume: 100.0,
            ..Default::default()
        };
        assert!(can_bypass_spatial_dsp(&dry_cue, dry));

        // Explicit non-zero channels never bypass so live SOUND_UPDATE still reaches DSP.
        let mut explicit_cue = dry_cue.clone();
        explicit_cue.channel = 5;
        assert!(!can_bypass_spatial_dsp(&explicit_cue, dry));

        // Positional, panned, muffled, attenuated, or wet cues must NOT bypass.
        let mut spatial_cue = dry_cue.clone();
        spatial_cue.x = 3.0;
        assert!(!can_bypass_spatial_dsp(&spatial_cue, dry));
        assert!(!can_bypass_spatial_dsp(&dry_cue, wet));

        let mut panned = dry;
        panned.pan = 0.4;
        assert!(!can_bypass_spatial_dsp(&dry_cue, panned));

        let mut muffled = dry;
        muffled.lowpass_cutoff_hz = SINGLE_WALL_LOWPASS_HZ;
        assert!(!can_bypass_spatial_dsp(&dry_cue, muffled));

        let mut quiet = dry;
        quiet.gain = 0.5;
        assert!(!can_bypass_spatial_dsp(&dry_cue, quiet));
    }

    #[test]
    fn ephemeral_voice_cap_and_burst_coalescing_preserve_explicit_channels() {
        let mut host = AudioHost::with_disk_cache_dir(None, 0);
        let mixer = AudioMixerConfig::default();

        // 1) Explicit BYOND channels (1..=4) must NEVER be stolen or coalesced.
        for ch in 1..=4 {
            host.handle_cue(
                &SoundCue {
                    file: Some(format!("sound/ambience/loop_{ch}.ogg")),
                    channel: ch,
                    volume: 10.0, // very quiet explicit channel — still must never be stolen!
                    ..Default::default()
                },
                &mixer,
            );
        }
        assert_eq!(host.active_channels(), 4);

        // 2) Duplicate channel-0 cue at the exact same position within 35 ms coalesces to 1 voice!
        let shot = SoundCue {
            file: Some("sound/weapons/shot.wav".into()),
            channel: 0,
            volume: 80.0,
            x: 2.0,
            y: 1.0,
            ..Default::default()
        };
        host.handle_cue(&shot, &mixer);
        let count_after_first = host.active_channels();
        assert_eq!(count_after_first, 5);
        host.handle_cue(&shot, &mixer);
        assert_eq!(
            host.active_channels(),
            5,
            "identical channel-0 cue at same position within 35 ms must coalesce"
        );

        // Same file at a DIFFERENT position must NOT coalesce!
        let mut shot_far = shot.clone();
        shot_far.x = -5.0;
        host.handle_cue(&shot_far, &mixer);
        assert_eq!(host.active_channels(), 6);

        // 3) Flood 80 distinct ephemeral SFX cues: ephemeral voices cap cleanly at 64,
        //    quietest/lowest-priority ephemeral voice gets stolen first, and ALL 4 explicit channels survive!
        host.handle_cue(
            &SoundCue {
                file: Some("sound/sfx/whisper_victim.wav".into()),
                channel: 0,
                volume: 5.0,
                priority: 0,
                ..Default::default()
            },
            &mixer,
        );
        host.handle_cue(
            &SoundCue {
                file: Some("sound/sfx/high_prio_siren.wav".into()),
                channel: 0,
                volume: 5.0,
                priority: 200,
                ..Default::default()
            },
            &mixer,
        );
        for i in 0..80 {
            host.handle_cue(
                &SoundCue {
                    file: Some(format!("sound/sfx/boom_{i}.wav")),
                    channel: 0,
                    volume: 90.0,
                    priority: 10,
                    ..Default::default()
                },
                &mixer,
            );
        }
        let ephemeral_count = host
            .channels
            .keys()
            .filter(|&&k| k >= EPHEMERAL_CHANNEL_BASE)
            .count();
        assert_eq!(
            ephemeral_count, MAX_EPHEMERAL_VOICES,
            "ephemeral channel-0 voices must cap at {MAX_EPHEMERAL_VOICES}"
        );
        for ch in 1..=4 {
            assert!(
                host.channels.contains_key(&ch),
                "explicit channel {ch} must never be evicted by ephemeral cap"
            );
        }
        assert!(
            !host
                .channels
                .values()
                .any(|c| c.file == "sound/sfx/whisper_victim.wav"),
            "lowest-priority/quietest ephemeral voice should be stolen first"
        );
        assert!(
            host
                .channels
                .values()
                .any(|c| c.file == "sound/sfx/high_prio_siren.wav"),
            "higher-priority voice must never be stolen by lower-priority cues (BYOND 516.1690)"
        );
        // A strictly lower-priority cue (priority 5) must NOT steal any active priority-10/200 voice.
        host.handle_cue(
            &SoundCue {
                file: Some("sound/sfx/low_prio_drop.wav".into()),
                channel: 0,
                volume: 100.0,
                priority: 5,
                ..Default::default()
            },
            &mixer,
        );
        assert!(
            !host
                .channels
                .values()
                .any(|c| c.file == "sound/sfx/low_prio_drop.wav"),
            "lower-priority cue must not evict higher-priority active voices"
        );
    }

    #[test]
    fn set_disk_cache_dir_hot_swaps_and_bumps_old_epoch() {
        let base = std::env::temp_dir().join(format!(
            "dmrun_test_audio_hotswap_{}",
            std::process::id()
        ));
        let dir_a = base.join("a");
        let dir_b = base.join("b");
        let _ = std::fs::remove_dir_all(&base);

        let mut host = AudioHost::with_disk_cache_dir(Some(dir_a.clone()), 8 * 1024 * 1024);
        assert_eq!(host.disk_cache_dir().as_deref(), Some(dir_a.as_path()));
        let old_dc = Arc::clone(host.disk_cache.as_ref().unwrap());
        let old_epoch = old_dc.invalidation_epoch();

        host.set_disk_cache_dir(Some(dir_b.clone()), 8 * 1024 * 1024);
        assert_eq!(host.disk_cache_dir().as_deref(), Some(dir_b.as_path()));
        assert!(
            old_dc.invalidation_epoch() > old_epoch,
            "hot-swapping audio disk cache must bump old invalidation_epoch"
        );

        host.set_disk_cache_dir(None, 0);
        assert_eq!(host.disk_cache_dir(), None);

        let _ = std::fs::remove_dir_all(&base);
    }
}
