//! Shared `browse()`, TGUI, and browser-role classification rules (single source of truth).
//!
//! Distinguishes cleanly between docked skin browsers (`browseroutput`, `statbrowser`),
//! map-anchored transparent overlays (`nova_title_browser`, `title_browser`, `escape_menu`,
//! `tooltip`), floating/popup browsers (`tgui_say`, `tgui-window-*`, general `browse()`),
//! and headless background iframes (`asset_cache_browser`, `commandbar_spy`, `ime_capture`),
//! alongside hidden-geometry detection and TGstation's unset-sequence TGUI chat JSON fix.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// High-level rendering role for a BYOND `browse()` / `.dmf` browser control in the
/// Unified Native UI Shell (matching the Web client's iframe layout).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserRole {
    /// Docked side-panel skin browsers (`browseroutput`, `statbrowser`) rendered as real
    /// iframes in the docked side panel.
    Docked,
    /// Map-anchored transparent overlay browsers (`nova_title_browser`, `title_browser`,
    /// `escape_menu`, `tooltip`) rendered as real anchored/transparent iframes over `#stage`.
    MapOverlay,
    /// Floating / popup browsers (`tgui_say`, `tgui-window-*`, `tgui_input_modal`, and
    /// arbitrary `browse()` windows) rendered as real floating iframes.
    Floating,
    /// Headless background iframes (`asset_cache_browser`, `commandbar_spy`, `ime_capture`)
    /// kept hidden (`display: none`) while still loading and executing JS inside the WebView
    /// shell.
    HeadlessBackground,
}

/// Parse BYOND semicolon/ampersand-delimited `browse()` / `winset()` option strings.
///
/// Keys are lowercased and trimmed; outer single/double quotes are stripped from values.
pub fn parse_browse_options(options: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for part in options.split([';', '&']) {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
            map.insert(key, val);
        }
    }
    map
}

/// Parse a `"WxH"` / `"WXH"` size pair.
pub fn parse_size_pair(s: &str) -> Option<(f32, f32)> {
    let (w, h) = s.split_once('x').or_else(|| s.split_once('X'))?;
    Some((w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?))
}

/// Parse an `"X,Y"` screen position pair.
pub fn parse_pos_pair(s: &str) -> Option<(f32, f32)> {
    let (x, y) = s.split_once(',')?;
    Some((x.trim().parse::<f32>().ok()?, y.trim().parse::<f32>().ok()?))
}

/// Interpret a BYOND `.dmf` boolean flag string (`"false"` / `"0"` -> `false`, everything else -> `true`).
pub fn parse_skin_flag(value: &str) -> bool {
    let t = value.trim();
    !(t.eq_ignore_ascii_case("false") || t == "0")
}

/// Classify a BYOND `browse()` / `.dmf` browser control ID into its rendering role:
/// - [`BrowserRole::HeadlessBackground`]: `asset_cache_browser`, `commandbar_spy`, `ime_capture`
///   (hidden `display:none` iframes that still load and run JS inside the WebView shell).
/// - [`BrowserRole::Docked`]: `browseroutput`, `statbrowser`, and `outputwindow.*` /
///   `output_browser.*` / `statwindow.*` side-panel browsers.
/// - [`BrowserRole::MapOverlay`]: `nova_title_browser`, `title_browser`, `escape_menu`,
///   `tooltip`, and `mapwindow.*` overlays anchored transparently over `#stage`.
/// - [`BrowserRole::Floating`]: `tgui_say`, `tgui-window-*`, `tgui_input_modal`, and arbitrary
///   `browse()` windows.
pub fn classify_browser_role(id: &str) -> BrowserRole {
    let lower = id.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return BrowserRole::Floating;
    }
    let leaf = lower.rsplit('.').next().unwrap_or(&lower);
    if is_headless_background_lower(&lower) || is_headless_background_lower(leaf) {
        return BrowserRole::HeadlessBackground;
    }
    if is_docked_skin_lower(&lower) || is_docked_skin_lower(leaf) {
        return BrowserRole::Docked;
    }
    if is_map_overlay_lower(&lower) || is_map_overlay_lower(leaf) {
        return BrowserRole::MapOverlay;
    }
    BrowserRole::Floating
}

