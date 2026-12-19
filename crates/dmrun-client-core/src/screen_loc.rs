//! Exact BYOND `screen_loc` parser, secondary-map detector, and click coordinate formatter.
//!
//! Coordinates are returned in bottom-left logical pixels (`+Y` up) for a standard
//! 32×32 logical tile grid (`TILE_SIZE_PX = 32.0`).

/// Standard BYOND logical tile size in pixels.
pub const TILE_SIZE_PX: f32 = 32.0;

/// Maximum number of expanded tiles returned for a single `screen_loc` range (`A to B`),
/// guarding against pathological full-map spans.
const MAX_SCREEN_POSITIONS: usize = 4096;

const SCREEN_KEYWORDS: [&str; 9] = [
    "CENTER", "WEST", "EAST", "NORTH", "SOUTH", "LEFT", "RIGHT", "TOP", "BOTTOM",
];

/// Parse a BYOND `screen_loc` string into ALL bottom-left logical pixel positions it occupies
/// on the primary map viewport (`cols × rows` tiles).
///
/// Semantics match BYOND 516 & `client/src/view.ts::screenPositions`:
/// - Skips secondary map targets (`"mapid:1,1"` where the prefix is not a BYOND directional
///   keyword or the primary `map` / `*.map` control).
/// - Splits `;`-separated coordinate lists.
/// - Expands `"A to B"` inclusive tile ranges (e.g. `"WEST,SOUTH to EAST,NORTH"`, `"1,1 to 15,15"`).
/// - Resolves swapped axis keywords (`"NORTH-0,1"`, `"SOUTH:6,CENTER-3"`) and single `"CENTER"`.
pub fn parse_screen_positions(loc: &str, cols: i32, rows: i32) -> Vec<[f32; 2]> {
    let mut out = Vec::new();
    let trimmed = loc.trim();
    if trimmed.is_empty() {
        return out;
    }

    for raw_piece in trimmed.split(';') {
        let piece = raw_piece.trim();
        if piece.is_empty() {
            continue;
        }
        // Skip secondary map prefixes (`"character_preview_1:1,1"`, `"lobby_map:CENTER"`),
        // while stripping an explicit primary `"map:"` or `"mapwindow.map:"` prefix.
        let effective = match classify_map_prefix(piece) {
            MapPrefix::Secondary => continue,
            MapPrefix::Primary(rest) => rest,
            MapPrefix::None => piece,
        };

        // Case-insensitive `" to "` range split.
        let (part_a, part_b) = split_screen_range(effective);
        let Some(p1) = parse_screen_point(part_a, cols, rows) else {
            continue;
        };
        let Some(p2) = part_b.and_then(|b| parse_screen_point(b, cols, rows)) else {
            out.push(p1);
            continue;
        };

        let min_x = p1[0].min(p2[0]);
        let max_x = p1[0].max(p2[0]);
        let min_y = p1[1].min(p2[1]);
        let max_y = p1[1].max(p2[1]);
        let mut y = min_y;
        while y <= max_y + 0.5 && out.len() < MAX_SCREEN_POSITIONS {
            let mut x = min_x;
            while x <= max_x + 0.5 && out.len() < MAX_SCREEN_POSITIONS {
                out.push([x, y]);
                x += TILE_SIZE_PX;
            }
            y += TILE_SIZE_PX;
        }
    }
    out
}

/// Parse a BYOND `screen_loc` string into its first bottom-left logical pixel coordinate
/// for a viewport of `cols × rows` tiles.
pub fn parse_screen_loc(loc: &str, cols: i32, rows: i32) -> Option<[f32; 2]> {
    parse_screen_positions(loc, cols, rows).into_iter().next()
}

/// Returns `true` when every piece of `spec` targets a secondary map control (e.g. Nova's
/// `"character_preview_map:CENTER"` or `"character_preview_[0x2001234]:1,1"`) rather than
/// the main map viewport.
pub fn is_secondary_map_screen_loc(spec: &str) -> bool {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return false;
    }
    trimmed
        .split(';')
        .all(|piece| matches!(classify_map_prefix(piece.trim()), MapPrefix::Secondary))
}

/// Format a BYOND click `screen-loc` parameter (`"tileX:pxX,tileY:pxY"`, 1-based tile & pixel)
/// from logical bottom-left map coordinates using the standard 32px BYOND tile size.
pub fn format_click_screen_loc(cursor_x: f32, cursor_y: f32) -> String {
    format_click_screen_loc_with_tile(cursor_x, cursor_y, TILE_SIZE_PX)
}

