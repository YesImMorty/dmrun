use super::{MegaAtlasStats, render_graph::RenderGraphStats};
use crate::protocol::AppearanceFilter;
use crate::scene::{ViewportConfig, ZoomMode};
use serde::{Deserialize, Serialize};
/// Default frame rate cap (`0` = follow display VSync cleanly when `vsync == true`,
/// or unlimited when `vsync == false`; positive values disable VSync and apply a software FPS cap).
pub const DEFAULT_MAX_FPS: u32 = 0;

pub use dmrun_client_core::graphics_quality::{
    AntiAliasingMode as AntiAliasing, BloomLevel as Bloom, GpuPreference, GraphicsPreset,
    MapScalingMode, RenderSettings as SharedRenderSettings, TonemapMode as Tonemap,
};

const DEFAULT_DUST_DENSITY: f32 = 0.35;

/// Native-only options share the existing flat render config and preset migrations.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RenderSettings {
    #[serde(flatten)]
    shared: SharedRenderSettings,
    pub volumetric_beams: bool,
    pub dust_density: f32,
}

impl std::ops::Deref for RenderSettings {
    type Target = SharedRenderSettings;
    fn deref(&self) -> &Self::Target {
        &self.shared
    }
}
impl std::ops::DerefMut for RenderSettings {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.shared
    }
}
impl Default for RenderSettings {
    fn default() -> Self {
        Self::default_for_preset(GraphicsPreset::Original)
    }
}
impl RenderSettings {
    pub fn default_for_preset(preset: GraphicsPreset) -> Self {
        Self {
            shared: SharedRenderSettings::default_for_preset(preset),
            volumetric_beams: preset == GraphicsPreset::Ultra,
            dust_density: DEFAULT_DUST_DENSITY,
        }
    }
    pub fn apply_preset(&mut self, preset: GraphicsPreset) {
        self.shared.apply_preset(preset);
        if preset != GraphicsPreset::Custom {
            self.volumetric_beams = preset == GraphicsPreset::Ultra;
            self.dust_density = DEFAULT_DUST_DENSITY;
        }
    }
    pub fn sanitize_clamped(&mut self) {
        self.shared.sanitize_clamped();
        self.dust_density = if self.dust_density.is_finite() {
            self.dust_density.clamp(0., 1.)
        } else {
            DEFAULT_DUST_DENSITY
        };
    }
}
impl<'de> Deserialize<'de> for RenderSettings {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Saved {
            #[serde(flatten)]
            shared: SharedRenderSettings,
            #[serde(alias = "volumetricBeams", alias = "volumetric")]
            volumetric_beams: Option<bool>,
            #[serde(alias = "dustDensity")]
            dust_density: Option<f32>,
        }
        let saved = Saved::deserialize(d)?;
        let mut result = Self {
            volumetric_beams: saved
                .volumetric_beams
                .unwrap_or(saved.shared.preset == GraphicsPreset::Ultra || saved.shared.atmosphere),
            dust_density: saved.dust_density.unwrap_or(DEFAULT_DUST_DENSITY),
            shared: saved.shared,
        };
        result.sanitize_clamped();
        Ok(result)
    }
}

pub trait MapScalingExt {
    fn apply_to_viewport(self, cfg: ViewportConfig) -> ViewportConfig;
}
impl MapScalingExt for MapScalingMode {
    /// Apply user map scaling preference onto a `.dmf`-derived `ViewportConfig`.
    fn apply_to_viewport(self, mut cfg: ViewportConfig) -> ViewportConfig {
        match self {
            Self::Stretch => {
                cfg.letterbox = false;
                cfg.integer_crisp = false;
                cfg.zoom_mode = ZoomMode::Distort;
            }
            Self::Fit => {
                cfg.integer_crisp = false;
            }
            Self::Integer => {
                cfg.integer_crisp = true;
                cfg.letterbox = true;
                if cfg.zoom_mode == ZoomMode::Distort {
                    cfg.zoom_mode = ZoomMode::Normal;
                }
            }
            Self::Pixel => {
                cfg.integer_crisp = false;
                cfg.letterbox = true;
                cfg.zoom = 1.0;
                cfg.icon_size = 0;
                if cfg.zoom_mode == ZoomMode::Distort {
                    cfg.zoom_mode = ZoomMode::Normal;
                }
            }
        }
        cfg
    }
}

pub fn gpu_name(preference: GpuPreference) -> &'static str {
    match preference {
        GpuPreference::Auto => "auto",
        GpuPreference::LowPower => "low_power",
        GpuPreference::HighPerformance => "high_performance",
    }
}

/// Normalize user GPU adapter preference to `"auto"` | `"low_power"` | `"high_performance"`.
pub fn sanitize_gpu_preference(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "low_power" | "low-power" | "lowpower" | "igpu" | "power_saving" => "low_power",
        "high_performance" | "high-performance" | "highperformance" | "dgpu" => "high_performance",
        _ => "auto",
    }
}

