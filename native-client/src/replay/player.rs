use super::archive::{Archive, POV_SINGLE_VIEW, ReplayAreaMeta, ReplayZLevelMeta, Result};
use crate::protocol::{DecodedView, SessionEvent, StatPanel, ViewAppearances, decode_dmrb_frame};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

const PLANE_MASTER_FLAG: u32 = 128;
const BLEND_DEFAULT: u8 = 1;
const BLEND_ADD: u8 = 2;
const BLEND_MULTIPLY: u8 = 4;
const REPLAY_LIGHT_MASTER_ID_BASE: u64 = 0x7FFF_0000;
const REPLAY_OLIGHT_MASTER_ID_BASE: u64 = 0x7FFF_1000;
const REPLAY_PLATE_MASTER_ID_BASE: u64 = 0x7FFF_2000;
const REPLAY_RELAY_ID_BASE: u64 = 0x7FFF_3000;
const REPLAY_MASK_MASTER_ID_BASE: u64 = 0x7FFF_4000;
const REPLAY_EMISSIVE_MASTER_ID_BASE: u64 = 0x7FFF_5000;
const MAX_REPLAY_CHAT: usize = 500;
const MAX_MINIMAP_DIM: i32 = 1024;
const MAX_MINIMAP_CELLS: usize = 1_048_576;

const EM_MASK_MATRIX: [f64; 20] = [
    0.0,
    0.0,
    0.0,
    1.0 / 3.0,
    0.0,
    0.0,
    0.0,
    1.0 / 3.0,
    0.0,
    0.0,
    0.0,
    1.0 / 3.0,
    0.0,
    0.0,
    0.0,
    0.0,
    1.0,
    1.0,
    1.0,
    0.0,
];

const EM_RELAY_COLOR: [f64; 20] = [
    1.0, 1.0, 1.0, 0.0,
    1.0, 1.0, 1.0, 0.0,
    0.0, 0.0, 0.0, 0.0,
    0.0, 0.0, 0.0, 1.0,
    0.0, 0.0, 0.0, 0.0,
];

const STANDARD_AMBIENT_FLOOR: f64 = 0.28;
const NIGHTVISION_AMBIENT_FLOOR: f64 = 0.48;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReplayLightingMode {
    #[default]
    Standard,
    Nightvision,
    Fullbright,
}

impl ReplayLightingMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Nightvision => "nightvision",
            Self::Fullbright => "fullbright",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "standard" => Some(Self::Standard),
            "nightvision" => Some(Self::Nightvision),
            "fullbright" => Some(Self::Fullbright),
            _ => None,
        }
    }

    fn cutoff_floor(self) -> Option<f64> {
        match self {
            Self::Standard => Some(STANDARD_AMBIENT_FLOOR),
            Self::Nightvision => Some(NIGHTVISION_AMBIENT_FLOOR),
            Self::Fullbright => None,
        }
    }
}

#[derive(Default, Clone, PartialEq, Eq)]
struct PlaneHints {
    lighting: BTreeSet<i32>,
    overlay_lighting: BTreeSet<i32>,
    emissive: BTreeSet<i32>,
    masks: BTreeSet<i32>,
    additive: BTreeSet<i32>,
    used: BTreeSet<i32>,
}

impl PlaneHints {
    fn total_len(&self) -> usize {
        self.lighting.len()
            + self.overlay_lighting.len()
            + self.emissive.len()
            + self.masks.len()
            + self.additive.len()
            + self.used.len()
    }

    fn merge_from(&mut self, other: &PlaneHints) {
        self.lighting.extend(other.lighting.iter().copied());
        self.overlay_lighting
            .extend(other.overlay_lighting.iter().copied());
        self.emissive.extend(other.emissive.iter().copied());
        self.masks.extend(other.masks.iter().copied());
        self.additive.extend(other.additive.iter().copied());
        self.used.extend(other.used.iter().copied());
    }
}

fn is_base_world_plane(p: i32) -> bool {
    (-25..=0).contains(&p)
}

fn is_lighting_overlay_icon(icon: &str) -> bool {
    let lower = icon.to_ascii_lowercase().replace('\\', "/");
    if lower.contains("icons/obj/") || lower.contains("/obj/lighting_overlay") {
        return false;
    }
    lower.contains("lighting_object") || lower.contains("effects/lighting_overlay")
}

fn is_aux_lighting_icon(icon: &str) -> bool {
    let lower = icon.to_ascii_lowercase();
    lower.contains("alphacolors") || lower.contains("lava_mask") || lower.contains("starlight")
}

fn is_overlay_lighting_icon(icon: &str) -> bool {
    let lower = icon.to_ascii_lowercase();
    lower.contains("light_overlays") || lower.contains("overlay_light")
}

fn is_tg_emissive_plane(p: i32) -> bool {
    p == -46 || (p < 0 && (-46 - p) % 107 == 0)
}

fn has_emissive_color_matrix(obj: &serde_json::Map<String, Value>) -> bool {
    let Some(arr) = obj.get("c").and_then(Value::as_array) else {
        return false;
    };
    if arr.len() != 20 {
        return false;
    }
    let mut nums = [0.0f64; 20];
    for (dst, item) in nums.iter_mut().zip(arr.iter()) {
        let Some(n) = item.as_f64().filter(|n| n.is_finite()) else {
            return false;
        };
        *dst = n;
    }
    // TG's EMISSIVE_COLOR / EM_BLOCK_COLOR matrices zero all RGB input rows, preserve alpha (m[15]=1),
    // and set RGB constants in [0, 1] with alpha offset 0.
    nums[0..15].iter().all(|v| v.abs() < 1e-4)
        && (nums[15] - 1.0).abs() < 1e-4
        && nums[19].abs() < 1e-4
        && nums[16..19].iter().all(|&v| (-1e-4..=1.0001).contains(&v))
}

fn is_genuine_mask_icon(icon: &str) -> bool {
    let lower = icon.to_ascii_lowercase().replace('\\', "/");
    if lower.contains("icons/obj/clothing/") {
        return false;
    }
    lower.contains("gravity_pulse")
        || lower.contains("displace")
        || lower.contains("shadow_mask")
        || lower.contains("weather_mask")
        || lower.contains("specular_mask")
        || lower.contains("alphamask")
}

fn scan_app_planes(
    app: &Value,
    hints: &mut PlaneHints,
    inherited_plane: Option<i32>,
    depth: usize,
) {
    if depth > 8 {
        return;
    }
    let Some(obj) = app.as_object() else {
        return;
    };
    let own_plane = obj
        .get("p")
        .and_then(|v| v.as_f64().filter(|n| n.is_finite()).map(|n| n.trunc() as i32))
        .filter(|&p| p != -32767);
    let eff_plane = own_plane.or(inherited_plane);
    if let Some(p) = eff_plane {
        if hints.used.len() < 256 {
            hints.used.insert(p);
        }
        let icon = obj.get("i").and_then(Value::as_str).unwrap_or("");
        let blend = obj.get("b").and_then(Value::as_f64).map(|n| n as i32);
        if blend == Some(2) && hints.additive.len() < 64 {
            hints.additive.insert(p);
        }
        if is_tg_emissive_plane(p)
            || (p <= -20 && has_emissive_color_matrix(obj))
            || (p < -6 && icon.to_ascii_lowercase().contains("emissive"))
        {
            if hints.emissive.len() < 32 {
                hints.emissive.insert(p);
            }
        } else if own_plane.is_some()
            && !is_base_world_plane(p)
            && (is_lighting_overlay_icon(icon)
                || (p > 0 && blend == Some(2) && is_aux_lighting_icon(icon)))
        {
            if hints.lighting.len() < 32 {
                hints.lighting.insert(p);
            }
        } else if is_overlay_lighting_icon(icon) {
            if hints.overlay_lighting.len() < 32 {
                hints.overlay_lighting.insert(p);
            }
        } else if ((-55..=-40).contains(&p)
            || (p < -55 && ((-45 - p) % 107 == 0 || is_genuine_mask_icon(icon))))
            && hints.masks.len() < 32
        {
            hints.masks.insert(p);
        }
    }
    for key in ["o", "u"] {
        if let Some(arr) = obj.get(key).and_then(Value::as_array) {
            for child in arr {
                scan_app_planes(child, hints, eff_plane, depth + 1);
            }
        }
    }
}

fn scan_atom_row_planes(row: &Value, hints: &mut PlaneHints) {
    let loc_plane = row
        .get(11)
        .and_then(|v| v.as_f64().filter(|n| n.is_finite()).map(|n| n.trunc() as i32))
        .filter(|&p| p != -32767);
    if let Some(app) = row.get(5) {
        scan_app_planes(app, hints, loc_plane, 0);
    }
}

fn ambient_cutoff_filters(r: f64) -> Vec<Value> {
    if r <= 0.0 {
        return Vec::new();
    }
    vec![
        json!({
            "type": "color",
            "color": [
                1.0, 0.0, 0.0, 0.0,
                0.0, 1.0, 0.0, 0.0,
                0.0, 0.0, 1.0, 0.0,
                0.0, 0.0, 0.0, 1.0,
                -r, -r, -r, 0.0
            ]
        }),
        json!({
            "type": "color",
            "color": [
                1.0, 0.0, 0.0, 0.0,
                0.0, 1.0, 0.0, 0.0,
                0.0, 0.0, 1.0, 0.0,
                0.0, 0.0, 0.0, 1.0,
                r, r, r, 0.0
            ]
        }),
    ]
}

fn build_lighting_filters(lighting_mode: ReplayLightingMode, has_emissive: bool) -> Vec<Value> {
    let Some(r) = lighting_mode.cutoff_floor() else {
        return Vec::new();
    };
    let mut filters = ambient_cutoff_filters(r);
    if has_emissive {
        filters.push(json!({
            "type": "alpha",
            "render_source": "*RENDER_PLANE_EMISSIVE",
            "flags": 1
        }));
    }
    filters
}

fn apply_lighting_mode_to_screen_masters(screen: &mut [Value], lighting_mode: ReplayLightingMode) {
    if lighting_mode == ReplayLightingMode::Standard {
        return;
    }
    for row in screen.iter_mut() {
        let Some(app) = row.get_mut(3).and_then(Value::as_object_mut) else {
            continue;
        };
        let is_master = app
            .get("f")
            .and_then(Value::as_u64)
            .is_some_and(|f| (f & u64::from(PLANE_MASTER_FLAG)) != 0);
        if !is_master {
            continue;
        }
        let is_multiply = app.get("b").and_then(Value::as_u64) == Some(u64::from(BLEND_MULTIPLY));
        let is_lighting_rt = app.get("rt").and_then(Value::as_str) == Some("lighting_plane");
        let has_emissive_alpha = app
            .get("filters")
            .and_then(Value::as_array)
            .is_some_and(|filters| {
                filters.iter().any(|f| {
                    f.get("type").and_then(Value::as_str) == Some("alpha")
                        && f.get("render_source")
                            .and_then(Value::as_str)
                            .is_some_and(|rs| rs.contains("RENDER_PLANE_EMISSIVE"))
                })
            });
        let is_light_plate = is_multiply || is_lighting_rt || has_emissive_alpha;
        if !is_light_plate {
            continue;
        }
        match lighting_mode {
            ReplayLightingMode::Standard => {}
            ReplayLightingMode::Fullbright => {
                app.insert("a".into(), json!(0));
            }
            ReplayLightingMode::Nightvision => {
                let mut existing = app
                    .get("filters")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let cutoff = ambient_cutoff_filters(NIGHTVISION_AMBIENT_FLOOR);
                let alpha_idx = existing
                    .iter()
                    .position(|f| f.get("type").and_then(Value::as_str) == Some("alpha"));
                if let Some(idx) = alpha_idx {
                    existing.splice(idx..idx, cutoff);
                } else {
                    existing.extend(cutoff);
                }
                app.insert("filters".into(), Value::Array(existing));
            }
        }
    }
}

