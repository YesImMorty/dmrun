//! Pure-Rust GAGS (Greyscale Auto-Generated Sprites) discovery, inspection, and live compositor.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};
use dm::dmi::{Dir, Metadata};
use lodepng::RGBA;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::base64;
use crate::dmi_codec::{encode_rgba_png, extract_sprite_frame};

const MAX_GAGS_JSON_BYTES: u64 = 2 << 20;

fn default_south_dir() -> i32 {
    2
}

/// Summary entry returned when discovering GAGS JSON configs in a workspace.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GagsListEntry {
    pub path: String,
    pub name: String,
    pub state_count: usize,
    pub color_slots: usize,
}

/// Detailed metadata for a single GAGS JSON config.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GagsConfigInfo {
    pub path: String,
    pub name: String,
    pub states: Vec<String>,
    pub color_slots: usize,
    pub color_ids: Vec<u32>,
    pub inferred_icon_path: Option<String>,
    pub raw_config: Value,
}

/// Request payload for rendering a live GAGS preview.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GagsRenderRequest {
    pub config_path: String,
    #[serde(default)]
    pub icon_state: Option<String>,
    #[serde(default)]
    pub icon_path: Option<String>,
    #[serde(default)]
    pub colors: Vec<String>,
    #[serde(default = "default_south_dir")]
    pub dir: i32,
    #[serde(default)]
    pub frame: u32,
}

/// Per-layer diagnostic trace produced during GAGS compositing.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GagsLayerTrace {
    pub layer_type: String,
    pub icon_state: Option<String>,
    pub blend_mode: String,
    pub applied_color: Option<String>,
    pub found: bool,
}

/// Rendered preview PNG and layer metadata returned to the client.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GagsRenderResponse {
    pub config_path: String,
    pub icon_state: String,
    pub icon_path: Option<String>,
    pub width: u32,
    pub height: u32,
    pub dir: i32,
    pub png_base64: String,
    pub layers: Vec<GagsLayerTrace>,
    pub missing_icon: Option<String>,
}

/// Scan workspace for TGstation / NovaSector GAGS JSON configuration files.
pub fn list_gags_configs(workspace_root: &Path) -> Vec<GagsListEntry> {
    let json_files = crate::list_files_by_ext(workspace_root, "json", None, 0);
    let mut entries = Vec::new();

    for entry in json_files {
        if entry.size == 0 || entry.size > MAX_GAGS_JSON_BYTES {
            continue;
        }
        // Skip common non-GAGS frontend/build trees.
        if entry.path.starts_with("tgui/")
            || entry.path.starts_with("tools/")
            || entry.path.starts_with("dist/")
            || entry.path.starts_with("client/")
        {
            continue;
        }
        let Ok(full_path) = crate::resolve_sandboxed_path(workspace_root, &entry.path) else {
            continue;
        };
        let Ok(bytes) = read_bounded(&full_path, MAX_GAGS_JSON_BYTES) else {
            continue;
        };
        let in_gags_dir = entry.path.contains("greyscale/json_configs/")
            || entry.path.contains("/GAGS/")
            || entry.path.contains("gags/");
        if !in_gags_dir
            && !contains_subslice(&bytes, b"\"icon_state\"")
            && !contains_subslice(&bytes, b"\"layer_group\"")
        {
            continue;
        }
        let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        let Some(obj) = val.as_object() else {
            continue;
        };
        let mut state_count = 0usize;
        let mut has_gags_layer = false;
        let mut color_ids = BTreeSet::new();
        for v in obj.values() {
            if let Some(arr) = v.as_array() {
                state_count += 1;
                if array_has_gags_layer(arr) {
                    has_gags_layer = true;
                }
                collect_color_ids(v, &mut color_ids);
            }
        }
        if !has_gags_layer || state_count == 0 {
            continue;
        }
        let name = Path::new(&entry.path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&entry.name)
            .to_owned();
        entries.push(GagsListEntry {
            path: entry.path,
            name,
            state_count,
            color_slots: count_color_slots(&color_ids),
        });
    }

    entries.sort_by(|a, b| a.path.cmp(&b.path));
    entries
}

