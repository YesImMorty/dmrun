//! Immutable wire rows live in the client snapshots which actually use them.
//! Evicting a snapshot releases its witnesses. Admission of new witnesses is
//! also limited across all clients, including overlapping old/new snapshots.
use super::*;
use crate::appearance::TurfVisibility;
use std::cell::Cell;
use std::mem::size_of;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

static NEXT_APP_CACHE_UID: AtomicU64 = AtomicU64::new(1);

pub(super) const CACHE_BYTES: usize = 96 << 20;
pub(super) const CACHE_ROWS: usize = 262_144;

#[cfg(test)]
thread_local! {
    pub(super) static EXAMPLE_REUSE: Cell<bool> = const { Cell::new(true) };
    pub(super) static EXAMPLE_HITS: Cell<usize> = const { Cell::new(0) };
    pub(super) static POSE_FAST_HITS: Cell<usize> = const { Cell::new(0) };
    pub(super) static POSE_DELTA_PTR_EQ_HITS: Cell<usize> = const { Cell::new(0) };
}

#[derive(Default)]
pub(super) struct Budget {
    pub bytes: Cell<usize>,
    pub rows: Cell<usize>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Placement {
    World { x: i32, y: i32, z: i32, rank: u8, glide: Option<u32> },
    Image {
        x: i32,
        y: i32,
        z: i32,
        rank: u8,
        glide: u32,
        loc: ObjId,
        anchor: [f32; 2],
        mouse: u8,
        loc_plane: u32,
        loc_layer: u32,
        loc_alpha: u32,
        force_reset_alpha: bool,
    },
    Screen,
    ScreenImage {
        host: ObjId,
        anchor_x: i32,
        anchor_y: i32,
        loc_plane: u32,
        loc_layer: u32,
        loc_alpha: u32,
        non_override: bool,
    },
}

const SCREEN_KEYWORDS: [&str; 9] = [
    "CENTER", "WEST", "EAST", "NORTH", "SOUTH", "LEFT", "RIGHT", "TOP", "BOTTOM",
];

fn is_screen_keyword_prefix(up: &str) -> bool {
    SCREEN_KEYWORDS.iter().any(|kw| {
        up == *kw
            || up
                .strip_prefix(kw)
                .is_some_and(|r| r.starts_with('+') || r.starts_with('-') || r.starts_with(' '))
    })
}

fn split_map_prefix(piece: &str) -> (Option<&str>, &str) {
    let Some((prefix, rest)) = piece.split_once(':') else {
        return (None, piece);
    };
    let p = prefix.trim();
    let rest = rest.trim();
    if p.is_empty() || rest.is_empty() {
        return (None, piece);
    }
    let first = p.as_bytes()[0];
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return (None, piece);
    }
    if !p.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'[' | b']')) {
        return (None, piece);
    }
    let up = p.to_ascii_uppercase();
    if is_screen_keyword_prefix(&up) {
        return (None, piece);
    }
    (Some(p), rest)
}

fn split_screen_range(piece: &str) -> (&str, Option<&str>) {
    let lower = piece.to_ascii_lowercase();
    if let Some(pos) = lower.find(" to ") {
        let a = piece[..pos].trim();
        let b = piece[pos + 4..].trim();
        if !b.is_empty() {
            return (a, Some(b));
        }
    }
    (piece, None)
}

fn starts_with_word(up: &str, words: &[&str]) -> bool {
    words.iter().any(|w| {
        up.strip_prefix(w)
            .is_some_and(|r| r.is_empty() || !r.as_bytes()[0].is_ascii_alphabetic())
    })
}

/// Parse one or more chained signed numeric pixel offset terms (`"6"`, `"-4"`, `"--6"`, `"+-4"`),
/// mirroring `crates/dmrun-client-core/src/screen_loc.rs::parse_signed_sum`.
fn parse_signed_sum(input: &str) -> Option<f32> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i == len {
        return None;
    }
    let mut total = 0.0_f32;
    let mut term_idx = 0usize;
    while i < len {
        let mut sign = 1.0_f32;
        let mut sign_count = 0usize;
        while i < len && matches!(bytes[i], b'+' | b'-') {
            if bytes[i] == b'-' {
                sign = -sign;
            }
            sign_count += 1;
            if sign_count > 2 {
                return None;
            }
            i += 1;
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
        }
        if term_idx > 0 && sign_count == 0 {
            return None;
        }
        let num_start = i;
        let mut digits = 0usize;
        let mut saw_dot = false;
        while i < len {
            let b = bytes[i];
            if b.is_ascii_digit() {
                digits += 1;
                i += 1;
            } else if b == b'.' && !saw_dot {
                saw_dot = true;
                i += 1;
            } else {
                break;
            }
        }
        if digits == 0 {
            return None;
        }
        let num = input[num_start..i].parse::<f32>().ok()?;
        if !num.is_finite() {
            return None;
        }
        total += sign * num;
        term_idx += 1;
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
    }
    (term_idx > 0).then_some(total)
}

fn shift_screen_axis(axis: &str, delta: i32) -> String {
    let trimmed = axis.trim();
    if delta == 0 || trimmed.is_empty() {
        return trimmed.to_owned();
    }
    match trimmed.split_once(':') {
        Some((tile_expr, px_expr)) => {
            if px_expr.contains(':') {
                return trimmed.to_owned();
            }
            let Some(px) = parse_signed_sum(px_expr) else {
                return trimmed.to_owned();
            };
            let total = f64::from(px) + f64::from(delta);
            let tile = tile_expr.trim();
            if total.fract() == 0.0 && total >= f64::from(i32::MIN) && total <= f64::from(i32::MAX) {
                format!("{tile}:{}", total as i32)
            } else {
                format!("{tile}:{total}")
            }
        }
        None => format!("{trimmed}:{delta}"),
    }
}

fn shift_screen_point(part: &str, dx: i32, dy: i32) -> String {
    let trimmed = part.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match trimmed.split_once(',') {
        Some((a, b)) => {
            let raw_a = a.trim();
            let raw_b = b.trim();
            let a_up = raw_a.to_ascii_uppercase();
            let b_up = raw_b.to_ascii_uppercase();
            let a_is_vert = starts_with_word(&a_up, &["NORTH", "SOUTH", "TOP", "BOTTOM"]);
            let b_is_horiz = starts_with_word(&b_up, &["EAST", "WEST", "LEFT", "RIGHT"]);
            let (da, db) = if a_is_vert || b_is_horiz { (dy, dx) } else { (dx, dy) };
            format!("{},{}", shift_screen_axis(raw_a, da), shift_screen_axis(raw_b, db))
        }
        None => {
            let up = trimmed.to_ascii_uppercase();
            if starts_with_word(&up, &["CENTER"]) {
                format!("{},{}", shift_screen_axis(trimmed, dx), shift_screen_axis("CENTER", dy))
            } else {
                trimmed.to_owned()
            }
        }
    }
}

/// Shift every coordinate in a BYOND `screen_loc` string by `(dx, dy)` logical pixels,
/// matching `crates/dmrun-client-core/src/screen_loc.rs` syntax (`;` clauses, optional
/// `map_id:` prefix, ` to ` ranges, single `"CENTER"`, and swapped vertical/horizontal keywords).
pub(super) fn shift_screen_loc(spec: &str, dx: i32, dy: i32) -> String {
    if dx == 0 && dy == 0 {
        return spec.to_owned();
    }
    let mut out = String::with_capacity(spec.len() + 16);
    for (idx, raw_piece) in spec.split(';').enumerate() {
        if idx > 0 {
            out.push(';');
        }
        let piece = raw_piece.trim();
        if piece.is_empty() {
            continue;
        }
        let (map_prefix, body) = split_map_prefix(piece);
        if let Some(prefix) = map_prefix {
            out.push_str(prefix);
            out.push(':');
        }
        let (part_a, part_b) = split_screen_range(body);
        out.push_str(&shift_screen_point(part_a, dx, dy));
        if let Some(b) = part_b {
            out.push_str(" to ");
            out.push_str(&shift_screen_point(b, dx, dy));
        }
    }
    out
}

type Locale = Option<std::num::NonZeroU64>;

struct Witness {
    placement: Placement,
    locale: Locale,
    name: Rc<str>,
    screen_loc: Option<Rc<str>>,
    icon_size: (u16, u16),
    inputs: Rc<proof::Proof>,
    budget: Rc<Budget>,
    bytes: usize,
}

impl Drop for Witness {
    fn drop(&mut self) {
        self.budget.bytes.set(self.budget.bytes.get() - self.bytes);
        self.budget.rows.set(self.budget.rows.get() - 1);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Pose {
    pub x: i32,
    pub y: i32,
    pub sx: i32,
    pub sy: i32,
    pub px: i32,
    pub py: i32,
    pub dir: i32,
    pub glide: u32,
    pub rank: u8,
    pub name_start: u16,
}

#[derive(Clone, Copy)]
pub(super) struct PoseDelta {
    pub id: ObjId,
    pub x: i32,
    pub y: i32,
    pub sx: i32,
    pub sy: i32,
    pub dir: i32,
    pub glide: u32,
}

fn scan_json_value(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start;
    let mut depth = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() {
                    match bytes[i] {
                        b'\\' => i += 2,
                        b'"' => { i += 1; break; }
                        _ => i += 1,
                    }
                }
                if depth == 0 { return Some(i); }
            }
            b'{' | b'[' => { depth += 1; i += 1; }
            b'}' | b']' => {
                if depth == 0 { return Some(i); }
                depth -= 1;
                i += 1;
                if depth == 0 { return Some(i); }
            }
            b',' if depth == 0 => return Some(i),
            _ => i += 1,
        }
    }
    (depth == 0).then_some(i)
}

fn next_kept_field<'a>(bytes: &'a [u8], pos: &mut usize) -> Option<&'a [u8]> {
    loop {
        if bytes.get(*pos) == Some(&b',') { *pos += 1; }
        if *pos >= bytes.len() || bytes[*pos] == b'}' { return None; }
        if bytes[*pos] != b'"' { return None; }
        let field_start = *pos;
        let mut i = *pos + 1;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => i += 2,
                b'"' => break,
                _ => i += 1,
            }
        }
        if bytes.get(i) != Some(&b'"') || bytes.get(i + 1) != Some(&b':') { return None; }
        let key = &bytes[field_start + 1..i];
        let val_end = scan_json_value(bytes, i + 2)?;
        *pos = val_end;
        if !matches!(key, b"d" | b"step" | b"x" | b"y") {
            return Some(&bytes[field_start..val_end]);
        }
    }
}

fn app_eq_ignoring_pose(a: &str, b: &str) -> bool {
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    if ab.first() != Some(&b'{') || bb.first() != Some(&b'{') { return false; }
    let (mut pa, mut pb) = (1, 1);
    loop {
        match (next_kept_field(ab, &mut pa), next_kept_field(bb, &mut pb)) {
            (Some(fa), Some(fb)) if fa == fb => {}
            (None, None) => return ab.get(pa) == Some(&b'}') && bb.get(pb) == Some(&b'}'),
            _ => return false,
        }
    }
}

/// Shared, thread-safe lazily-derived appearance caches (`slot_tag`, JSON layer spans,
/// parsed `BinaryApp`, DMRB `LayerTemplate`, and SS14 parsed appearance data). Every field
/// is a pure deterministic function of the serialized appearance JSON slice, so identical
/// appearances (tile crossings, `common_appearance` clones, and `GLIDE_SIZE`-only updates)
/// share one `Arc` and monotonic `uid`.
pub(super) struct CachedAppearance {
    pub(super) uid: u64,
    pub(super) slot_tag: OnceLock<dictionary::SlotTag>,
    pub(super) layers: OnceLock<Box<[dictionary::Layer]>>,
    pub(super) binary_app: OnceLock<Option<dmrun_protocol::binary_view::BinaryApp>>,
    pub(super) binary_layers: OnceLock<Option<Box<super::binary_wire::LayerTemplate>>>,
    pub(super) ss14_app: OnceLock<Option<Arc<crate::net::Ss14AppData>>>,
}

impl CachedAppearance {
    #[inline]
    pub(super) fn new() -> Self {
        Self {
            uid: NEXT_APP_CACHE_UID.fetch_add(1, Ordering::Relaxed),
            slot_tag: OnceLock::new(),
            layers: OnceLock::new(),
            binary_app: OnceLock::new(),
            binary_layers: OnceLock::new(),
            ss14_app: OnceLock::new(),
        }
    }

    #[inline]
    pub(super) fn ss14_app(&self, raw_app_json: &str) -> Option<Arc<crate::net::Ss14AppData>> {
        self.ss14_app
            .get_or_init(|| crate::net::ss14::build_ss14_app_data(self.uid, raw_app_json).map(Arc::new))
            .clone()
    }
}