fn synthesize_replay_plane_masters(
    atoms: &[Value],
    known: &PlaneHints,
    lighting_mode: ReplayLightingMode,
) -> Vec<Value> {
    let mut hints = known.clone();
    for row in atoms {
        scan_atom_row_planes(row, &mut hints);
    }
    let lighting_snapshot: Vec<i32> = hints.lighting.iter().copied().collect();
    for lp in lighting_snapshot {
        let candidate = lp.saturating_add(1);
        if !is_base_world_plane(candidate)
            && !hints.lighting.contains(&candidate)
            && hints.additive.contains(&candidate)
            && hints.overlay_lighting.len() < 32
        {
            hints.overlay_lighting.insert(candidate);
        }
    }
    hints.overlay_lighting.retain(|p| !hints.lighting.contains(p));
    hints
        .emissive
        .retain(|p| !hints.lighting.contains(p) && !hints.overlay_lighting.contains(p));
    hints.masks.retain(|p| {
        !hints.lighting.contains(p)
            && !hints.overlay_lighting.contains(p)
            && !hints.emissive.contains(p)
    });

    let mut occupied = hints.used.clone();
    occupied.extend(hints.lighting.iter().copied());
    occupied.extend(hints.overlay_lighting.iter().copied());
    occupied.extend(hints.emissive.iter().copied());
    occupied.extend(hints.masks.iter().copied());

    let mut paired: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
    let mut unpaired_overlays: Vec<i32> = Vec::new();
    if !hints.lighting.is_empty() {
        for &op in &hints.overlay_lighting {
            let prev = op.saturating_sub(1);
            let target_lp = if hints.lighting.contains(&prev) {
                prev
            } else if let Some(&lp) = hints.lighting.range(..op).next_back() {
                lp
            } else {
                *hints.lighting.iter().next().unwrap()
            };
            paired.entry(target_lp).or_default().push(op);
        }
    } else {
        unpaired_overlays.extend(hints.overlay_lighting.iter().copied());
    }

    let mut screen = Vec::new();
    let mut light_seq = 0u64;
    let mut olight_seq = 0u64;
    let mut plate_seq = 0u64;
    let mut relay_seq = 0u64;
    let mut mask_seq = 0u64;
    let mut emissive_seq = 0u64;

    let fullbright = lighting_mode == ReplayLightingMode::Fullbright;
    let has_emissive = !hints.emissive.is_empty();
    let emit_emissive_plate = has_emissive && !fullbright && !hints.lighting.is_empty();
    if has_emissive {
        let mut em_rts = Vec::with_capacity(hints.emissive.len());
        for &ep in &hints.emissive {
            let em_rt = format!("*replay_emissive_src_{ep}");
            emissive_seq += 1;
            screen.push(json!([
                REPLAY_EMISSIVE_MASTER_ID_BASE + emissive_seq,
                "CENTER,CENTER",
                "replay_emissive_master",
                {"p": ep, "f": PLANE_MASTER_FLAG, "m": 0, "l": 0, "rt": em_rt}
            ]));
            em_rts.push(em_rt);
        }

        if emit_emissive_plate {
            let mut emissive_plate_plane = hints.emissive.iter().next().unwrap().saturating_sub(1);
            while occupied.contains(&emissive_plate_plane) {
                emissive_plate_plane = emissive_plate_plane.saturating_sub(1);
            }
            occupied.insert(emissive_plate_plane);

            emissive_seq += 1;
            screen.push(json!([
                REPLAY_EMISSIVE_MASTER_ID_BASE + emissive_seq,
                "CENTER,CENTER",
                "replay_emissive_plate",
                {
                    "p": emissive_plate_plane,
                    "f": PLANE_MASTER_FLAG,
                    "m": 0,
                    "l": 0,
                    "rt": "*RENDER_PLANE_EMISSIVE",
                    "c": EM_MASK_MATRIX
                }
            ]));

            for (idx, em_rt) in em_rts.into_iter().enumerate() {
                relay_seq += 1;
                screen.push(json!([
                    REPLAY_RELAY_ID_BASE + relay_seq,
                    "1,1",
                    "replay_emissive_relay",
                    {
                        "p": emissive_plate_plane,
                        "rs": em_rt,
                        "b": BLEND_DEFAULT,
                        "l": 1 + idx as i32,
                        "m": 0,
                        "c": EM_RELAY_COLOR
                    }
                ]));
            }
        }
    }

    let lighting_filters = build_lighting_filters(lighting_mode, emit_emissive_plate);

    for &lp in &hints.lighting {
        if let Some(ops) = paired.get(&lp) {
            let max_plane = ops.iter().copied().fold(lp, i32::max);
            let mut plate_plane = max_plane.saturating_add(1);
            while occupied.contains(&plate_plane) {
                plate_plane = plate_plane.saturating_add(1);
            }
            occupied.insert(plate_plane);

            let light_rt = format!("*replay_light_{lp}");
            light_seq += 1;
            screen.push(json!([
                REPLAY_LIGHT_MASTER_ID_BASE + light_seq,
                "CENTER,CENTER",
                "replay_lighting_master",
                {"p": lp, "f": PLANE_MASTER_FLAG, "m": 0, "l": 0, "rt": light_rt}
            ]));

            let mut olight_rts = Vec::with_capacity(ops.len());
            for &op in ops {
                let olight_rt = format!("*replay_olight_{op}");
                olight_seq += 1;
                screen.push(json!([
                    REPLAY_OLIGHT_MASTER_ID_BASE + olight_seq,
                    "CENTER,CENTER",
                    "replay_olight_master",
                    {"p": op, "f": PLANE_MASTER_FLAG, "m": 0, "l": 0, "rt": olight_rt}
                ]));
                olight_rts.push(olight_rt);
            }

            plate_seq += 1;
            let mut plate_app = json!({
                "p": plate_plane,
                "f": PLANE_MASTER_FLAG,
                "b": BLEND_MULTIPLY,
                "m": 0,
                "l": 0
            });
            if fullbright {
                plate_app["a"] = json!(0);
            } else if !lighting_filters.is_empty() {
                plate_app["filters"] = Value::Array(lighting_filters.clone());
            }
            screen.push(json!([
                REPLAY_PLATE_MASTER_ID_BASE + plate_seq,
                "CENTER,CENTER",
                "replay_lighting_plate",
                plate_app
            ]));

            relay_seq += 1;
            screen.push(json!([
                REPLAY_RELAY_ID_BASE + relay_seq,
                "1,1",
                "replay_light_relay",
                {"p": plate_plane, "rs": light_rt, "b": BLEND_DEFAULT, "l": 1, "m": 0}
            ]));

            for (idx, olight_rt) in olight_rts.into_iter().enumerate() {
                relay_seq += 1;
                screen.push(json!([
                    REPLAY_RELAY_ID_BASE + relay_seq,
                    "1,1",
                    "replay_olight_relay",
                    {"p": plate_plane, "rs": olight_rt, "b": BLEND_ADD, "l": 2 + idx as i32, "m": 0}
                ]));
            }
        } else {
            light_seq += 1;
            let mut light_app = json!({
                "p": lp,
                "f": PLANE_MASTER_FLAG,
                "b": BLEND_MULTIPLY,
                "m": 0,
                "l": 0
            });
            if fullbright {
                light_app["a"] = json!(0);
            } else if !lighting_filters.is_empty() {
                light_app["filters"] = Value::Array(lighting_filters.clone());
            }
            screen.push(json!([
                REPLAY_LIGHT_MASTER_ID_BASE + light_seq,
                "CENTER,CENTER",
                "replay_lighting_master",
                light_app
            ]));
        }
    }

    for op in unpaired_overlays {
        olight_seq += 1;
        screen.push(json!([
            REPLAY_OLIGHT_MASTER_ID_BASE + olight_seq,
            "CENTER,CENTER",
            "replay_hidden_olight_master",
            {"p": op, "f": PLANE_MASTER_FLAG, "m": 0, "l": 0, "rt": format!("*replay_hidden_olight_{op}")}
        ]));
    }

    for &plane in &hints.masks {
        mask_seq += 1;
        screen.push(json!([
            REPLAY_MASK_MASTER_ID_BASE + mask_seq,
            "CENTER,CENTER",
            "replay_mask_master",
            {"p": plane, "f": PLANE_MASTER_FLAG, "m": 0, "l": 0, "rt": format!("*replay_hidden_{plane}")}
        ]));
    }

    screen
}

// ============================================================================
// Minimap Terrain Classifier & Z-Level Decoder
// ============================================================================

const TERRAIN_EMPTY: u8 = 0;
const TERRAIN_FLOOR: u8 = 1;
const TERRAIN_PLATING: u8 = 2;
const TERRAIN_LAVALAND: u8 = 3;
const TERRAIN_WALL: u8 = 4;
const TERRAIN_RWALL: u8 = 5;
const TERRAIN_ROCK: u8 = 6;
const TERRAIN_DOOR: u8 = 7;
const TERRAIN_WINDOW: u8 = 8;
const TERRAIN_LAVA: u8 = 9;
const TERRAIN_WATER_CHASM: u8 = 10;
const TERRAIN_STRUCTURE: u8 = 11;

fn terrain_priority(class: u8) -> u8 {
    match class {
        TERRAIN_EMPTY => 0,
        TERRAIN_FLOOR | TERRAIN_PLATING | TERRAIN_LAVALAND => 1,
        TERRAIN_LAVA | TERRAIN_WATER_CHASM => 2,
        TERRAIN_STRUCTURE => 3,
        TERRAIN_WINDOW => 4,
        TERRAIN_DOOR => 5,
        TERRAIN_WALL | TERRAIN_ROCK => 6,
        TERRAIN_RWALL => 7,
        _ => 0,
    }
}

fn json_truthy(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        _ => false,
    }
}