/// Format a BYOND click `screen-loc` parameter (`"tileX:pxX,tileY:pxY"`) for a custom tile size.
pub fn format_click_screen_loc_with_tile(cursor_x: f32, cursor_y: f32, tile_px: f32) -> String {
    let tile = if tile_px.is_finite() && tile_px > 0.0 {
        tile_px
    } else {
        TILE_SIZE_PX
    };
    let tx = (cursor_x / tile).floor() as i32 + 1;
    let px = cursor_x.rem_euclid(tile).floor() as i32 + 1;
    let ty = (cursor_y / tile).floor() as i32 + 1;
    let py = cursor_y.rem_euclid(tile).floor() as i32 + 1;
    format!("{tx}:{px},{ty}:{py}")
}

enum MapPrefix<'a> {
    None,
    Primary(&'a str),
    Secondary,
}

fn classify_map_prefix(piece: &str) -> MapPrefix<'_> {
    let Some((prefix, rest)) = piece.split_once(':') else {
        return MapPrefix::None;
    };
    let p = prefix.trim();
    let rest = rest.trim();
    if p.is_empty() || rest.is_empty() {
        return MapPrefix::None;
    }
    let first = p.as_bytes()[0];
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return MapPrefix::None;
    }
    if !p
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'[' | b']'))
    {
        return MapPrefix::None;
    }
    let up = p.to_ascii_uppercase();
    if is_screen_keyword_prefix(&up) {
        return MapPrefix::None;
    }
    if up == "MAP" || up.ends_with(".MAP") {
        return MapPrefix::Primary(rest);
    }
    MapPrefix::Secondary
}