impl Default for CachedAppearance {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone)]
pub(super) enum Ss14CachedRow {
    Atom(Arc<crate::net::Ss14AtomRowData>),
    Screen(Arc<crate::net::Ss14ScreenRowData>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PoseMode {
    None,
    Browser,
    Ss14 { tl_unchanged: bool },
}

#[inline]
fn parse_ss14_json_str_token(s: &str) -> Option<(String, &str)> {
    let bytes = s.as_bytes();
    if *bytes.first()? != b'"' {
        return None;
    }
    let mut i = 1;
    let mut has_escape = false;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                has_escape = true;
                i += 2;
            }
            b'"' => {
                let text = if !has_escape {
                    s[1..i].to_owned()
                } else {
                    serde_json::from_str::<String>(&s[..=i]).ok()?
                };
                return Some((text, &s[i + 1..]));
            }
            _ => i += 1,
        }
    }
    None
}

#[inline]
fn parse_ss14_opt_f32_token(tok: &str) -> Option<Option<f32>> {
    if tok == "null" {
        return Some(None);
    }
    tok.parse::<f32>().ok().map(Some)
}

#[inline]
fn ss14_f32_to_opt_i32(v: Option<f32>) -> Option<i32> {
    v.filter(|n| n.is_finite())
        .map(|n| f64::from(n).round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32)
}

fn parse_ss14_atom_row_fast(row: &WireRow) -> Option<crate::net::Ss14AtomRowData> {
    let json = &row.json;
    if row.appearance.start < 2 || row.appearance.end >= json.len() {
        return None;
    }
    let prefix = &json[1..row.appearance.start - 1];
    let (_, rest) = prefix.split_once(',')?;
    let (xs, rest) = rest.split_once(',')?;
    let (ys, rest) = rest.split_once(',')?;
    let (rs, name_tok) = rest.split_once(',')?;
    let x: i32 = xs.parse().ok()?;
    let y: i32 = ys.parse().ok()?;
    let rank: u8 = rs.parse().ok()?;
    let (name, _) = parse_ss14_json_str_token(name_tok)?;
    let app = row.app_cache.ss14_app(&json[row.appearance.clone()])?;

    let suffix = &json[row.appearance.end..json.len() - 1];
    let (glide, is_image, image_loc_id, image_anchor_x, image_anchor_y, image_mouse, image_loc_plane) =
        if suffix.is_empty() {
            if app.has_img_flag {
                (0.0, true, app.img_json_loc, 0.0, 0.0, None, None)
            } else {
                (0.0, false, None, 0.0, 0.0, None, None)
            }
        } else if let Some(tail) = suffix.strip_prefix(',') {
            let mut parts = tail.split(',');
            let g = parse_ss14_opt_f32_token(parts.next()?)?.filter(|n| n.is_finite()).unwrap_or(0.0);
            if let Some(loc_s) = parts.next() {
                let loc_id = loc_s.parse::<u32>().ok().filter(|&n| n != 0);
                let anchor_x = parts
                    .next()
                    .and_then(|s| parse_ss14_opt_f32_token(s).flatten())
                    .filter(|n| n.is_finite())
                    .unwrap_or(0.0);
                let anchor_y = parts
                    .next()
                    .and_then(|s| parse_ss14_opt_f32_token(s).flatten())
                    .filter(|n| n.is_finite())
                    .unwrap_or(0.0);
                let mouse = parts
                    .next()
                    .and_then(|s| parse_ss14_opt_f32_token(s).flatten())
                    .filter(|n| n.is_finite())
                    .map(|n| (n.round().clamp(0.0, 255.0) as u8).min(2));
                let loc_plane = ss14_f32_to_opt_i32(
                    parts.next().and_then(|s| parse_ss14_opt_f32_token(s).flatten()),
                );
                (g, true, loc_id, anchor_x, anchor_y, mouse, loc_plane)
            } else if app.has_img_flag {
                (g, true, app.img_json_loc, 0.0, 0.0, None, None)
            } else {
                (g, false, None, 0.0, 0.0, None, None)
            }
        } else if app.has_img_flag {
            (0.0, true, app.img_json_loc, 0.0, 0.0, None, None)
        } else {
            (0.0, false, None, 0.0, 0.0, None, None)
        };

    Some(crate::net::Ss14AtomRowData {
        id: row.id.0,
        x,
        y,
        rank,
        name: name.into_boxed_str(),
        app,
        glide,
        is_image,
        image_loc_id,
        image_anchor_x,
        image_anchor_y,
        image_mouse,
        image_loc_plane,
    })
}

fn parse_ss14_atom_row_fallback(row: &WireRow) -> Option<crate::net::Ss14AtomRowData> {
    let val: serde_json::Value = serde_json::from_str(&row.json).ok()?;
    let arr = val.as_array()?;
    if arr.len() < 6 {
        return None;
    }
    let id = u32::try_from(arr[0].as_u64()?).ok()?;
    let x = arr[1].as_i64()? as i32;
    let y = arr[2].as_i64()? as i32;
    let rank = arr[3].as_u64().unwrap_or(1) as u8;
    let name = arr[4].as_str().unwrap_or("").to_owned();
    let app = if !row.appearance.is_empty() {
        row.app_cache.ss14_app(&row.json[row.appearance.clone()])?
    } else {
        Arc::new(crate::net::ss14::build_ss14_app_data_from_value(row.app_cache.uid, arr[5].clone()))
    };
    let glide = arr.get(6).and_then(serde_json::Value::as_f64).unwrap_or(0.0) as f32;
    let (is_image, image_loc_id, image_anchor_x, image_anchor_y, image_mouse, image_loc_plane) =
        if arr.len() >= 8 {
            let loc_id = arr
                .get(7)
                .and_then(serde_json::Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .filter(|&n| n != 0);
            let anchor_x = arr
                .get(8)
                .and_then(serde_json::Value::as_f64)
                .filter(|n| n.is_finite())
                .map_or(0.0, |n| n as f32);
            let anchor_y = arr
                .get(9)
                .and_then(serde_json::Value::as_f64)
                .filter(|n| n.is_finite())
                .map_or(0.0, |n| n as f32);
            let mouse = arr
                .get(10)
                .and_then(serde_json::Value::as_f64)
                .filter(|n| n.is_finite())
                .map(|n| (n.round().clamp(0.0, 255.0) as u8).min(2));
            let loc_plane = arr
                .get(11)
                .and_then(serde_json::Value::as_f64)
                .filter(|n| n.is_finite())
                .map(|n| n.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32);
            (true, loc_id, anchor_x, anchor_y, mouse, loc_plane)
        } else if app.has_img_flag {
            (true, app.img_json_loc, 0.0, 0.0, None, None)
        } else {
            (false, None, 0.0, 0.0, None, None)
        };
    Some(crate::net::Ss14AtomRowData {
        id,
        x,
        y,
        rank,
        name: name.into_boxed_str(),
        app,
        glide,
        is_image,
        image_loc_id,
        image_anchor_x,
        image_anchor_y,
        image_mouse,
        image_loc_plane,
    })
}

fn parse_ss14_screen_row_fast(row: &WireRow) -> Option<crate::net::Ss14ScreenRowData> {
    let json = &row.json;
    if row.appearance.start < 2 || row.appearance.end >= json.len() {
        return None;
    }
    let prefix = &json[1..row.appearance.start - 1];
    let (_, rest) = prefix.split_once(',')?;
    let (screen_loc, rest) = parse_ss14_json_str_token(rest)?;
    let rest = rest.strip_prefix(',')?;
    let (name, _) = parse_ss14_json_str_token(rest)?;
    let app = row.app_cache.ss14_app(&json[row.appearance.clone()])?;
    Some(crate::net::Ss14ScreenRowData {
        id: row.id.0,
        screen_loc: screen_loc.into_boxed_str(),
        name: name.into_boxed_str(),
        app,
    })
}

fn parse_ss14_screen_row_fallback(row: &WireRow) -> Option<crate::net::Ss14ScreenRowData> {
    let val: serde_json::Value = serde_json::from_str(&row.json).ok()?;
    let arr = val.as_array()?;
    if arr.len() < 4 {
        return None;
    }
    let id = u32::try_from(arr[0].as_u64()?).ok()?;
    let screen_loc = arr[1].as_str().unwrap_or("").to_owned();
    let name = arr[2].as_str().unwrap_or("").to_owned();
    let app = if !row.appearance.is_empty() {
        row.app_cache.ss14_app(&row.json[row.appearance.clone()])?
    } else {
        Arc::new(crate::net::ss14::build_ss14_app_data_from_value(row.app_cache.uid, arr[3].clone()))
    };
    Some(crate::net::Ss14ScreenRowData {
        id,
        screen_loc: screen_loc.into_boxed_str(),
        name: name.into_boxed_str(),
        app,
    })
}

/// Rewrite ONLY the top-level pose fields (`"d"`, `"step"`, `"x"`, `"y"`) in the
/// prefix of an existing `write_view_appearance` JSON object, preserving the exact
/// canonical field order of `appearance.rs` and copying the entire tail verbatim.
///
/// Returns `Some(changed)` on success (`false` iff the output is byte-identical to
/// `old_app`), or `None` if a fallback to full `write_view_appearance` is required
/// (e.g. `"d"` changed on an atom with `vis_contents` that might inherit dir).
#[allow(clippy::too_many_arguments)]
fn rewrite_pose_appearance_json(
    out: &mut String,
    old_app: &str,
    dir: Option<f32>,
    step: [f32; 2],
    eff_x: Option<f32>,
    eff_y: Option<f32>,
    allow_dir_change: bool,
) -> Option<bool> {
    let bytes = old_app.as_bytes();
    if bytes.first() != Some(&b'{') || bytes.last() != Some(&b'}') {
        return None;
    }
    let start_out = out.len();
    out.push('{');
    let push_raw_field = |out: &mut String, field: &str| {
        if out.len() > start_out + 1 {
            out.push(',');
        }
        out.push_str(field);
    };

    let mut stage = 0u8;
    let mut old_d_val: Option<&str> = None;
    let mut pos = 1usize;
    let mut tail_start: Option<usize> = None;

    let flush_to = |target: u8, stage: &mut u8, out: &mut String| {
        if *stage < 1 && target >= 1 {
            if let Some(d) = dir {
                if out.len() > start_out + 1 {
                    out.push(',');
                }
                out.push_str("\"d\":");
                push_json_f32(out, d);
            }
            *stage = 1;
        }
        if *stage < 2 && target >= 2 {
            if step != [0.0, 0.0] {
                if out.len() > start_out + 1 {
                    out.push(',');
                }
                out.push_str("\"step\":[");
                push_json_f32(out, step[0]);
                out.push(',');
                push_json_f32(out, step[1]);
                out.push(']');
            }
            *stage = 2;
        }
        if *stage < 3 && target >= 3 {
            if let Some(x) = eff_x.filter(|&n| n != 0.0) {
                if out.len() > start_out + 1 {
                    out.push(',');
                }
                out.push_str("\"x\":");
                push_json_f32(out, x);
            }
            *stage = 3;
        }
        if *stage < 4 && target >= 4 {
            if let Some(y) = eff_y.filter(|&n| n != 0.0) {
                if out.len() > start_out + 1 {
                    out.push(',');
                }
                out.push_str("\"y\":");
                push_json_f32(out, y);
            }
            *stage = 4;
        }
    };

    while pos < bytes.len() {
        if bytes[pos] == b',' {
            pos += 1;
        }
        if bytes.get(pos) == Some(&b'}') {
            break;
        }
        if bytes.get(pos) != Some(&b'"') {
            out.truncate(start_out);
            return None;
        }
        let field_start = pos;
        let mut i = pos + 1;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => i += 2,
                b'"' => break,
                _ => i += 1,
            }
        }
        if bytes.get(i) != Some(&b'"') || bytes.get(i + 1) != Some(&b':') {
            out.truncate(start_out);
            return None;
        }
        let key = &bytes[field_start + 1..i];
        let val_start = i + 2;
        let Some(val_end) = scan_json_value(bytes, val_start) else {
            out.truncate(start_out);
            return None;
        };
        match key {
            b"particles" | b"i" | b"s" => {
                if stage > 0 {
                    out.truncate(start_out);
                    return None;
                }
                push_raw_field(out, &old_app[field_start..val_end]);
            }
            b"d" => {
                old_d_val = Some(&old_app[val_start..val_end]);
                flush_to(1, &mut stage, out);
            }
            b"vi" | b"ti" | b"m" | b"dp" => {
                if stage > 1 {
                    out.truncate(start_out);
                    return None;
                }
                flush_to(1, &mut stage, out);
                push_raw_field(out, &old_app[field_start..val_end]);
            }
            b"step" => {
                flush_to(2, &mut stage, out);
            }
            b"gs" | b"va" | b"l" | b"p" => {
                if stage > 2 {
                    out.truncate(start_out);
                    return None;
                }
                flush_to(2, &mut stage, out);
                push_raw_field(out, &old_app[field_start..val_end]);
            }
            b"x" => {
                flush_to(3, &mut stage, out);
            }
            b"y" => {
                flush_to(4, &mut stage, out);
            }
            _ => {
                flush_to(4, &mut stage, out);
                tail_start = Some(field_start);
                break;
            }
        }
        pos = val_end;
    }

    if !allow_dir_change {
        let mut new_d_buf = String::new();
        let new_d = dir.map(|d| {
            push_json_f32(&mut new_d_buf, d);
            new_d_buf.as_str()
        });
        if old_d_val != new_d {
            out.truncate(start_out);
            return None;
        }
    }

    flush_to(4, &mut stage, out);
    if let Some(ts) = tail_start {
        if out.len() > start_out + 1 {
            out.push(',');
        }
        out.push_str(&old_app[ts..]);
    } else {
        out.push('}');
    }
    let changed = &out[start_out..] != old_app;
    Some(changed)
}