/// Returns `true` for docked side-panel skin browsers (`browseroutput`, `statbrowser`) that
/// render as real iframes in the side panel.
pub fn is_docked_skin_browser(id: &str) -> bool {
    classify_browser_role(id) == BrowserRole::Docked
}

/// Returns `true` for map-anchored overlay browsers (`nova_title_browser`, `title_browser`,
/// `escape_menu`, `tooltip`) that render as transparent/anchored iframes over `#stage`.
pub fn is_map_overlay_browser(id: &str) -> bool {
    classify_browser_role(id) == BrowserRole::MapOverlay
}

/// Returns `true` for floating/popup browsers (`tgui_say`, `tgui-window-*`, arbitrary `browse()`
/// windows) that render as real floating iframes.
pub fn is_floating_browser(id: &str) -> bool {
    classify_browser_role(id) == BrowserRole::Floating
}

/// Returns `true` for headless background iframes (`asset_cache_browser`, `commandbar_spy`,
/// `ime_capture`) that stay hidden (`display: none`) while still loading and running JS inside
/// the WebView shell.
pub fn is_headless_background_browser(id: &str) -> bool {
    classify_browser_role(id) == BrowserRole::HeadlessBackground
}

/// Returns `true` ONLY for headless background utility iframes (`asset_cache_browser`,
/// `commandbar_spy`, `ime_capture`) that never show visible chrome.
///
/// Docked skin browsers (`browseroutput`, `statbrowser`), map overlays (`nova_title_browser`,
/// `title_browser`, `escape_menu`, `tooltip`), and floating controls (`tgui_say`,
/// `tgui-window-*`) return `false` so they render as real HTML/CSS/JS iframes in WebView.
pub fn is_utility_browser_id(id: &str) -> bool {
    is_headless_background_browser(id)
}

/// Alias for [`is_utility_browser_id`]: returns `true` ONLY for headless background utility
/// iframes (`asset_cache_browser`, `commandbar_spy`, `ime_capture`).
pub fn is_always_hidden_utility(id: &str) -> bool {
    is_headless_background_browser(id)
}

fn is_headless_background_lower(id_lower: &str) -> bool {
    matches!(
        id_lower,
        "asset_cache_browser"
            | "commandbar_spy"
            | "ime_capture"
            | "imecapture"
            | "ime_input"
            | "ime_helper"
    )
}

fn is_docked_skin_lower(id_lower: &str) -> bool {
    matches!(
        id_lower,
        "browseroutput"
            | "statbrowser"
            | "statusbrowser"
            | "infobrowser"
            | "output_browser.browseroutput"
            | "outputwindow.browseroutput"
            | "statwindow.statbrowser"
    ) || id_lower.starts_with("outputwindow.")
        || id_lower.starts_with("output_browser.")
        || id_lower.starts_with("statwindow.")
        || id_lower.starts_with("statuswindow.")
        || id_lower.starts_with("infowindow.")
}

fn is_map_overlay_lower(id_lower: &str) -> bool {
    matches!(
        id_lower,
        "nova_title_browser" | "title_browser" | "escape_menu" | "tooltip"
    ) || id_lower.starts_with("mapwindow.")
}

/// Returns `true` for pre-warmed / on-demand controls that start hidden until explicitly shown
/// via `winset(..., "is-visible=true")` (TGstation's pre-warmed `tgui-window-*` pool,
/// `tgui_say`, `tgui_input_modal`, `escape_menu`, and `tooltip`).
///
/// Lobby overlays (`nova_title_browser`, `title_browser`) and docked side-panel browsers
/// (`browseroutput`, `statbrowser`) are NOT forced hidden here; their visibility follows `.dmf`
/// skin defaults and `winset()`.
pub fn is_initially_hidden_control(id: &str) -> bool {
    let lower = id.trim().to_ascii_lowercase();
    let leaf = lower.rsplit('.').next().unwrap_or(&lower);
    matches!(
        leaf,
        "tgui_say" | "escape_menu" | "tooltip" | "tgui_input_modal"
    ) || lower.starts_with("tgui_say.")
        || lower.starts_with("tgui-window-")
        || leaf.starts_with("tgui-window-")
}