/// Returns `true` if a plane-level appearance filter should be skipped when
/// `reduce_plane_filters` (or `GraphicsPreset::Performance`) is active.
///
/// Skips heavy cosmetic plane filters (`bloom`, `drop_shadow`, `blur`) while strictly
/// preserving gameplay-critical `alpha` masks, `color` matrices (lighting cutoffs, emissive
/// masks, dark/colorblind tint), `outline` filters (gameplay silhouettes such as bitrunning and
/// psionic sense), and all `render_source` relays.
#[inline]
pub fn should_skip_plane_filter(filter_type: &str, reduce_plane_filters: bool) -> bool {
    reduce_plane_filters && matches!(filter_type, "bloom" | "drop_shadow" | "blur")
}

#[inline]
pub(super) fn plane_has_active_filters(
    filters: &[AppearanceFilter],
    reduce_plane_filters: bool,
) -> bool {
    filters.iter().any(|f| {
        f.filter_type
            .as_deref()
            .is_some_and(|k| !should_skip_plane_filter(k, reduce_plane_filters))
    })
}

pub trait AntiAliasingExt {
    fn enabled(self) -> bool;
    fn mode(self) -> f32;
}
impl AntiAliasingExt for AntiAliasing {
    fn enabled(self) -> bool {
        self != Self::Off
    }
    // Shader ABI is independent of the shared enum's discriminants.
    fn mode(self) -> f32 {
        match self {
            Self::Off => 0.,
            Self::SharpBilinear => 1.,
            Self::XbrLite => 2.,
            Self::Smaa => 3.,
        }
    }
}

pub fn parse_aa(value: &serde_json::Value) -> Option<AntiAliasing> {
    serde_json::from_value(value.clone()).ok()
}

/// Live per-frame compositor statistics shown in the F3 overlay, Settings drawer & JSON benchmarks.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RenderTelemetry {
    pub draw_calls: usize,
    pub sprite_draw_calls: usize,
    pub sprite_instances: usize,
    pub uploaded_textures: usize,
    pub active_planes: usize,
    /// Allocated full-res offscreen `plane_targets` slot count (for VRAM diagnostics).
    #[serde(default)]
    pub plane_target_count: usize,
    pub fog_enabled: bool,
    pub physical_size: (u32, u32),
    pub logical_size: (f32, f32),
    pub gpu_particles_active: u32,
    pub radiance_cascades_enabled: bool,
    pub radiance_cascades_ms: f32,
    /// Dust animated over the cached light field without a new GPU trace.
    #[serde(default)]
    pub radiance_cache_hit: bool,
    pub render_graph: RenderGraphStats,
    pub mega_atlas: MegaAtlasStats,
    /// Total Mega-Atlas LRU layer evictions since startup (0 in steady-state with 64 layers).
    #[serde(default)]
    pub atlas_evictions: u64,
    /// `true` when this frame reused the cached `output_target` without re-rendering GPU passes.
    #[serde(default)]
    pub frame_cache_hit: bool,
}

pub trait RenderSettingsExt {
    fn post_enabled(&self) -> bool;
}
impl RenderSettingsExt for RenderSettings {
    fn post_enabled(&self) -> bool {
        self.bloom != Bloom::Off || self.tonemap != Tonemap::Off
    }
}

#[test]
fn legacy_and_unified_visual_settings() {
    use serde_json::{from_value, json, to_value};
    for (preset, enabled, expected, aa) in [
        ("crisp_pixel", false, "original", AntiAliasing::Off),
        ("balanced", true, "high", AntiAliasing::Smaa),
    ] {
        let s: RenderSettings =
            from_value(json!({"preset":preset,"anti_aliasing":enabled})).unwrap();
        assert_eq!(to_value(s.preset).unwrap(), expected);
        assert_eq!(s.anti_aliasing, aa);
        assert_eq!(s.smooth_lighting, expected == "high");
        assert_eq!(s.gi_intensity, 0.7);
    }
    let s:RenderSettings=from_value(json!({"preset":"ultra","anti_aliasing":"sharp_bilinear","scaling_mode":"stretch","sharpening":2.})).unwrap();
    assert!(s.radiance_cascades && s.smooth_lighting);
    assert_eq!(s.sharpening, 1.);
    assert_eq!(s.scaling_mode, MapScalingMode::Stretch);
    assert_eq!(s.anti_aliasing, AntiAliasing::SharpBilinear);
    assert_eq!(s.bloom, Bloom::Medium);
    assert_eq!(s.tonemap, Tonemap::Aces);
    let value = to_value(s).unwrap();
    assert_eq!(
        to_value(from_value::<RenderSettings>(value.clone()).unwrap()).unwrap(),
        value
    );
}