/// Inspect a single GAGS JSON config, returning its states, color slots, and inferred `.dmi` path.
pub fn inspect_gags_config(workspace_root: &Path, rel_path: &str) -> Result<GagsConfigInfo> {
    let full_path = crate::resolve_sandboxed_path(workspace_root, rel_path)?;
    let bytes = read_bounded(&full_path, MAX_GAGS_JSON_BYTES)
        .with_context(|| format!("failed to read GAGS config '{rel_path}'"))?;
    let raw_config: Value = serde_json::from_slice(&bytes)
        .with_context(|| format!("invalid JSON in GAGS config '{rel_path}'"))?;
    let obj = raw_config
        .as_object()
        .ok_or_else(|| anyhow!("GAGS config '{rel_path}' root must be a JSON object"))?;

    let mut states = Vec::new();
    let mut color_ids_set = BTreeSet::new();
    let mut referenced_states = Vec::new();
    for (k, v) in obj {
        if v.is_array() {
            states.push(k.clone());
            collect_color_ids(v, &mut color_ids_set);
            collect_referenced_icon_states(v, &mut referenced_states);
        }
    }

    let color_slots = count_color_slots(&color_ids_set);
    let color_ids: Vec<u32> = color_ids_set.into_iter().collect();
    let inferred_icon_path = infer_icon_path(workspace_root, rel_path, &raw_config, &referenced_states);
    let name = Path::new(rel_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(rel_path)
        .to_owned();

    Ok(GagsConfigInfo {
        path: rel_path.to_owned(),
        name,
        states,
        color_slots,
        color_ids,
        inferred_icon_path,
        raw_config,
    })
}

/// Render a live pure-Rust GAGS preview for the requested state, direction, and palette.
pub fn render_gags_preview(
    workspace_root: &Path,
    req: &GagsRenderRequest,
) -> Result<GagsRenderResponse> {
    let config_full = crate::resolve_sandboxed_path(workspace_root, &req.config_path)?;
    let bytes = read_bounded(&config_full, MAX_GAGS_JSON_BYTES)
        .with_context(|| format!("failed to read GAGS config '{}'", req.config_path))?;
    let raw_config: Value = serde_json::from_slice(&bytes)
        .with_context(|| format!("invalid JSON in GAGS config '{}'", req.config_path))?;
    let obj = raw_config
        .as_object()
        .ok_or_else(|| anyhow!("GAGS config '{}' root must be a JSON object", req.config_path))?;

    let mut all_color_ids = BTreeSet::new();
    for v in obj.values() {
        if v.is_array() {
            collect_color_ids(v, &mut all_color_ids);
        }
    }
    let zero_based = all_color_ids.contains(&0);

    let chosen_state = match req.icon_state.as_deref().filter(|s| !s.is_empty()) {
        Some(st) => st.to_owned(),
        None => obj
            .iter()
            .find_map(|(k, v)| v.is_array().then(|| k.clone()))
            .ok_or_else(|| anyhow!("GAGS config '{}' contains no icon states", req.config_path))?,
    };
    let layers_val = obj
        .get(&chosen_state)
        .and_then(Value::as_array)
        .ok_or_else(|| {
            anyhow!(
                "icon_state '{}' not found in GAGS config '{}'",
                chosen_state,
                req.config_path
            )
        })?;

    let mut referenced_states = Vec::new();
    collect_referenced_icon_states(&Value::Array(layers_val.clone()), &mut referenced_states);

    let explicit_icon = req
        .icon_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let resolved_rel_icon = if let Some(p) = explicit_icon {
        // Validate sandbox immediately even if the file does not exist yet.
        let _ = crate::resolve_sandboxed_path(workspace_root, p)?;
        Some(p.to_owned())
    } else {
        infer_icon_path(workspace_root, &req.config_path, &raw_config, &referenced_states)
    };

    let loaded_dmi = match resolved_rel_icon.as_deref() {
        Some(rel) => {
            let full = crate::resolve_sandboxed_path(workspace_root, rel)?;
            if full.is_file() {
                match dm::dmi::read_png(&full).and_then(|b| Metadata::from_bytes(&b)) {
                    Ok((bitmap, meta)) => Some((rel.to_owned(), bitmap, meta)),
                    Err(e) => {
                        return render_synthetic_fallback(
                            req,
                            &chosen_state,
                            layers_val,
                            zero_based,
                            Some(rel.to_owned()),
                            format!("failed to decode DMI '{rel}': {e}"),
                        );
                    }
                }
            } else {
                None
            }
        }
        None => None,
    };

    let Some((icon_rel, bitmap, meta)) = loaded_dmi else {
        let missing_msg = resolved_rel_icon
            .clone()
            .unwrap_or_else(|| format!("no matching .dmi found for '{}'", req.config_path));
        return render_synthetic_fallback(
            req,
            &chosen_state,
            layers_val,
            zero_based,
            resolved_rel_icon,
            missing_msg,
        );
    };

    let width = meta.width.max(1);
    let height = meta.height.max(1);
    let dir = Dir::from_int(req.dir).unwrap_or(Dir::South);
    let mut trace = Vec::new();

    let ctx = RenderCtx {
        workspace_root,
        bitmap: &bitmap,
        meta: &meta,
        width,
        height,
        dir,
        frame: req.frame,
        colors: &req.colors,
        zero_based,
    };

    let canvas = eval_layer_group(&ctx, layers_val, &mut trace)?
        .unwrap_or_else(|| vec![RGBA::new(0, 0, 0, 0); (width as usize) * (height as usize)]);
    let png = encode_rgba_png(&canvas, width, height)?;

    Ok(GagsRenderResponse {
        config_path: req.config_path.clone(),
        icon_state: chosen_state,
        icon_path: Some(icon_rel),
        width,
        height,
        dir: dir.to_int(),
        png_base64: base64::encode(&png),
        layers: trace,
        missing_icon: None,
    })
}

struct RenderCtx<'a> {
    workspace_root: &'a Path,
    bitmap: &'a lodepng::Bitmap<RGBA>,
    meta: &'a Metadata,
    width: u32,
    height: u32,
    dir: Dir,
    frame: u32,
    colors: &'a [String],
    zero_based: bool,
}