fn classify_replay_atom_terrain(row: &Value) -> u8 {
    let rank = row.get(3).and_then(Value::as_u64).unwrap_or(1);
    if rank >= 2 {
        // Mobs are rendered separately from `status.mobs`, never baked into static terrain.
        return TERRAIN_EMPTY;
    }
    let name = row
        .get(4)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let app = row.get(5).and_then(Value::as_object);
    let icon = app
        .and_then(|a| a.get("i"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let state = app
        .and_then(|a| a.get("s"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let plane = app
        .and_then(|a| a.get("p"))
        .and_then(Value::as_f64)
        .map(|n| n.trunc() as i32);
    if app
        .and_then(|a| a.get("a"))
        .and_then(Value::as_f64)
        .is_some_and(|a| a <= 0.0)
    {
        return TERRAIN_EMPTY;
    }
    if is_lighting_overlay_icon(&icon)
        || is_overlay_lighting_icon(&icon)
        || plane.is_some_and(is_tg_emissive_plane)
    {
        return TERRAIN_EMPTY;
    }
    let dense = json_truthy(app.and_then(|a| a.get("density")));
    let opaque = json_truthy(app.and_then(|a| a.get("opacity")));
    let surface = json_truthy(app.and_then(|a| a.get("surface")));

    if rank == 0 {
        if name.contains("lava")
            || name.contains("magma")
            || icon.contains("lava")
            || state.contains("lava")
        {
            return TERRAIN_LAVA;
        }
        if name.contains("chasm")
            || name.contains("abyss")
            || name.contains("water")
            || name.contains("ocean")
            || name.contains("river")
            || icon.contains("chasm")
            || icon.contains("water")
            || state.contains("chasm")
            || state.contains("abyss")
            || state.contains("water")
        {
            return TERRAIN_WATER_CHASM;
        }
        if (icon.contains("space.dmi") && !icon.contains("transit") && !state.contains("transit"))
            || ((name == "space" || name == "open space" || name == "openspace") && !dense)
        {
            return TERRAIN_EMPTY;
        }
        if icon.contains("reinforced")
            || icon.contains("indestructible")
            || icon.contains("plastitanium")
            || icon.contains("titanium")
            || icon.contains("vault")
            || icon.contains("r_wall")
            || icon.contains("rwall")
            || state.starts_with("rwall")
            || state.starts_with("r_wall")
            || ((name.contains("reinforced")
                || name.contains("indestructible")
                || name.contains("plastitanium")
                || name.contains("vault")
                || name.contains("r-wall")
                || name.contains("rwall"))
                && (name.contains("wall") || icon.contains("wall") || dense))
        {
            return TERRAIN_RWALL;
        }
        if (icon.contains("mineral")
            || icon.contains("asteroid")
            || (icon.contains("mining") && (dense || opaque))
            || (icon.contains("rock") && (dense || opaque)))
            || ((name.contains("asteroid")
                || name.contains("mineral")
                || name.contains("rock")
                || name.contains("mountain")
                || name.contains("cliff"))
                && (dense || opaque || icon.contains("wall") || icon.contains("rock") || icon.contains("mining")))
        {
            return TERRAIN_ROCK;
        }
        if icon.contains("/walls/")
            || icon.contains("walls.dmi")
            || icon.contains("wall.dmi")
            || name.contains("wall")
            || name.contains("bulkhead")
            || name.contains("hull")
            || (dense && opaque)
        {
            return TERRAIN_WALL;
        }
        if icon.contains("lavaland")
            || icon.contains("mining")
            || icon.contains("sand")
            || icon.contains("desert")
            || icon.contains("snow")
            || icon.contains("grass")
            || icon.contains("dirt")
            || icon.contains("wasteland")
            || name.contains("basalt")
            || name.contains("ash")
            || name.contains("sand")
            || name.contains("dirt")
            || name.contains("grass")
            || name.contains("snow")
            || name.contains("asteroid")
            || name.contains("lavaland")
            || name.contains("wasteland")
            || state.contains("basalt")
            || state.contains("ash")
            || state.contains("sand")
        {
            return TERRAIN_LAVALAND;
        }
        if name.contains("plating")
            || name.contains("catwalk")
            || name.contains("lattice")
            || state.contains("plating")
            || state.contains("catwalk")
            || state.contains("lattice")
        {
            return TERRAIN_PLATING;
        }
        return TERRAIN_FLOOR;
    }

    // rank == 1 (obj / movable)
    if icon.contains("/doors/")
        || icon.contains("airlock")
        || icon.contains("blastdoor")
        || icon.contains("firedoor")
        || icon.contains("poddoor")
        || icon.contains("windoor")
        || name.contains("airlock")
        || name.contains("door")
        || name.contains("firelock")
        || name.contains("shutter")
        || name.contains("windoor")
    {
        return TERRAIN_DOOR;
    }
    if icon.contains("window")
        || icon.contains("grille")
        || name.contains("window")
        || name.contains("grille")
    {
        return TERRAIN_WINDOW;
    }
    if name.contains("catwalk")
        || name.contains("lattice")
        || state.contains("catwalk")
        || state.contains("lattice")
    {
        return TERRAIN_PLATING;
    }
    if surface || dense {
        return TERRAIN_STRUCTURE;
    }
    TERRAIN_EMPTY
}

#[derive(Clone)]
struct CachedMinimap {
    z: i32,
    max_x: i32,
    max_y: i32,
    rev: u64,
    recorded: bool,
    checked_base: bool,
    grid: Vec<u8>,
    grid_b64: String,
}

impl CachedMinimap {
    fn to_json(&self) -> Value {
        json!({
            "z": self.z,
            "max_x": self.max_x,
            "max_y": self.max_y,
            "rev": self.rev,
            "recorded": self.recorded,
            "grid_b64": self.grid_b64,
        })
    }
}

fn rasterize_chunk_minimap_cells(rows: &[Value], max_x: i32, max_y: i32) -> Vec<(u16, u16, u8)> {
    let mut best: HashMap<(u16, u16), u8> = HashMap::new();
    for row in rows {
        let Some(x) = row.get(1).and_then(Value::as_i64).map(|n| n as i32) else {
            continue;
        };
        let Some(y) = row.get(2).and_then(Value::as_i64).map(|n| n as i32) else {
            continue;
        };
        if x < 1 || x > max_x || y < 1 || y > max_y {
            continue;
        }
        let cls = classify_replay_atom_terrain(row);
        if cls == TERRAIN_EMPTY {
            continue;
        }
        let k = (x as u16, y as u16);
        best.entry(k)
            .and_modify(|cur| {
                if terrain_priority(cls) > terrain_priority(*cur) {
                    *cur = cls;
                }
            })
            .or_insert(cls);
    }
    best.into_iter().map(|((x, y), cls)| (x, y, cls)).collect()
}

fn blit_chunk_minimap_cells(grid: &mut [u8], max_x: i32, max_y: i32, cells: &[(u16, u16, u8)]) {
    for &(x, y, cls) in cells {
        let gx = i32::from(x);
        let gy = i32::from(y);
        if gx < 1 || gx > max_x || gy < 1 || gy > max_y {
            continue;
        }
        let dst_idx = ((gy - 1) * max_x + (gx - 1)) as usize;
        if terrain_priority(cls) > terrain_priority(grid[dst_idx]) {
            grid[dst_idx] = cls;
        }
    }
}

fn parse_statpanels(v: &Value) -> Option<(Option<String>, Vec<StatPanel>)> {
    let arr = v.get("panels")?.as_array()?;
    let active = v.get("active").and_then(Value::as_str).map(str::to_owned);
    let mut panels = Vec::new();
    for p in arr {
        let name = p
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Status")
            .to_owned();
        let mut lines = Vec::new();
        for row in p.get("lines").and_then(Value::as_array).into_iter().flatten() {
            if let Some(a) = row.as_array() {
                let k = a.first().and_then(Value::as_str).unwrap_or("").to_owned();
                let val = a.get(1).and_then(Value::as_str).unwrap_or("").to_owned();
                let id = a.get(2).and_then(Value::as_u64);
                lines.push((k, val, id));
            }
        }
        panels.push(StatPanel { name, lines });
    }
    (!panels.is_empty()).then_some((active, panels))
}

pub const SPEEDS: [f64; 6] = [0.25, 0.5, 1., 2., 4., 8.];
fn items(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten().filter(|e| {
        e.get("admin").is_none_or(|a| a != true)
            && e.get("vis")
                .is_none_or(|v| v.is_null() || v == 0 || v == "public")
    })
}
fn coord(v: &Value) -> Result<i32> {
    let n = v.as_i64().ok_or("Missing coordinate")?;
    if n.abs_diff(0) > 10_000_000 {
        return Err("Invalid coordinate".into());
    }
    Ok(n as i32)
}

/// Identifies hidden underfloor pipes/cables serialized by older server replays before
/// invisibility filtering (`invisibility = INVISIBILITY_MAXIMUM (100)`, `alpha = 128`,
/// `plane <= -5`). Exposed pipes/vents use full alpha (255 / omitted) and stay visible.
pub(crate) fn is_hidden_underfloor_replay_row(row: &Value) -> bool {
    if row.get(3).and_then(Value::as_i64) != Some(1) {
        return false;
    }
    let Some(app) = row.get(5).and_then(Value::as_object) else {
        return false;
    };
    if app.get("a").and_then(Value::as_f64) != Some(128.0) {
        return false;
    }
    let Some(plane) = app.get("p").and_then(Value::as_f64).filter(|p| p.is_finite()) else {
        return false;
    };
    if (plane.trunc() as i32) > -5 {
        return false;
    }
    let Some(icon) = app.get("i").and_then(Value::as_str) else {
        return false;
    };
    let lower = icon.to_ascii_lowercase().replace('\\', "/");
    lower.contains("pipes_n_cables/")
        || lower.contains("/pipes/")
        || lower.contains("/cables/")
        || lower.contains("subfloor")
        || lower.contains("disposal")
}

fn relocate_replay_row(row: &Value, x: i32, y: i32) -> Value {
    if row.get(1).and_then(Value::as_i64) == Some(i64::from(x))
        && row.get(2).and_then(Value::as_i64) == Some(i64::from(y))
    {
        return row.clone();
    }
    let mut copy = row.clone();
    if let Some(arr) = copy.as_array_mut() {
        if arr.len() > 2 {
            arr[1] = json!(x);
            arr[2] = json!(y);
        }
        if let Some(app) = arr.get_mut(5).and_then(Value::as_object_mut) {
            app.remove("step");
        }
    }
    copy
}

#[derive(Default)]
struct World {
    chunks: HashMap<(i32, i32, i32), Vec<Value>>,
    chunk_revs: HashMap<(i32, i32, i32), u64>,
    mob_rows: HashMap<u64, HashMap<(i32, i32, i32), Value>>,
    recently_deleted_mobs: HashMap<u64, ((i32, i32, i32), Value)>,
    z_revs: HashMap<i32, u64>,
    recorded_zs: HashSet<i32>,
    mobs: Vec<Value>,
    screen_masters: Vec<Value>,
    plane_hints: PlaneHints,
    hints_rev: u64,
    pov: Option<DecodedView>,
    statpanels: Option<(Option<String>, Vec<StatPanel>)>,
    wt: f64,
}
impl World {
    fn bump_z(&mut self, z: i32, rev_clock: &mut u64) {
        *rev_clock = rev_clock.saturating_add(1);
        self.z_revs.insert(z, *rev_clock);
    }
    fn bump_chunk_rev(&mut self, key: (i32, i32, i32), rev_clock: &mut u64) {
        *rev_clock = rev_clock.saturating_add(1);
        self.chunk_revs.insert(key, *rev_clock);
    }
    fn note_plane_hints(&mut self, rows: &[Value]) {
        if !self.screen_masters.is_empty() {
            return;
        }
        let before = self.plane_hints.total_len();
        for row in rows {
            scan_atom_row_planes(row, &mut self.plane_hints);
        }
        if self.plane_hints.total_len() != before {
            self.hints_rev = self.hints_rev.saturating_add(1);
        }
    }
    fn remove_mob_from_chunk(&mut self, id: u64, key: (i32, i32, i32)) {
        if let Some(by_chunk) = self.mob_rows.get_mut(&id) {
            if let Some(prev) = by_chunk.remove(&key) {
                if by_chunk.is_empty() {
                    self.mob_rows.remove(&id);
                    self.recently_deleted_mobs.insert(id, (key, prev));
                }
            }
        }
    }
    fn put_mob_in_chunk(&mut self, key: (i32, i32, i32), row: &Value) {
        if row.get(3).and_then(Value::as_i64) != Some(2) {
            return;
        }
        let Some(id) = row.get(0).and_then(Value::as_u64) else {
            return;
        };
        self.mob_rows
            .entry(id)
            .or_default()
            .insert(key, row.clone());
        self.recently_deleted_mobs.remove(&id);
    }
    fn replace_chunk_mobs(
        &mut self,
        key: (i32, i32, i32),
        prev_rows: Option<&[Value]>,
        next_rows: Option<&[Value]>,
    ) {
        if let Some(prev) = prev_rows {
            for r in prev {
                if r.get(3).and_then(Value::as_i64) == Some(2) {
                    if let Some(id) = r.get(0).and_then(Value::as_u64) {
                        self.remove_mob_from_chunk(id, key);
                    }
                }
            }
        }
        if let Some(next) = next_rows {
            for r in next {
                if r.get(3).and_then(Value::as_i64) == Some(2) {
                    self.put_mob_in_chunk(key, r);
                }
            }
        }
    }
    fn seed_base(
        &mut self,
        bases: Vec<((i32, i32, i32), Vec<Value>)>,
        rev_clock: &mut u64,
        z_levels_rev: &mut u64,
    ) {
        self.mob_rows.clear();
        self.recently_deleted_mobs.clear();
        let mut touched: HashSet<i32> = HashSet::new();
        let mut new_z = false;
        for (key, rows) in bases {
            touched.insert(key.0);
            self.bump_chunk_rev(key, rev_clock);
            if rows.is_empty() {
                self.chunks.remove(&key);
            } else {
                if self.recorded_zs.insert(key.0) {
                    new_z = true;
                }
                self.note_plane_hints(&rows);
                for row in &rows {
                    self.put_mob_in_chunk(key, row);
                }
                self.chunks.insert(key, rows);
            }
        }
        for z in touched {
            self.bump_z(z, rev_clock);
        }
        if new_z {
            *z_levels_rev = z_levels_rev.saturating_add(1);
        }
    }
    fn apply_chunk(
        &mut self,
        c: &Value,
        rev_clock: &mut u64,
        z_levels_rev: &mut u64,
    ) -> Result<()> {
        let key = (coord(&c["z"])?, coord(&c["cx"])?, coord(&c["cy"])?);
        if c.get("rows").is_some() {
            let rows: Vec<_> = items(&c["rows"]).cloned().collect();
            let prev = self.chunks.remove(&key);
            self.replace_chunk_mobs(
                key,
                prev.as_deref(),
                if rows.is_empty() { None } else { Some(&rows) },
            );
            if !rows.is_empty() {
                if self.recorded_zs.insert(key.0) {
                    *z_levels_rev = z_levels_rev.saturating_add(1);
                }
                self.note_plane_hints(&rows);
                self.chunks.insert(key, rows);
            }
            self.bump_chunk_rev(key, rev_clock);
            self.bump_z(key.0, rev_clock);
            return Ok(());
        }
        let has_put = c.get("put").and_then(Value::as_array).is_some_and(|a| !a.is_empty());
        let has_del = c.get("del").and_then(Value::as_array).is_some_and(|a| !a.is_empty());
        if !has_put && !has_del {
            return Ok(());
        }
        let mut by_id: BTreeMap<u64, Value> = BTreeMap::new();
        let mut unkeyed: Vec<Value> = Vec::new();
        if let Some(existing) = self.chunks.remove(&key) {
            for row in existing {
                if let Some(id) = row.get(0).and_then(Value::as_u64) {
                    by_id.insert(id, row);
                } else {
                    unkeyed.push(row);
                }
            }
        }
        if let Some(del_arr) = c.get("del").and_then(Value::as_array) {
            for id in del_arr.iter().filter_map(Value::as_u64) {
                by_id.remove(&id);
                self.remove_mob_from_chunk(id, key);
            }
        }
        let put_before = self.plane_hints.total_len();
        for row in items(&c["put"]) {
            if self.screen_masters.is_empty() {
                scan_atom_row_planes(row, &mut self.plane_hints);
            }
            self.put_mob_in_chunk(key, row);
            if let Some(id) = row.get(0).and_then(Value::as_u64) {
                by_id.insert(id, row.clone());
            } else {
                unkeyed.push(row.clone());
            }
        }
        if self.plane_hints.total_len() != put_before {
            self.hints_rev = self.hints_rev.saturating_add(1);
        }
        let mut merged: Vec<Value> = by_id.into_values().collect();
        merged.extend(unkeyed);
        if merged.is_empty() {
            self.chunks.remove(&key);
        } else {
            if self.recorded_zs.insert(key.0) {
                *z_levels_rev = z_levels_rev.saturating_add(1);
            }
            self.chunks.insert(key, merged);
        }
        self.bump_chunk_rev(key, rev_clock);
        self.bump_z(key.0, rev_clock);
        Ok(())
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct HydrateOutcome {
    pub viewport_dirty: bool,
    pub minimap_dirty: bool,
    pub z_levels_dirty: bool,
}

#[derive(Default)]
pub struct StatusDeltaTracker {
    sent_static_meta: bool,
    z_levels_rev: u64,
    mobs_rev: u64,
    last_mobs_sent: Option<Instant>,
    chat_rev: u64,
    stat_rev: u64,
    minimap_sent: Option<(i32, u64)>,
}

pub struct Player {
    pub archive: Archive,
    pub tick: u32,
    pub playing: bool,
    pub speed: f64,
    pub camera: [i32; 3],
    camera_frac: [f64; 2],
    pub follow: Option<u64>,
    pub lighting_mode: ReplayLightingMode,
    world: World,
    backfill_chunks: HashMap<(i32, i32, i32), Vec<Value>>,
    backfill_z_set: HashSet<i32>,
    backfill_z_revs: HashMap<i32, u64>,
    backfill_plane_hints: PlaneHints,
    backfill_hints_rev: u64,
    backfill_complete: bool,
    cached_synth_screen: Option<(u64, u64, ReplayLightingMode, Vec<Value>)>,
    chat: VecDeque<Value>,
    apps: ViewAppearances,
    debt: f64,
    segment: usize,
    rows: Vec<Value>,
    cursor: usize,
    dirty: bool,
    initial_camera_placed: bool,
    rev_clock: u64,
    z_levels_rev: u64,
    mobs_rev: u64,
    chat_rev: u64,
    stat_rev: u64,
    minimap_active: bool,
    minimap_z: Option<i32>,
    minimap_cache: HashMap<i32, CachedMinimap>,
    chunk_minimap_cache: HashMap<(i32, i32, i32), (u64, Vec<(u16, u16, u8)>)>,
    z_levels_cache: Option<(u64, Vec<ReplayZLevelMeta>)>,
    cached_export_formats: Option<Value>,
}
impl Player {
    pub fn open(path: &str) -> Result<Self> {
        let archive = Archive::open(path)?;
        let h = &archive.header;
        let camera = [
            h.max_x.clamp(1, 10_000_000).div_ceil(2) as i32,
            h.max_y.clamp(1, 10_000_000).div_ceil(2) as i32,
            1,
        ];
        let tick = archive.index.segments[0].start_tick;
        let initial_camera_placed = archive.flags & POV_SINGLE_VIEW != 0;
        let backfill_complete =
            initial_camera_placed || archive.next_uncached_base_segment().is_none();
        Ok(Self {
            archive,
            tick,
            playing: true,
            speed: 1.,
            camera,
            camera_frac: [f64::from(camera[0]), f64::from(camera[1])],
            follow: None,
            lighting_mode: ReplayLightingMode::Standard,
            world: World::default(),
            backfill_chunks: HashMap::new(),
            backfill_z_set: HashSet::new(),
            backfill_z_revs: HashMap::new(),
            backfill_plane_hints: PlaneHints::default(),
            backfill_hints_rev: 0,
            backfill_complete,
            cached_synth_screen: None,
            chat: VecDeque::new(),
            apps: ViewAppearances::new(),
            debt: 0.,
            segment: 0,
            rows: vec![],
            cursor: 0,
            dirty: true,
            initial_camera_placed,
            rev_clock: 1,
            z_levels_rev: 1,
            mobs_rev: 1,
            chat_rev: 1,
            stat_rev: 0,
            minimap_active: false,
            minimap_z: None,
            minimap_cache: HashMap::new(),
            chunk_minimap_cache: HashMap::new(),
            z_levels_cache: None,
            cached_export_formats: None,
        })
    }
    pub fn last(&self) -> u32 {
        self.archive.index.segments.last().unwrap().end_tick
    }
    pub fn tick_rate(&self) -> f64 {
        if self.archive.flags & POV_SINGLE_VIEW != 0 {
            self.archive.header.record_hz
        } else {
            (10. / self.archive.header.tick_lag).min(1000.)
        }
    }
    pub fn is_backfill_complete(&self) -> bool {
        self.backfill_complete
    }

    fn combined_z_rev(&self, z: i32) -> u64 {
        let live = self.world.z_revs.get(&z).copied().unwrap_or(0);
        let back = self.backfill_z_revs.get(&z).copied().unwrap_or(0);
        live ^ back.rotate_left(32)
    }

    fn ingest_base_entries(
        &mut self,
        entries: Vec<((i32, i32, i32), Vec<Value>)>,
    ) -> HydrateOutcome {
        let mut outcome = HydrateOutcome::default();
        let [cam_x, cam_y, cam_z] = self.camera;
        let min_cx = (cam_x - 9 - 1).div_euclid(16);
        let max_cx = (cam_x + 9 - 1).div_euclid(16);
        let min_cy = (cam_y - 9 - 1).div_euclid(16);
        let max_cy = (cam_y + 9 - 1).div_euclid(16);
        let target_minimap_z = self.minimap_z.unwrap_or(cam_z);
        let mut touched_z: HashSet<i32> = HashSet::new();
        let before_hints = self.backfill_plane_hints.total_len();
        for (key @ (z, cx, cy), rows) in entries {
            if rows.is_empty() || self.backfill_chunks.contains_key(&key) {
                continue;
            }
            // Strip mobs (rank == 2) from future base chunks so characters from later ticks
            // never appear out of time while static terrain/structures/lighting fill black holes.
            let static_rows: Vec<Value> = rows
                .into_iter()
                .filter(|r| r.get(3).and_then(Value::as_i64) != Some(2))
                .collect();
            if static_rows.is_empty() {
                continue;
            }
            for row in &static_rows {
                scan_atom_row_planes(row, &mut self.backfill_plane_hints);
            }
            self.backfill_chunks.insert(key, static_rows);
            touched_z.insert(z);
            if self.backfill_z_set.insert(z) && !self.world.recorded_zs.contains(&z) {
                self.z_levels_rev = self.z_levels_rev.saturating_add(1);
                outcome.z_levels_dirty = true;
            }
            if !self.world.chunks.contains_key(&key) {
                self.chunk_minimap_cache.remove(&key);
                if z == cam_z
                    && (min_cx..=max_cx).contains(&cx)
                    && (min_cy..=max_cy).contains(&cy)
                {
                    self.dirty = true;
                    outcome.viewport_dirty = true;
                }
            }
        }
        if self.backfill_plane_hints.total_len() != before_hints {
            self.backfill_hints_rev = self.backfill_hints_rev.saturating_add(1);
        }
        for z in touched_z {
            self.rev_clock = self.rev_clock.saturating_add(1);
            self.backfill_z_revs.insert(z, self.rev_clock);
            if self.minimap_active && z == target_minimap_z {
                outcome.minimap_dirty = true;
            }
        }
        if self.archive.next_uncached_base_segment().is_none() {
            self.backfill_complete = true;
        }
        outcome
    }

    pub fn ingest_hydrated_base_batch(
        &mut self,
        batch: super::archive::HydratedBaseBatch,
    ) -> HydrateOutcome {
        self.archive
            .record_base_segment(batch.seg_idx, batch.entries.clone());
        self.ingest_base_entries(batch.entries)
    }

    fn hydrate_one_base_segment(&mut self) -> Result<HydrateOutcome> {
        if self.backfill_complete || self.archive.flags & POV_SINGLE_VIEW != 0 {
            self.backfill_complete = true;
            return Ok(HydrateOutcome::default());
        }
        let Some(idx) = self.archive.next_uncached_base_segment() else {
            self.backfill_complete = true;
            return Ok(HydrateOutcome::default());
        };
        let entries = match self.archive.load_base_segment(idx)? {
            Some(slice) => slice.to_vec(),
            None => return Ok(HydrateOutcome::default()),
        };
        Ok(self.ingest_base_entries(entries))
    }

    pub fn hydrate_step(&mut self, max_budget: Duration) -> Result<HydrateOutcome> {
        let mut total = HydrateOutcome::default();
        if self.backfill_complete || self.archive.flags & POV_SINGLE_VIEW != 0 {
            self.backfill_complete = true;
            return Ok(total);
        }
        let start = Instant::now();
        let remote = self.archive.is_remote();
        loop {
            let step = self.hydrate_one_base_segment()?;
            total.viewport_dirty |= step.viewport_dirty;
            total.minimap_dirty |= step.minimap_dirty;
            total.z_levels_dirty |= step.z_levels_dirty;
            if self.backfill_complete || remote || start.elapsed() >= max_budget {
                break;
            }
        }
        Ok(total)
    }

    fn build_minimap_grid(&mut self, z: i32, allow_archive_base: bool) -> Option<&CachedMinimap> {
        if self.archive.flags & POV_SINGLE_VIEW != 0 {
            return None;
        }
        let max_x = self.archive.header.max_x.min(MAX_MINIMAP_DIM as u32) as i32;
        let max_y = self.archive.header.max_y.min(MAX_MINIMAP_DIM as u32) as i32;
        if max_x <= 0
            || max_y <= 0
            || (max_x as usize).saturating_mul(max_y as usize) > MAX_MINIMAP_CELLS
        {
            return None;
        }
        // For local files only, do a short bounded hydration burst if this Z-level has no
        // chunks yet; never block remote HTTP replays on sequential range requests.
        if allow_archive_base
            && !self.archive.is_remote()
            && !self.backfill_complete
            && !self.world.recorded_zs.contains(&z)
            && !self.backfill_z_set.contains(&z)
        {
            let known_unrecorded = self
                .archive
                .index
                .z_levels
                .iter()
                .find(|zl| zl.z == z)
                .is_some_and(|zl| zl.recorded == Some(false));
            if !known_unrecorded {
                let _ = self.hydrate_step(Duration::from_millis(12));
            }
        }

        let cur_rev = self.combined_z_rev(z);
        if let Some(existing) = self.minimap_cache.get(&z) {
            if existing.rev == cur_rev
                && (existing.recorded || !allow_archive_base || existing.checked_base)
            {
                return self.minimap_cache.get(&z);
            }
        }

        let mut grid = vec![0u8; (max_x as usize) * (max_y as usize)];
        let mut recorded = false;

        // Collect all chunks on `z` (live chunks shadow backfill chunks) and rasterize using
        // the per-chunk 16x16 terrain cache so updating 1 chunk never re-scans all 60k atoms.
        let live_keys: Vec<(i32, i32, i32)> = self
            .world
            .chunks
            .keys()
            .copied()
            .filter(|&(cz, _, _)| cz == z)
            .collect();
        for key in &live_keys {
            recorded = true;
            let crev = self.world.chunk_revs.get(key).copied().unwrap_or(1).max(1);
            let needs_build = self
                .chunk_minimap_cache
                .get(key)
                .is_none_or(|(cached_rev, _)| *cached_rev != crev);
            if needs_build {
                let rows = &self.world.chunks[key];
                let cells = rasterize_chunk_minimap_cells(rows, max_x, max_y);
                self.chunk_minimap_cache.insert(*key, (crev, cells));
            }
            if let Some((_, cells)) = self.chunk_minimap_cache.get(key) {
                blit_chunk_minimap_cells(&mut grid, max_x, max_y, cells);
            }
        }

        let backfill_keys: Vec<(i32, i32, i32)> = self
            .backfill_chunks
            .keys()
            .copied()
            .filter(|key| key.0 == z && !self.world.chunks.contains_key(key))
            .collect();
        for key in &backfill_keys {
            recorded = true;
            let needs_build = self
                .chunk_minimap_cache
                .get(key)
                .is_none_or(|(cached_rev, _)| *cached_rev != 0);
            if needs_build {
                let rows = &self.backfill_chunks[key];
                let cells = rasterize_chunk_minimap_cells(rows, max_x, max_y);
                self.chunk_minimap_cache.insert(*key, (0, cells));
            }
            if let Some((_, cells)) = self.chunk_minimap_cache.get(key) {
                blit_chunk_minimap_cells(&mut grid, max_x, max_y, cells);
            }
        }

        let mut rev = cur_rev;
        let checked_base = allow_archive_base && self.backfill_complete;
        if recorded && rev == 0 {
            self.rev_clock = self.rev_clock.saturating_add(1);
            rev = self.rev_clock;
        }

        let grid_b64 = crate::webview_ipc::encode_base64(&grid);
        self.minimap_cache.insert(
            z,
            CachedMinimap {
                z,
                max_x,
                max_y,
                rev,
                recorded,
                checked_base,
                grid,
                grid_b64,
            },
        );
        self.minimap_cache.get(&z)
    }

    fn infer_z_levels(&self) -> Vec<ReplayZLevelMeta> {
        let max_z = self.archive.header.max_z.clamp(1, 256) as i32;
        let mut live_recorded_zs: HashSet<i32> = self.world.recorded_zs.clone();
        live_recorded_zs.extend(self.backfill_z_set.iter().copied());

        // 1. Prefer authoritative archive metadata (index finalized at round end, else header).
        let source = if !self.archive.index.z_levels.is_empty() {
            Some(self.archive.index.z_levels.as_slice())
        } else if !self.archive.header.z_levels.is_empty() {
            Some(self.archive.header.z_levels.as_slice())
        } else {
            None
        };
        if let Some(src) = source {
            let mut by_z: BTreeMap<i32, ReplayZLevelMeta> = BTreeMap::new();
            for meta in src {
                let mut m = meta.clone();
                let has_live = live_recorded_zs.contains(&m.z);
                m.recorded = Some(m.recorded.unwrap_or(false) || has_live);
                by_z.insert(m.z, m);
            }
            for z in 1..=max_z {
                by_z.entry(z).or_insert_with(|| ReplayZLevelMeta {
                    z,
                    name: format!("Z{z}"),
                    traits: Vec::new(),
                    is_station: false,
                    recorded: Some(live_recorded_zs.contains(&z)),
                    areas: Vec::new(),
                });
            }
            return by_z.into_values().collect();
        }

        // 2. Legacy archive fallback: infer from archive/live mobs[].area, header.map_name, and chunks.
        struct AreaAcc {
            min_x: i32,
            min_y: i32,
            max_x: i32,
            max_y: i32,
            sum_x: i64,
            sum_y: i64,
            count: u32,
        }
        let mut areas_by_z: BTreeMap<i32, BTreeMap<String, AreaAcc>> = BTreeMap::new();
        for m in self.archive.index.mobs.iter().chain(self.world.mobs.iter()) {
            let (Some(x), Some(y), Some(z)) = (
                m.get("x").and_then(Value::as_i64).map(|n| n as i32),
                m.get("y").and_then(Value::as_i64).map(|n| n as i32),
                m.get("z").and_then(Value::as_i64).map(|n| n as i32),
            ) else {
                continue;
            };
            if z < 1 || z > max_z {
                continue;
            }
            let Some(area) = m
                .get("area")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("space"))
            else {
                continue;
            };
            areas_by_z
                .entry(z)
                .or_default()
                .entry(area.to_owned())
                .and_modify(|a| {
                    a.min_x = a.min_x.min(x);
                    a.min_y = a.min_y.min(y);
                    a.max_x = a.max_x.max(x);
                    a.max_y = a.max_y.max(y);
                    a.sum_x += i64::from(x);
                    a.sum_y += i64::from(y);
                    a.count = a.count.saturating_add(1);
                })
                .or_insert(AreaAcc {
                    min_x: x,
                    min_y: y,
                    max_x: x,
                    max_y: y,
                    sum_x: i64::from(x),
                    sum_y: i64::from(y),
                    count: 1,
                });
        }

        // Sample terrain distribution per recorded Z to classify legacy archives without mob areas.
        let mut terrain_counts: HashMap<i32, [u32; 12]> = HashMap::new();
        for (&(z, _, _), rows) in self.world.chunks.iter().chain(
            self.backfill_chunks
                .iter()
                .filter(|(k, _)| !self.world.chunks.contains_key(*k)),
        ) {
            let counts = terrain_counts.entry(z).or_insert([0; 12]);
            for row in rows {
                let cls = classify_replay_atom_terrain(row) as usize;
                if cls > 0 && cls < counts.len() {
                    counts[cls] = counts[cls].saturating_add(1);
                }
            }
        }

        #[derive(Default)]
        struct ZScore {
            station_hits: u32,
            centcom_hits: u32,
            lavaland_hits: u32,
            transit_hits: u32,
            ruin_hits: u32,
            interior_tiles: u32,
            lavaland_tiles: u32,
        }

        let mut scores: BTreeMap<i32, ZScore> = BTreeMap::new();
        for z in 1..=max_z {
            let mut s = ZScore::default();
            if let Some(amap) = areas_by_z.get(&z) {
                for name in amap.keys() {
                    let l = name.to_ascii_lowercase();
                    if l.contains("centcom") || l.contains("central command") {
                        s.centcom_hits += 1;
                    } else if l.contains("lavaland")
                        || l.contains("necropolis")
                        || l.contains("mining")
                        || l.contains("ash")
                    {
                        s.lavaland_hits += 1;
                    } else if l.contains("transit") || l.contains("hyperspace") {
                        s.transit_hits += 1;
                    } else if l.contains("ruin")
                        || l.contains("derelict")
                        || l.contains("away")
                        || l.contains("syndicate")
                    {
                        s.ruin_hits += 1;
                    } else if l.contains("bridge")
                        || l.contains("medbay")
                        || l.contains("security")
                        || l.contains("engineering")
                        || l.contains("cargo")
                        || l.contains("science")
                        || l.contains("hallway")
                        || l.contains("bar")
                        || l.contains("kitchen")
                        || l.contains("arrivals")
                        || l.contains("departures")
                        || l.contains("maintenance")
                        || l.contains("dorm")
                        || l.contains("chapel")
                        || l.contains("brig")
                        || l.contains("atmos")
                        || l.contains("hydroponics")
                        || l.contains("robotics")
                        || l.contains("chemistry")
                        || l.contains("armory")
                    {
                        s.station_hits += 1;
                    }
                }
            }
            if let Some(c) = terrain_counts.get(&z) {
                s.interior_tiles = c[TERRAIN_FLOOR as usize]
                    + c[TERRAIN_WALL as usize]
                    + c[TERRAIN_RWALL as usize]
                    + c[TERRAIN_DOOR as usize]
                    + c[TERRAIN_WINDOW as usize];
                s.lavaland_tiles = c[TERRAIN_LAVALAND as usize]
                    + c[TERRAIN_LAVA as usize]
                    + c[TERRAIN_ROCK as usize];
            }
            scores.insert(z, s);
        }

        let primary_station_z = if max_z == 1 {
            Some(1)
        } else {
            scores
                .iter()
                .filter(|(_, s)| s.station_hits > 0 && s.centcom_hits == 0)
                .max_by_key(|(z, s)| (s.station_hits, s.interior_tiles, std::cmp::Reverse(**z)))
                .map(|(z, _)| *z)
                .or_else(|| {
                    scores
                        .iter()
                        .filter(|(z, s)| {
                            live_recorded_zs.contains(*z)
                                && s.centcom_hits == 0
                                && s.lavaland_hits == 0
                                && s.interior_tiles > s.lavaland_tiles
                        })
                        .max_by_key(|(z, s)| (s.interior_tiles, std::cmp::Reverse(**z)))
                        .map(|(z, _)| *z)
                })
        };

        let map_name = self.archive.header.map_name.trim();
        let mut out = Vec::with_capacity(max_z as usize);
        for z in 1..=max_z {
            let s = &scores[&z];
            let is_station = primary_station_z == Some(z);
            let mut traits = Vec::new();
            let name = if is_station {
                traits.push("Station".into());
                if !map_name.is_empty() {
                    map_name.to_owned()
                } else {
                    format!("Station (Z{z})")
                }
            } else if s.centcom_hits > 0 {
                traits.push("Centcom".into());
                "CentCom".into()
            } else if s.lavaland_hits > 0 || s.lavaland_tiles > s.interior_tiles.saturating_mul(2)
            {
                traits.push("Mining".into());
                "Lavaland".into()
            } else if s.transit_hits > 0 {
                traits.push("Transit".into());
                "Transit".into()
            } else if s.ruin_hits > 0 {
                traits.push("Away".into());
                format!("Ruins / Away (Z{z})")
            } else if live_recorded_zs.contains(&z) && s.interior_tiles == 0 && s.lavaland_tiles == 0
            {
                traits.push("Space".into());
                format!("Space (Z{z})")
            } else {
                format!("Z{z}")
            };

            let mut areas: Vec<ReplayAreaMeta> = areas_by_z
                .remove(&z)
                .unwrap_or_default()
                .into_iter()
                .map(|(aname, acc)| {
                    let lower = aname.to_ascii_lowercase();
                    let is_ruin = lower.contains("ruin")
                        || lower.contains("derelict")
                        || lower.contains("shuttle")
                        || lower.contains("away")
                        || lower.contains("syndicate");
                    let denom = i64::from(acc.count.max(1));
                    let cx = ((acc.sum_x / denom) as i32).clamp(acc.min_x, acc.max_x);
                    let cy = ((acc.sum_y / denom) as i32).clamp(acc.min_y, acc.max_y);
                    ReplayAreaMeta {
                        name: aname,
                        min_x: acc.min_x,
                        min_y: acc.min_y,
                        max_x: acc.max_x,
                        max_y: acc.max_y,
                        cx,
                        cy,
                        tiles: acc.count,
                        is_ruin,
                    }
                })
                .collect();
            areas.sort_by(|a, b| {
                b.is_ruin
                    .cmp(&a.is_ruin)
                    .then_with(|| b.tiles.cmp(&a.tiles))
                    .then_with(|| a.name.cmp(&b.name))
            });
            areas.truncate(160);

            out.push(ReplayZLevelMeta {
                z,
                name,
                traits,
                is_station,
                recorded: Some(live_recorded_zs.contains(&z)),
                areas,
            });
        }
        out
    }

    fn resolve_z_levels(&mut self) -> &[ReplayZLevelMeta] {
        let key = self.z_levels_rev;
        if self.z_levels_cache.as_ref().is_none_or(|(k, _)| *k != key) {
            let built = self.infer_z_levels();
            self.z_levels_cache = Some((key, built));
        }
        &self.z_levels_cache.as_ref().unwrap().1
    }

    fn is_camera_in_empty_space(&mut self, x: i32, y: i32, z: i32) -> bool {
        let Some(mm) = self.build_minimap_grid(z, false) else {
            return true;
        };
        if !mm.recorded || mm.max_x <= 0 || mm.max_y <= 0 {
            return true;
        }
        let x0 = (x - 1).clamp(1, mm.max_x);
        let x1 = (x + 1).clamp(1, mm.max_x);
        let y0 = (y - 1).clamp(1, mm.max_y);
        let y1 = (y + 1).clamp(1, mm.max_y);
        for ty in y0..=y1 {
            for tx in x0..=x1 {
                let idx = ((ty - 1) * mm.max_x + (tx - 1)) as usize;
                if mm.grid.get(idx).copied().unwrap_or(0) != TERRAIN_EMPTY {
                    return false;
                }
            }
        }
        true
    }

    fn find_best_landing_spot(&mut self, z: i32) -> Option<(i32, i32)> {
        // 1. Densest 16x16 non-space chunk in the cached minimap grid for `z`.
        if let Some(mm) = self.build_minimap_grid(z, false) {
            if mm.recorded && mm.max_x > 0 && mm.max_y > 0 {
                let chunks_x = (mm.max_x + 15) / 16;
                let chunks_y = (mm.max_y + 15) / 16;
                let mut best_score = 0u64;
                let mut best_xy: Option<(i32, i32)> = None;
                for cy in 0..chunks_y {
                    let y0 = cy * 16 + 1;
                    let y1 = (y0 + 15).min(mm.max_y);
                    for cx in 0..chunks_x {
                        let x0 = cx * 16 + 1;
                        let x1 = (x0 + 15).min(mm.max_x);
                        let mut score = 0u64;
                        let mut sum_x = 0i64;
                        let mut sum_y = 0i64;
                        let mut count = 0i64;
                        for y in y0..=y1 {
                            let row_off = ((y - 1) * mm.max_x) as usize;
                            for x in x0..=x1 {
                                let cls = mm.grid[row_off + (x - 1) as usize];
                                if cls == TERRAIN_EMPTY {
                                    continue;
                                }
                                let w = match cls {
                                    TERRAIN_FLOOR
                                    | TERRAIN_PLATING
                                    | TERRAIN_WALL
                                    | TERRAIN_RWALL
                                    | TERRAIN_DOOR
                                    | TERRAIN_WINDOW
                                    | TERRAIN_STRUCTURE => 2,
                                    _ => 1,
                                };
                                score += w;
                                sum_x += i64::from(x);
                                sum_y += i64::from(y);
                                count += 1;
                            }
                        }
                        if score > best_score && count > 0 {
                            best_score = score;
                            best_xy = Some(((sum_x / count) as i32, (sum_y / count) as i32));
                        }
                    }
                }
                if best_xy.is_some() {
                    return best_xy;
                }
            }
        }

        // 2. Fall back to largest/first known area center on `z`.
        if let Some(area) = self
            .resolve_z_levels()
            .iter()
            .find(|zl| zl.z == z)
            .and_then(|zl| zl.areas.first())
        {
            return Some((area.cx, area.cy));
        }

        // 3. Fall back to a mob on `z` (preferring players).
        let pick_mob = |mobs: &[Value]| -> Option<(i32, i32)> {
            let mut fallback = None;
            for m in mobs {
                if m.get("z").and_then(Value::as_i64) != Some(i64::from(z)) {
                    continue;
                }
                let (Some(x), Some(y)) = (
                    m.get("x").and_then(Value::as_i64).map(|n| n as i32),
                    m.get("y").and_then(Value::as_i64).map(|n| n as i32),
                ) else {
                    continue;
                };
                if m.get("player").and_then(Value::as_bool) == Some(true) {
                    return Some((x, y));
                }
                fallback.get_or_insert((x, y));
            }
            fallback
        };
        pick_mob(&self.world.mobs).or_else(|| pick_mob(&self.archive.index.mobs))
    }

    fn pick_initial_station_z(&mut self) -> i32 {
        let z_levels = self.resolve_z_levels().to_vec();
        if let Some(zl) = z_levels
            .iter()
            .find(|zl| zl.is_station && zl.recorded == Some(true))
        {
            return zl.z;
        }
        if let Some(zl) = z_levels.iter().find(|zl| zl.is_station) {
            return zl.z;
        }
        let is_non_station = |zl: &ReplayZLevelMeta| {
            zl.traits
                .iter()
                .any(|t| matches!(t.as_str(), "Centcom" | "Transit" | "Space" | "Mining" | "Away"))
        };
        let mut best_recorded: Option<(u64, i32)> = None;
        for zl in &z_levels {
            if zl.recorded != Some(true) || is_non_station(zl) {
                continue;
            }
            let interior: u64 = self
                .world
                .chunks
                .iter()
                .filter(|((cz, _, _), _)| *cz == zl.z)
                .flat_map(|(_, rows)| rows.iter())
                .filter(|row| {
                    matches!(
                        classify_replay_atom_terrain(row),
                        TERRAIN_FLOOR
                            | TERRAIN_PLATING
                            | TERRAIN_WALL
                            | TERRAIN_RWALL
                            | TERRAIN_DOOR
                            | TERRAIN_WINDOW
                            | TERRAIN_STRUCTURE
                    )
                })
                .count() as u64;
            let players: u64 = self
                .world
                .mobs
                .iter()
                .filter(|m| {
                    m.get("z").and_then(Value::as_i64) == Some(i64::from(zl.z))
                        && (m.get("player").and_then(Value::as_bool) == Some(true)
                            || m.get("key")
                                .and_then(Value::as_str)
                                .is_some_and(|k| !k.trim().is_empty()))
                })
                .count() as u64;
            let score = interior + players * 500 + zl.areas.len() as u64 * 25;
            if best_recorded.is_none_or(|(bs, _)| score > bs) {
                best_recorded = Some((score, zl.z));
            }
        }
        if let Some((_, z)) = best_recorded.filter(|(s, _)| *s > 0) {
            return z;
        }
        if let Some(zl) = z_levels.iter().find(|zl| zl.recorded == Some(true)) {
            return zl.z;
        }
        self.camera[2]
    }

    /// Place the initial camera near the geometric center of the station on `z`,
    /// avoiding outer-space margins even when the station center is a courtyard.
    fn find_station_center_landing(&mut self, z: i32) -> Option<(i32, i32)> {
        if let Some(mm) = self.build_minimap_grid(z, false) {
            if mm.recorded && mm.max_x > 0 && mm.max_y > 0 {
                let mut sum_x = 0i64;
                let mut sum_y = 0i64;
                let mut weight_sum = 0i64;
                for y in 1..=mm.max_y {
                    let row_off = ((y - 1) * mm.max_x) as usize;
                    for x in 1..=mm.max_x {
                        let cls = mm.grid[row_off + (x - 1) as usize];
                        let w = match cls {
                            TERRAIN_FLOOR
                            | TERRAIN_PLATING
                            | TERRAIN_WALL
                            | TERRAIN_RWALL
                            | TERRAIN_DOOR
                            | TERRAIN_WINDOW
                            | TERRAIN_STRUCTURE => 2i64,
                            _ => 0i64,
                        };
                        if w > 0 {
                            sum_x += i64::from(x) * w;
                            sum_y += i64::from(y) * w;
                            weight_sum += w;
                        }
                    }
                }
                if weight_sum > 0 {
                    let cx = ((sum_x / weight_sum) as i32).clamp(1, mm.max_x);
                    let cy = ((sum_y / weight_sum) as i32).clamp(1, mm.max_y);
                    // Prefer the station centroid directly if it has non-space tiles within 3 tiles.
                    let x0 = (cx - 3).clamp(1, mm.max_x);
                    let x1 = (cx + 3).clamp(1, mm.max_x);
                    let y0 = (cy - 3).clamp(1, mm.max_y);
                    let y1 = (cy + 3).clamp(1, mm.max_y);
                    let mut near_interior = 0usize;
                    for ty in y0..=y1 {
                        let row_off = ((ty - 1) * mm.max_x) as usize;
                        for tx in x0..=x1 {
                            if mm.grid[row_off + (tx - 1) as usize] != TERRAIN_EMPTY {
                                near_interior += 1;
                            }
                        }
                    }
                    if near_interior >= 4 {
                        return Some((cx, cy));
                    }
                    // Ring-shaped station: pick the dense interior 16x16 chunk closest to centroid.
                    let chunks_x = (mm.max_x + 15) / 16;
                    let chunks_y = (mm.max_y + 15) / 16;
                    let mut best_rank = f64::NEG_INFINITY;
                    let mut best_xy: Option<(i32, i32)> = None;
                    for cgy in 0..chunks_y {
                        let by0 = cgy * 16 + 1;
                        let by1 = (by0 + 15).min(mm.max_y);
                        for cgx in 0..chunks_x {
                            let bx0 = cgx * 16 + 1;
                            let bx1 = (bx0 + 15).min(mm.max_x);
                            let mut sx = 0i64;
                            let mut sy = 0i64;
                            let mut cnt = 0i64;
                            for y in by0..=by1 {
                                let row_off = ((y - 1) * mm.max_x) as usize;
                                for x in bx0..=bx1 {
                                    let cls = mm.grid[row_off + (x - 1) as usize];
                                    if matches!(
                                        cls,
                                        TERRAIN_FLOOR
                                            | TERRAIN_PLATING
                                            | TERRAIN_WALL
                                            | TERRAIN_RWALL
                                            | TERRAIN_DOOR
                                            | TERRAIN_WINDOW
                                            | TERRAIN_STRUCTURE
                                    ) {
                                        sx += i64::from(x);
                                        sy += i64::from(y);
                                        cnt += 1;
                                    }
                                }
                            }
                            if cnt >= 12 {
                                let mx = (sx / cnt) as i32;
                                let my = (sy / cnt) as i32;
                                let dist = f64::from(mx - cx).hypot(f64::from(my - cy));
                                let rank = (cnt as f64) / (1.0 + dist * 0.12);
                                if rank > best_rank {
                                    best_rank = rank;
                                    best_xy = Some((mx, my));
                                }
                            }
                        }
                    }
                    if best_xy.is_some() {
                        return best_xy;
                    }
                }
            }
        }
        // Fallback before chunks are loaded (e.g. remote archive at segment 0): compute the
        // tile-weighted centroid of all known station areas on `z` (preferring non-ruin areas),
        // then snap to the area closest to that centroid so the camera never starts in space.
        if let Some(zl) = self.resolve_z_levels().iter().find(|zl| zl.z == z) {
            if !zl.areas.is_empty() {
                let non_ruins: Vec<&ReplayAreaMeta> =
                    zl.areas.iter().filter(|a| !a.is_ruin).collect();
                let pool: Vec<&ReplayAreaMeta> = if non_ruins.is_empty() {
                    zl.areas.iter().collect()
                } else {
                    non_ruins
                };
                let mut sx = 0i64;
                let mut sy = 0i64;
                let mut wsum = 0i64;
                for a in &pool {
                    let w = i64::from(a.tiles.max(1));
                    sx += i64::from(a.cx) * w;
                    sy += i64::from(a.cy) * w;
                    wsum += w;
                }
                if wsum > 0 {
                    let cx = (sx / wsum) as i32;
                    let cy = (sy / wsum) as i32;
                    if let Some(closest) = pool.iter().min_by_key(|a| {
                        let dx = i64::from(a.cx - cx);
                        let dy = i64::from(a.cy - cy);
                        dx * dx + dy * dy
                    }) {
                        return Some((closest.cx, closest.cy));
                    }
                }
            }
        }
        self.find_best_landing_spot(z)
    }

    fn build_mobs_json(&self) -> Vec<Value> {
        let mut mob_entries: Vec<&Value> = self.world.mobs.iter().collect();
        mob_entries.sort_by_key(|m| {
            let is_player = m.get("player").and_then(Value::as_bool) == Some(true)
                || m.get("key")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty());
            !is_player
        });
        mob_entries
            .into_iter()
            .take(1024)
            .map(|m| {
                let mut obj = json!({
                    "id": m["id"],
                    "name": m["name"],
                    "x": m["x"],
                    "y": m["y"],
                    "z": m["z"],
                });
                if let Some(k) = m
                    .get("key")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    obj["key"] = json!(k);
                }
                if let Some(p) = m.get("player").and_then(Value::as_bool) {
                    obj["player"] = json!(p);
                }
                if let Some(a) = m
                    .get("area")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    obj["area"] = json!(a);
                }
                obj
            })
            .collect()
    }

    fn export_formats_json(&mut self) -> Value {
        if let Some(cached) = &self.cached_export_formats {
            return cached.clone();
        }
        let val = json!(super::export::detect_available_formats());
        self.cached_export_formats = Some(val.clone());
        val
    }

    fn statpanels_json(&self) -> Option<Value> {
        self.world.statpanels.as_ref().map(|(active, panels)| {
            json!({
                "active": active,
                "panels": panels.iter().map(|p| json!({
                    "name": p.name,
                    "lines": p.lines.iter().map(|(k, v, _)| json!([k, v])).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            })
        })
    }

    /// Lightweight incremental status update for the live playback worker loop.
    /// Sends only ~250 bytes on routine ticks/pans and attaches heavy arrays
    /// (`markers`, `export_formats`, `z_levels`, `mobs`, `chat`, `statpanels`,
    /// `minimap`) strictly when their revision changed (and `minimap` only while
    /// explicitly opened by the UI).
    pub fn status_delta(&mut self, tracker: &mut StatusDeltaTracker, force_mobs: bool) -> Value {
        let mut status_obj = json!({
            "playing": self.playing,
            "tick": self.tick,
            "speed": self.speed,
            "first": self.archive.index.segments[0].start_tick,
            "last": self.last(),
            "camera": self.camera,
            "x": self.camera[0],
            "y": self.camera[1],
            "z": self.camera[2],
            "max_x": self.archive.header.max_x,
            "max_y": self.archive.header.max_y,
            "max_z": self.archive.header.max_z,
            "follow": self.follow,
            "pov": self.archive.flags & POV_SINGLE_VIEW != 0,
            "rate": self.tick_rate(),
            "round_id": self.archive.header.round_id,
            "lighting_mode": self.lighting_mode.as_str(),
        });
        if !tracker.sent_static_meta {
            tracker.sent_static_meta = true;
            status_obj["markers"] = self.public_markers();
            status_obj["export_formats"] = self.export_formats_json();
        }
        if tracker.z_levels_rev != self.z_levels_rev {
            tracker.z_levels_rev = self.z_levels_rev;
            status_obj["z_levels"] =
                serde_json::to_value(self.resolve_z_levels()).unwrap_or_else(|_| json!([]));
        }
        let now = Instant::now();
        let mobs_due = tracker.last_mobs_sent.is_none_or(|t| {
            now.saturating_duration_since(t) >= Duration::from_millis(180)
        });
        if tracker.mobs_rev != self.mobs_rev && (force_mobs || !self.playing || mobs_due) {
            tracker.mobs_rev = self.mobs_rev;
            tracker.last_mobs_sent = Some(now);
            status_obj["mobs"] = Value::Array(self.build_mobs_json());
        }
        if tracker.chat_rev != self.chat_rev {
            tracker.chat_rev = self.chat_rev;
            status_obj["chat"] = Value::Array(self.chat.iter().cloned().collect());
        }
        if tracker.stat_rev != self.stat_rev {
            tracker.stat_rev = self.stat_rev;
            if let Some(sp) = self.statpanels_json() {
                status_obj["statpanels"] = sp;
            }
        }
        if self.minimap_active && (self.archive.flags & POV_SINGLE_VIEW == 0) {
            let target_minimap_z = self.minimap_z.unwrap_or(self.camera[2]);
            let key = (target_minimap_z, self.combined_z_rev(target_minimap_z));
            if tracker.minimap_sent != Some(key) {
                if let Some(mm) = self.build_minimap_grid(target_minimap_z, false) {
                    tracker.minimap_sent = Some((target_minimap_z, mm.rev));
                    status_obj["minimap"] = mm.to_json();
                } else {
                    tracker.minimap_sent = Some(key);
                }
            }
        }
        status_obj
    }

    pub fn status(&mut self) -> Value {
        let mobs = self.build_mobs_json();
        let z_levels = serde_json::to_value(self.resolve_z_levels()).unwrap_or_else(|_| json!([]));
        let target_minimap_z = self.minimap_z.unwrap_or(self.camera[2]);
        let minimap = self
            .build_minimap_grid(target_minimap_z, false)
            .map(CachedMinimap::to_json)
            .unwrap_or(Value::Null);
        let export_formats = self.export_formats_json();
        let mut status_obj = json!({
            "playing": self.playing,
            "tick": self.tick,
            "speed": self.speed,
            "first": self.archive.index.segments[0].start_tick,
            "last": self.last(),
            "camera": self.camera,
            "x": self.camera[0],
            "y": self.camera[1],
            "z": self.camera[2],
            "max_x": self.archive.header.max_x,
            "max_y": self.archive.header.max_y,
            "max_z": self.archive.header.max_z,
            "follow": self.follow,
            "pov": self.archive.flags & POV_SINGLE_VIEW != 0,
            "rate": self.tick_rate(),
            "round_id": self.archive.header.round_id,
            "lighting_mode": self.lighting_mode.as_str(),
            "z_levels": z_levels,
            "minimap": minimap,
            "export_formats": export_formats,
            "mobs": mobs,
            "chat": self.chat.iter().cloned().collect::<Vec<_>>(),
        });
        if let Some(sp) = self.statpanels_json() {
            status_obj["statpanels"] = sp;
        }
        status_obj
    }
    pub fn public_markers(&self) -> Value {
        Value::Array(
            self.archive
                .index
                .markers
                .iter()
                .filter(|m| m["vis"].is_null() || m["vis"] == 0 || m["vis"] == "public")
                .filter(|m| m["admin"] != true && m["tick"].is_u64())
                .take(1024)
                .map(|m| {
                    let mut obj = json!({
                        "tick": m["tick"],
                        "kind": m["kind"],
                        "label": m["label"],
                    });
                    if let Some(x) = m.get("x").and_then(Value::as_i64) {
                        obj["x"] = json!(x);
                    }
                    if let Some(y) = m.get("y").and_then(Value::as_i64) {
                        obj["y"] = json!(y);
                    }
                    if let Some(z) = m.get("z").and_then(Value::as_i64) {
                        obj["z"] = json!(z);
                    }
                    if let Some(mid) = m.get("mob_id").and_then(Value::as_u64) {
                        obj["mob_id"] = json!(mid);
                    }
                    obj
                })
                .collect(),
        )
    }
    fn apply(
        &mut self,
        tick: u32,
        t: &Value,
        events: &mut Vec<SessionEvent>,
        emit: bool,
    ) -> Result<()> {
        let w = &mut self.world;
        w.wt = t["wt"].as_f64().unwrap_or(w.wt);
        if self.archive.flags & POV_SINGLE_VIEW != 0 {
            if let Some(packet) = t["pov_dmrb_b64"].as_str() {
                let bytes = crate::webview_ipc::decode_base64(packet)?;
                w.pov = Some(decode_dmrb_frame(&bytes, &mut self.apps)?);
            } else if t["pov_view"].is_object() {
                let mut v = t["pov_view"].clone();
                if v["t"].is_null() {
                    v["t"] = json!("view");
                }
                if v["screen"].is_null() {
                    v["screen"] = json!([]);
                }
                w.pov = Some(self.apps.decode_view_json(&v)?);
            }
        } else {
            if let Some(masters) = t.get("screen_masters").and_then(Value::as_array) {
                if !masters.is_empty() {
                    w.screen_masters = masters.clone();
                }
            }
            for c in items(&t["chunks"]) {
                w.apply_chunk(c, &mut self.rev_clock, &mut self.z_levels_rev)?;
            }
            if t["mobs"].is_array() {
                w.mobs = items(&t["mobs"]).cloned().collect();
                self.mobs_rev = self.mobs_rev.saturating_add(1);
                if self.archive.index.z_levels.is_empty() && self.archive.header.z_levels.is_empty()
                {
                    self.z_levels_rev = self.z_levels_rev.saturating_add(1);
                }
            }
        }
        if let Some(parsed) = t.get("statpanels").and_then(parse_statpanels) {
            w.statpanels = Some(parsed.clone());
            self.stat_rev = self.stat_rev.saturating_add(1);
            if emit {
                events.push(SessionEvent::StatPanels {
                    active: parsed.0,
                    panels: parsed.1,
                });
            }
        }
        for msg in items(&t["chat"]) {
            if let Some(text) = msg
                .as_str()
                .or_else(|| msg["text"].as_str())
                .or_else(|| msg["html"].as_str())
            {
                if !super::recorder::is_raw_tgui_ipc_payload(text) {
                    let mut entry = json!({
                        "tick": tick,
                        "text": text,
                    });
                    if let Some(cat) = msg.get("cat").and_then(Value::as_str) {
                        entry["cat"] = json!(cat);
                    }
                    if let Some(x) = msg.get("x").and_then(Value::as_i64) {
                        entry["x"] = json!(x);
                    }
                    if let Some(y) = msg.get("y").and_then(Value::as_i64) {
                        entry["y"] = json!(y);
                    }
                    if let Some(z) = msg.get("z").and_then(Value::as_i64) {
                        entry["z"] = json!(z);
                    }
                    if self.chat.len() >= MAX_REPLAY_CHAT {
                        self.chat.pop_front();
                    }
                    self.chat.push_back(entry);
                    self.chat_rev = self.chat_rev.saturating_add(1);
                    if emit {
                        events.push(SessionEvent::ChatOutput {
                            control: None,
                            text: text.into(),
                        });
                    }
                }
            }
        }
        if emit {
            for v in items(&t["sounds"]) {
                if let Ok(cue) = serde_json::from_value(v.get("cue").unwrap_or(v).clone()) {
                    events.push(SessionEvent::Sound(cue));
                }
            }
            for v in items(&t["flicks"]) {
                if let Ok(flick) = serde_json::from_value(v.clone()) {
                    events.push(SessionEvent::Flick(flick));
                }
            }
        }
        Ok(())
    }
    fn slice(&mut self) -> Result<DecodedView> {
        if self.archive.flags & POV_SINGLE_VIEW != 0 {
            return self.world.pov.clone().ok_or("Missing POV snapshot".into());
        }
        let free_cam = self.follow.is_none();
        if let Some(m) = self
            .follow
            .and_then(|id| self.world.mobs.iter().find(|m| m["id"] == id))
        {
            let nx = coord(&m["x"])?;
            let ny = coord(&m["y"])?;
            let nz = coord(&m["z"])?;
            self.camera = [nx, ny, nz];
            self.camera_frac = [f64::from(nx), f64::from(ny)];
        }
        let [x, y, z] = self.camera;
        let sub_x = if free_cam {
            ((self.camera_frac[0] - f64::from(x)) * 32.0).round() as i32
        } else {
            0
        };
        let sub_y = if free_cam {
            ((self.camera_frac[1] - f64::from(y)) * 32.0).round() as i32
        } else {
            0
        };
        let span_x: u32 = 7 + u32::from(sub_x != 0);
        let span_y: u32 = 7 + u32::from(sub_y != 0);
        let chunk = |c: i32| (c - 1).div_euclid(16);
        let mut tracked_mobs: HashMap<u64, (i32, i32, i32)> = HashMap::new();
        for m in &self.world.mobs {
            let Some(id) = m.get("id").and_then(Value::as_u64) else {
                continue;
            };
            let is_player = m.get("player").and_then(Value::as_bool) == Some(true)
                || m.get("key")
                    .and_then(Value::as_str)
                    .is_some_and(|k| !k.trim().is_empty());
            if is_player || self.follow == Some(id) {
                if let (Ok(mx), Ok(my), Ok(mz)) = (coord(&m["x"]), coord(&m["y"]), coord(&m["z"])) {
                    tracked_mobs.insert(id, (mx, my, mz));
                }
            }
        }
        let mut placed_tracked: HashMap<u64, (usize, bool)> = HashMap::new();
        let mut atoms = vec![];
        for cy in chunk(y - span_y as i32)..=chunk(y + span_y as i32) {
            for cx in chunk(x - span_x as i32)..=chunk(x + span_x as i32) {
                let rows_opt = self
                    .world
                    .chunks
                    .get(&(z, cx, cy))
                    .or_else(|| self.backfill_chunks.get(&(z, cx, cy)));
                if let Some(rows) = rows_opt {
                    for row in rows {
                        let rx = coord(&row[1])?;
                        let ry = coord(&row[2])?;
                        if rx.abs_diff(x) > span_x || ry.abs_diff(y) > span_y {
                            continue;
                        }
                        if is_hidden_underfloor_replay_row(row) {
                            continue;
                        }
                        if row.get(3).and_then(Value::as_i64) == Some(2) {
                            if let Some(id) = row.get(0).and_then(Value::as_u64) {
                                if let Some(&(mx, my, mz)) = tracked_mobs.get(&id) {
                                    if mz != z
                                        || mx.abs_diff(x) > span_x
                                        || my.abs_diff(y) > span_y
                                    {
                                        continue;
                                    }
                                    let exact = rx == mx && ry == my;
                                    if let Some(&mut (idx, ref mut prev_exact)) =
                                        placed_tracked.get_mut(&id)
                                    {
                                        if exact && !*prev_exact {
                                            atoms[idx] = row.clone();
                                            *prev_exact = true;
                                        }
                                        continue;
                                    }
                                    placed_tracked.insert(id, (atoms.len(), exact));
                                    atoms.push(if exact {
                                        row.clone()
                                    } else {
                                        relocate_replay_row(row, mx, my)
                                    });
                                    continue;
                                }
                            }
                        }
                        atoms.push(row.clone());
                    }
                }
            }
        }
        for (&id, &(mx, my, mz)) in &tracked_mobs {
            if mz != z || mx.abs_diff(x) > span_x || my.abs_diff(y) > span_y {
                continue;
            }
            if placed_tracked.contains_key(&id) {
                continue;
            }
            let fallback = if let Some(by_chunk) = self.world.mob_rows.get(&id) {
                by_chunk
                    .iter()
                    .find(|((cz, _, _), _)| *cz == z)
                    .or_else(|| by_chunk.iter().next())
                    .map(|(_, r)| r)
            } else if let Some((from_key, row)) = self.world.recently_deleted_mobs.get(&id) {
                let target_key = (mz, chunk(mx), chunk(my));
                if *from_key != target_key {
                    Some(row)
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(row) = fallback {
                atoms.push(relocate_replay_row(row, mx, my));
            }
        }
        let screen = if !self.world.screen_masters.is_empty() {
            let mut s = self.world.screen_masters.clone();
            apply_lighting_mode_to_screen_masters(&mut s, self.lighting_mode);
            s
        } else {
            let cache_key = (self.world.hints_rev, self.backfill_hints_rev, self.lighting_mode);
            if let Some((wrev, brev, mode, cached)) = &self.cached_synth_screen {
                if (*wrev, *brev, *mode) == cache_key {
                    cached.clone()
                } else {
                    let mut merged = self.world.plane_hints.clone();
                    merged.merge_from(&self.backfill_plane_hints);
                    let built = synthesize_replay_plane_masters(&[], &merged, self.lighting_mode);
                    self.cached_synth_screen =
                        Some((cache_key.0, cache_key.1, cache_key.2, built.clone()));
                    built
                }
            } else {
                let mut merged = self.world.plane_hints.clone();
                merged.merge_from(&self.backfill_plane_hints);
                let built = synthesize_replay_plane_masters(&[], &merged, self.lighting_mode);
                self.cached_synth_screen =
                    Some((cache_key.0, cache_key.1, cache_key.2, built.clone()));
                built
            }
        };
        let mut v = json!({"t":"view","cx":x,"cy":y,"cz":z,"rx":7,"ry":7,"wt":self.world.wt,"tl":self.archive.header.tick_lag,"eyeId":self.follow,"atoms":atoms,"screen":screen,"pipeline":true});
        if free_cam && (sub_x != 0 || sub_y != 0) {
            v["eyeStep"] = json!([sub_x, sub_y]);
        }
        Ok(self.apps.decode_view_json(&v)?)
    }
    fn advance_to(&mut self, target: u32, seek: bool) -> Result<Vec<SessionEvent>> {
        let target = target.clamp(self.archive.index.segments[0].start_tick, self.last());
        if seek || self.rows.is_empty() {
            self.world = World::default();
            self.minimap_cache.clear();
            self.cached_synth_screen = None;
            self.z_levels_cache = None;
            self.rev_clock = self.rev_clock.saturating_add(1);
            self.z_levels_rev = self.z_levels_rev.saturating_add(1);
            self.mobs_rev = self.mobs_rev.saturating_add(1);
            self.chat_rev = self.chat_rev.saturating_add(1);
            self.stat_rev = self.stat_rev.saturating_add(1);
            self.chat.clear();
            self.apps = ViewAppearances::new();
            self.segment = self.archive.keyframe(target);
            let seg = self.archive.segment(self.segment)?;
            if seg.from_base {
                let bases = self.archive.base_chunks(self.segment)?;
                self.world
                    .seed_base(bases, &mut self.rev_clock, &mut self.z_levels_rev);
            }
            self.rows = seg.ticks;
            self.cursor = 0;
            self.debt = 0.;
        }
        let mut out = vec![];
        let mut changed = self.dirty || seek;
        loop {
            if self.cursor >= self.rows.len() {
                if self
                    .archive
                    .index
                    .segments
                    .get(self.segment + 1)
                    .is_none_or(|e| e.start_tick > target)
                {
                    break;
                }
                self.segment += 1;
                let seg = self.archive.segment(self.segment)?;
                self.rows = seg.ticks;
                self.cursor = 0;
                if self.archive.index.segments[self.segment].keyframe {
                    self.world = World::default();
                    self.minimap_cache.clear();
                    self.cached_synth_screen = None;
                    self.z_levels_cache = None;
                    self.rev_clock = self.rev_clock.saturating_add(1);
                    self.z_levels_rev = self.z_levels_rev.saturating_add(1);
                    self.apps = ViewAppearances::new();
                    if seg.from_base {
                        let bases = self.archive.base_chunks(self.segment)?;
                        self.world
                            .seed_base(bases, &mut self.rev_clock, &mut self.z_levels_rev);
                    }
                }
                continue;
            }
            let n = self.rows[self.cursor]["tick"]
                .as_u64()
                .ok_or("Invalid tick")? as u32;
            if n > target {
                break;
            }
            let t = self.rows[self.cursor].take();
            self.cursor += 1;
            changed = true;
            self.apply(n, &t, &mut out, !seek || n == target)?;
        }
        self.tick = target;
        if target == self.last() {
            self.playing = false;
        }
        if !self.initial_camera_placed
            && self.follow.is_none()
            && (self.archive.flags & POV_SINGLE_VIEW == 0)
        {
            self.initial_camera_placed = true;
            // For local files, do a brief bounded base-chunk hydration before initial camera
            // placement so early-round station chunks are already visible on frame 0 without
            // blocking remote HTTP opens.
            if !self.archive.is_remote() && !self.backfill_complete {
                let _ = self.hydrate_step(Duration::from_millis(45));
            }
            let prev_z = self.camera[2];
            let station_z = self.pick_initial_station_z();
            self.camera[2] = station_z;
            if station_z != prev_z
                || self.is_camera_in_empty_space(self.camera[0], self.camera[1], station_z)
            {
                if let Some((nx, ny)) = self.find_station_center_landing(station_z) {
                    let max_x = self.archive.header.max_x.clamp(1, 10_000_000) as i32;
                    let max_y = self.archive.header.max_y.clamp(1, 10_000_000) as i32;
                    self.camera[0] = nx.clamp(1, max_x);
                    self.camera[1] = ny.clamp(1, max_y);
                    self.camera_frac = [f64::from(self.camera[0]), f64::from(self.camera[1])];
                }
            }
            changed = true;
        }
        self.dirty = false;
        if !changed {
            return Ok(out);
        }
        let mut v = self.slice()?;
        if !(0..=128).contains(&v.rx)
            || !(0..=128).contains(&v.ry)
            || v.cx.unsigned_abs() > 10_000_000
            || v.cy.unsigned_abs() > 10_000_000
            || v.atoms
                .iter()
                .any(|a| a.x.unsigned_abs() > 10_000_000 || a.y.unsigned_abs() > 10_000_000)
        {
            return Err("Invalid replay viewport".into());
        }
        v.wt = Some(self.world.wt);
        out.insert(
            0,
            SessionEvent::Clock {
                wt: self.world.wt,
                tl: v.tl,
            },
        );
        out.insert(1, SessionEvent::View(Box::new(v)));
        if seek {
            if let Some((active, panels)) = self.world.statpanels.clone() {
                out.push(SessionEvent::StatPanels { active, panels });
            }
        }
        Ok(out)
    }
    pub fn seek(&mut self, t: u32) -> Result<Vec<SessionEvent>> {
        self.advance_to(t, true)
    }
    pub fn seek_forward(&mut self, t: u32) -> Result<Vec<SessionEvent>> {
        self.advance_to(t, false)
    }
    pub fn advance(&mut self, secs: f64) -> Result<Vec<SessionEvent>> {
        if self.rows.is_empty() {
            return self.seek(self.tick);
        }
        // Full-world segment ticks are simulation tick_count, often sparse
        // when record_hz < world.fps. POV ticks use the recorder clock.
        let rate = self.tick_rate();
        if self.playing {
            self.debt += secs * self.speed * rate;
        }
        let steps = if self.playing {
            (self.debt as u32).min(64)
        } else {
            0
        };
        if steps == 0 && !self.dirty {
            return Ok(vec![]);
        }
        self.debt -= steps as f64;
        self.advance_to(self.tick.saturating_add(steps), false)
    }
    fn apply_camera_coords(&mut self, c: &Value) -> bool {
        if self.archive.flags & POV_SINGLE_VIEW != 0 {
            return false;
        }
        let h = &self.archive.header;
        let mut changed = false;
        let prev_z = self.camera[2];
        for (i, (key, max)) in [("x", h.max_x), ("y", h.max_y), ("z", h.max_z)]
            .into_iter()
            .enumerate()
        {
            if let Ok(n) = coord(&c[key]) {
                self.camera[i] = n.clamp(1, max.clamp(1, 10_000_000) as i32);
                if i < 2 {
                    self.camera_frac[i] = f64::from(self.camera[i]);
                }
                changed = true;
            }
        }
        if self.camera[2] != prev_z {
            self.minimap_z = None;
        }
        if changed {
            self.follow = None;
            self.initial_camera_placed = true;
            self.dirty = true;
        }
        changed
    }
    pub fn control(&mut self, c: &Value) -> Result<Vec<SessionEvent>> {
        let action = c["action"].as_str().unwrap_or("");
        if self.archive.flags & POV_SINGLE_VIEW != 0
            && matches!(action, "camera" | "follow" | "pan" | "z" | "minimap")
        {
            return Ok(vec![]);
        }
        match action {
            "play" => {
                self.playing = self.tick < self.last();
                self.debt = 0.0;
            }
            "pause" => {
                self.playing = false;
                self.debt = 0.0;
            }
            "speed" => {
                if let Some(s) = c["speed"].as_f64().filter(|s| SPEEDS.contains(s)) {
                    self.speed = s
                }
            }
            "step" => {
                self.playing = false;
                self.debt = 0.0;
                return self.seek(
                    self.tick
                        .saturating_add_signed(coord(&c["delta"])?.signum()),
                );
            }
            "seek" => {
                self.apply_camera_coords(c);
                return self.seek(c["tick"].as_u64().ok_or("Missing tick")?.try_into()?);
            }
            "jump" => {
                self.apply_camera_coords(c);
                if let Some(tick) = c["tick"].as_u64() {
                    return self.seek(tick.try_into()?);
                }
            }
            "follow" => {
                self.follow = c["id"].as_u64().or_else(|| c["mob_id"].as_u64());
                self.initial_camera_placed = true;
                self.minimap_z = None;
                // Apply optional fallback coords immediately so clicking a player jumps
                // cleanly even if they momentarily left `world.mobs` (e.g. inside a pod/locker).
                let h = &self.archive.header;
                for (i, (key, max)) in [("x", h.max_x), ("y", h.max_y), ("z", h.max_z)]
                    .into_iter()
                    .enumerate()
                {
                    if let Ok(n) = coord(&c[key]) {
                        self.camera[i] = n.clamp(1, max.clamp(1, 10_000_000) as i32);
                        if i < 2 {
                            self.camera_frac[i] = f64::from(self.camera[i]);
                        }
                    }
                }
                self.dirty = true;
            }
            "lighting" => {
                if let Some(mode) = c["mode"].as_str().and_then(ReplayLightingMode::parse) {
                    if self.lighting_mode != mode {
                        self.lighting_mode = mode;
                        self.dirty = true;
                    }
                }
            }
            "minimap" => {
                if let Ok(z) = coord(&c["z"]) {
                    let max_z = self.archive.header.max_z.clamp(1, 10_000_000) as i32;
                    let clamped = z.clamp(1, max_z);
                    self.minimap_active = true;
                    self.minimap_z = Some(clamped);
                    let _ = self.build_minimap_grid(clamped, !self.archive.is_remote());
                }
            }
            "minimap_close" => {
                self.minimap_active = false;
            }
            "camera" | "pan" | "z" => {
                self.follow = None;
                self.initial_camera_placed = true;
                let prev_z = self.camera[2];
                let explicit_xy = c.get("x").and_then(Value::as_f64).is_some()
                    || c.get("y").and_then(Value::as_f64).is_some()
                    || c.get("dx").and_then(Value::as_f64).is_some()
                    || c.get("dy").and_then(Value::as_f64).is_some();
                let h = &self.archive.header;
                for (i, (key, d, max)) in [
                    ("x", "dx", h.max_x),
                    ("y", "dy", h.max_y),
                ]
                .into_iter()
                .enumerate()
                {
                    let max_f = f64::from(max.clamp(1, 10_000_000) as i32);
                    let base = c
                        .get(key)
                        .and_then(Value::as_f64)
                        .filter(|v| v.is_finite())
                        .unwrap_or(self.camera_frac[i]);
                    let delta = c
                        .get(d)
                        .and_then(Value::as_f64)
                        .filter(|v| v.is_finite())
                        .unwrap_or(0.0);
                    let next = (base + delta).clamp(1.0, max_f);
                    self.camera_frac[i] = next;
                    self.camera[i] = next.round() as i32;
                }
                let max_z = h.max_z.clamp(1, 10_000_000) as i32;
                let next_z = coord(&c["z"]).unwrap_or(self.camera[2]) + coord(&c["dz"]).unwrap_or(0);
                self.camera[2] = next_z.clamp(1, max_z);
                if self.camera[2] != prev_z {
                    self.minimap_z = None;
                    if action == "z"
                        && !explicit_xy
                        && self.is_camera_in_empty_space(
                            self.camera[0],
                            self.camera[1],
                            self.camera[2],
                        )
                    {
                        if let Some((nx, ny)) = self.find_best_landing_spot(self.camera[2]) {
                            let max_x = self.archive.header.max_x.clamp(1, 10_000_000) as i32;
                            let max_y = self.archive.header.max_y.clamp(1, 10_000_000) as i32;
                            self.camera[0] = nx.clamp(1, max_x);
                            self.camera[1] = ny.clamp(1, max_y);
                            self.camera_frac = [f64::from(self.camera[0]), f64::from(self.camera[1])];
                        }
                    }
                }
                self.dirty = true;
            }
            _ => {}
        }
        self.advance(0.)
    }
}