/// Immutable, thread-safe wire payload for a row. Shared across clients and
/// safely read by parallel view encoder workers without cloning `Rc<Row>`.
pub(super) struct WireRow {
    pub id: ObjId,
    pub json: Box<str>,
    pub(super) appearance: std::ops::Range<usize>,
    pub(super) app_cache: Arc<CachedAppearance>,
    /// Shared identity token across pose-only updates (`STEP_X | STEP_Y | DIR | GLIDE_SIZE`
    /// and tile crossings) enabling O(1) `Arc::ptr_eq` in `pose_delta`.
    pub(super) pose_base: Arc<CachedAppearance>,
    pub(super) binary_cache: OnceLock<Box<super::binary_wire::CachedWireBinary>>,
    pub(super) ss14_cache: OnceLock<Option<Ss14CachedRow>>,
    pose: Option<Pose>,
}

impl WireRow {
    /// Lazily build/share the structured SS14 world atom row for this `WireRow`.
    #[inline]
    pub(super) fn ss14_atom(&self) -> Option<Arc<crate::net::Ss14AtomRowData>> {
        match self.ss14_cache.get_or_init(|| {
            parse_ss14_atom_row_fast(self)
                .or_else(|| parse_ss14_atom_row_fallback(self))
                .map(|r| Ss14CachedRow::Atom(Arc::new(r)))
        }) {
            Some(Ss14CachedRow::Atom(arc)) => Some(Arc::clone(arc)),
            _ => None,
        }
    }

    /// Lazily build/share the structured SS14 screen/HUD row for this `WireRow`.
    #[inline]
    pub(super) fn ss14_screen(&self) -> Option<Arc<crate::net::Ss14ScreenRowData>> {
        match self.ss14_cache.get_or_init(|| {
            parse_ss14_screen_row_fast(self)
                .or_else(|| parse_ss14_screen_row_fallback(self))
                .map(|r| Ss14CachedRow::Screen(Arc::new(r)))
        }) {
            Some(Ss14CachedRow::Screen(arc)) => Some(Arc::clone(arc)),
            _ => None,
        }
    }

    /// SS14 pose-only delta: ONLY when a movable changed `(x, y, step_x, step_y)` with
    /// identical `dir`, `glide` (and `tick_lag` when `glide != 0`), `pixel_x/y`, `name`,
    /// and appearance — guaranteeing OpenDream's `DreamAppearance` is 100% unchanged.
    #[inline]
    pub(super) fn ss14_pose_delta(&self, new: &WireRow, tl_unchanged: bool) -> Option<PoseDelta> {
        let (Some(a), Some(b)) = (self.pose, new.pose) else { return None };
        if a.rank == 0 || a.dir != b.dir || a.glide != b.glide {
            return None;
        }
        if !tl_unchanged && a.glide != 0.0_f32.to_bits() {
            return None;
        }
        self.pose_delta(new)
    }

    #[inline]
    fn pose_delta_for_mode(&self, new: &WireRow, mode: PoseMode) -> Option<PoseDelta> {
        match mode {
            PoseMode::None => None,
            PoseMode::Browser => self.pose_delta(new),
            PoseMode::Ss14 { tl_unchanged } => self.ss14_pose_delta(new, tl_unchanged),
        }
    }
    pub(super) fn pose_delta(&self, new: &WireRow) -> Option<PoseDelta> {
        let (Some(a), Some(b)) = (self.pose, new.pose) else { return None };
        if self.id != new.id || a.rank != b.rank || a.px != b.px || a.py != b.py {
            return None;
        }
        let a_name = self.json.get(a.name_start as usize..self.appearance.start.saturating_sub(1))?;
        let b_name = new.json.get(b.name_start as usize..new.appearance.start.saturating_sub(1))?;
        if a_name != b_name { return None; }
        let same_base = if Arc::ptr_eq(&self.pose_base, &new.pose_base) {
            #[cfg(test)]
            POSE_DELTA_PTR_EQ_HITS.with(|c| c.set(c.get() + 1));
            debug_assert!({
                let a_app = self.json.get(self.appearance.clone()).unwrap_or("");
                let b_app = new.json.get(new.appearance.clone()).unwrap_or("");
                app_eq_ignoring_pose(a_app, b_app)
            });
            true
        } else {
            let a_app = self.json.get(self.appearance.clone())?;
            let b_app = new.json.get(new.appearance.clone())?;
            app_eq_ignoring_pose(a_app, b_app)
        };
        same_base.then_some(PoseDelta {
            id: new.id,
            x: b.x,
            y: b.y,
            sx: b.sx,
            sy: b.sy,
            dir: b.dir,
            glide: b.glide,
        })
    }
    #[cfg(test)]
    pub(super) fn test_stub(id: ObjId, json: &str, appearance: std::ops::Range<usize>) -> Self {
        let app_cache = Arc::new(CachedAppearance::default());
        Self {
            id,
            json: json.into(),
            appearance,
            pose_base: Arc::clone(&app_cache),
            app_cache,
            binary_cache: OnceLock::new(),
            ss14_cache: OnceLock::new(),
            pose: None,
        }
    }
}

pub(super) struct Row {
    pub(super) wire: WireRow,
    pub(super) see_range: std::ops::Range<f32>,
    witness: Option<Box<Witness>>,
}

impl Row {
    #[cfg(test)]
    pub(super) fn test_from_wire(wire: WireRow) -> Self {
        Self { wire, witness: None, see_range: f32::NEG_INFINITY..f32::INFINITY }
    }
}

impl std::ops::Deref for Row {
    type Target = WireRow;
    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.wire
    }
}

impl Row {
    // A retained screen row already passed the HUD eligibility checks. The
    // root's revision covers screen_loc, appearance_flags, name and target.
    #[inline]
    pub(super) fn screen_reusable(&self, vm: &Vm, see: f32, icon_size: (u16, u16), scratch: &mut Vec<proof::Input>) -> bool {
        self.see_range.contains(&see) && self.witness.as_deref().is_some_and(|w| {
            w.placement == Placement::Screen
                && w.icon_size == icon_size
                && w.inputs.matches_revision(vm, self.wire.id, scratch)
        })
    }

    /// Fast dependency check for a retained world row whose root `Stamp` was
    /// already verified unchanged by `Tiles::at_turf`.
    #[inline]
    pub(super) fn world_deps_valid(&self, vm: &Vm, icon_size: (u16, u16), scratch: &mut Vec<proof::Input>) -> bool {
        self.witness.as_deref().is_some_and(|w| {
            w.icon_size == icon_size && w.inputs.matches_revision_deps_only(vm, self.wire.id, scratch)
        })
    }

    /// Strict read-only dependency check safe to invoke from parallel pre-validation
    /// workers without writing any `Cell` fields.
    #[inline]
    pub(super) fn world_deps_valid_readonly(
        &self,
        vm: &Vm,
        icon_size: (u16, u16),
        scratch: &mut Vec<proof::Input>,
    ) -> bool {
        self.witness.as_deref().is_some_and(|w| {
            w.icon_size == icon_size && w.inputs.matches_revision_deps_only_readonly(vm, self.wire.id, scratch)
        })
    }

    /// Extract flat dependency checks for a tile's drawn rows or HUD rows.
    pub(super) fn extract_flat_deps(
        &self,
        vm: &Vm,
        icon_size: (u16, u16),
        lists: &mut Vec<Rc<std::cell::Cell<bool>>>,
        children: &mut Vec<(ObjId, proof::Stamp)>,
        turf_children: &mut Vec<proof::TurfChildDep>,
        interned: &mut Vec<(ObjId, proof::Stamp)>,
        icon_resources: &mut Vec<(ObjId, ResourceFile)>,
    ) -> bool {
        self.witness.as_deref().is_some_and(|w| {
            w.icon_size == icon_size
                && w.inputs.extract_flat_deps(vm, lists, children, Some(turf_children), interned, icon_resources)
        })
    }

    /// Extract flat dependency checks for a HUD row (`Placement::Screen`, or optionally
    /// `Placement::ScreenImage` when the caller watches image candidates and chains).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn extract_hud_flat_deps(
        &self,
        vm: &Vm,
        icon_size: (u16, u16),
        allow_screen_image: bool,
        lists: &mut Vec<Rc<std::cell::Cell<bool>>>,
        children: &mut Vec<(ObjId, proof::Stamp)>,
        interned: &mut Vec<(ObjId, proof::Stamp)>,
        icon_resources: &mut Vec<(ObjId, ResourceFile)>,
    ) -> bool {
        self.witness.as_deref().is_some_and(|w| {
            let placement_ok = w.placement == Placement::Screen
                || (allow_screen_image && matches!(w.placement, Placement::ScreenImage { .. }));
            placement_ok
                && w.icon_size == icon_size
                && w.inputs.extract_flat_deps(vm, lists, children, None, interned, icon_resources)
        })
    }

    #[inline]
    pub(super) fn is_plain_screen(&self) -> bool {
        self.witness
            .as_deref()
            .is_some_and(|w| w.placement == Placement::Screen)
    }

    /// Return the simple revision stamp of a screen row when it has no extra
    /// dependencies, allowing flat zero-pointer-chase HUD revalidation.
    #[inline]
    pub(super) fn simple_screen_stamp(&self, icon_size: (u16, u16)) -> Option<proof::Stamp> {
        let w = self.witness.as_deref()?;
        if w.placement == Placement::Screen && w.icon_size == icon_size {
            w.inputs.simple_stamp()
        } else {
            None
        }
    }

    #[inline]
    pub fn has_witness(&self) -> bool {
        self.witness.is_some()
    }

    pub(super) fn world_placement(&self) -> Option<Placement> {
        self.witness.as_deref().map(|w| w.placement).filter(|p| matches!(p, Placement::World { .. }))
    }
}

pub(super) type Handle = Rc<Row>;

/// Read-only handle to a `WireRow` borrowed from main-thread `Handle`s during a
/// synchronous parallel encoding pass.
#[derive(Clone, Copy)]
pub(super) struct WireRef(*const WireRow);

// SAFETY: `WireRow` is immutable once built (with thread-safe `OnceLock` caches)
// and is only dereferenced while the main thread keeps every owning `Handle` live
// across the synchronous `rayon::ThreadPool::install` call.
unsafe impl Send for WireRef {}
unsafe impl Sync for WireRef {}

impl WireRef {
    pub(super) fn from_row(row: &WireRow) -> Self { Self(row) }

    #[inline]
    pub(super) fn from_handle(h: &Handle) -> Self {
        Self(&h.wire as *const WireRow)
    }

    #[inline]
    pub(super) unsafe fn get<'a>(self) -> &'a WireRow {
        &*self.0
    }

    #[inline]
    pub(super) fn ptr_eq(self, other: Self) -> bool {
        self.0 == other.0
    }
}

/// Borrowed read-only slice of `Handle`s for parallel Phase 2 workers.
#[derive(Clone, Copy)]
pub(super) struct HandleSlice {
    ptr: *const Handle,
    len: usize,
}

// SAFETY: Workers only dereference `(*ptr.add(i)).wire`, never touching `Rc`
// refcounts or `witness`, and the backing `Vec<Handle>` stays live and immutable
// on the main thread for the entire synchronous Phase 2 pass.
unsafe impl Send for HandleSlice {}
unsafe impl Sync for HandleSlice {}