fn eval_layer_group(
    ctx: &RenderCtx<'_>,
    layers: &[Value],
    trace: &mut Vec<GagsLayerTrace>,
) -> Result<Option<Vec<RGBA>>> {
    let mut canvas: Option<Vec<RGBA>> = None;

    for item in layers {
        if let Some(nested) = item.as_array() {
            // TGstation implicit layer group: nested JSON array.
            let blend_str = nested
                .first()
                .and_then(|v| v.get("blend_mode"))
                .and_then(Value::as_str)
                .unwrap_or("overlay");
            let mode = BlendMode::parse(blend_str);
            if let Some(sub) = eval_layer_group(ctx, nested, trace)? {
                blend_onto(&mut canvas, &sub, mode);
            }
            continue;
        }

        let Some(obj) = item.as_object() else {
            continue;
        };
        let layer_type = obj
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("icon_state");
        let blend_str = obj
            .get("blend_mode")
            .and_then(Value::as_str)
            .unwrap_or("overlay");
        let mode = BlendMode::parse(blend_str);

        match layer_type {
            "icon_state" => {
                let state_name = obj
                    .get("icon_state")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let tint = resolve_first_layer_color(obj.get("color_ids"), ctx.colors, ctx.zero_based);

                let frame_pixels = if let Some(override_icon) =
                    obj.get("icon_file").and_then(Value::as_str).filter(|s| !s.is_empty())
                {
                    load_override_state(ctx, override_icon, state_name)
                } else {
                    extract_sprite_frame(ctx.bitmap, ctx.meta, state_name, ctx.dir, ctx.frame)
                };

                let found = frame_pixels.is_some();
                trace.push(GagsLayerTrace {
                    layer_type: "icon_state".to_owned(),
                    icon_state: Some(state_name.to_owned()),
                    blend_mode: blend_str.to_owned(),
                    applied_color: tint.as_ref().map(|(hex, _)| hex.clone()),
                    found,
                });

                if let Some(mut pixels) = frame_pixels {
                    if let Some((_, color)) = tint {
                        tint_multiply(&mut pixels, color);
                    }
                    blend_onto(&mut canvas, &pixels, mode);
                }
            }
            "layer_group" => {
                let children = obj
                    .get("layers")
                    .or_else(|| obj.get("children"))
                    .and_then(Value::as_array);
                let tint = resolve_first_layer_color(obj.get("color_ids"), ctx.colors, ctx.zero_based);
                trace.push(GagsLayerTrace {
                    layer_type: "layer_group".to_owned(),
                    icon_state: None,
                    blend_mode: blend_str.to_owned(),
                    applied_color: tint.as_ref().map(|(hex, _)| hex.clone()),
                    found: children.is_some(),
                });
                if let Some(children) = children {
                    if let Some(mut sub) = eval_layer_group(ctx, children, trace)? {
                        if let Some((_, color)) = tint {
                            tint_multiply(&mut sub, color);
                        }
                        blend_onto(&mut canvas, &sub, mode);
                    }
                }
            }
            "color_matrix" => {
                let applied = obj
                    .get("color_matrix")
                    .and_then(parse_color_matrix)
                    .map(|mat| {
                        if let Some(buf) = canvas.as_mut() {
                            for px in buf.iter_mut() {
                                *px = apply_color_matrix(*px, &mat);
                            }
                        }
                    })
                    .is_some();
                trace.push(GagsLayerTrace {
                    layer_type: "color_matrix".to_owned(),
                    icon_state: None,
                    blend_mode: blend_str.to_owned(),
                    applied_color: None,
                    found: applied,
                });
            }
            other => {
                trace.push(GagsLayerTrace {
                    layer_type: other.to_owned(),
                    icon_state: obj
                        .get("icon_state")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    blend_mode: blend_str.to_owned(),
                    applied_color: resolve_first_layer_color(
                        obj.get("color_ids"),
                        ctx.colors,
                        ctx.zero_based,
                    )
                    .map(|(hex, _)| hex),
                    found: false,
                });
            }
        }
    }

    Ok(canvas)
}

fn load_override_state(ctx: &RenderCtx<'_>, rel_icon: &str, state_name: &str) -> Option<Vec<RGBA>> {
    let full = crate::resolve_sandboxed_path(ctx.workspace_root, rel_icon).ok()?;
    let bytes = dm::dmi::read_png(&full).ok()?;
    let (bitmap, meta) = Metadata::from_bytes(&bytes).ok()?;
    if meta.width != ctx.width || meta.height != ctx.height {
        return None;
    }
    extract_sprite_frame(&bitmap, &meta, state_name, ctx.dir, ctx.frame)
}