fn is_screen_keyword_prefix(up: &str) -> bool {
    SCREEN_KEYWORDS.iter().any(|kw| {
        up == *kw
            || up
                .strip_prefix(kw)
                .is_some_and(|r| r.starts_with('+') || r.starts_with('-') || r.starts_with(' '))
    })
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

fn parse_screen_point(part: &str, view_cols: i32, view_rows: i32) -> Option<[f32; 2]> {
    let trimmed = part.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (mut raw_x, mut raw_y) = match trimmed.split_once(',') {
        Some((a, b)) => (a.trim(), b.trim()),
        None => {
            let up = trimmed.to_ascii_uppercase();
            if starts_with_word(&up, &["CENTER"]) {
                (trimmed, "CENTER")
            } else {
                return None;
            }
        }
    };

    // BYOND resolves axes from directional keywords: `"NORTH-0,1"` or `"SOUTH:6,CENTER-3"` is `(y, x)`.
    let x_up = raw_x.to_ascii_uppercase();
    let y_up = raw_y.to_ascii_uppercase();
    let x_is_vert = starts_with_word(&x_up, &["NORTH", "SOUTH", "TOP", "BOTTOM"]);
    let y_is_horiz = starts_with_word(&y_up, &["EAST", "WEST", "LEFT", "RIGHT"]);
    if x_is_vert || y_is_horiz {
        std::mem::swap(&mut raw_x, &mut raw_y);
    }

    let x = parse_screen_axis(raw_x, view_cols, true)?;
    let y = parse_screen_axis(raw_y, view_rows, false)?;
    Some([x, y])
}

fn starts_with_word(up: &str, words: &[&str]) -> bool {
    words.iter().any(|w| {
        up.strip_prefix(w)
            .is_some_and(|r| r.is_empty() || !r.as_bytes()[0].is_ascii_alphabetic())
    })
}

/// Parse one or more chained signed numeric terms (`"+-1"`, `"--1"`, `"-2-1"`, `"-2+0.5"`, `"3:-4"`).
///
/// Matches BYOND's `screen_loc` offset grammar (and `client/src/view.ts::parseSignedSum`):
/// - Each term may carry 1..=2 leading signs (`+`/`-`) separated by optional whitespace
///   (e.g. `CENTER+-1` from `"CENTER+[x_off]"` with `x_off = -1`, `CENTER--1`, `NORTH-2-1`).
/// - When `require_leading_sign` is `true` (offsets following a keyword anchor), the first term
///   must start with at least one explicit `+`/`-` so `"CENTER1"` is rejected.
/// - Every subsequent term must start with at least one explicit `+`/`-` so `"1 2"` is rejected.
fn parse_signed_sum(input: &str, require_leading_sign: bool) -> Option<f32> {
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
        if (term_idx == 0 && require_leading_sign && sign_count == 0)
            || (term_idx > 0 && sign_count == 0)
        {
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

fn parse_screen_axis(part: &str, span_tiles: i32, is_x: bool) -> Option<f32> {
    let (tile_expr, px) = match part.split_once(':') {
        Some((t, p)) => {
            if p.contains(':') {
                return None;
            }
            (t.trim(), parse_signed_sum(p, false)?)
        }
        None => (part.trim(), 0.0),
    };
    if tile_expr.is_empty() {
        return None;
    }

    let upper = tile_expr.to_ascii_uppercase();
    let anchor: Option<(f32, &str)> = if starts_with_word(&upper, &["CENTER"]) {
        Some(((span_tiles as f32 + 1.0) * 0.5, &tile_expr[6..]))
    } else if is_x && starts_with_word(&upper, &["WEST"]) {
        Some((1.0, &tile_expr[4..]))
    } else if is_x && starts_with_word(&upper, &["LEFT"]) {
        Some((1.0, &tile_expr[4..]))
    } else if is_x && starts_with_word(&upper, &["EAST"]) {
        Some((span_tiles as f32, &tile_expr[4..]))
    } else if is_x && starts_with_word(&upper, &["RIGHT"]) {
        Some((span_tiles as f32, &tile_expr[5..]))
    } else if !is_x && starts_with_word(&upper, &["SOUTH"]) {
        Some((1.0, &tile_expr[5..]))
    } else if !is_x && starts_with_word(&upper, &["BOTTOM"]) {
        Some((1.0, &tile_expr[6..]))
    } else if !is_x && starts_with_word(&upper, &["NORTH"]) {
        Some((span_tiles as f32, &tile_expr[5..]))
    } else if !is_x && starts_with_word(&upper, &["TOP"]) {
        Some((span_tiles as f32, &tile_expr[3..]))
    } else {
        None
    };

    let tile = if let Some((base_tile, rest)) = anchor {
        let rest_trimmed = rest.trim();
        let offset = if rest_trimmed.is_empty() {
            0.0
        } else {
            parse_signed_sum(rest_trimmed, true)?
        };
        base_tile + offset
    } else {
        parse_signed_sum(tile_expr, false)?
    };
    let res = ((tile - 1.0) * TILE_SIZE_PX + px).round();
    Some(if res == 0.0 { 0.0 } else { res })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_keywords_swapped_axes_and_pixel_offsets() {
        assert_eq!(parse_screen_positions("NORTH-0,1", 21, 15), vec![[0.0, 448.0]]);
        assert_eq!(
            parse_screen_positions("SOUTH:6,CENTER-3", 15, 15),
            vec![[128.0, 6.0]]
        );
        assert_eq!(parse_screen_positions("CENTER", 15, 15), vec![[224.0, 224.0]]);
        assert_eq!(
            parse_screen_positions("WEST+1:4,SOUTH+2:8", 15, 15),
            vec![[36.0, 72.0]]
        );
        assert_eq!(
            parse_screen_positions("CENTER - 1, TOP - 1", 15, 15),
            vec![[192.0, 416.0]]
        );
    }

    #[test]
    fn parses_chained_and_double_signed_offsets() {
        // Nova/tg right-hand HUD slot: ui_hand_position(2) -> "CENTER+-1:16,SOUTH+0:5"
        assert_eq!(
            parse_screen_positions("CENTER+-1:16,SOUTH+0:5", 15, 15),
            vec![[208.0, 5.0]]
        );
        // Left-hand HUD slot: ui_hand_position(1) -> "CENTER+0:16,SOUTH+0:5"
        assert_eq!(
            parse_screen_positions("CENTER+0:16,SOUTH+0:5", 15, 15),
            vec![[240.0, 5.0]]
        );
        // Double-minus sign folding: CENTER--1:16 == CENTER+1:16
        assert_eq!(
            parse_screen_positions("CENTER--1:16,SOUTH+0:5", 15, 15),
            vec![[272.0, 5.0]]
        );
        // Multi-term chained offset: ui_perk_position(2) -> "WEST+0.5:12,NORTH-2-1:20"
        assert_eq!(
            parse_screen_positions("WEST+0.5:12,NORTH-2-1:20", 15, 15),
            vec![[28.0, 372.0]]
        );
        // Mixed chained signs & fractional offsets
        assert_eq!(
            parse_screen_positions("CENTER+-1+0.5:16,NORTH-2+0.5:20", 15, 15),
            vec![[224.0, 420.0]]
        );
        assert_eq!(
            parse_screen_positions("CENTER + -1 + 0.5 : 16, NORTH - 2 - 1 : 20", 15, 15),
            vec![[224.0, 372.0]]
        );
        // Single-token CENTER with chained offsets
        assert_eq!(
            parse_screen_positions("CENTER+-1:16", 15, 15),
            vec![[208.0, 224.0]]
        );
        assert_eq!(
            parse_screen_positions("CENTER-2-1:4", 15, 15),
            vec![[132.0, 224.0]]
        );
        // Double-signed pixel offset (e.g. NORTH+0:--6 from action_group)
        assert_eq!(
            parse_screen_positions("WEST+0:6,NORTH+0:--6", 15, 15),
            vec![[6.0, 454.0]]
        );
        // Numeric base with chained offsets and negative pixel offset
        assert_eq!(
            parse_screen_positions("3+1-0.5:-4,2-1:8", 15, 15),
            vec![[76.0, 8.0]]
        );
    }

    #[test]
    fn rejects_malformed_screen_loc_axes() {
        assert!(parse_screen_positions("CENTER1,SOUTH", 15, 15).is_empty());
        assert!(parse_screen_positions("CENTER+-,SOUTH", 15, 15).is_empty());
        assert!(parse_screen_positions("CENTER---1,SOUTH", 15, 15).is_empty());
        assert!(parse_screen_positions("CENTER+1 2,SOUTH", 15, 15).is_empty());
        assert!(parse_screen_positions("CENTER:abc,SOUTH", 15, 15).is_empty());
        assert!(parse_screen_positions("CENTER:,SOUTH", 15, 15).is_empty());
        assert!(parse_screen_positions("CENTER:1:2,SOUTH", 15, 15).is_empty());
        assert!(parse_screen_positions("CENTERED,SOUTH", 15, 15).is_empty());
        assert!(parse_screen_positions("CENTERED", 15, 15).is_empty());
    }

    #[test]
    fn expands_ranges_and_semicolon_lists() {
        let range = parse_screen_positions("1,1 to 3,2", 15, 15);
        assert_eq!(range.len(), 6);
        assert_eq!(range[0], [0.0, 0.0]);
        assert_eq!(range[5], [64.0, 32.0]);

        let multi = parse_screen_positions("1,1;EAST,NORTH", 15, 15);
        assert_eq!(multi, vec![[0.0, 0.0], [448.0, 448.0]]);
    }

    #[test]
    fn expands_wide_29x17_fullscreen_range_without_truncating_top_rows() {
        let positions = parse_screen_positions("WEST,SOUTH to EAST,NORTH", 29, 17);
        assert_eq!(positions.len(), 29 * 17);
        assert_eq!(positions.first(), Some(&[0.0, 0.0]));
        assert_eq!(positions.last(), Some(&[(29 - 1) as f32 * TILE_SIZE_PX, (17 - 1) as f32 * TILE_SIZE_PX]));

        // Pathological spans are still capped at MAX_SCREEN_POSITIONS (4096).
        let capped = parse_screen_positions("WEST,SOUTH to EAST,NORTH", 100, 100);
        assert_eq!(capped.len(), MAX_SCREEN_POSITIONS);
    }

    #[test]
    fn distinguishes_primary_and_secondary_maps() {
        assert!(is_secondary_map_screen_loc("character_preview_1:1,1"));
        assert!(is_secondary_map_screen_loc("character_preview_[0x2001234]:1,1"));
        assert!(is_secondary_map_screen_loc("lobby_map:CENTER"));
        assert!(!is_secondary_map_screen_loc("map:1,1"));
        assert!(!is_secondary_map_screen_loc("mapwindow.map:CENTER"));
        assert!(!is_secondary_map_screen_loc("SOUTH:6,CENTER-3"));
        assert!(!is_secondary_map_screen_loc("1:8,2:4"));
        assert!(!is_secondary_map_screen_loc(""));

        assert!(parse_screen_positions("character_preview_1:1,1", 15, 15).is_empty());
        assert!(parse_screen_positions("lobby_map:CENTER", 15, 15).is_empty());
        assert_eq!(parse_screen_positions("map:1,1", 15, 15), vec![[0.0, 0.0]]);
        assert_eq!(
            parse_screen_positions("mapwindow.map:CENTER", 15, 15),
            vec![[224.0, 224.0]]
        );
    }

    #[test]
    fn formats_click_screen_loc_1_based() {
        assert_eq!(format_click_screen_loc(0.0, 0.0), "1:1,1:1");
        assert_eq!(format_click_screen_loc(31.9, 32.0), "1:32,2:1");
        assert_eq!(format_click_screen_loc(64.5, 95.2), "3:1,3:32");
    }
}