impl HandleSlice {
    #[inline]
    pub(super) fn empty() -> Self {
        Self { ptr: std::ptr::NonNull::dangling().as_ptr(), len: 0 }
    }

    #[inline]
    pub(super) fn from_slice(slice: &[Handle]) -> Self {
        Self { ptr: slice.as_ptr(), len: slice.len() }
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(super) unsafe fn wire_at(&self, i: usize) -> &WireRow {
        debug_assert!(i < self.len);
        &(&*self.ptr.add(i)).wire
    }

    #[inline]
    pub(super) unsafe fn wire_ref_at(&self, i: usize) -> WireRef {
        debug_assert!(i < self.len);
        WireRef::from_handle(&*self.ptr.add(i))
    }
}

/// Borrowed read-only slice of `(index, Handle)` sparse patches for Phase 2 workers.
#[derive(Clone, Copy)]
pub(super) struct PatchSlice {
    ptr: *const (usize, Handle),
    len: usize,
}

// SAFETY: Same invariants as `HandleSlice`.
unsafe impl Send for PatchSlice {}
unsafe impl Sync for PatchSlice {}

impl PatchSlice {
    #[inline]
    pub(super) fn empty() -> Self {
        Self { ptr: std::ptr::NonNull::dangling().as_ptr(), len: 0 }
    }

    #[inline]
    pub(super) fn from_slice(slice: &[(usize, Handle)]) -> Self {
        Self { ptr: slice.as_ptr(), len: slice.len() }
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub(super) unsafe fn at(&self, i: usize) -> (usize, WireRef) {
        debug_assert!(i < self.len);
        let entry = &*self.ptr.add(i);
        (entry.0, WireRef::from_handle(&entry.1))
    }
}

/// Effective post-update sequence of rows for wire encoding without requiring
/// `old_order` to be mutated in-place on worker threads.
#[derive(Clone, Copy)]
pub(super) enum WireSeq {
    Slice(HandleSlice),
    Patched { base: HandleSlice, patches: PatchSlice },
}

impl WireSeq {
    #[inline]
    pub(super) fn len(&self) -> usize {
        match *self {
            Self::Slice(s) => s.len(),
            Self::Patched { base, .. } => base.len(),
        }
    }

    #[inline]
    pub(super) unsafe fn for_each(&self, mut f: impl FnMut(usize, &WireRow)) {
        match *self {
            Self::Slice(s) => {
                for i in 0..s.len() {
                    f(i, s.wire_at(i));
                }
            }
            Self::Patched { base, patches } => {
                let mut p = 0;
                let plen = patches.len();
                for i in 0..base.len() {
                    let row = if p < plen {
                        let (pi, pr) = patches.at(p);
                        if pi == i {
                            p += 1;
                            pr.get()
                        } else {
                            base.wire_at(i)
                        }
                    } else {
                        base.wire_at(i)
                    };
                    f(i, row);
                }
            }
        }
    }

    /// Most deltas are smaller than the first few full rows. Stop once
    /// those bytes suffice, retaining the exact full-frame cutoff on ties.
    pub(super) unsafe fn delta_is_smaller(self, screen: Self, len: usize) -> bool {
        let mut bytes = 96 + self.len().saturating_sub(1) + screen.len().saturating_sub(1);
        for seq in [self, screen] {
            match seq {
                Self::Slice(rows) => {
                    for i in 0..rows.len() {
                        bytes += rows.wire_at(i).json.len();
                        if bytes > len { return true; }
                    }
                }
                Self::Patched { .. } => seq.for_each(|_, row| bytes += row.json.len()),
            }
        }
        bytes > len
    }

    pub(super) unsafe fn full_bytes(&self) -> usize {
        let mut total = 0usize;
        self.for_each(|_, r| total += r.json.len());
        total + self.len().saturating_sub(1)
    }
}

#[derive(Clone, Default)]
pub(super) struct Rows {
    pub order: Vec<Handle>,
    pub index: HashMap<ObjId, usize>,
}

impl Rows {
    pub fn previous(&self, id: ObjId, position: usize) -> Option<&Handle> {
        self.order.get(position).filter(|r| r.id == id).or_else(|| self.index.get(&id).and_then(|&i| self.order.get(i)))
    }

    fn reindex(&mut self) {
        self.index.clear();
        self.index.reserve(self.order.len());
        self.index.extend(self.order.iter().enumerate().map(|(i, r)| (r.id, i)));
    }

    #[cfg(test)]
    pub fn update(
        &mut self,
        incoming: &mut Vec<Handle>,
        patches: &mut Vec<(usize, Handle)>,
        changed: &mut Vec<Handle>,
        order: Option<&mut String>,
        poses: Option<&mut Vec<PoseDelta>>,
    ) -> bool {
        self.update_with_binary_order(incoming, patches, changed, order, None, poses)
    }

    #[cfg(test)]
    pub fn update_with_binary_order(
        &mut self,
        incoming: &mut Vec<Handle>,
        patches: &mut Vec<(usize, Handle)>,
        changed: &mut Vec<Handle>,
        order: Option<&mut String>,
        binary_order: Option<&mut dmrun_protocol::binary_view::OrderUpdate>,
        poses: Option<&mut Vec<PoseDelta>>,
    ) -> bool {
        let mode = if poses.is_some() { PoseMode::Browser } else { PoseMode::None };
        self.update_with_options(incoming, patches, changed, order, binary_order, poses, mode, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_with_options(
        &mut self,
        incoming: &mut Vec<Handle>,
        patches: &mut Vec<(usize, Handle)>,
        changed: &mut Vec<Handle>,
        order: Option<&mut String>,
        binary_order: Option<&mut dmrun_protocol::binary_view::OrderUpdate>,
        mut poses: Option<&mut Vec<PoseDelta>>,
        pose_mode: PoseMode,
        removed: Option<&mut Vec<u32>>,
    ) -> bool {
        changed.clear();
        if let Some(p) = poses.as_deref_mut() { p.clear(); }
        if !patches.is_empty() {
            if let Some(bo) = binary_order {
                *bo = dmrun_protocol::binary_view::OrderUpdate::Unchanged;
            }
            if let Some(rem) = removed {
                rem.clear();
            }
            for (i, row) in patches.drain(..) {
                let old = &self.order[i];
                if old.json != row.json {
                    if let Some((out, pose)) = poses.as_deref_mut().and_then(|out| {
                        old.wire.pose_delta_for_mode(&row.wire, pose_mode).map(|pose| (out, pose))
                    }) {
                        out.push(pose);
                    } else {
                        changed.push(row.clone());
                    }
                }
                self.order[i] = row;
            }
            return !changed.is_empty() || poses.as_deref().is_some_and(|p| !p.is_empty());
        }
        let mut reordered = incoming.len() != self.order.len();
        let unique = self.index.len() == self.order.len();
        let mut cursor = 0;
        for (i, row) in incoming.iter().enumerate() {
            let previous = if unique && self.order.get(cursor).is_some_and(|old| old.id == row.id) {
                Some(cursor)
            } else if self.order.get(i).is_some_and(|old| old.id == row.id) {
                Some(i)
            } else {
                self.index.get(&row.id).copied()
            };
            reordered |= previous != Some(i);
            let old = previous.map(|pos| {
                cursor = pos + 1;
                &self.order[pos]
            });
            // A hit never reads the JSON. An independently rebuilt handle
            // (eviction, resync or equivalent DM write) may still be identical.
            if let Some(old) = old {
                if !Rc::ptr_eq(old, row) && old.json != row.json {
                    if let Some((out, pose)) = poses.as_deref_mut().and_then(|out| {
                        old.wire.pose_delta_for_mode(&row.wire, pose_mode).map(|pose| (out, pose))
                    }) {
                        out.push(pose);
                    } else {
                        changed.push(row.clone());
                    }
                }
            } else {
                changed.push(row.clone());
            }
        }
        if let Some(out) = order.filter(|_| reordered) {
            write_order_runs_handles(out, &self.order, &self.index, incoming);
        }
        if let Some(bo) = binary_order {
            *bo = if reordered {
                super::binary_wire::build_order_runs(&self.order, &self.index, incoming)
            } else {
                dmrun_protocol::binary_view::OrderUpdate::Unchanged
            };
        }
        std::mem::swap(&mut self.order, incoming);
        if reordered {
            self.reindex();
        }
        if let Some(rem) = removed {
            rem.clear();
            if reordered {
                for old_row in incoming.iter() {
                    if !self.index.contains_key(&old_row.id) {
                        rem.push(old_row.id.0);
                    }
                }
            }
        }
        incoming.clear();
        reordered || !changed.is_empty() || poses.as_deref().is_some_and(|p| !p.is_empty())
    }
}

// A camera step usually keeps long strips of the old ordered view.
// A number is a literal ID; a pair copies a range of the previous frame.
fn write_order_runs_handles(out: &mut String, old: &[Handle], index: &HashMap<ObjId, usize>, new: &[Handle]) {
    out.push('[');
    let mut i = 0;
    while i < new.len() {
        if i > 0 { out.push(','); }
        let id = new[i].id;
        if let Some(&start) = index.get(&id) {
            let len = new[i..].iter().zip(&old[start..])
                .take_while(|(a, b)| a.id == b.id).count();
            if len >= 3 {
                out.push('[');
                push_u64(out, start as u64);
                out.push(',');
                push_u64(out, len as u64);
                out.push(']');
                i += len;
                continue;
            }
        }
        push_u32(out, id.0);
        i += 1;
    }
    out.push(']');
}

/// Parallel-safe equivalent of `Rows::update` operating purely on read-only
/// `HandleSlice`/`PatchSlice` inputs and an owned `index`.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn update_wire(
    old_order: HandleSlice,
    index: &mut HashMap<ObjId, usize>,
    incoming: HandleSlice,
    patches: PatchSlice,
    changed: &mut Vec<WireRef>,
    order_runs: Option<&mut String>,
    binary_order: Option<&mut dmrun_protocol::binary_view::OrderUpdate>,
    mut poses: Option<&mut Vec<PoseDelta>>,
    pose_mode: PoseMode,
    removed: Option<&mut Vec<u32>>,
) -> (bool, bool, WireSeq) {
    changed.clear();
    if let Some(p) = poses.as_deref_mut() { p.clear(); }
    if !patches.is_empty() {
        if let Some(bo) = binary_order {
            *bo = dmrun_protocol::binary_view::OrderUpdate::Unchanged;
        }
        if let Some(rem) = removed {
            rem.clear();
        }
        for k in 0..patches.len() {
            let (i, row_ref) = patches.at(k);
            let old = old_order.wire_at(i);
            let row = row_ref.get();
            if old.json != row.json {
                if let Some(out) = poses.as_deref_mut() {
                    if let Some(pose) = old.pose_delta_for_mode(row, pose_mode) {
                        out.push(pose);
                        continue;
                    }
                }
                changed.push(row_ref);
            }
        }
        let any = !changed.is_empty() || poses.as_deref().is_some_and(|p| !p.is_empty());
        return (any, false, WireSeq::Patched { base: old_order, patches });
    }
    let old_len = old_order.len();
    let new_len = incoming.len();
    let mut reordered = new_len != old_len;
    // A camera step shifts whole runs. Following the previous match avoids
    // a hash probe per row. Keep positional precedence for repeated IDs.
    let unique = index.len() == old_len;
    let mut cursor = 0;
    for i in 0..new_len {
        let row_ref = incoming.wire_ref_at(i);
        let row = row_ref.get();
        let previous = if unique && cursor < old_len && old_order.wire_at(cursor).id == row.id {
            Some(cursor)
        } else if i < old_len && old_order.wire_at(i).id == row.id {
            Some(i)
        } else {
            index.get(&row.id).copied()
        };
        let Some(pos) = previous else {
            reordered = true;
            changed.push(row_ref);
            continue;
        };
        cursor = pos + 1;
        reordered |= pos != i;
        let old_ref = old_order.wire_ref_at(pos);
        if old_ref.ptr_eq(row_ref) { continue; }
        let old = old_ref.get();
        if old.json != row.json {
            if let Some(out) = poses.as_deref_mut() {
                if let Some(pose) = old.pose_delta_for_mode(row, pose_mode) {
                    out.push(pose);
                    continue;
                }
            }
            changed.push(row_ref);
        }
    }
    if let Some(out) = order_runs.filter(|_| reordered) {
        out.push('[');
        let mut i = 0;
        while i < new_len {
            if i > 0 { out.push(','); }
            let id = incoming.wire_at(i).id;
            if let Some(&start) = index.get(&id) {
                let mut len = 0;
                while i + len < new_len && start + len < old_len
                    && incoming.wire_at(i + len).id == old_order.wire_at(start + len).id
                {
                    len += 1;
                }
                if len >= 3 {
                    out.push('[');
                    push_u64(out, start as u64);
                    out.push(',');
                    push_u64(out, len as u64);
                    out.push(']');
                    i += len;
                    continue;
                }
            }
            push_u32(out, id.0);
            i += 1;
        }
        out.push(']');
    }
    if let Some(bo) = binary_order {
        *bo = if reordered {
            super::binary_wire::build_order_runs_wire(old_order, index, incoming)
        } else {
            dmrun_protocol::binary_view::OrderUpdate::Unchanged
        };
    }
    if reordered {
        index.clear();
        index.reserve(new_len);
        for i in 0..new_len {
            index.insert(incoming.wire_at(i).id, i);
        }
        if let Some(rem) = removed {
            rem.clear();
            for i in 0..old_len {
                let id = old_order.wire_at(i).id;
                if !index.contains_key(&id) {
                    rem.push(id.0);
                }
            }
        }
    } else if let Some(rem) = removed {
        rem.clear();
    }
    let any = reordered || !changed.is_empty() || poses.as_deref().is_some_and(|p| !p.is_empty());
    (any, reordered, WireSeq::Slice(incoming))
}

/// Keep the previous order in place while IDs match. Changes to a stationary
/// view often replace just a handful of appearances in hundreds of rows.
pub(super) struct Incoming<'a> {
    old: &'a [Handle],
    buf: &'a mut Vec<Handle>,
    patches: &'a mut Vec<(usize, Handle)>,
    prefix: usize,
}

impl<'a> Incoming<'a> {
    pub fn new(old: &'a [Handle], buf: &'a mut Vec<Handle>, patches: &'a mut Vec<(usize, Handle)>) -> Self {
        debug_assert!(buf.is_empty() && patches.is_empty());
        Self { old, buf, patches, prefix: 0 }
    }