fn render_synthetic_fallback(
    req: &GagsRenderRequest,
    chosen_state: &str,
    layers_val: &[Value],
    zero_based: bool,
    icon_path: Option<String>,
    missing_reason: String,
) -> Result<GagsRenderResponse> {
    let width = 32u32;
    let height = 32u32;
    let mut trace = Vec::new();
    let mut swatches = Vec::new();
    collect_synthetic_trace(layers_val, &req.colors, zero_based, &mut trace, &mut swatches);

    // Build a clean 32x32 dark checkerboard with color swatch bands representing active layers.
    let mut pixels = vec![RGBA::new(0, 0, 0, 0); (width * height) as usize];
    for y in 0..height {
        for x in 0..width {
            let checker = ((x / 4) + (y / 4)) % 2 == 0;
            let bg = if checker {
                RGBA::new(28, 34, 46, 255)
            } else {
                RGBA::new(20, 25, 35, 255)
            };
            pixels[(y * width + x) as usize] = bg;
        }
    }
    if !swatches.is_empty() {
        let band_h = (20 / swatches.len() as u32).max(2);
        for (idx, col) in swatches.iter().enumerate() {
            let y0 = 6 + (idx as u32) * band_h;
            let y1 = (y0 + band_h).min(height - 6);
            for y in y0..y1 {
                for x in 6..(width - 6) {
                    pixels[(y * width + x) as usize] = *col;
                }
            }
        }
    }

    let png = encode_rgba_png(&pixels, width, height)?;
    let dir = Dir::from_int(req.dir).unwrap_or(Dir::South);
    Ok(GagsRenderResponse {
        config_path: req.config_path.clone(),
        icon_state: chosen_state.to_owned(),
        icon_path,
        width,
        height,
        dir: dir.to_int(),
        png_base64: base64::encode(&png),
        layers: trace,
        missing_icon: Some(missing_reason),
    })
}

