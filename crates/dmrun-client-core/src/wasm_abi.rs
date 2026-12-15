//! Pure-Rust bridges and direct wasm32-unknown-unknown exports.
//!
//! Build a standalone module with Cargo's `rustc --crate-type cdylib` option.
//! One instance owns one prediction engine, one acoustic grid and one reusable
//! buffer. Call `dmrun_input(byte_count)`, write UTF-8 JSON at the returned
//! offset, then call the desired operation. Read its returned offset and
//! `dmrun_output_len()` bytes before the next operation. Reacquire memory.buffer
//! after calls that can grow memory. A null offset indicates invalid input.
//! Fog returns raw bottom-up RGBA8. Other buffer outputs are UTF-8 JSON.
//! See the export functions for scalar exceptions and the WASM smoke test for usage.

#[cfg(target_arch = "wasm32")]
mod exports;
#[cfg(target_arch = "wasm32")]
pub use exports::*;

use crate::audio_math::{AudioBus, classify_sound_bus_from_meta, playback_rate_of};
use crate::browse_rules::{
    BrowserRole, classify_browser_role, hidden_browser_geometry, is_docked_browser_ready_href,
    is_initially_hidden_control, is_utility_browser_id, normalize_tgui_chat_message,
    parse_browse_options,
};
use crate::glide::{StepGlide, compute_step_glide};
use crate::macro_rules::{lookup_macro_command, substitute_macro_command};
use crate::screen_loc::{is_secondary_map_screen_loc, parse_screen_positions};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// JSON output payload returned by [`parse_screen_loc_json`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreenLocResult {
    pub secondary_map: bool,
    pub positions: Vec<[f32; 2]>,
}

/// JSON output payload returned by [`classify_browse_json`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrowseClassification {
    pub id: String,
    pub role: BrowserRole,
    pub is_utility: bool,
    pub is_initially_hidden: bool,
    pub hidden_geometry: bool,
    pub should_auto_hide: bool,
    pub display_zero_resource: Option<String>,
    pub options: BTreeMap<String, String>,
}

/// JSON output payload returned by [`lookup_macro_json`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MacroLookupResult {
    pub matched: bool,
    pub command: Option<String>,
    pub expanded_lines: Vec<String>,
}

/// Parse a BYOND `screen_loc` string and serialize `{ secondary_map, positions }` as JSON.
pub fn parse_screen_loc_json(loc: &str, cols: i32, rows: i32) -> String {
    let result = ScreenLocResult {
        secondary_map: is_secondary_map_screen_loc(loc),
        positions: parse_screen_positions(loc, cols, rows),
    };
    serde_json::to_string(&result).unwrap_or_else(|_| r#"{"secondary_map":false,"positions":[]}"#.to_string())
}

/// Classify a `browse(html, options)` / `winset` browser target and serialize the result as JSON.
pub fn classify_browse_json(id: &str, options: &str, viewport_w: f32, viewport_h: f32) -> String {
    let opts = parse_browse_options(options);
    let effective_id = if id.trim().is_empty() {
        opts.get("window")
            .cloned()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "browser".to_string())
    } else {
        id.trim().to_string()
    };
    let role = classify_browser_role(&effective_id);
    let is_utility = is_utility_browser_id(&effective_id);
    let is_initially_hidden = is_initially_hidden_control(&effective_id);
    let hidden_geometry = hidden_browser_geometry(&opts, viewport_w, viewport_h);
    let display_zero_resource = if opts.get("display").is_some_and(|v| v == "0") {
        opts.get("file").cloned()
    } else {
        None
    };
    let should_auto_hide =
        is_utility || is_initially_hidden || hidden_geometry || display_zero_resource.is_some();

    let sorted_options: BTreeMap<String, String> = opts.into_iter().collect();
    let result = BrowseClassification {
        id: effective_id,
        role,
        is_utility,
        is_initially_hidden,
        hidden_geometry,
        should_auto_hide,
        display_zero_resource,
        options: sorted_options,
    };
    serde_json::to_string(&result).unwrap_or_else(|_| "{}".to_string())
}

/// Normalize a TGUI `chat/message` JSON string (fixing unset first `"sequence":,`).
pub fn normalize_tgui_chat(msg: &str) -> String {
    normalize_tgui_chat_message(msg)
}

/// Compute the BYOND playback speed multiplier for `(frequency, sample_rate)`.
///
/// Passing `sample_rate = 0` uses BYOND's default `44_100` Hz.
pub fn byond_playback_rate(frequency: f32, sample_rate: u32) -> f32 {
    playback_rate_of(frequency, sample_rate)
}

/// Check whether a `byond://?...` or `?...` topic href is a docked browser ready handshake.
pub fn is_docked_ready_href(href: &str) -> bool {
    is_docked_browser_ready_href(href)
}

/// Classify a sound cue into `"music"`, `"ambience"`, or `"sfx"`.
pub fn classify_sound_bus_name(channel: i32, file: &str, repeat: i32, volume: f32) -> &'static str {
    let file_opt = if file.trim().is_empty() {
        None
    } else {
        Some(file)
    };
    match classify_sound_bus_from_meta(channel, file_opt, repeat, volume) {
        AudioBus::Music => "music",
        AudioBus::Ambience => "ambience",
        AudioBus::Sfx => "sfx",
    }
}