    pub fn len(&self) -> usize {
        if self.buf.is_empty() {
            self.prefix
        } else {
            self.buf.len()
        }
    }

    fn materialize(&mut self) {
        self.buf.reserve(self.old.len() + 16);
        self.buf.extend_from_slice(&self.old[..self.prefix]);
        for (i, row) in self.patches.drain(..) { self.buf[i] = row; }
    }

    pub fn push(&mut self, row: &Handle) {
        if self.buf.is_empty() {
            if let Some(old) = self.old.get(self.prefix).filter(|old| Rc::ptr_eq(old, row) || old.id == row.id) {
                if !Rc::ptr_eq(old, row) { self.patches.push((self.prefix, row.clone())); }
                self.prefix += 1;
                return;
            }
            self.materialize();
        }
        self.buf.push(row.clone());
    }

    pub fn extend(&mut self, rows: &[Handle]) {
        if self.buf.is_empty() {
            let end = self.prefix + rows.len();
            if self.old.get(self.prefix..end).is_some_and(|old| old.iter().zip(rows).all(|(a, b)| Rc::ptr_eq(a, b))) {
                self.prefix = end;
                return;
            }
            for (i, row) in rows.iter().enumerate() {
                self.push(row);
                if !self.buf.is_empty() {
                    self.buf.extend_from_slice(&rows[i + 1..]);
                    break;
                }
            }
            return;
        }
        self.buf.extend_from_slice(rows);
    }

    /// Resolve private image locations against the actual visible rows. A
    /// stationary target generally keeps its index even if its appearance
    /// changed. An unchanged prefix cannot contain any additional IDs.
    pub fn image_positions(&self, old: &Rows, targets: &mut HashMap<ObjId, Option<(i32, i32, u8)>>) {
        if targets.is_empty() { return; }
        let unchanged = self.buf.is_empty();
        let rows = if unchanged { &self.old[..self.prefix] } else { self.buf.as_slice() };
        let position = |row: &Row| {
            if let Some(Placement::World { x, y, rank, .. }) = row.witness.as_deref().map(|w| w.placement) {
                return Some((x, y, rank));
            }
            // Uncached rows still have the exact world placement in their
            // numeric wire prefix. It may differ from the turf of a container.
            let mut fields = row.json.split(',').skip(1);
            Some((fields.next()?.parse().ok()?, fields.next()?.parse().ok()?, fields.next()?.parse().ok()?))
        };
        let mut missing = false;
        for (id, target) in targets.iter_mut() {
            if let Some(row) = old.index.get(id).and_then(|&i| {
                let row = rows.get(i)?;
                self.patches.binary_search_by_key(&i, |p| p.0).ok().map(|p| &self.patches[p].1).or(Some(row))
            }).filter(|r| r.id == *id) {
                *target = position(row);
            } else {
                missing = true;
            }
        }
        if !unchanged && missing {
            for row in &rows[self.prefix..] {
                if let Some(target) = targets.get_mut(&row.id) { *target = position(row); }
            }
        }
    }

    pub fn finish(mut self, materialize: bool) -> bool {
        if self.buf.is_empty() {
            if !materialize && self.prefix == self.old.len() {
                return self.patches.is_empty();
            }
            self.materialize();
        }
        false
    }
}

#[derive(Default)]
pub(super) struct Builder {
    // ObjIds are monotonic and include millions of never-visible datums. Index
    // only rows currently cached in `world` so table memory tracks visible rows
    // rather than max ObjId.
    indices: crate::fast::HashMap<ObjId, u32>,
    world: Vec<WorldRow>,
    pass: u64,
    full_pass: u64,
    surface_types: Option<(usize, u32, [Option<dm::objtree::NodeIndex>; 3])>,
    // Bound the search to one candidate per rank and bucket. Interleaved
    // turf and object types need not evict each other on every tile.
    world_examples: [[Option<Handle>; 32]; 2],
    pub inputs: Vec<proof::Input>,
    pub buf: String,
}

struct WorldRow {
    row: Handle,
    placement: Placement,
    locale: Locale,
    pass: u64,
    full_pass: u64,
    simple: Option<proof::Stamp>,
    icon_size: (u16, u16),
}

impl Builder {
    #[inline]
    fn example_bucket(obj: &Obj) -> usize {
        let area = if obj.kind == Kind::Turf { obj.loc.map_or(0, |id| id.0 as usize) } else { 0 };
        (obj.ty.index() ^ area) & 31
    }

    fn common_appearance<'a>(
        examples: &'a [[Option<Handle>; 32]; 2],
        vm: &Vm,
        id: ObjId,
        placement: Placement,
    ) -> Option<(&'a str, proof::Stamp, Arc<CachedAppearance>)> {
        let Placement::World { rank, .. } = placement else { return None };
        #[cfg(test)]
        if !EXAMPLE_REUSE.get() { return None; }
        let obj = vm.obj(id)?;
        // A bucket hit is not evidence of equality. All checks below
        // still apply; labels, poses and witnesses stay per-object.
        let example = examples.get(usize::from(rank))?[Self::example_bucket(obj)].as_ref()?;
        let old = vm.obj(example.id)?;
        // A simple witness certifies a scalar root with no child, list,
        // dynamic resource or animation dependencies. Require the very
        // same immutable defaults and exact own fields, including the
        // sign of zero. Dynamic inputs outside the store are per-ID.
        if obj.ty != old.ty || obj.kind != old.kind || obj.dir_mode != old.dir_mode
            || !Rc::ptr_eq(&obj.vars.defaults, &old.vars.defaults)
            || (obj.kind == Kind::Turf && obj.loc != old.loc)
            || vm.ext.animations.contains_key(&id) || vm.vis_contents_lists.contains_key(&id)
            || !example.witness.as_ref()?.inputs.simple_stamp()?.current(vm, old)
        {
            return None;
        }
        let fields = obj.vars.own.iter();
        let previous = old.vars.own.iter();
        if fields.len() > 8 || fields.len() != previous.len() { return None; }
        for ((key, value), (prior_key, prior)) in fields.zip(previous) {
            if key != prior_key { return None; }
            match (value, prior) {
                (Value::Null, Value::Null) => {}
                (Value::Num(a), Value::Num(b)) if a.to_bits() == b.to_bits() => {}
                _ => return None,
            }
        }
        #[cfg(test)]
        EXAMPLE_HITS.set(EXAMPLE_HITS.get() + 1);
        // Both roots are dependency-free by construction. Give the new
        // witness its own birth ID, revision and area stamp.
        Some((
            &example.json[example.appearance.clone()],
            proof::Stamp::of(vm, obj),
            Arc::clone(&example.wire.app_cache),
        ))
    }

    #[inline]
    fn surface_types(&mut self, vm: &Vm) -> [Option<dm::objtree::NodeIndex>; 3] {
        let vm_id = vm as *const Vm as usize;
        let epoch = vm.type_tree_epoch;
        if let Some((cached, cached_epoch, tys)) = self.surface_types {
            if cached == vm_id && cached_epoch == epoch {
                return tys;
            }
        }
        let tys = [
            vm.find_type("/obj/structure"),
            vm.find_type("/obj/machinery"),
            vm.find_type("/obj/item"),
        ];
        self.surface_types = Some((vm_id, epoch, tys));
        tys
    }

    /// Advance the in-pass epoch after an early single-client observer subpass
    /// without evicting other clients' cached world rows.
    pub fn finish_subpass(&mut self) {
        self.world_examples = Default::default();
        self.pass = self.pass.checked_add(1).expect("view pass overflow");
    }

    pub fn finish_pass(&mut self) {
        self.world_examples = Default::default();
        let finished_full = self.full_pass;
        let mut index = 0u32;
        self.world.retain(|entry| {
            let keep = entry.full_pass == finished_full;
            if keep {
                if let Some(slot) = self.indices.get_mut(&entry.row.id) {
                    *slot = index;
                } else {
                    self.indices.insert(entry.row.id, index);
                }
                index += 1;
            } else {
                self.indices.remove(&entry.row.id);
            }
            keep
        });
        let keep_len = self.world.len();
        if self.indices.capacity() > keep_len.saturating_mul(4).max(1024) {
            self.indices.shrink_to(keep_len.saturating_mul(2).max(512));
        }
        self.pass = self.pass.checked_add(1).expect("view pass overflow");
        self.full_pass = self.full_pass.checked_add(1).expect("view full_pass overflow");
    }

    #[allow(clippy::too_many_arguments)]
    pub fn world_row(
        &mut self,
        vm: &mut Vm,
        id: ObjId,
        placement: Placement,
        client: ObjId,
        see: f32,
        locale: Locale,
        stamp: proof::Stamp,
        icon_size: (u16, u16),
        hint: Option<&Handle>,
        budget: &Rc<Budget>,
    ) -> Option<Handle> {
        let existing = self
            .indices
            .get(&id)
            .map(|&i| i as usize)
            .filter(|&i| self.world.get(i).is_some_and(|e| e.row.id == id));
        let previous = if let Some(i) = existing {
            let e = &mut self.world[i];
            if e.placement == placement && e.icon_size == icon_size && e.locale == locale && e.row.see_range.contains(&see) {
                if e.pass == self.pass || (e.simple == Some(stamp) && stamp.reusable()) {
                    e.pass = self.pass;
                    e.full_pass = self.full_pass;
                    return Some(e.row.clone());
                }
                // Fast validation for turfs with lighting_object/area lists and
                // atoms with overlays/vis_contents: avoids `self.row()`,
                // `vm.catalog_for()`, `vm.view_name()`, and redundant `Stamp::of`.
                if stamp.reusable()
                    && e.row.witness.as_deref().is_some_and(|w| {
                        w.inputs.matches_revision_with_stamp(vm, id, stamp, &mut self.inputs) == Some(true)
                    })
                {
                    e.pass = self.pass;
                    e.full_pass = self.full_pass;
                    return Some(e.row.clone());
                }
            }
            Some(e.row.clone())
        } else if let Some(h) = hint {
            // Revalidate a row retained on `Tile`/`Candidate` even after
            // `Builder::finish_pass` evicted its redundant copy.
            if stamp.reusable()
                && h.see_range.contains(&see)
                && h.witness.as_deref().is_some_and(|w| {
                    w.placement == placement
                        && w.icon_size == icon_size
                        && w.locale == locale
                        && w.inputs.matches_revision_with_stamp(vm, id, stamp, &mut self.inputs) == Some(true)
                })
            {
                return Some(h.clone());
            }
            Some(h.clone())
        } else {
            None
        };
        let row = self.row_inner(vm, id, placement, client, see, locale, previous.as_ref(), None, budget)?;
        if let Some(w) = &row.witness {
            let simple = match &*w.inputs {
                proof::Proof::Revision(stamp, None) => Some(*stamp),
                _ => None,
            };
            if let Placement::World { rank, .. } = placement {
                if let Some(slots) = self.world_examples.get_mut(usize::from(rank)) {
                    if simple.is_some() && row.appearance.len() <= 4096 {
                        if let Some(obj) = vm.obj(id).filter(|o| matches!(o.kind, Kind::Turf | Kind::Obj)) {
                            slots[Self::example_bucket(obj)] = Some(row.clone());
                        }
                    }
                }
            }
            let entry = WorldRow {
                row: row.clone(),
                placement,
                locale,
                pass: self.pass,
                full_pass: self.full_pass,
                simple,
                icon_size,
            };
            if let Some(i) = existing {
                self.world[i] = entry;
            } else {
                self.indices.insert(id, self.world.len() as u32);
                self.world.push(entry);
            }
        }
        Some(row)
    }