fn collect_synthetic_trace(
    layers: &[Value],
    colors: &[String],
    zero_based: bool,
    trace: &mut Vec<GagsLayerTrace>,
    swatches: &mut Vec<RGBA>,
) {
    for item in layers {
        if let Some(arr) = item.as_array() {
            collect_synthetic_trace(arr, colors, zero_based, trace, swatches);
            continue;
        }
        let Some(obj) = item.as_object() else {
            continue;
        };
        let layer_type = obj
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("icon_state");
        let blend_mode = obj
            .get("blend_mode")
            .and_then(Value::as_str)
            .unwrap_or("overlay");
        let tint = resolve_first_layer_color(obj.get("color_ids"), colors, zero_based);
        if let Some((_, rgba)) = tint {
            swatches.push(rgba);
        }
        trace.push(GagsLayerTrace {
            layer_type: layer_type.to_owned(),
            icon_state: obj
                .get("icon_state")
                .and_then(Value::as_str)
                .map(str::to_owned),
            blend_mode: blend_mode.to_owned(),
            applied_color: tint.map(|(hex, _)| hex),
            found: false,
        });
        if layer_type == "layer_group" {
            if let Some(children) = obj
                .get("layers")
                .or_else(|| obj.get("children"))
                .and_then(Value::as_array)
            {
                collect_synthetic_trace(children, colors, zero_based, trace, swatches);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlendMode {
    Overlay,
    Multiply,
    Add,
    Subtract,
    Underlay,
    Or,
    And,
}

impl BlendMode {
    fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "multiply" | "icon_multiply" => Self::Multiply,
            "add" | "icon_add" => Self::Add,
            "subtract" | "icon_subtract" => Self::Subtract,
            "underlay" | "icon_underlay" => Self::Underlay,
            "or" | "icon_or" => Self::Or,
            "and" | "icon_and" => Self::And,
            _ => Self::Overlay,
        }
    }
}

#[inline]
fn mul8(a: u8, b: u8) -> u8 {
    ((u16::from(a) * u16::from(b) + 127) / 255) as u8
}

#[inline]
fn union_alpha(a: u8, b: u8) -> u8 {
    let inv = mul8(255 - a, 255 - b);
    255 - inv
}

fn over(src: RGBA, dst: RGBA) -> RGBA {
    if src.a == 255 || dst.a == 0 {
        return src;
    }
    if src.a == 0 {
        return dst;
    }
    let sa = u32::from(src.a);
    let da = u32::from(dst.a);
    let inv_sa = 255 - sa;
    let out_a = sa + ((da * inv_sa + 127) / 255);
    if out_a == 0 {
        return RGBA::new(0, 0, 0, 0);
    }
    let denom = out_a * 255;
    let ch = |sc: u8, dc: u8| -> u8 {
        let num = u32::from(sc) * sa * 255 + u32::from(dc) * da * inv_sa;
        ((num + denom / 2) / denom).min(255) as u8
    };
    RGBA::new(
        ch(src.r, dst.r),
        ch(src.g, dst.g),
        ch(src.b, dst.b),
        out_a.min(255) as u8,
    )
}

fn tint_multiply(pixels: &mut [RGBA], color: RGBA) {
    for px in pixels.iter_mut() {
        if px.a == 0 {
            continue;
        }
        px.r = mul8(px.r, color.r);
        px.g = mul8(px.g, color.g);
        px.b = mul8(px.b, color.b);
        px.a = mul8(px.a, color.a);
    }
}

fn blend_pixel(dst: RGBA, src: RGBA, mode: BlendMode) -> RGBA {
    match mode {
        BlendMode::Overlay => over(src, dst),
        BlendMode::Underlay => over(dst, src),
        BlendMode::Add | BlendMode::Subtract | BlendMode::Multiply if dst.a == 0 => dst,
        BlendMode::Add | BlendMode::Subtract | BlendMode::Multiply if src.a == 0 => src,
        BlendMode::Add => RGBA::new(
            dst.r.saturating_add(src.r),
            dst.g.saturating_add(src.g),
            dst.b.saturating_add(src.b),
            mul8(dst.a, src.a),
        ),
        BlendMode::Subtract => RGBA::new(
            dst.r.saturating_sub(src.r),
            dst.g.saturating_sub(src.g),
            dst.b.saturating_sub(src.b),
            mul8(dst.a, src.a),
        ),
        BlendMode::Multiply => RGBA::new(
            mul8(dst.r, src.r),
            mul8(dst.g, src.g),
            mul8(dst.b, src.b),
            mul8(dst.a, src.a),
        ),
        BlendMode::Or if dst.a == 0 => src,
        BlendMode::Or if src.a == 0 => dst,
        BlendMode::Or => RGBA::new(
            dst.r.saturating_add(src.r),
            dst.g.saturating_add(src.g),
            dst.b.saturating_add(src.b),
            union_alpha(dst.a, src.a),
        ),
        BlendMode::And => RGBA::new(dst.r & src.r, dst.g & src.g, dst.b & src.b, dst.a & src.a),
    }
}

fn blend_onto(canvas: &mut Option<Vec<RGBA>>, layer: &[RGBA], mode: BlendMode) {
    match canvas {
        None => *canvas = Some(layer.to_vec()),
        Some(dst) => {
            for (d, s) in dst.iter_mut().zip(layer.iter()) {
                *d = blend_pixel(*d, *s, mode);
            }
        }
    }
}

fn resolve_first_layer_color(
    color_ids: Option<&Value>,
    colors: &[String],
    zero_based: bool,
) -> Option<(String, RGBA)> {
    let arr = color_ids?.as_array()?;
    let first = arr.first()?;
    if let Some(literal) = first.as_str() {
        let rgba = parse_hex_color(literal)?;
        return Some((literal.to_owned(), rgba));
    }
    let idx_raw = first.as_u64()? as usize;
    let slot = if zero_based {
        idx_raw
    } else {
        idx_raw.checked_sub(1)?
    };
    let hex = colors.get(slot)?;
    let rgba = parse_hex_color(hex)?;
    Some((hex.clone(), rgba))
}

/// Parse `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, or basic CSS/BYOND color names.
pub(crate) fn parse_hex_color(s: &str) -> Option<RGBA> {
    let s = s.trim();
    match s.to_ascii_lowercase().as_str() {
        "white" => return Some(RGBA::new(255, 255, 255, 255)),
        "black" => return Some(RGBA::new(0, 0, 0, 255)),
        "red" => return Some(RGBA::new(255, 0, 0, 255)),
        "green" => return Some(RGBA::new(0, 255, 0, 255)),
        "blue" => return Some(RGBA::new(0, 0, 255, 255)),
        "gray" | "grey" => return Some(RGBA::new(128, 128, 128, 255)),
        _ => {}
    }
    let h = s.strip_prefix('#').unwrap_or(s);
    if !h.is_ascii() {
        return None;
    }
    let hex = |start: usize, len: usize| u8::from_str_radix(&h[start..start + len], 16).ok();
    match h.len() {
        3 => Some(RGBA::new(hex(0, 1)? * 17, hex(1, 1)? * 17, hex(2, 1)? * 17, 255)),
        4 => Some(RGBA::new(
            hex(0, 1)? * 17,
            hex(1, 1)? * 17,
            hex(2, 1)? * 17,
            hex(3, 1)? * 17,
        )),
        6 => Some(RGBA::new(hex(0, 2)?, hex(2, 2)?, hex(4, 2)?, 255)),
        8 => Some(RGBA::new(hex(0, 2)?, hex(2, 2)?, hex(4, 2)?, hex(6, 2)?)),
        _ => None,
    }
}

fn parse_color_matrix(val: &Value) -> Option<[[f32; 4]; 5]> {
    let arr = val.as_array()?;
    if arr.len() < 16 {
        return None;
    }
    let nums: Vec<f32> = arr
        .iter()
        .take(20)
        .map(|v| v.as_f64().map(|f| f as f32))
        .collect::<Option<_>>()?;
    let mut m = [[0.0f32; 4]; 5];
    for r in 0..4 {
        for c in 0..4 {
            m[r][c] = nums[r * 4 + c];
        }
    }
    if nums.len() >= 20 {
        m[4].copy_from_slice(&nums[16..20]);
    }
    Some(m)
}

fn apply_color_matrix(p: RGBA, m: &[[f32; 4]; 5]) -> RGBA {
    let v = [p.r, p.g, p.b, p.a];
    let ch = |c: usize| -> u8 {
        let mut x = f64::from(m[4][c]) * 255.0;
        for i in 0..4 {
            x += f64::from(v[i]) * f64::from(m[i][c]);
        }
        x.round().clamp(0.0, 255.0) as u8
    };
    RGBA::new(ch(0), ch(1), ch(2), ch(3))
}

fn array_has_gags_layer(arr: &[Value]) -> bool {
    for item in arr {
        if let Some(nested) = item.as_array() {
            if array_has_gags_layer(nested) {
                return true;
            }
        } else if let Some(obj) = item.as_object() {
            if let Some(t) = obj.get("type").and_then(Value::as_str) {
                if matches!(t, "icon_state" | "layer_group" | "reference") {
                    return true;
                }
            }
        }
    }
    false
}

fn collect_color_ids(val: &Value, out: &mut BTreeSet<u32>) {
    match val {
        Value::Array(arr) => {
            for item in arr {
                collect_color_ids(item, out);
            }
        }
        Value::Object(obj) => {
            if let Some(ids) = obj.get("color_ids").and_then(Value::as_array) {
                for id in ids {
                    if let Some(n) = id.as_u64().and_then(|v| u32::try_from(v).ok()) {
                        out.insert(n);
                    }
                }
            }
            for key in ["layers", "children"] {
                if let Some(nested) = obj.get(key) {
                    collect_color_ids(nested, out);
                }
            }
        }
        _ => {}
    }
}

fn collect_referenced_icon_states(val: &Value, out: &mut Vec<String>) {
    match val {
        Value::Array(arr) => {
            for item in arr {
                collect_referenced_icon_states(item, out);
            }
        }
        Value::Object(obj) => {
            if obj.get("type").and_then(Value::as_str) == Some("icon_state") {
                if let Some(st) = obj.get("icon_state").and_then(Value::as_str) {
                    if !st.is_empty() && !out.iter().any(|s| s == st) {
                        out.push(st.to_owned());
                    }
                }
            }
            for key in ["layers", "children"] {
                if let Some(nested) = obj.get(key) {
                    collect_referenced_icon_states(nested, out);
                }
            }
        }
        _ => {}
    }
}

fn count_color_slots(ids: &BTreeSet<u32>) -> usize {
    let Some(&max_id) = ids.iter().next_back() else {
        return 0;
    };
    if ids.contains(&0) {
        (max_id as usize) + 1
    } else {
        max_id as usize
    }
}

fn infer_icon_path(
    workspace_root: &Path,
    config_rel_path: &str,
    raw_config: &Value,
    referenced_states: &[String],
) -> Option<String> {
    // 1. Explicit root-level `icon_file` field.
    if let Some(icon_file) = raw_config
        .get("icon_file")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        if crate::resolve_sandboxed_path(workspace_root, icon_file)
            .is_ok_and(|p| p.is_file())
        {
            return Some(icon_file.to_owned());
        }
    }

    // 2. Layer-level `icon_file` field.
    if let Some(icon_file) = find_first_layer_icon_file(raw_config) {
        if crate::resolve_sandboxed_path(workspace_root, &icon_file)
            .is_ok_and(|p| p.is_file())
        {
            return Some(icon_file);
        }
    }

    // 3. Sibling `.dmi` next to the JSON config.
    let cfg_path = Path::new(config_rel_path);
    let stem = cfg_path.file_stem()?.to_str()?;
    let sibling = cfg_path.with_extension("dmi");
    let sibling_str = sibling.to_string_lossy().replace('\\', "/");
    if crate::resolve_sandboxed_path(workspace_root, &sibling_str).is_ok_and(|p| p.is_file()) {
        return Some(sibling_str);
    }

    // 4. DM greyscale config definition binding (`json_config = '...'` -> `icon_file = '...'`).
    if let Some(dm_icon) = infer_from_dm_config(workspace_root, config_rel_path) {
        if crate::resolve_sandboxed_path(workspace_root, &dm_icon).is_ok_and(|p| p.is_file()) {
            return Some(dm_icon);
        }
    }

    // 5. Match by `.dmi` stem in workspace (`icons/` prioritized).
    let dmis = crate::list_files_by_ext(workspace_root, "dmi", None, 2000);
    let stem_lower = stem.to_ascii_lowercase();
    if let Some(entry) = dmis.iter().find(|e| {
        Path::new(&e.path)
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case(&stem_lower))
    }) {
        return Some(entry.path.clone());
    }

    // 6. Probe DMI metadata headers for a `.dmi` containing the first referenced `icon_state`.
    if let Some(first_state) = referenced_states.first() {
        let needle = dm::dmi::StateIndex::from(first_state.as_str());
        for entry in dmis.iter().take(128) {
            if let Ok(full) = crate::resolve_sandboxed_path(workspace_root, &entry.path) {
                if let Ok(meta) = Metadata::read_description(&full) {
                    if meta.get_icon_state(&needle).is_some() {
                        return Some(entry.path.clone());
                    }
                }
            }
        }
    }

    None
}