/// Returns `true` when `(leaf, win)` identifies a known docked chat or status browser panel.
pub fn is_known_docked_panel(leaf: &str, win: &str) -> bool {
    let leaf_lower = leaf.trim().to_ascii_lowercase();
    let win_lower = win.trim().to_ascii_lowercase();
    if matches!(leaf_lower.as_str(), "browseroutput" | "statbrowser") {
        return true;
    }
    let is_status_name = |s: &str| {
        matches!(
            s,
            "stat"
                | "status"
                | "info"
                | "statbrowser"
                | "statusbrowser"
                | "infobrowser"
                | "statwindow"
                | "statuswindow"
                | "infowindow"
                | "statpane"
                | "statuspane"
                | "infopane"
        )
    };
    is_status_name(&leaf_lower) || is_status_name(&win_lower)
}

/// Returns `true` for tiny `0x0`/`1x1` utility windows or off-screen frameless utility windows.
///
/// Checks `props["titlebar"]` to determine whether the window is frameless; use
/// [`hidden_browser_geometry_frameless`] when the caller knows `frameless` externally.
pub fn hidden_browser_geometry(
    props: &HashMap<String, String>,
    viewport_width: f32,
    viewport_height: f32,
) -> bool {
    let frameless = props.get("titlebar").is_some_and(|v| !parse_skin_flag(v));
    hidden_browser_geometry_frameless(props, viewport_width, viewport_height, frameless)
}

/// Direct port of `client/src/browse.ts::hiddenBrowserGeometry` with explicit `frameless` flag.
pub fn hidden_browser_geometry_frameless(
    props: &HashMap<String, String>,
    viewport_width: f32,
    viewport_height: f32,
    frameless: bool,
) -> bool {
    let size = props.get("size").and_then(|s| parse_size_pair(s));
    if let Some((w, h)) = size {
        if (0.0..=1.0).contains(&w) && (0.0..=1.0).contains(&h) {
            return true;
        }
    }
    if !frameless {
        return false;
    }
    if let Some((x, y)) = props.get("pos").and_then(|s| parse_pos_pair(s)) {
        let (w, h) = size.unwrap_or((0.0, 0.0));
        return x >= viewport_width
            || y >= viewport_height
            || (w > 0.0 && x + w <= 0.0)
            || (h > 0.0 && y + h <= 0.0);
    }
    false
}

/// Fix TGstation's unset first TGUI chat sequence number:
/// `{"type":"chat/message","payload":"{\"sequence\":,\"content\":...}"}` ->
/// `{"type":"chat/message","payload":"{\"sequence\":0,\"content\":...}"}`.
///
/// Exact shared port of `client/src/browse.ts::normalizeTguiChatMessage`.
pub fn normalize_tgui_chat_message(msg: &str) -> String {
    if !msg.contains("\"chat/message\"") || !msg.contains("sequence") {
        return msg.to_string();
    }
    if let Ok(mut pkt) = serde_json::from_str::<serde_json::Value>(msg) {
        if pkt.get("type").and_then(serde_json::Value::as_str) == Some("chat/message") {
            if let Some(p_str) = pkt.get("payload").and_then(serde_json::Value::as_str) {
                if let Some(fixed) = fix_empty_sequence_json(p_str) {
                    pkt["payload"] = serde_json::Value::String(fixed);
                    return pkt.to_string();
                }
            }
        }
    }
    msg.to_string()
}

/// Repair an inner TGUI chat JSON payload whose `"sequence":` value was interpolated empty
/// (e.g. `{"sequence":,"content":...}` -> `{"sequence":0,"content":...}`).
pub fn fix_empty_sequence_json(payload: &str) -> Option<String> {
    let t = payload.trim_start();
    let seq_pos = t.find("\"sequence\"")?;
    let after_seq = &t[seq_pos + "\"sequence\"".len()..];
    let colon_pos = after_seq.find(':')?;
    let after_colon = &after_seq[colon_pos + 1..];
    let trimmed_val = after_colon.trim_start();
    if trimmed_val.starts_with(',') {
        let prefix_len = payload.len() - after_colon.len();
        let mut out = String::with_capacity(payload.len() + 1);
        out.push_str(&payload[..prefix_len]);
        out.push('0');
        out.push_str(after_colon);
        return Some(out);
    }
    None
}