    pub fn row_excluding(
        &mut self,
        vm: &mut Vm,
        id: ObjId,
        placement: Placement,
        client: ObjId,
        see: f32,
        hidden_vis: &crate::fast::HashSet<ObjId>,
        budget: &Rc<Budget>,
    ) -> Option<Handle> {
        let locale = vm.catalog_for(client).map(crate::i18n::Catalog::id);
        self.row_inner(vm, id, placement, client, see, locale, None, Some(hidden_vis), budget)
    }

    pub fn clear_world_examples(&mut self) {
        self.world_examples = Default::default();
    }

    pub fn replay_row(
        &mut self,
        vm: &mut Vm,
        id: ObjId,
        placement: Placement,
        client: ObjId,
        previous: Option<&Handle>,
        budget: &Rc<Budget>,
    ) -> Option<Handle> {
        let row = self.row_inner(vm, id, placement, client, 0.0, None, previous, None, budget)?;
        if let (Placement::World { rank, .. }, Some(w)) = (placement, &row.witness) {
            if matches!(&*w.inputs, proof::Proof::Revision(_, None)) && row.appearance.len() <= 4096 {
                if let Some(slots) = self.world_examples.get_mut(usize::from(rank)) {
                    if let Some(obj) = vm.obj(id).filter(|o| matches!(o.kind, Kind::Turf | Kind::Obj)) {
                        slots[Self::example_bucket(obj)] = Some(row.clone());
                    }
                }
            }
        }
        Some(row)
    }

    pub fn row(
        &mut self,
        vm: &mut Vm,
        id: ObjId,
        placement: Placement,
        client: ObjId,
        see: f32,
        previous: Option<&Handle>,
        budget: &Rc<Budget>,
    ) -> Option<Handle> {
        let locale = vm.catalog_for(client).map(crate::i18n::Catalog::id);
        self.row_inner(vm, id, placement, client, see, locale, previous, None, budget)
    }