/// Compute a `StepGlide` from JSON-serialized optional previous glide (`"null"` or `StepGlide` JSON).
pub fn compute_step_glide_json(
    previous_json: &str,
    dx_tiles: f32,
    dy_tiles: f32,
    glide_size: f32,
    tick_ms: f64,
    now_ms: f64,
) -> String {
    let prev: Option<StepGlide> = serde_json::from_str(previous_json).ok();
    let next = compute_step_glide(prev, dx_tiles, dy_tiles, glide_size, tick_ms, now_ms);
    serde_json::to_string(&next).unwrap_or_else(|_| "null".to_string())
}

/// Look up and expand a `.dmf` macro from a JSON map of `UPPERCASE_MACRO -> command`.
pub fn lookup_macro_json(
    macros_json: &str,
    byond_key: &str,
    alt: bool,
    ctrl: bool,
    shift: bool,
    up: bool,
    allow_any: bool,
) -> String {
    let macros: HashMap<String, String> = serde_json::from_str(macros_json).unwrap_or_default();
    let cmd = lookup_macro_command(&macros, byond_key, alt, ctrl, shift, up, allow_any);
    let result = match cmd {
        Some(c) => MacroLookupResult {
            matched: true,
            command: Some(c.to_string()),
            expanded_lines: substitute_macro_command(c, byond_key, None, None),
        },
        None => MacroLookupResult {
            matched: false,
            command: None,
            expanded_lines: Vec::new(),
        },
    };
    serde_json::to_string(&result).unwrap_or_else(|_| r#"{"matched":false,"command":null,"expanded_lines":[]}"#.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_loc_json_roundtrip() {
        let json = parse_screen_loc_json("SOUTH:6,CENTER-3", 15, 15);
        let parsed: ScreenLocResult = serde_json::from_str(&json).unwrap();
        assert!(!parsed.secondary_map);
        assert_eq!(parsed.positions, vec![[128.0, 6.0]]);

        let sec_json = parse_screen_loc_json("character_preview_1:1,1", 15, 15);
        let sec: ScreenLocResult = serde_json::from_str(&sec_json).unwrap();
        assert!(sec.secondary_map);
        assert!(sec.positions.is_empty());
    }

    #[test]
    fn browse_classification_json_covers_utility_hidden_and_visible() {
        let docked: BrowseClassification = serde_json::from_str(&classify_browse_json(
            "OutputWindow.BrowserOutput",
            "size=400x300",
            1440.0,
            900.0,
        ))
        .unwrap();
        assert_eq!(docked.role, BrowserRole::Docked);
        assert!(!docked.is_utility);
        assert!(!docked.should_auto_hide);

        let overlay: BrowseClassification = serde_json::from_str(&classify_browse_json(
            "mapwindow.nova_title_browser",
            "size=900x600",
            1440.0,
            900.0,
        ))
        .unwrap();
        assert_eq!(overlay.role, BrowserRole::MapOverlay);
        assert!(!overlay.is_utility);
        assert!(!overlay.should_auto_hide);

        let headless: BrowseClassification = serde_json::from_str(&classify_browse_json(
            "asset_cache_browser",
            "size=1x1",
            1440.0,
            900.0,
        ))
        .unwrap();
        assert_eq!(headless.role, BrowserRole::HeadlessBackground);
        assert!(headless.is_utility);
        assert!(headless.should_auto_hide);

        let rsc: BrowseClassification = serde_json::from_str(&classify_browse_json(
            "",
            "display=0;file=title.png",
            1440.0,
            900.0,
        ))
        .unwrap();
        assert_eq!(rsc.display_zero_resource.as_deref(), Some("title.png"));
        assert!(rsc.should_auto_hide);

        let normal: BrowseClassification = serde_json::from_str(&classify_browse_json(
            "airlock_panel",
            "size=500x360;title=Airlock",
            1440.0,
            900.0,
        ))
        .unwrap();
        assert_eq!(normal.role, BrowserRole::Floating);
        assert!(!normal.should_auto_hide);
        assert_eq!(normal.options.get("title").map(String::as_str), Some("Airlock"));
    }

    #[test]
    fn chat_audio_glide_and_macro_wasm_bridges() {
        let broken = r#"{"type":"chat/message","payload":"{\"sequence\":,\"content\":\"hi\"}"}"#;
        assert!(normalize_tgui_chat(broken).contains(r#"\"sequence\":0"#));

        assert!((byond_playback_rate(22_050.0, 44_100) - 0.5).abs() < 1e-3);
        assert_eq!(classify_sound_bus_name(1024, "a.ogg", 0, 100.0), "music");
        assert!(is_docked_ready_href("?tgui=1&window_id=browseroutput&type=ready"));

        let glide_json = compute_step_glide_json("null", -1.0, 0.0, 8.0, 50.0, 100.0);
        let glide: Option<StepGlide> = serde_json::from_str(&glide_json).unwrap();
        assert!(glide.is_some());
        assert_eq!(
            compute_step_glide_json("null", -1.0, 0.0, -1.0, 50.0, 100.0),
            "null"
        );

        let macro_json = lookup_macro_json(
            r#"{"ANY":"KeyDown \"[[*]]\"","ANY+UP":"KeyUp \"[[*]]\""}"#,
            "W",
            false,
            false,
            false,
            true,
            true,
        );
        let res: MacroLookupResult = serde_json::from_str(&macro_json).unwrap();
        assert!(res.matched);
        assert_eq!(res.expanded_lines, vec![r#"KeyUp "W""#.to_string()]);
    }
}