/// Returns `true` when a `byond://?...` or `?…` topic href is a docked browser ready handshake
/// (either TGUI `tgui=1&...&type=ready` or legacy `chatOutput` `action=ehjax&type=datum&datum=chatOutput&proc=doneLoading`).
///
/// Direct shared port of `client/src/browse.ts::isDockedBrowserReadyMessage`.
pub fn is_docked_browser_ready_href(href: &str) -> bool {
    let trimmed = href.trim();
    let stripped = if trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("byond://") {
        &trimmed[8..]
    } else {
        trimmed
    };
    let Some(query) = stripped.strip_prefix('?') else {
        return false;
    };
    let params = parse_browse_options(query);
    let is_tgui_ready = params.get("tgui").map(String::as_str) == Some("1")
        && params.get("type").map(String::as_str) == Some("ready");
    let is_legacy_chat_ready = params.get("action").map(String::as_str) == Some("ehjax")
        && params.get("type").map(String::as_str) == Some("datum")
        && params.get("datum").map(String::as_str) == Some("chatOutput")
        && params.get("proc").map(String::as_str) == Some("doneLoading");
    is_tgui_ready || is_legacy_chat_ready
}

/// Returns `true` when a TGUI HTML shell has no visible text outside
/// `<head>/<script>/<style>/<noscript>` and TGUI's CSS-hidden `<div id="FatalError">` BSOD container
/// (e.g. TG's pre-initialized empty `tgui-window-*` shell before any UI mounts).
pub fn is_script_only_tgui_shell(html: &str) -> bool {
    let mut s = strip_fatal_error_div(html);
    for tag in ["script", "style", "head", "noscript"] {
        s = strip_tag_block(&s, tag);
    }
    strip_html_tags(&s).trim().is_empty()
}