    fn row_inner(
        &mut self,
        vm: &mut Vm,
        id: ObjId,
        placement: Placement,
        client: ObjId,
        see: f32,
        locale: Locale,
        previous: Option<&Handle>,
        hidden_vis: Option<&crate::fast::HashSet<ObjId>>,
        budget: &Rc<Budget>,
    ) -> Option<Handle> {
        let icon_size = vm.world_icon_size();
        let previous = previous.filter(|row| row.see_range.contains(&see));
        let same_app_overrides = |w: &Witness| -> bool {
            match (w.placement, placement) {
                (
                    Placement::Image { loc_layer: old_l, loc_alpha: old_a, force_reset_alpha: old_r, .. },
                    Placement::Image { loc_layer: new_l, loc_alpha: new_a, force_reset_alpha: new_r, .. },
                ) => old_l == new_l && old_a == new_a && old_r == new_r,
                (
                    Placement::ScreenImage {
                        loc_plane: old_p,
                        loc_layer: old_l,
                        loc_alpha: old_a,
                        non_override: old_no,
                        ..
                    },
                    Placement::ScreenImage {
                        loc_plane: new_p,
                        loc_layer: new_l,
                        loc_alpha: new_a,
                        non_override: new_no,
                        ..
                    },
                ) => old_p == new_p && old_l == new_l && old_a == new_a && old_no == new_no,
                (Placement::Image { .. }, _)
                | (_, Placement::Image { .. })
                | (Placement::ScreenImage { .. }, _)
                | (_, Placement::ScreenImage { .. }) => false,
                _ => true,
            }
        };
        let valid = previous
            .filter(|_| hidden_vis.is_none())
            .and_then(|r| Some((r, r.witness.as_deref()?)))
            .filter(|(_, w)| {
                w.icon_size == icon_size
                    && same_app_overrides(w)
                    && w.inputs.matches(vm, id, &mut self.inputs)
            });
        if let Some((old, w)) = valid {
            if old.json.is_empty() {
                return Some(old.clone());
            }
            let same_labels = match placement {
                Placement::World { .. } => {
                    let unchanged_name = (w.locale == locale && matches!(*w.inputs, proof::Proof::Revision(..)))
                        || (locale.is_none()
                            && vm.obj(id).is_some_and(
                                |o| matches!(o.vars.get_sym(sym::NAME), Some(Value::Text(t)) if t.flat_ptr_eq(&w.name)),
                            ));
                    unchanged_name || vm.view_name(id, vm.catalog_for(client)).as_ref() == &*w.name
                }
                Placement::Image { .. } => true,
                Placement::Screen if matches!(*w.inputs, proof::Proof::Revision(..)) => true,
                Placement::Screen => {
                    let o = vm.obj(id)?;
                    let name_matches = match o.vars.get_sym(sym::NAME) {
                        Some(Value::Text(t)) => t.flat_ptr_eq(&w.name) || t.as_str() == &*w.name,
                        Some(v) => &*vm.flat(v) == &*w.name,
                        None => w.name.is_empty(),
                    };
                    name_matches
                        && match o.vars.get_sym(sym::SCREEN_LOC) {
                            Some(Value::Text(t)) => {
                                w.screen_loc.as_ref().is_some_and(|old| t.flat_ptr_eq(old) || t.as_str() == &**old)
                            }
                            _ => w.screen_loc.is_none(),
                        }
                }
                Placement::ScreenImage { host, .. } => {
                    let h = vm.obj(host)?;
                    match h.vars.get_sym(sym::SCREEN_LOC) {
                        Some(Value::Text(t)) if !t.is_empty() => {
                            w.screen_loc.as_ref().is_some_and(|old| t.flat_ptr_eq(old) || t.as_str() == &**old)
                        }
                        _ => false,
                    }
                }
            };
            if w.placement == placement && same_labels {
                return Some(old.clone());
            }
        }
        let o = vm.obj(id)?;
        // Pose-only fast path for movables (`Placement::World`): when every mutation since
        // `vm.pose_base_rev[id]` touched ONLY `STEP_X | STEP_Y | DIR | GLIDE_SIZE` or a
        // turf-to-turf `relocate`, skip `write_view_appearance` and `Proof::capture`, rewrite
        // only the top-level `"d"`, `"step"`, `"x"`, `"y"` prefix, and share `pose_base` (and
        // `app_cache` when the appearance JSON is unchanged) across rows!
        let pose_reuse = if valid.is_none() && hidden_vis.is_none() && o.kind.is_movable() {
            if let (Placement::World { rank: new_rank, .. }, Some(old)) = (placement, previous) {
                if !old.json.is_empty() && o.vars.pose_chain_intact() {
                    if let (Some(w), Some(&base_rev)) = (old.witness.as_deref(), vm.pose_base_rev.get(&id)) {
                        if w.icon_size == icon_size
                            && matches!(w.placement, Placement::World { rank: old_rank, .. } if old_rank == new_rank)
                        {
                            w.inputs
                                .rebase_pose(vm, id, o, base_rev, &mut self.inputs)
                                .map(|rebased_proof| (old, w, rebased_proof))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        let raw_name = o.vars.get_sym(sym::NAME);
        let obj_ty = o.ty;
        let obj_is_movable = o.kind.is_movable();
        let name: Rc<str> = match placement {
            Placement::World { .. } => {
                if let Some((_, w, _)) = &pose_reuse {
                    if w.locale == locale {
                        Rc::clone(&w.name)
                    } else {
                        let display = vm.view_name(id, vm.catalog_for(client));
                        match raw_name {
                            Some(Value::Text(t)) if std::ptr::eq(t.as_str(), display.as_ref()) => t.flat(),
                            _ => Rc::from(display.as_ref()),
                        }
                    }
                } else {
                    let display = vm.view_name(id, vm.catalog_for(client));
                    match raw_name {
                        Some(Value::Text(t)) if std::ptr::eq(t.as_str(), display.as_ref()) => t.flat(),
                        _ => Rc::from(display.as_ref()),
                    }
                }
            }
            Placement::Screen => raw_name.map_or_else(|| Rc::from(""), |v| vm.flat(v)),
            Placement::Image { .. } | Placement::ScreenImage { .. } => Rc::from(""),
        };
        let screen_loc = match placement {
            Placement::Screen => match o.vars.get_sym(sym::SCREEN_LOC) {
                Some(Value::Text(t)) => Some(t.flat()),
                _ => None,
            },
            Placement::ScreenImage { host, .. } => match vm.obj(host)?.vars.get_sym(sym::SCREEN_LOC) {
                Some(Value::Text(t)) if !t.is_empty() => Some(t.flat()),
                _ => return None,
            },
            _ => None,
        };
        let surface_tys = if valid.is_none() && pose_reuse.is_none() && matches!(placement, Placement::World { rank: 1, .. }) {
            Some(self.surface_types(vm))
        } else {
            None
        };
        let buf = &mut self.buf;
        buf.clear();
        buf.push('[');
        push_u32(buf, id.0);
        buf.push(',');
        let mut name_start = 0u16;
        match placement {
            Placement::World { x, y, rank, .. } | Placement::Image { x, y, rank, .. } => {
                push_i32(buf, x);
                buf.push(',');
                push_i32(buf, y);
                buf.push(',');
                push_u32(buf, rank.into());
                buf.push(',');
                name_start = buf.len().try_into().unwrap_or(0);
            }
            Placement::Screen => {
                push_json_str(buf, screen_loc.as_deref().unwrap_or(""));
                buf.push(',');
            }
            Placement::ScreenImage { anchor_x, anchor_y, .. } => {
                let raw = screen_loc.as_deref().unwrap_or("");
                if anchor_x == 0 && anchor_y == 0 {
                    push_json_str(buf, raw);
                } else {
                    let shifted = shift_screen_loc(raw, anchor_x, anchor_y);
                    push_json_str(buf, &shifted);
                }
                buf.push(',');
            }
        }
        push_json_str(buf, &name);
        buf.push(',');
        let app_start = buf.len();
        let mut simple = None;
        let mut rebased_proof: Option<proof::Proof> = None;
        let mut shared_app_cache: Option<Arc<CachedAppearance>> = None;
        let mut shared_pose_base: Option<Arc<CachedAppearance>> = None;
        let mut visibility = TurfVisibility::new(see);
        let drawn = if let Some((old, _)) = valid {
            visibility.range = old.see_range.clone();
            buf.push_str(&old.json[old.appearance.clone()]);
            shared_app_cache = Some(Arc::clone(&old.wire.app_cache));
            shared_pose_base = Some(Arc::clone(&old.wire.pose_base));
            true
        } else if let Some((old, _, proof_rebased)) = pose_reuse {
            let o = vm.obj(id)?;
            let num = |k: Sym| match o.vars.get_sym(k) {
                Some(Value::Num(n)) => Some(*n),
                _ => None,
            };
            let dir = num(sym::DIR);
            let step = [num(sym::STEP_X).unwrap_or(0.0), num(sym::STEP_Y).unwrap_or(0.0)];
            let eff_x = if step[0] != 0.0 {
                Some(num(sym::PIXEL_X).unwrap_or(0.0) + step[0])
            } else {
                num(sym::PIXEL_X)
            };
            let eff_y = if step[1] != 0.0 {
                Some(num(sym::PIXEL_Y).unwrap_or(0.0) + step[1])
            } else {
                num(sym::PIXEL_Y)
            };
            let has_vis_contents = vm
                .vis_contents_lists
                .get(&id)
                .is_some_and(|l| !l.borrow().items.is_empty())
                || matches!(o.vars.get_sym(sym::VIS_CONTENTS), Some(Value::List(l)) if !l.borrow().items.is_empty());
            let old_app = &old.json[old.appearance.clone()];
            if let Some(app_changed) = rewrite_pose_appearance_json(
                buf,
                old_app,
                dir,
                step,
                eff_x,
                eff_y,
                !has_vis_contents,
            ) {
                #[cfg(test)]
                {
                    POSE_FAST_HITS.with(|c| c.set(c.get() + 1));
                    let mut oracle = String::new();
                    let drew_oracle = vm.write_view_appearance(&mut oracle, id, &mut TurfVisibility::new(see));
                    let surface_oracle = matches!(placement, Placement::World { rank: 1, .. })
                        && self.surface_types(vm).into_iter().flatten().any(|parent| vm.is_subtype(obj_ty, parent));
                    if drew_oracle && surface_oracle {
                        oracle.pop();
                        if oracle.ends_with('{') {
                            oracle.push_str("\"surface\":true}");
                        } else {
                            oracle.push_str(",\"surface\":true}");
                        }
                    }
                    assert!(drew_oracle, "pose-only fast path hit on undrawn atom {id:?}");
                    assert_eq!(
                        &self.buf[app_start..],
                        oracle.as_str(),
                        "pose-only fast path JSON mismatch for atom {id:?}"
                    );
                }
                if !app_changed {
                    shared_app_cache = Some(Arc::clone(&old.wire.app_cache));
                }
                shared_pose_base = Some(Arc::clone(&old.wire.pose_base));
                visibility.range = old.see_range.clone();
                rebased_proof = Some(proof_rebased);
                true
            } else {
                let surface = matches!(placement, Placement::World { rank: 1, .. })
                    && self
                        .surface_types(vm)
                        .into_iter()
                        .flatten()
                        .any(|parent| vm.is_subtype(obj_ty, parent));
                let buf = &mut self.buf;
                let drew = vm.write_view_appearance(buf, id, &mut visibility);
                if drew && surface {
                    buf.pop();
                    if buf.ends_with('{') {
                        buf.push_str("\"surface\":true}");
                    } else {
                        buf.push_str(",\"surface\":true}");
                    }
                }
                drew
            }
        } else if let Some((app, stamp, cache)) = hidden_vis.is_none()
            .then(|| Self::common_appearance(&self.world_examples, vm, id, placement)).flatten()
        {
            buf.push_str(app);
            simple = Some(stamp);
            shared_app_cache = Some(cache);
            // A scalar root without an icon or other drawable fields can
            // legitimately serialize to nothing. Keep its own witness.
            !app.is_empty()
        } else {
            let surface = surface_tys.is_some_and(|tys| {
                tys.into_iter().flatten().any(|parent| vm.is_subtype(obj_ty, parent))
            });
            let drew = match (placement, hidden_vis) {
                (_, Some(excluded)) => vm.write_view_appearance_excluding(buf, id, excluded, &mut visibility),
                (Placement::Image { loc_layer, loc_alpha, force_reset_alpha, .. }, None) => {
                    let alpha = f32::from_bits(loc_alpha);
                    vm.write_view_appearance_image(
                        buf,
                        id,
                        crate::appearance::ImageAppearanceOverrides {
                            resolved_plane: None,
                            resolved_layer: Some(f32::from_bits(loc_layer)),
                            force_mouse_opacity: None,
                            inherited_alpha: (alpha < 255.0).then_some(alpha),
                            force_reset_alpha,
                        },
                        &mut visibility,
                    )
                }
                (Placement::ScreenImage { loc_plane, loc_layer, loc_alpha, non_override, .. }, None) => {
                    let alpha = f32::from_bits(loc_alpha);
                    vm.write_view_appearance_image(
                        buf,
                        id,
                        crate::appearance::ImageAppearanceOverrides {
                            resolved_plane: Some(f32::from_bits(loc_plane)),
                            resolved_layer: Some(f32::from_bits(loc_layer)),
                            force_mouse_opacity: non_override.then_some(0),
                            inherited_alpha: (non_override && alpha < 255.0).then_some(alpha),
                            force_reset_alpha: false,
                        },
                        &mut visibility,
                    )
                }
                (_, None) => vm.write_view_appearance(buf, id, &mut visibility),
            };
            if drew && surface {
                buf.pop();
                if buf.ends_with('{') {
                    buf.push_str("\"surface\":true}");
                } else {
                    buf.push_str(",\"surface\":true}");
                }
            }
            drew
        };
        let buf = &mut self.buf;
        let appearance = if drawn { app_start..buf.len() } else { 0..0 };
        match placement {
            Placement::World { glide: Some(g), .. } | Placement::Image { glide: g, .. } => {
                buf.push(',');
                push_json_f32(buf, f32::from_bits(g));
            }
            _ => {}
        }
        if let Placement::Image { loc, anchor, mouse, loc_plane, .. } = placement {
            buf.push(',');
            push_u32(buf, loc.0);
            for offset in anchor {
                buf.push(',');
                push_json_f32(buf, offset);
            }
            buf.push(',');
            push_u32(buf, u32::from(mouse));
            let loc_plane = f32::from_bits(loc_plane);
            if loc_plane != 0.0 {
                buf.push(',');
                push_json_f32(buf, loc_plane);
            }
        }
        buf.push(']');
        if !drawn {
            buf.clear();
        }
        let pose = match (placement, vm.obj(id)) {
            (Placement::World { x, y, rank, glide, .. }, Some(o)) if drawn && name_start > 0 => {
                let num = |k| o.vars.get_sym(k).and_then(Value::as_num);
                let int = |v: f32| (v.is_finite() && v.fract() == 0.0 && (-32768.0..=32767.0).contains(&v)).then(|| v as i32);
                let vis_dir = num(sym::APPEARANCE_FLAGS).is_some_and(|f| (f as i32) & 4 != 0);
                let sx = if o.kind.is_movable() { num(sym::STEP_X).unwrap_or(0.0) } else { 0.0 };
                let sy = if o.kind.is_movable() { num(sym::STEP_Y).unwrap_or(0.0) } else { 0.0 };
                let px = num(sym::PIXEL_X).unwrap_or(0.0);
                let py = num(sym::PIXEL_Y).unwrap_or(0.0);
                match (num(sym::DIR).and_then(int).filter(|_| !vis_dir), int(sx), int(sy), int(px), int(py)) {
                    (Some(dir), Some(sx), Some(sy), Some(px), Some(py)) => Some(Pose {
                        x, y, sx, sy, px, py, dir,
                        glide: glide.unwrap_or_else(|| 0.0_f32.to_bits()),
                        rank,
                        name_start,
                    }),
                    _ => None,
                }
            }
            _ => None,
        };
        let witness = (hidden_vis.is_none() && budget.rows.get() < CACHE_ROWS && budget.bytes.get() + buf.len() < CACHE_BYTES)
            .then(|| {
                #[cfg(test)]
                if let Some(stamp) = simple {
                    let capture = proof::Proof::capture(vm, id, &mut self.inputs);
                    assert!(capture.as_ref().and_then(proof::Proof::simple_stamp) == Some(stamp));
                }
                valid
                    .map(|(_, w)| w.inputs.clone())
                    .or_else(|| rebased_proof.map(Rc::new))
                    .or_else(|| simple.map(|stamp| Rc::new(proof::Proof::Revision(stamp, None))))
                    .or_else(|| proof::Proof::capture(vm, id, &mut self.inputs).map(Rc::new))
            })
            .flatten()
            .and_then(|inputs| {
                let bytes = buf.len()
                    + name.len()
                    + screen_loc.as_deref().map_or(0, str::len)
                    + inputs.heap_bytes()
                    + size_of::<Witness>()
                    + size_of::<Row>()
                    + size_of::<proof::Proof>()
                    + 4 * size_of::<usize>();
                if bytes + budget.bytes.get() > CACHE_BYTES {
                    return None;
                }
                budget.rows.set(budget.rows.get() + 1);
                budget.bytes.set(budget.bytes.get() + bytes);
                Some(Box::new(Witness {
                    placement,
                    locale,
                    name,
                    screen_loc,
                    icon_size,
                    inputs,
                    budget: budget.clone(),
                    bytes,
                }))
            });
        if !drawn && witness.is_none() {
            return None;
        }
        // Arm the pose-only chain when building a fresh reusable World row for a movable.
        if drawn && obj_is_movable && hidden_vis.is_none() && matches!(placement, Placement::World { .. }) {
            if let Some(w) = witness.as_deref() {
                if let proof::Proof::Revision(stamp, _) = &*w.inputs {
                    if stamp.reusable() {
                        let missing_base = !vm.pose_base_rev.contains_key(&id);
                        let armed = vm.obj_mut(id).is_some_and(|obj| {
                            if obj.vars.is_visual_tracked()
                                && (!obj.vars.pose_chain_intact() || missing_base)
                            {
                                obj.vars.set_pose_chain();
                                true
                            } else {
                                false
                            }
                        });
                        if armed {
                            vm.pose_base_rev.insert(id, stamp.revision);
                        }
                    }
                }
            }
        }
        let app_cache = shared_app_cache.unwrap_or_else(|| Arc::new(CachedAppearance::default()));
        let pose_base = shared_pose_base.unwrap_or_else(|| Arc::clone(&app_cache));
        Some(Rc::new(Row {
            see_range: visibility.range,
            wire: WireRow {
                id,
                json: buf.as_str().into(),
                appearance,
                pose,
                app_cache,
                pose_base,
                binary_cache: OnceLock::new(),
                ss14_cache: OnceLock::new(),
            },
            witness,
        }))
    }
}

pub(super) fn message(
    header: Header,
    atoms: &[Handle],
    screen: &[Handle],
    delta: Option<(&[Handle], &[Handle])>,
) -> String {
    encode(header, atoms, screen, delta, None)
}

pub(super) struct CompactView<'a> {
    pub table: &'a dictionary::Dictionary,
    pub known: &'a mut dictionary::SlotTable,
    pub layers: Option<&'a mut dictionary::SlotTable>,
    pub runs: Option<(&'a str, &'a str)>,
    pub poses: Option<&'a [PoseDelta]>,
}

fn push_header(out: &mut String, tag: &str, header: Header, compact: bool) {
    out.push_str("{\"t\":\"");
    out.push_str(tag);
    out.push_str("\",\"cx\":");
    push_i32(out, header.cx);
    out.push_str(",\"cy\":");
    push_i32(out, header.cy);
    out.push_str(",\"rx\":");
    push_i32(out, header.rx);
    out.push_str(",\"ry\":");
    push_i32(out, header.ry);
    out.push_str(",\"tl\":");
    push_json_f32(out, f32::from_bits(header.tl));
    if compact {
        out.push_str(",\"ac\":1");
    }
}

fn push_poses(out: &mut String, poses: &[PoseDelta]) {
    out.push_str("],\"poses\":[");
    for (idx, p) in poses.iter().enumerate() {
        if idx != 0 { out.push(','); }
        out.push('[');
        push_u32(out, p.id.0);
        out.push(',');
        push_i32(out, p.x);
        out.push(',');
        push_i32(out, p.y);
        out.push(',');
        push_i32(out, p.sx);
        out.push(',');
        push_i32(out, p.sy);
        out.push(',');
        push_i32(out, p.dir);
        out.push(',');
        push_json_f32(out, f32::from_bits(p.glide));
        out.push(']');
    }
}

pub(super) fn encode(
    header: Header,
    atoms: &[Handle],
    screen: &[Handle],
    delta: Option<(&[Handle], &[Handle])>,
    mut encoding: Option<CompactView<'_>>,
) -> String {
    let compact = encoding.is_some();
    let runs = encoding.as_ref().and_then(|c| c.runs);
    let poses = encoding.as_ref().and_then(|c| c.poses).unwrap_or(&[]);
    if let Some(c) = &mut encoding {
        if delta.is_none() {
            c.known.reset();
            if let Some(layers) = &mut c.layers { layers.reset(); }
        } else {
            c.known.begin_frame();
            if let Some(layers) = &mut c.layers { layers.begin_frame(); }
        }
    }
    let mut joined = |out: &mut String, rows: &[Handle], ids: bool| {
        for (idx, r) in rows.iter().enumerate() {
            if idx != 0 { out.push(','); }
            if ids {
                push_u32(out, r.id.0);
            } else if let Some(c) = &mut encoding {
                c.table.write(out, &r.wire, c.known, c.layers.as_deref_mut());
            } else {
                out.push_str(&r.json);
            }
        }
    };
    let (tag, cap) = if delta.is_some() {
        ("view_delta", if let Some((a, s)) = runs { 256 + a.len() + s.len() + poses.len() * 32 } else { 256 + 8 * (atoms.len() + screen.len()) + poses.len() * 32 })
    } else {
        ("view", if compact { 128 + 32 * (atoms.len() + screen.len()) } else { full_len(atoms, screen) })
    };
    let mut out = String::with_capacity(cap);
    push_header(&mut out, tag, header, compact);
    let pipeline = if header.pipeline { "true" } else { "false" };
    if let Some((changed_atoms, changed_screen)) = delta {
        out.push_str(",\"pipeline\":");
        out.push_str(pipeline);
        out.push_str(",\"atoms\":[");
        joined(&mut out, changed_atoms, false);
        if !poses.is_empty() {
            push_poses(&mut out, poses);
        }
        if let Some((atoms_runs, screen_runs)) = runs {
            out.push_str("],\"screen\":[");
            joined(&mut out, changed_screen, false);
            out.push_str("],\"atom_runs\":");
            out.push_str(if atoms_runs.is_empty() { "null" } else { atoms_runs });
            out.push_str(",\"screen_runs\":");
            out.push_str(if screen_runs.is_empty() { "null" } else { screen_runs });
            out.push('}');
        } else {
            out.push_str("],\"atom_order\":[");
            joined(&mut out, atoms, true);
            out.push_str("],\"screen\":[");
            joined(&mut out, changed_screen, false);
            out.push_str("],\"screen_order\":[");
            joined(&mut out, screen, true);
            out.push_str("]}");
        }
    } else {
        out.push_str(",\"atoms\":[");
        joined(&mut out, atoms, false);
        out.push_str("],\"screen\":[");
        joined(&mut out, screen, false);
        out.push_str("],\"pipeline\":");
        out.push_str(pipeline);
        out.push('}');
    }
    out
}

/// Parallel-safe wire encoder operating on `WireSeq` and `&[WireRef]`.
/// Produces byte-for-byte identical output to `encode()`.
pub(super) unsafe fn encode_wire(
    header: Header,
    atoms: WireSeq,
    screen: WireSeq,
    delta: Option<(&[WireRef], &[WireRef])>,
    mut encoding: Option<CompactView<'_>>,
) -> String {
    let compact = encoding.is_some();
    let runs = encoding.as_ref().and_then(|c| c.runs);
    let poses = encoding.as_ref().and_then(|c| c.poses).unwrap_or(&[]);
    if let Some(c) = &mut encoding {
        if delta.is_none() {
            c.known.reset();
            if let Some(layers) = &mut c.layers { layers.reset(); }
        } else {
            c.known.begin_frame();
            if let Some(layers) = &mut c.layers { layers.begin_frame(); }
        }
    }
    let (tag, cap) = if delta.is_some() {
        ("view_delta", if let Some((a, s)) = runs { 256 + a.len() + s.len() + poses.len() * 32 } else { 256 + 8 * (atoms.len() + screen.len()) + poses.len() * 32 })
    } else {
        ("view", if compact { 128 + 32 * (atoms.len() + screen.len()) } else { 96 + atoms.full_bytes() + screen.full_bytes() })
    };
    let mut out = String::with_capacity(cap);
    push_header(&mut out, tag, header, compact);
    let pipeline = if header.pipeline { "true" } else { "false" };
    if let Some((changed_atoms, changed_screen)) = delta {
        out.push_str(",\"pipeline\":");
        out.push_str(pipeline);
        out.push_str(",\"atoms\":[");
        for (idx, &r) in changed_atoms.iter().enumerate() {
            if idx != 0 { out.push(','); }
            let row = r.get();
            if let Some(c) = &mut encoding {
                c.table.write(&mut out, row, c.known, c.layers.as_deref_mut());
            } else {
                out.push_str(&row.json);
            }
        }
        if !poses.is_empty() {
            push_poses(&mut out, poses);
        }
        if let Some((atoms_runs, screen_runs)) = runs {
            out.push_str("],\"screen\":[");
            for (idx, &r) in changed_screen.iter().enumerate() {
                if idx != 0 { out.push(','); }
                let row = r.get();
                if let Some(c) = &mut encoding {
                    c.table.write(&mut out, row, c.known, c.layers.as_deref_mut());
                } else {
                    out.push_str(&row.json);
                }
            }
            out.push_str("],\"atom_runs\":");
            out.push_str(if atoms_runs.is_empty() { "null" } else { atoms_runs });
            out.push_str(",\"screen_runs\":");
            out.push_str(if screen_runs.is_empty() { "null" } else { screen_runs });
            out.push('}');
        } else {
            out.push_str("],\"atom_order\":[");
            atoms.for_each(|idx, row| {
                if idx != 0 { out.push(','); }
                push_u32(&mut out, row.id.0);
            });
            out.push_str("],\"screen\":[");
            for (idx, &r) in changed_screen.iter().enumerate() {
                if idx != 0 { out.push(','); }
                let row = r.get();
                if let Some(c) = &mut encoding {
                    c.table.write(&mut out, row, c.known, c.layers.as_deref_mut());
                } else {
                    out.push_str(&row.json);
                }
            }
            out.push_str("],\"screen_order\":[");
            screen.for_each(|idx, row| {
                if idx != 0 { out.push(','); }
                push_u32(&mut out, row.id.0);
            });
            out.push_str("]}");
        }
    } else {
        out.push_str(",\"atoms\":[");
        atoms.for_each(|idx, row| {
            if idx != 0 { out.push(','); }
            if let Some(c) = &mut encoding {
                c.table.write(&mut out, row, c.known, c.layers.as_deref_mut());
            } else {
                out.push_str(&row.json);
            }
        });
        out.push_str("],\"screen\":[");
        screen.for_each(|idx, row| {
            if idx != 0 { out.push(','); }
            if let Some(c) = &mut encoding {
                c.table.write(&mut out, row, c.known, c.layers.as_deref_mut());
            } else {
                out.push_str(&row.json);
            }
        });
        out.push_str("],\"pipeline\":");
        out.push_str(pipeline);
        out.push('}');
    }
    out
}

pub(super) fn delta_is_smaller(atoms: &[Handle], screen: &[Handle], len: usize) -> bool {
    let mut bytes = 96 + atoms.len().saturating_sub(1) + screen.len().saturating_sub(1);
    for row in atoms.iter().chain(screen) {
        bytes += row.json.len();
        if bytes > len { return true; }
    }
    bytes > len
}

pub(super) fn full_len(atoms: &[Handle], screen: &[Handle]) -> usize {
    96 + atoms.iter().chain(screen).map(|r| r.json.len()).sum::<usize>()
        + atoms.len().saturating_sub(1)
        + screen.len().saturating_sub(1)
}

/// Build a zero-JSON `Ss14ViewPacket` from parallel `WireSeq`/`&[WireRef]` slices.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn encode_ss14_wire(
    header: Header,
    eye: Eye,
    time: Option<f32>,
    sight_flags: i32,
    atoms_seq: WireSeq,
    screen_seq: WireSeq,
    delta: Option<(&[WireRef], &[WireRef])>,
    poses: &[PoseDelta],
    edge_forget: Vec<(i32, i32)>,
    removed_atoms: Vec<u32>,
    removed_screen: Vec<u32>,
) -> Box<crate::net::Ss14ViewPacket> {
    let tl = f32::from_bits(header.tl);
    let tick_lag = if tl.is_finite() { tl } else { 0.5 };
    let px = f32::from_bits(eye.pixel[0]);
    let py = f32::from_bits(eye.pixel[1]);
    let eye_pixel = if px.is_finite() && py.is_finite() && (px != 0.0 || py != 0.0) {
        [px, py]
    } else {
        [0.0, 0.0]
    };
    let is_delta = delta.is_some();
    let (atoms, screen, pose_deltas, removed_atoms, removed_screen) =
        if let Some((changed_atoms, changed_screen)) = delta {
            let mut out_atoms = Vec::with_capacity(changed_atoms.len());
            for &r in changed_atoms {
                if let Some(atom) = r.get().ss14_atom() {
                    out_atoms.push(atom);
                }
            }
            let mut out_screen = Vec::with_capacity(changed_screen.len());
            for &r in changed_screen {
                if let Some(scr) = r.get().ss14_screen() {
                    out_screen.push(scr);
                }
            }
            let out_poses = poses
                .iter()
                .map(|p| crate::net::Ss14PoseUpdate {
                    id: p.id.0,
                    x: p.x,
                    y: p.y,
                    step_x: p.sx as f32,
                    step_y: p.sy as f32,
                })
                .collect();
            (out_atoms, out_screen, out_poses, removed_atoms, removed_screen)
        } else {
            let mut out_atoms = Vec::with_capacity(atoms_seq.len());
            atoms_seq.for_each(|_, row| {
                if let Some(atom) = row.ss14_atom() {
                    out_atoms.push(atom);
                }
            });
            let mut out_screen = Vec::with_capacity(screen_seq.len());
            screen_seq.for_each(|_, row| {
                if let Some(scr) = row.ss14_screen() {
                    out_screen.push(scr);
                }
            });
            (out_atoms, out_screen, Vec::new(), Vec::new(), Vec::new())
        };
    Box::new(crate::net::Ss14ViewPacket {
        is_delta,
        cx: header.cx,
        cy: header.cy,
        cz: eye.z.max(1),
        rx: header.rx,
        ry: header.ry,
        tick_lag,
        world_time: time.filter(|t| t.is_finite()),
        eye_id: eye.id.0,
        eye_step: [eye.step[0] as f32, eye.step[1] as f32],
        eye_pixel,
        sight_flags,
        edge_forget,
        removed_atoms,
        removed_screen,
        pose_deltas,
        atoms,
        screen,
    })
}

/// Build a zero-JSON `Ss14ViewPacket` from single-threaded `&[Handle]` slices.
#[allow(clippy::too_many_arguments)]
pub(super) fn encode_ss14_handles(
    header: Header,
    eye: Eye,
    time: Option<f32>,
    sight_flags: i32,
    atoms: &[Handle],
    screen: &[Handle],
    delta: Option<(&[Handle], &[Handle])>,
    poses: &[PoseDelta],
    edge_forget: Vec<(i32, i32)>,
    removed_atoms: Vec<u32>,
    removed_screen: Vec<u32>,
) -> Box<crate::net::Ss14ViewPacket> {
    let tl = f32::from_bits(header.tl);
    let tick_lag = if tl.is_finite() { tl } else { 0.5 };
    let px = f32::from_bits(eye.pixel[0]);
    let py = f32::from_bits(eye.pixel[1]);
    let eye_pixel = if px.is_finite() && py.is_finite() && (px != 0.0 || py != 0.0) {
        [px, py]
    } else {
        [0.0, 0.0]
    };
    let is_delta = delta.is_some();
    let (out_atoms, out_screen, pose_deltas, removed_atoms, removed_screen) =
        if let Some((changed_atoms, changed_screen)) = delta {
            let mut oa = Vec::with_capacity(changed_atoms.len());
            for h in changed_atoms {
                if let Some(atom) = h.wire.ss14_atom() {
                    oa.push(atom);
                }
            }
            let mut os = Vec::with_capacity(changed_screen.len());
            for h in changed_screen {
                if let Some(scr) = h.wire.ss14_screen() {
                    os.push(scr);
                }
            }
            let op = poses
                .iter()
                .map(|p| crate::net::Ss14PoseUpdate {
                    id: p.id.0,
                    x: p.x,
                    y: p.y,
                    step_x: p.sx as f32,
                    step_y: p.sy as f32,
                })
                .collect();
            (oa, os, op, removed_atoms, removed_screen)
        } else {
            let mut oa = Vec::with_capacity(atoms.len());
            for h in atoms {
                if let Some(atom) = h.wire.ss14_atom() {
                    oa.push(atom);
                }
            }
            let mut os = Vec::with_capacity(screen.len());
            for h in screen {
                if let Some(scr) = h.wire.ss14_screen() {
                    os.push(scr);
                }
            }
            (oa, os, Vec::new(), Vec::new(), Vec::new())
        };
    Box::new(crate::net::Ss14ViewPacket {
        is_delta,
        cx: header.cx,
        cy: header.cy,
        cz: eye.z.max(1),
        rx: header.rx,
        ry: header.ry,
        tick_lag,
        world_time: time.filter(|t| t.is_finite()),
        eye_id: eye.id.0,
        eye_step: [eye.step[0] as f32, eye.step[1] as f32],
        eye_pixel,
        sight_flags,
        edge_forget,
        removed_atoms,
        removed_screen,
        pose_deltas,
        atoms: out_atoms,
        screen: out_screen,
    })
}

#[cfg(test)]
pub(super) fn test_row(id: ObjId, wire: String) -> Handle {
    let app_cache = Arc::new(CachedAppearance::default());
    Rc::new(Row {
        see_range: f32::NEG_INFINITY..f32::INFINITY,
        wire: WireRow {
            id,
            json: wire.into_boxed_str(),
            appearance: 0..0,
            pose: None,
            pose_base: Arc::clone(&app_cache),
            app_cache,
            binary_cache: OnceLock::new(),
            ss14_cache: OnceLock::new(),
        },
        witness: None,
    })
}
