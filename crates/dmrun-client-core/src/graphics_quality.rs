//! Cross-client saved settings and the linear-light reference for the cascade shaders.

use serde::{de, Deserialize, Deserializer, Serialize};
use std::fmt;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphicsPreset {
    #[serde(alias = "Performance", alias = "low")]
    Performance,
    #[default]
    #[serde(
        alias = "crisp_pixel",
        alias = "CrispPixel",
        alias = "Original",
        alias = "classic"
    )]
    Original,
    #[serde(
        alias = "balanced",
        alias = "Balanced",
        alias = "High",
        alias = "modern"
    )]
    High,
    #[serde(alias = "Ultra")]
    Ultra,
    #[serde(alias = "Custom")]
    Custom,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapScalingMode {
    #[default]
    Fit,
    Integer,
    Pixel,
    Stretch,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AntiAliasingMode {
    #[default]
    Off,
    Smaa,
    SharpBilinear,
    XbrLite,
}

impl<'de> Deserialize<'de> for AntiAliasingMode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct AaVisitor;
        impl de::Visitor<'_> for AaVisitor {
            type Value = AntiAliasingMode;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an anti-aliasing mode or a legacy boolean")
            }

            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
                Ok(if v {
                    AntiAliasingMode::Smaa
                } else {
                    AntiAliasingMode::Off
                })
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                match v {
                    "off" => Ok(AntiAliasingMode::Off),
                    "smaa" => Ok(AntiAliasingMode::Smaa),
                    "sharp_bilinear" | "sharp-bilinear" => Ok(AntiAliasingMode::SharpBilinear),
                    "xbr_lite" | "xbr-lite" => Ok(AntiAliasingMode::XbrLite),
                    _ => Err(E::invalid_value(de::Unexpected::Str(v), &self)),
                }
            }
        }
        deserializer.deserialize_any(AaVisitor)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BloomLevel {
    #[default]
    Off,
    Subtle,
    Medium,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TonemapMode {
    #[default]
    Off,
    Aces,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuPreference {
    #[default]
    Auto,
    #[serde(alias = "low-power", alias = "igpu", alias = "lowPower")]
    LowPower,
    #[serde(alias = "high-performance", alias = "dgpu", alias = "highPerformance")]
    HighPerformance,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "SavedSettings")]
pub struct RenderSettings {
    pub preset: GraphicsPreset,
    pub scaling_mode: MapScalingMode,
    pub resolution_scale: f32,
    pub gpu_preference: GpuPreference,
    pub vsync: bool,
    pub max_fps: u32,
    pub smooth_camera: bool,
    pub anti_aliasing: AntiAliasingMode,
    pub bloom: BloomLevel,
    pub tonemap: TonemapMode,
    pub sharpening: f32,
    pub smooth_lighting: bool,
    pub radiance_cascades: bool,
    pub gi_intensity: f32,
    pub fog_of_war: bool,
    pub reduce_plane_filters: bool,
    pub hidpi_maptext: bool,
    pub atmosphere: bool,
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self::default_for_preset(GraphicsPreset::Original)
    }
}

impl RenderSettings {
    pub fn default_for_preset(preset: GraphicsPreset) -> Self {
        let performance = preset == GraphicsPreset::Performance;
        let ultra = preset == GraphicsPreset::Ultra;
        let enhanced = ultra || preset == GraphicsPreset::High;
        Self {
            preset,
            scaling_mode: MapScalingMode::Fit,
            resolution_scale: 1.0,
            gpu_preference: GpuPreference::Auto,
            vsync: true,
            max_fps: 0,
            smooth_camera: true,
            anti_aliasing: if ultra {
                AntiAliasingMode::Smaa
            } else if enhanced {
                AntiAliasingMode::SharpBilinear
            } else {
                AntiAliasingMode::Off
            },
            bloom: if ultra {
                BloomLevel::Medium
            } else if enhanced {
                BloomLevel::Subtle
            } else {
                BloomLevel::Off
            },
            tonemap: if enhanced {
                TonemapMode::Aces
            } else {
                TonemapMode::Off
            },
            sharpening: if ultra { 0.25 } else { 0.0 },
            smooth_lighting: enhanced,
            radiance_cascades: ultra,
            gi_intensity: 0.7,
            fog_of_war: !performance,
            reduce_plane_filters: performance,
            hidpi_maptext: !performance,
            atmosphere: false,
        }
    }