fn find_first_layer_icon_file(val: &Value) -> Option<String> {
    match val {
        Value::Array(arr) => arr.iter().find_map(find_first_layer_icon_file),
        Value::Object(obj) => {
            if let Some(s) = obj
                .get("icon_file")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                return Some(s.to_owned());
            }
            for v in obj.values() {
                if let Some(found) = find_first_layer_icon_file(v) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

fn infer_from_dm_config(workspace_root: &Path, config_rel_path: &str) -> Option<String> {
    let search_dirs = [
        "code/datums/greyscale/config_types",
        "code/modules/greyscale",
        "modular_nova/modules/GAGS",
    ];
    let file_name = Path::new(config_rel_path).file_name()?.to_str()?;
    for dir in search_dirs {
        let dir_path = workspace_root.join(dir);
        if !dir_path.is_dir() {
            continue;
        }
        let dms = crate::list_files_by_ext(&dir_path, "dm", None, 256);
        for dm_entry in dms {
            let full = dir_path.join(&dm_entry.path);
            let Ok(text) = std::fs::read_to_string(&full) else {
                continue;
            };
            if !text.contains(file_name) {
                continue;
            }
            // Scan datum blocks in the DM file to find the matching `json_config` and its `icon_file`.
            let mut block_icon: Option<String> = None;
            let mut block_matched = false;
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("/datum/greyscale_config") {
                    if block_matched {
                        if let Some(icon) = block_icon.take() {
                            return Some(icon);
                        }
                    }
                    block_icon = None;
                    block_matched = false;
                } else if let Some(rest) = trimmed.strip_prefix("icon_file") {
                    if let Some(path) = extract_quoted_resource(rest) {
                        block_icon = Some(path);
                    }
                } else if let Some(rest) = trimmed.strip_prefix("json_config") {
                    if let Some(path) = extract_quoted_resource(rest) {
                        if path == config_rel_path || path.ends_with(file_name) {
                            block_matched = true;
                        }
                    }
                }
            }
            if block_matched {
                if let Some(icon) = block_icon {
                    return Some(icon);
                }
            }
        }
    }
    None
}

fn extract_quoted_resource(rhs: &str) -> Option<String> {
    let after_eq = rhs.split_once('=')?.1.trim();
    let quote = after_eq.chars().next()?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    let inner = &after_eq[1..];
    let end = inner.find(quote)?;
    Some(inner[..end].to_owned())
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        bail!("file '{}' exceeds size limit ({limit} bytes)", path.display());
    }
    Ok(bytes)
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dmi_codec::{write_dmi_bytes, DmiStateDto};

    fn make_synthetic_gags_dmi(path: &Path) {
        // 3 states in a 3x1 sheet (96x32):
        //  - "base":   left half (x 0..16) bright white (255,255,255,255), right half (16..32) mid grey (128,128,128,255)
        //  - "shade":  top half (y 0..16) 50% grey (128,128,128,255), bottom half (16..32) white (255,255,255,255)
        //  - "stripe": center strip (x 10..22, y 10..22) opaque white (255,255,255,255), elsewhere transparent
        let w = 32u32;
        let h = 32u32;
        let sw = 96u32;
        let sh = 32u32;
        let mut rgba = vec![0u8; (sw * sh * 4) as usize];

        let mut set_px = |slot: u32, x: u32, y: u32, px: [u8; 4]| {
            let idx = (((y * sw) + (slot * w + x)) * 4) as usize;
            rgba[idx..idx + 4].copy_from_slice(&px);
        };

        for y in 0..h {
            for x in 0..w {
                let v = if x < 16 { 255 } else { 128 };
                set_px(0, x, y, [v, v, v, 255]);
                let sv = if y < 16 { 128 } else { 255 };
                set_px(1, x, y, [sv, sv, sv, 255]);
                if (10..22).contains(&x) && (10..22).contains(&y) {
                    set_px(2, x, y, [255, 255, 255, 255]);
                }
            }
        }

        let states = vec![
            DmiStateDto {
                name: "base".to_owned(),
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
                name: "shade".to_owned(),
                dirs: 1,
                frames: 1,
                delays: vec![1.0],
                rewind: false,
                loop_count: 0,
                movement: false,
                hotspot: None,
                first_slot: 1,
            },
            DmiStateDto {
                name: "stripe".to_owned(),
                dirs: 1,
                frames: 1,
                delays: vec![1.0],
                rewind: false,
                loop_count: 0,
                movement: false,
                hotspot: None,
                first_slot: 2,
            },
        ];
        let bytes = write_dmi_bytes(w, h, &states, &rgba, sw, sh).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn gags_render_tints_and_composites_multiply_and_overlay() {
        let dir = tempfile::tempdir().unwrap();
        let dmi_path = dir.path().join("icons/jumpsuit.dmi");
        make_synthetic_gags_dmi(&dmi_path);

        let cfg_rel = "code/modules/greyscale/json_configs/jumpsuit.json";
        let cfg_path = dir.path().join(cfg_rel);
        std::fs::create_dir_all(cfg_path.parent().unwrap()).unwrap();
        let cfg_json = r##"{
            "icon_file": "icons/jumpsuit.dmi",
            "jumpsuit": [
                {
                    "type": "icon_state",
                    "icon_state": "base",
                    "blend_mode": "overlay",
                    "color_ids": [0]
                },
                {
                    "type": "icon_state",
                    "icon_state": "shade",
                    "blend_mode": "multiply"
                },
                {
                    "type": "layer_group",
                    "blend_mode": "overlay",
                    "layers": [
                        {
                            "type": "icon_state",
                            "icon_state": "stripe",
                            "blend_mode": "overlay",
                            "color_ids": [1]
                        }
                    ]
                }
            ]
        }"##;
        std::fs::write(&cfg_path, cfg_json).unwrap();

        let listed = list_gags_configs(dir.path());
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].path, cfg_rel);
        assert_eq!(listed[0].color_slots, 2);

        let info = inspect_gags_config(dir.path(), cfg_rel).unwrap();
        assert_eq!(info.states, vec!["jumpsuit"]);
        assert_eq!(info.color_ids, vec![0, 1]);
        assert_eq!(info.color_slots, 2);
        assert_eq!(info.inferred_icon_path.as_deref(), Some("icons/jumpsuit.dmi"));

        let res = render_gags_preview(
            dir.path(),
            &GagsRenderRequest {
                config_path: cfg_rel.to_owned(),
                icon_state: Some("jumpsuit".to_owned()),
                icon_path: None,
                colors: vec!["#ff3344".to_owned(), "#22cc88".to_owned()],
                dir: 2,
                frame: 0,
            },
        )
        .unwrap();

        assert!(res.missing_icon.is_none());
        assert_eq!(res.width, 32);
        assert_eq!(res.height, 32);

        let png = base64::decode(&res.png_base64).unwrap();
        let bmp = lodepng::decode32(&png).unwrap();
        assert_eq!(bmp.width, 32);
        assert_eq!(bmp.height, 32);

        // Bottom-left (x=4, y=24): base=(255,255,255) * #ff3344, shade=(255,255,255) -> (255, 51, 68, 255).
        assert_eq!(bmp.buffer[24 * 32 + 4], RGBA::new(0xff, 0x33, 0x44, 255));

        // Top-left (x=4, y=4): base * #ff3344 multiplied by shade(128) -> ~half brightness.
        let shaded = bmp.buffer[4 * 32 + 4];
        assert_eq!(shaded, RGBA::new(mul8(0xff, 128), mul8(0x33, 128), mul8(0x44, 128), 255));

        // Center stripe (x=14, y=14): overlaid stripe tinted with #22cc88 -> (0x22, 0xcc, 0x88, 255).
        assert_eq!(bmp.buffer[14 * 32 + 14], RGBA::new(0x22, 0xcc, 0x88, 255));
    }

    #[test]
    fn gags_supports_one_based_tgstation_colors_and_missing_icon_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_rel = "code/datums/greyscale/json_configs/bandana.json";
        let cfg_path = dir.path().join(cfg_rel);
        std::fs::create_dir_all(cfg_path.parent().unwrap()).unwrap();
        std::fs::write(
            &cfg_path,
            r#"{
                "bandana": [
                    { "type": "icon_state", "icon_state": "bandana_cloth", "blend_mode": "overlay", "color_ids": [1] },
                    { "type": "icon_state", "icon_state": "bandana_trim", "blend_mode": "overlay", "color_ids": [2] }
                ]
            }"#,
        )
        .unwrap();

        let info = inspect_gags_config(dir.path(), cfg_rel).unwrap();
        assert_eq!(info.color_slots, 2);
        assert_eq!(info.color_ids, vec![1, 2]);
        assert!(info.inferred_icon_path.is_none());

        let res = render_gags_preview(
            dir.path(),
            &GagsRenderRequest {
                config_path: cfg_rel.to_owned(),
                icon_state: None,
                icon_path: None,
                colors: vec!["#3366ff".to_owned(), "#ffaa00".to_owned()],
                dir: 2,
                frame: 0,
            },
        )
        .unwrap();

        assert!(res.missing_icon.is_some());
        assert_eq!(res.layers.len(), 2);
        assert_eq!(res.layers[0].applied_color.as_deref(), Some("#3366ff"));
        assert_eq!(res.layers[1].applied_color.as_deref(), Some("#ffaa00"));
        let png = base64::decode(&res.png_base64).unwrap();
        let bmp = lodepng::decode32(&png).unwrap();
        assert_eq!((bmp.width, bmp.height), (32, 32));
    }

    #[test]
    fn gags_supports_add_subtract_nested_arrays_and_literal_hex_colors() {
        let dir = tempfile::tempdir().unwrap();
        make_synthetic_gags_dmi(&dir.path().join("icons/fx.dmi"));
        let cfg_rel = "gags/fx.json";
        let cfg_path = dir.path().join(cfg_rel);
        std::fs::create_dir_all(cfg_path.parent().unwrap()).unwrap();
        std::fs::write(
            &cfg_path,
            r##"{
                "icon_file": "icons/fx.dmi",
                "glow": [
                    { "type": "icon_state", "icon_state": "base", "blend_mode": "overlay", "color_ids": ["#402010"] },
                    [
                        { "type": "icon_state", "icon_state": "stripe", "blend_mode": "add", "color_ids": [0] },
                        { "type": "icon_state", "icon_state": "stripe", "blend_mode": "subtract", "color_ids": [1] }
                    ]
                ]
            }"##,
        )
        .unwrap();

        let res = render_gags_preview(
            dir.path(),
            &GagsRenderRequest {
                config_path: cfg_rel.to_owned(),
                icon_state: Some("glow".to_owned()),
                icon_path: None,
                colors: vec!["#303030".to_owned(), "#101010".to_owned()],
                dir: 2,
                frame: 0,
            },
        )
        .unwrap();
        assert!(res.missing_icon.is_none());
        let bmp = lodepng::decode32(base64::decode(&res.png_base64).unwrap()).unwrap();
        // Inside stripe (14,14): sub-group = #303030 - #101010 = (0x20,0x20,0x20),
        // added to base(255)*#402010 = (0x40,0x20,0x10) => (0x60,0x40,0x30,255).
        assert_eq!(bmp.buffer[14 * 32 + 14], RGBA::new(0x60, 0x40, 0x30, 255));
    }
}