/// Remove TGUI's CSS-hidden `<div id="FatalError" ...>...</div>` BSOD container (depth-aware for
/// nested `<div>` tags) so raw `"002B:C562F1B7"` templates are never treated as visible fallback UI.
pub fn strip_fatal_error_div(html: &str) -> String {
    let mut cur = html.to_string();
    loop {
        let lower = cur.to_ascii_lowercase();
        let mut found: Option<(usize, usize)> = None;
        let mut search_from = 0usize;
        while let Some(rel) = lower[search_from..].find("<div") {
            let start = search_from + rel;
            let after_div = start + 4;
            let next_ch = lower.as_bytes().get(after_div).copied();
            if !matches!(next_ch, Some(b' ' | b'\t' | b'\n' | b'\r' | b'>')) {
                search_from = after_div;
                continue;
            }
            let Some(gt_rel) = lower[start..].find('>') else {
                break;
            };
            let tag_end = start + gt_rel + 1;
            let tag_slice = &lower[start..tag_end];
            if tag_slice.contains("id=\"fatalerror\"")
                || tag_slice.contains("id='fatalerror'")
                || tag_slice.contains("class=\"fatalerror\"")
                || tag_slice.contains("class='fatalerror'")
            {
                let mut depth = 1usize;
                let mut scan = tag_end;
                while depth > 0 && scan < lower.len() {
                    let next_open = lower[scan..].find("<div").map(|r| scan + r);
                    let next_close = lower[scan..].find("</div").map(|r| scan + r);
                    match (next_open, next_close) {
                        (Some(o), Some(c)) if o < c => {
                            let after_o = o + 4;
                            if matches!(
                                lower.as_bytes().get(after_o).copied(),
                                Some(b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/')
                            ) {
                                if let Some(gt) = lower[o..].find('>') {
                                    let is_self_closing = lower[o..o + gt].trim_end().ends_with('/');
                                    if !is_self_closing {
                                        depth += 1;
                                    }
                                    scan = o + gt + 1;
                                } else {
                                    scan = lower.len();
                                }
                            } else {
                                scan = after_o;
                            }
                        }
                        (_, Some(c)) => {
                            depth = depth.saturating_sub(1);
                            if let Some(gt) = lower[c..].find('>') {
                                scan = c + gt + 1;
                            } else {
                                scan = lower.len();
                            }
                        }
                        _ => {
                            scan = lower.len();
                        }
                    }
                }
                found = Some((start, scan));
                break;
            }
            search_from = tag_end;
        }
        let Some((start, end)) = found else {
            break;
        };
        cur.replace_range(start..end, "");
    }
    cur
}

/// Extract TGstation's `asset_cache_confirm_arrival=<token>` handshake topic from
/// `asset_cache_browser` HTML payloads.
pub fn extract_asset_cache_confirm_href(html: &str) -> Option<String> {
    let needle = "asset_cache_confirm_arrival=";
    let idx = html.find(needle)?;
    let rest = &html[idx + needle.len()..];
    let digits: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if digits.is_empty() {
        return None;
    }
    Some(format!("?asset_cache_confirm_arrival={digits}"))
}

/// Strip HTML tags `<...>` from a string, returning only text nodes.
pub fn strip_html_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn strip_tag_block(html: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut cur = html.to_string();
    loop {
        let lower = cur.to_ascii_lowercase();
        let Some(start) = lower.find(&open) else {
            break;
        };
        let end = lower[start..]
            .find(&close)
            .map(|r| start + r + close.len())
            .unwrap_or(cur.len());
        cur.replace_range(start..end, "");
    }
    cur
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_role_and_utility_classification() {
        // 1. Headless background iframes (hidden display:none, still run JS in WebView)
        for id in [
            "asset_cache_browser",
            "commandbar_spy",
            "ime_capture",
            "mapwindow.ime_capture",
            "IME_CAPTURE",
            "imecapture",
            "ime_input",
            "ime_helper",
        ] {
            assert_eq!(classify_browser_role(id), BrowserRole::HeadlessBackground, "{id}");
            assert!(is_headless_background_browser(id), "{id}");
            assert!(is_utility_browser_id(id), "{id}");
            assert!(is_always_hidden_utility(id), "{id}");
        }

        // 2. Docked skin browsers -> real side-panel iframes (NOT always-hidden utilities)
        for id in [
            "browseroutput",
            "OutputWindow.BrowserOutput",
            "output_browser.browseroutput",
            "statbrowser",
            "statwindow.statbrowser",
        ] {
            assert_eq!(classify_browser_role(id), BrowserRole::Docked, "{id}");
            assert!(is_docked_skin_browser(id), "{id}");
            assert!(!is_utility_browser_id(id), "{id} must not be always-hidden utility");
            assert!(!is_always_hidden_utility(id), "{id} must not be always-hidden utility");
        }

        // 3. Map overlay browsers -> real transparent/anchored iframes over #stage
        for id in [
            "nova_title_browser",
            "mapwindow.nova_title_browser",
            "title_browser",
            "mapwindow.title_browser",
            "escape_menu",
            "mapwindow.escape_menu",
            "tooltip",
            "mapwindow.tooltip",
        ] {
            assert_eq!(classify_browser_role(id), BrowserRole::MapOverlay, "{id}");
            assert!(is_map_overlay_browser(id), "{id}");
            assert!(!is_utility_browser_id(id), "{id} must not be always-hidden utility");
            assert!(!is_always_hidden_utility(id), "{id} must not be always-hidden utility");
        }

        // 4. Floating / popup browsers -> real floating iframes
        for id in [
            "tgui_say",
            "tgui_say.browser",
            "tgui-window-1",
            "tgui-window-4.browser",
            "tgui_input_modal",
            "character_setup",
            "airlock_control",
        ] {
            assert_eq!(classify_browser_role(id), BrowserRole::Floating, "{id}");
            assert!(is_floating_browser(id), "{id}");
            assert!(!is_utility_browser_id(id), "{id} must not be always-hidden utility");
            assert!(!is_always_hidden_utility(id), "{id} must not be always-hidden utility");
        }

        // 5. Initially hidden on-demand / pre-warmed controls vs lobby / regular panels
        assert!(is_initially_hidden_control("tgui-window-1"));
        assert!(is_initially_hidden_control("tgui_say.browser"));
        assert!(is_initially_hidden_control("tgui_input_modal"));
        assert!(is_initially_hidden_control("escape_menu"));
        assert!(is_initially_hidden_control("mapwindow.tooltip"));
        assert!(!is_initially_hidden_control("nova_title_browser"));
        assert!(!is_initially_hidden_control("title_browser"));
        assert!(!is_initially_hidden_control("browseroutput"));
        assert!(!is_initially_hidden_control("statbrowser"));
        assert!(!is_initially_hidden_control("airlock_control"));
    }

    #[test]
    fn hidden_geometry_catches_tiny_and_offscreen_frameless() {
        let tiny = parse_browse_options("window=probe;size=1x1");
        assert!(hidden_browser_geometry(&tiny, 1440.0, 900.0));

        let offscreen_frameless =
            parse_browse_options("size=400x300;pos=2000,50;titlebar=0");
        assert!(hidden_browser_geometry(&offscreen_frameless, 1440.0, 900.0));

        let offscreen_framed = parse_browse_options("size=400x300;pos=2000,50;titlebar=1");
        assert!(!hidden_browser_geometry(&offscreen_framed, 1440.0, 900.0));

        let normal = parse_browse_options("size=600x400;pos=100,100;titlebar=0");
        assert!(!hidden_browser_geometry(&normal, 1440.0, 900.0));
    }

    #[test]
    fn normalizes_unset_tgui_chat_sequence() {
        let broken = r#"{"type":"chat/message","payload":"{\"sequence\":,\"content\":\"<b>Hi</b>\"}"}"#;
        let fixed = normalize_tgui_chat_message(broken);
        let v: serde_json::Value = serde_json::from_str(&fixed).unwrap();
        let inner: serde_json::Value =
            serde_json::from_str(v["payload"].as_str().unwrap()).unwrap();
        assert_eq!(inner["sequence"], 0);
        assert_eq!(inner["content"], "<b>Hi</b>");

        // Already-valid payload is untouched.
        let valid = r#"{"type":"chat/message","payload":"{\"sequence\":7,\"content\":\"ok\"}"}"#;
        assert_eq!(normalize_tgui_chat_message(valid), valid);
    }

    #[test]
    fn parses_browse_options_and_docked_ready_hrefs() {
        let opts = parse_browse_options("window=\"tgui-window-1\";size=640x480&title='APC'");
        assert_eq!(opts.get("window").map(String::as_str), Some("tgui-window-1"));
        assert_eq!(opts.get("size").map(String::as_str), Some("640x480"));
        assert_eq!(opts.get("title").map(String::as_str), Some("APC"));

        assert!(is_docked_browser_ready_href(
            "?tgui=1&window_id=browseroutput&type=ready"
        ));
        assert!(is_docked_browser_ready_href(
            "BYOND://?tgui=1&window_id=statbrowser&type=ready"
        ));
        assert!(is_docked_browser_ready_href(
            "?action=ehjax&type=datum&datum=chatOutput&proc=doneLoading"
        ));
        assert!(!is_docked_browser_ready_href(
            "?tgui=1&window_id=browseroutput&type=ping"
        ));
        assert!(!is_docked_browser_ready_href("https://example.com"));
    }

    #[test]
    fn detects_script_only_tgui_and_asset_confirm() {
        let shell = r#"<html><head><script>window.tgui=1;</script></head><body><script>boot()</script></body></html>"#;
        assert!(is_script_only_tgui_shell(shell));
        let real_tgui = r#"<!doctype html><html><head><meta id="tgui:windowId" content="tgui-window-1" /></head><body><div id="react-root"></div><div id="FatalError" class="FatalError"><div class="FatalError__logo">NTOS</div><p>002B:C562F1B7</p><div id="FatalError__stack"></div></div><noscript><div>Javascript is required</div></noscript><script>Byond.sendMessage('ready');</script></body></html>"#;
        assert!(is_script_only_tgui_shell(real_tgui));
        assert!(!is_script_only_tgui_shell("<html><body>Visible UI</body></html>"));
        assert_eq!(
            extract_asset_cache_confirm_href(
                "<script>window.location='byond://?asset_cache_confirm_arrival=42'</script>"
            )
            .as_deref(),
            Some("?asset_cache_confirm_arrival=42")
        );
    }
}