    /// Preserve device, presentation and camera preferences across quality changes.
    pub fn apply_preset(&mut self, preset: GraphicsPreset) {
        if preset == GraphicsPreset::Custom {
            self.preset = preset;
            return;
        }
        *self = Self {
            scaling_mode: self.scaling_mode,
            gpu_preference: self.gpu_preference,
            vsync: self.vsync,
            max_fps: self.max_fps,
            smooth_camera: self.smooth_camera,
            resolution_scale: if preset == GraphicsPreset::Performance {
                self.resolution_scale.min(1.0)
            } else {
                self.resolution_scale
            },
            ..Self::default_for_preset(preset)
        };
        self.sanitize_clamped();
    }

    pub fn sanitize_clamped(&mut self) {
        self.gi_intensity = finite_or(self.gi_intensity, 0.7).clamp(0.0, 1.5);
        self.sharpening = finite_or(self.sharpening, 0.0).clamp(0.0, 1.0);
        self.resolution_scale = finite_or(self.resolution_scale, 1.0).clamp(0.5, 2.0);
    }
}

/// Read from the same saved object as RenderSettings. Keeping this separate
/// preserves existing RenderSettings literals and their serialized shape.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(from = "SavedVolumetrics")]
pub struct VolumetricSettings {
    pub volumetric_beams: bool,
    pub dust_density: f32,
}

fn default_dust_density() -> f32 {
    0.35
}

impl Default for VolumetricSettings {
    fn default() -> Self {
        Self::default_for_preset(GraphicsPreset::default())
    }
}

impl VolumetricSettings {
    pub fn default_for_preset(preset: GraphicsPreset) -> Self {
        Self {
            volumetric_beams: preset == GraphicsPreset::Ultra,
            dust_density: default_dust_density(),
        }
    }

    pub fn sanitize_clamped(&mut self) {
        self.dust_density = finite_or(self.dust_density, default_dust_density()).clamp(0., 1.);
    }
}

#[derive(Deserialize)]
struct SavedVolumetrics {
    #[serde(default)]
    preset: GraphicsPreset,
    #[serde(default, alias = "volumetricBeams", alias = "volumetric")]
    volumetric_beams: Option<bool>,
    #[serde(default = "default_dust_density", alias = "dustDensity")]
    dust_density: f32,
}

impl From<SavedVolumetrics> for VolumetricSettings {
    fn from(raw: SavedVolumetrics) -> Self {
        let mut settings = Self::default_for_preset(raw.preset);
        if let Some(enabled) = raw.volumetric_beams {
            settings.volumetric_beams = enabled;
        }
        settings.dust_density = raw.dust_density;
        settings.sanitize_clamped();
        settings
    }
}

fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

// Resolve the preset first, then overlay only fields actually present in the save.
#[derive(Deserialize)]
struct SavedSettings {
    preset: Option<GraphicsPreset>,
    #[serde(alias = "scalingMode", alias = "mapScaling", alias = "map_scaling")]
    scaling_mode: Option<MapScalingMode>,
    #[serde(alias = "resolutionScale")]
    resolution_scale: Option<Scale>,
    #[serde(alias = "gpuPreference")]
    gpu_preference: Option<GpuPreference>,
    vsync: Option<bool>,
    #[serde(alias = "maxFps")]
    max_fps: Option<u32>,
    #[serde(alias = "smoothCamera")]
    smooth_camera: Option<bool>,
    #[serde(alias = "antiAliasing")]
    anti_aliasing: Option<AntiAliasingMode>,
    bloom: Option<BloomLevel>,
    tonemap: Option<TonemapMode>,
    sharpening: Option<f32>,
    #[serde(alias = "smoothLighting")]
    smooth_lighting: Option<bool>,
    #[serde(alias = "radianceCascades", alias = "gi2d")]
    radiance_cascades: Option<bool>,
    #[serde(alias = "giIntensity")]
    gi_intensity: Option<f32>,
    #[serde(alias = "fogOfWar")]
    fog_of_war: Option<bool>,
    #[serde(alias = "reducePlaneFilters")]
    reduce_plane_filters: Option<bool>,
    #[serde(alias = "hidpiMaptext")]
    hidpi_maptext: Option<bool>,
    atmosphere: Option<bool>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Scale {
    Factor(f32),
    Web(String),
}

impl From<SavedSettings> for RenderSettings {
    fn from(raw: SavedSettings) -> Self {
        let mut settings = Self::default_for_preset(raw.preset.unwrap_or_default());
        macro_rules! overlay {
            ($($field:ident),*) => { $(if let Some(v) = raw.$field { settings.$field = v; })* };
        }
        overlay!(
            scaling_mode,
            gpu_preference,
            vsync,
            max_fps,
            smooth_camera,
            anti_aliasing,
            bloom,
            tonemap,
            sharpening,
            smooth_lighting,
            radiance_cascades,
            gi_intensity,
            fog_of_war,
            reduce_plane_filters,
            hidpi_maptext,
            atmosphere
        );
        settings.resolution_scale = match raw.resolution_scale {
            Some(Scale::Factor(v)) => v,
            // Web's auto-integer has a logical backing scale of one.
            Some(Scale::Web(s)) => {
                s.strip_suffix('%')
                    .and_then(|v| v.parse::<f32>().ok())
                    .unwrap_or(100.0)
                    / 100.0
            }
            None => 1.0,
        };
        settings.sanitize_clamped();
        settings
    }
}

/// IEC 61966-2-1 electro-optical transfer function.
pub fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Inverse IEC 61966-2-1 transfer function. HDR inputs are not clipped here.
pub fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn smoothstep(low: f32, high: f32, v: f32) -> f32 {
    let t = ((v - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn min_channel([r, g, b]: [f32; 3]) -> f32 {
    r.min(g).min(b)
}

/// Reference for cs_extract_rc_scene. The emissive plane supplies coverage only.
/// The neighborhood average should be computed in linear light and encoded as sRGB.
pub fn extract_physical_emission(
    world_srgb: [f32; 3],
    light_srgb: [f32; 3],
    local_light_avg_srgb: [f32; 3],
    emissive_alpha: f32,
    wall_occ: f32,
) -> [f32; 3] {
    let surface = world_srgb.map(srgb_to_linear);
    let light = light_srgb.map(srgb_to_linear);
    let avg = local_light_avg_srgb.map(srgb_to_linear);
    let peak = light[0].max(light[1]).max(light[2]);
    let colored = smoothstep(0.1, 0.35, peak - min_channel(light)) * smoothstep(0.45, 1.0, peak);
    let open = 1.0 - smoothstep(0.4, 0.9, wall_occ);
    let neutral = min_channel(surface);
    std::array::from_fn(|i| {
        let lamp = (light[i] - avg[i] - 0.08).max(light[i] * colored * 0.7);
        let bleed = ((surface[i] - neutral) * light[i]).clamp(0.0, 1.0) * 0.06;
        let direct = surface[i] * emissive_alpha.clamp(0.0, 1.0);
        (direct + lamp + bleed).clamp(0.0, 1.0) * open
    })
}

/// Integrate a segment using the same opacity for absorption and emission.
/// Sigma is extinction per tile (four times peak emission in the cascade shader).
pub fn radiative_transfer_step(
    radiance: [f32; 3],
    transmittance: f32,
    emissive: [f32; 3],
    sigma: f32,
    step_tiles: f32,
    dist_tiles: f32,
) -> ([f32; 3], f32) {
    let t = transmittance.clamp(0.0, 1.0);
    let alpha = 1.0 - (-sigma.max(0.0) * step_tiles.max(0.0)).exp();
    let d = dist_tiles.max(0.0);
    let attenuation = 1.0 / (1.0 + 0.28 * d + 0.06 * d * d);
    let next_t = t * (1.0 - alpha);
    let next = std::array::from_fn(|i| {
        (radiance[i] + t * emissive[i].clamp(0.0, 1.0) * alpha * attenuation).clamp(0.0, 1.0)
    });
    (next, next_t)
}

/// Contact AO affects direct light. Bounced light requires nonzero surface albedo.
pub fn composite_radiance_pixel(
    base_srgb: [f32; 3],
    gi_linear: [f32; 3],
    wall_vis: f32,
    gi_intensity: f32,
    ao_strength: f32,
) -> [f32; 3] {
    let ao = 1.0 - 0.24 * (1.0 - smoothstep(0.15, 0.85, wall_vis)) * ao_strength.clamp(0.0, 1.0);
    let intensity = gi_intensity.clamp(0.0, 1.5);
    std::array::from_fn(|i| {
        let base = srgb_to_linear(base_srgb[i].clamp(0.0, 1.0));
        // Even an infinite HDR sample must not lift a black channel.
        if base == 0.0 {
            return 0.0;
        }
        let headroom = 1.0 - base;
        let bounce = base * gi_linear[i].max(0.0) * intensity * (0.25 + 0.75 * headroom);
        linear_to_srgb(base * ao + bounce.min(headroom))
    })
}

pub fn soft_shoulder_tonemap(linear_rgb: [f32; 3]) -> [f32; 3] {
    linear_rgb.map(|v| {
        let over = (v - 0.85).max(0.0);
        v.min(0.85) + over / (1.0 + over / 0.15)
    })
}

/// RGB bytes and angles match the DMRB light buffer. The Web tuple omits
/// zero flags. Preserve nonzero flags in the extended ten-field form.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "LightTuple", into = "LightTuple")]
pub struct VisibleLight {
    pub x_px: f32,
    pub y_px: f32,
    pub radius_px: f32,
    pub bulb_r: f32,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub flags: u8,
    pub dir_deg: i16,
    pub cone_half_deg: u16,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum LightTuple {
    Web(f32, f32, f32, f32, u8, u8, u8, i16, u16),
    Extended(f32, f32, f32, f32, u8, u8, u8, u8, i16, u16),
}

impl From<VisibleLight> for LightTuple {
    fn from(l: VisibleLight) -> Self {
        let VisibleLight {
            x_px,
            y_px,
            radius_px,
            bulb_r,
            r,
            g,
            b,
            flags,
            dir_deg,
            cone_half_deg,
        } = l;
        if flags == 0 {
            Self::Web(
                x_px,
                y_px,
                radius_px,
                bulb_r,
                r,
                g,
                b,
                dir_deg,
                cone_half_deg,
            )
        } else {
            Self::Extended(
                x_px,
                y_px,
                radius_px,
                bulb_r,
                r,
                g,
                b,
                flags,
                dir_deg,
                cone_half_deg,
            )
        }
    }
}

impl From<LightTuple> for VisibleLight {
    fn from(l: LightTuple) -> Self {
        let (x_px, y_px, radius_px, bulb_r, r, g, b, flags, dir_deg, cone_half_deg) = match l {
            LightTuple::Web(x, y, radius, bulb, r, g, b, dir, cone) => {
                (x, y, radius, bulb, r, g, b, 0, dir, cone)
            }
            LightTuple::Extended(x, y, radius, bulb, r, g, b, flags, dir, cone) => {
                (x, y, radius, bulb, r, g, b, flags, dir, cone)
            }
        };
        Self {
            x_px,
            y_px,
            radius_px,
            bulb_r,
            r,
            g,
            b,
            flags,
            dir_deg,
            cone_half_deg,
        }
    }
}

// Per-channel ceiling for the beam buffer, before dust modulation.
const MAX_SCATTER: f32 = 0.35;

/// Single scattering in linear light. There is no ambient visibility floor
/// behind a closed airlock. Apply the same ceiling when summing beams.
pub fn volumetric_beam_scatter(
    light_lin: [f32; 3],
    cone_weight: f32,
    radial_falloff: f32,
    ray_vis: f32,
    strength: f32,
) -> [f32; 3] {
    let unit = |v| finite_or(v, 0.).clamp(0., 1.);
    let weight = unit(ray_vis) * unit(cone_weight) * unit(radial_falloff) * unit(strength);
    if weight == 0. {
        return [0.; 3];
    }
    light_lin.map(|v| (finite_or(v, 0.) * weight).clamp(0., MAX_SCATTER))
}

/// The shaders reserve 28% for uniform air and modulate the remainder with
/// the dust texture. No additive term can light a fully occluded sample.
pub fn volumetric_dust_modulate(
    beam_lin: [f32; 3],
    dust_sample: f32,
    dust_density: f32,
) -> [f32; 3] {
    let density = finite_or(dust_density, default_dust_density()).clamp(0., 1.);
    let sample = finite_or(dust_sample, 0.).clamp(0., 1.);
    let weight = 0.28 + 0.72 * sample * density;
    beam_lin.map(|v| finite_or(v, 0.).clamp(0., MAX_SCATTER) * weight)
}

/// Carve only the occluded portion of authored linear light, including HDR.
pub fn carve_raytraced_shadow(
    authored_light_lin: [f32; 3],
    shadow_vis: f32,
    ambient_floor: f32,
) -> [f32; 3] {
    let floor = ambient_floor.clamp(0., 1.);
    let gain = floor + (1. - floor) * shadow_vis.clamp(0., 1.);
    authored_light_lin.map(|v| v * gain)
}

pub fn apply_emissive_protected_ao(local_ao: f32, emissive_alpha: f32) -> f32 {
    local_ao + (1. - local_ao) * emissive_alpha.clamp(0., 1.)
}

/// Each feedback channel has gain <= 0.45, even for HDR albedo. Thus a
/// unit impulse contributes at most sum(0.45^n) = 1 / 0.55 over all frames.
pub fn temporal_multibounce_emit(
    reproj_gi_lin: [f32; 3],
    albedo_lin: [f32; 3],
    bounce_factor: f32,
) -> [f32; 3] {
    let factor = bounce_factor.clamp(0., 0.45);
    std::array::from_fn(|i| {
        let gain = albedo_lin[i].clamp(0., 1.) * factor;
        if gain > 0. {
            reproj_gi_lin[i].max(0.) * gain
        } else {
            0.
        }
    })
}

/// Visibility at one SDF sample. Take the minimum along the shadow ray.
/// `ray_t` is the fraction of the distance from the receiver to the bulb,
/// so the projected cone radius grows from zero to `bulb_radius`.
pub fn cone_shadow_penumbra(sdf_dist: f32, ray_t: f32, bulb_radius: f32) -> f32 {
    if sdf_dist <= 0. {
        return 0.;
    }
    let radius = ray_t.max(0.) * bulb_radius.max(0.);
    (sdf_dist / radius.max(f32::MIN_POSITIVE)).min(1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volumetric_defaults_and_saved_overrides() {
        use GraphicsPreset::*;
        for preset in [Performance, Original, High, Ultra, Custom] {
            let save = serde_json::to_value(RenderSettings::default_for_preset(preset)).unwrap();
            let v: VolumetricSettings = serde_json::from_value(save).unwrap();
            assert_eq!(v.volumetric_beams, preset == Ultra);
            assert_eq!(v.dust_density, 0.35);
        }
        let disabled: VolumetricSettings = serde_json::from_str(
            r#"{"preset":"ultra","volumetric_beams":false,"dust_density":-1}"#,
        )
        .unwrap();
        assert!(!disabled.volumetric_beams);
        assert_eq!(disabled.dust_density, 0.);
        let enabled: VolumetricSettings =
            serde_json::from_str(r#"{"volumetricBeams":true,"dustDensity":5}"#).unwrap();
        assert!(enabled.volumetric_beams);
        assert_eq!(enabled.dust_density, 1.);
    }

    #[test]
    fn closed_airlock_blocks_beams_and_dust_exactly() {
        let beam = volumetric_beam_scatter([f32::MAX; 3], 1., 1., 0., 1.);
        assert_eq!(beam, [0.; 3]);
        assert_eq!(volumetric_dust_modulate(beam, 1., 1.), [0.; 3]);
        assert_eq!(volumetric_beam_scatter([1.; 3], 0., 1., 1., 1.), [0.; 3]);
        assert_eq!(volumetric_beam_scatter([1.; 3], 1., 0., 1., 1.), [0.; 3]);
    }

    #[test]
    fn hdr_beams_stay_bounded() {
        let bright = [f32::MAX, f32::MAX * 0.5, -1.];
        let beam = volumetric_beam_scatter(bright, 4., 3., 2., f32::MAX);
        assert_eq!(beam, [0.35, 0.35, 0.]);
        assert_eq!(
            volumetric_beam_scatter([1., 0.5, 0.], 0.5, 0.5, 0.5, 0.25),
            [0.03125, 0.015625, 0.]
        );
        let invalid = volumetric_beam_scatter([f32::NAN, f32::INFINITY, 1.], 1., 1., 1., 1.);
        assert!(invalid.iter().all(|v| (0.0..=0.35).contains(v)));
    }

    #[test]
    fn dust_preserves_uniform_air_and_cannot_amplify_beams() {
        let beam = [0.35, 0.2, 0.];
        assert_eq!(
            volumetric_dust_modulate(beam, 1., 0.),
            beam.map(|v| v * 0.28)
        );
        near(volumetric_dust_modulate(beam, 0.5, 1.)[0], 0.35 * 0.64);
        assert_eq!(volumetric_dust_modulate(beam, 9., 5.), beam);
    }

    #[test]
    fn compact_visible_light_roundtrip() {
        let web = serde_json::json!([12., -4., 80., 3., 255, 127, 0, -90, 45]);
        let light: VisibleLight = serde_json::from_value(web.clone()).unwrap();
        assert_eq!(light.flags, 0);
        assert_eq!(serde_json::to_value(light).unwrap(), web);
        let wire = serde_json::json!([12., -4., 80., 3., 255, 127, 0, 5, 90, 45]);
        let light: VisibleLight = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(light.flags, 5);
        assert_eq!(serde_json::to_value(light).unwrap(), wire);
    }

    #[test]
    fn shadow_cannot_white_out_authored_light_and_ao_respects_emission() {
        let light = [0., 0.25, 2.];
        for floor in [-1., 0., 0.2, 1., 9.] {
            for vis in [-1., 0., 0.5, 1., 2.] {
                let carved = carve_raytraced_shadow(light, vis, floor);
                assert!(carved
                    .iter()
                    .zip(light)
                    .all(|(&v, l)| (0.0..=l).contains(&v)));
            }
        }
        assert_eq!(carve_raytraced_shadow(light, 1., 0.2), light);
        assert_eq!(carve_raytraced_shadow(light, 0., 0.5), [0., 0.125, 1.]);
        near(apply_emissive_protected_ao(0.2, 0.5), 0.6);
        near(apply_emissive_protected_ao(0.2, 2.), 1.);
        near(apply_emissive_protected_ao(0.2, -1.), 0.2);
    }

    #[test]
    fn worst_case_feedback_converges_in_one_hundred_bounces() {
        let mut energy = [1.; 3];
        let mut sum = [1.0_f64; 3];
        for _ in 0..100 {
            energy = temporal_multibounce_emit(energy, [2., 0.5, 0.], 100.);
            for i in 0..3 {
                sum[i] += f64::from(energy[i]);
                assert!(sum[i] <= 1. / 0.55);
            }
        }
        near(sum[0] as f32, 1. / 0.55);
        near(sum[1] as f32, 1. / 0.775);
        assert_eq!(sum[2], 1.);
        assert!(energy[0] < 1e-30);
    }

    #[test]
    fn penumbra_is_crisp_at_contact_and_widens_with_distance() {
        assert_eq!(cone_shadow_penumbra(0., 0., 0.), 0.);
        assert_eq!(cone_shadow_penumbra(0.01, 0., 4.), 1.);
        assert_eq!(cone_shadow_penumbra(1., 0.5, 4.), 0.5);
        assert_eq!(cone_shadow_penumbra(1., 1., 4.), 0.25);
        assert_eq!(cone_shadow_penumbra(1., 1., 0.), 1.);
    }

    fn near(x: f32, y: f32) {
        assert!((x - y).abs() < 2e-6, "{x} != {y}");
    }

    #[test]
    fn legacy_aliases_use_the_named_baseline_before_overrides() {
        let s: RenderSettings = serde_json::from_str(
            r#"{"preset":"crisp_pixel","anti_aliasing":true,"map_scaling":"pixel"}"#,
        )
        .unwrap();
        assert_eq!(s.preset, GraphicsPreset::Original);
        assert_eq!(s.anti_aliasing, AntiAliasingMode::Smaa);
        assert_eq!(s.scaling_mode, MapScalingMode::Pixel);
        let s:RenderSettings=serde_json::from_str(r#"{"preset":"balanced","antiAliasing":false,"giIntensity":2,"resolutionScale":"125%"}"#).unwrap();
        assert_eq!(s.preset, GraphicsPreset::High);
        assert!(s.smooth_lighting);
        assert_eq!(s.bloom, BloomLevel::Subtle);
        assert_eq!(s.anti_aliasing, AntiAliasingMode::Off);
        assert_eq!((s.gi_intensity, s.resolution_scale), (1.5, 1.25));
        assert_eq!(serde_json::to_string(&s.preset).unwrap(), r#""high""#);
        assert!(serde_json::from_str::<AntiAliasingMode>("1").is_err());
    }

    #[test]
    fn named_presets_round_trip_and_custom_keeps_overrides() {
        use GraphicsPreset::*;
        for preset in [Performance, Original, High, Ultra, Custom] {
            let s = RenderSettings::default_for_preset(preset);
            assert_eq!(s.gi_intensity, 0.7);
            assert_eq!(s.radiance_cascades, preset == Ultra);
            assert_eq!(s.reduce_plane_filters, preset == Performance);
            assert_eq!(s.smooth_lighting, matches!(preset, High | Ultra));
            assert_eq!(
                serde_json::from_str::<RenderSettings>(&serde_json::to_string(&s).unwrap())
                    .unwrap(),
                s
            );
            let mut applied = RenderSettings::default();
            applied.apply_preset(preset);
            assert_eq!(applied, s);
        }
        let mut s = RenderSettings {
            gi_intensity: -2.0,
            resolution_scale: 4.0,
            sharpening: 4.0,
            ..Default::default()
        };
        s.sanitize_clamped();
        assert_eq!(
            (s.gi_intensity, s.resolution_scale, s.sharpening),
            (0.0, 2.0, 1.0)
        );
        s.apply_preset(Custom);
        assert_eq!(s.sharpening, 1.0);
        s.gi_intensity = f32::NAN;
        s.resolution_scale = f32::INFINITY;
        s.sharpening = f32::NEG_INFINITY;
        s.sanitize_clamped();
        assert_eq!(
            (s.gi_intensity, s.resolution_scale, s.sharpening),
            (0.7, 1.0, 0.0)
        );
    }

    #[test]
    fn iec_breakpoints_and_all_byte_values() {
        assert_eq!(srgb_to_linear(0.04045), 0.04045 / 12.92);
        assert_eq!(linear_to_srgb(0.0031308), 0.0031308 * 12.92);
        near(srgb_to_linear(0.5), 0.21404114);
        for b in 0..=255 {
            let v = b as f32 / 255.;
            near(linear_to_srgb(srgb_to_linear(v)), v);
        }
    }

    #[test]
    fn neutral_floor_never_emits_and_black_never_lifts() {
        assert_eq!(
            composite_radiance_pixel([0.; 3], [f32::INFINITY; 3], 0., 1.5, 1.),
            [0.; 3]
        );
        for b in 0..=255 {
            let v = b as f32 / 255.;
            for light in [[1.; 3], [v; 3]] {
                assert_eq!(
                    extract_physical_emission([v; 3], light, light, 0., 0.),
                    [0.; 3]
                );
            }
            for intensity in [0., 0.7, 1.5, 10.] {
                for strength in [0., 0.5, 1.] {
                    assert_eq!(
                        composite_radiance_pixel(
                            [0.; 3],
                            [v, 1., f32::MAX],
                            v,
                            intensity,
                            strength
                        ),
                        [0.; 3]
                    );
                }
            }
        }
    }

    #[test]
    fn emission_uses_mask_color_contrast_and_only_chromatic_bleed() {
        let w = [0.4, 0.8, 0.2];
        assert_eq!(
            extract_physical_emission(w, [0.; 3], [0.; 3], 0.5, 0.),
            w.map(|c| srgb_to_linear(c) * 0.5)
        );
        assert_eq!(
            extract_physical_emission(w, [1.; 3], [0.; 3], 1., 1.),
            [0.; 3]
        );
        let red = [1., 0., 0.];
        assert_eq!(
            extract_physical_emission(red, [1.; 3], [1.; 3], 0., 0.),
            [0.06, 0., 0.]
        );
        assert_eq!(
            extract_physical_emission([0.; 3], red, red, 0., 0.),
            [0.7, 0., 0.]
        );
        near(
            extract_physical_emission([0.; 3], [1.; 3], [0.; 3], 0., 0.)[0],
            0.92,
        );
    }

    #[test]
    fn beer_lambert_uses_remaining_energy_once_per_segment() {
        for sigma in [0., 0.01, 1., 4., 100.] {
            let (mut r, mut t) = ([0.; 3], 1.);
            for _ in 0..4096 {
                let prev = t;
                (r, t) = radiative_transfer_step(r, t, [1., 0.5, 0.], sigma, 0.125, 0.);
                let alpha = 1.0 - (-sigma * 0.125).exp();
                assert_eq!(t, prev * (1.0 - alpha));
                assert!((0.0..=prev).contains(&t));
                assert!(r.into_iter().all(|v| (0.0..=1.0).contains(&v)));
                assert!((r[0] + t - 1.0).abs() < 0.00005);
                near(r[1], r[0] * 0.5);
                assert_eq!(r[2], 0.);
            }
        }
        let (r, t) = radiative_transfer_step([0.; 3], 1., [1.; 3], 1., 1., 2.);
        near(r[0], (1. - t) / 1.8);
    }

    #[test]
    fn ao_headroom_and_shoulder_in_linear_space() {
        let base = [linear_to_srgb(0.5); 3];
        let lin = |gi, vis, strength| {
            srgb_to_linear(composite_radiance_pixel(base, [gi; 3], vis, 1., strength)[0])
        };
        near(lin(0., 0., 1.), 0.38);
        near(lin(0., 0., 0.), 0.5);
        near(lin(1., 1., 1.), 0.8125);
        near(lin(20., 1., 1.), 1.);
        assert_eq!(soft_shoulder_tonemap([0., 0.45, 0.85]), [0., 0.45, 0.85]);
        let [a, b, c] = soft_shoulder_tonemap([0.86, 1., 100.]);
        near(b, 0.925);
        assert!(0.85 < a && a < b && b < c && c < 1.);
    }
}
