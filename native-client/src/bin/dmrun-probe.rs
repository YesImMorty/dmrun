//! Headless Native Client Gameplay QA Probe (`dmrun-probe`).
//!
//! Exercises the real `dmrun_client` subsystems end-to-end against a live DMRun
//! server (`examples/hello`, `Goonstation`, `SPLURT-zh`, etc.) with zero mocks:
//! - HTTP `/status` & `/skin` ingestion into `ClientSkinTree`
//! - WebSocket raw-DEFLATE + `view=delta` session (`spawn_session`)
//! - Automatic `winget` answering (`dpi=1`, `hwmode=true`, skin-aware)
//! - Background `/rsc-batch` DMI sprite sheet fetching & decoding (`AssetManager`)
//! - Real-time movement prediction & server reconciliation (`PredictionEngine`)
//! - 3A 2D voxel wall-occlusion / vacuum / reverb acoustics (`AudioHost` + `AcousticGrid`)
//! - `browse()` / `browse_rsc` / TGUI document staging (`WebViewHost`)

use dmrun_client::audio::{
    AcousticGrid, AudioEngine, AudioHost, compute_spatial_acoustics,
};
use dmrun_client::config::AppConfig;
use dmrun_client::protocol::{
    App, ClientPacket, DecodedView, HttpClient, ParsedAddress, PredictionEngine, SessionEvent,
    ViewportMetrics, WingetMsg, WsConnectOptions, answer_winget_with_skin, dir_to_delta,
    parse_address, spawn_session,
};
use dmrun_client::scene::assets::{AssetManager, decode_sprite_sheet};
use dmrun_client::ui::ClientSkinTree;
use dmrun_client::webview::WebViewHost;
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt};
use tracing_subscriber::util::SubscriberInitExt;

/// Cardinal BYOND direction bitmasks cycled during movement probing: N, E, S, W.
const CARDINAL_DIRS: [u8; 4] = [1, 4, 2, 8];

#[derive(Debug, Clone)]
struct CliArgs {
    server_url: String,
    player: String,
    duration_secs: u64,
    moves: u64,
    report_json: Option<PathBuf>,
    quiet: bool,
    auto_observe: bool,
    auto_join: bool,
    extra_commands: Vec<String>,
    extra_verbs: Vec<String>,
}

fn print_usage() {
    eprintln!(
        "Usage: dmrun-probe <server_url> --player <name> [options]\n\
         \n\
         Options:\n\
           --player <name>         Player key / ckey (default: NativeProbe)\n\
           --duration-secs <N>     Total probe session duration in seconds (default: 12)\n\
           --moves <N>             Number of directional movement steps to issue (default: 16)\n\
           --report-json <path>    Write structured JSON QA report to file\n\
           --quiet                 Suppress progress logs on stderr\n\
           --auto-observe          Click lobby observe link & accept prompt if offered\n\
           --auto-join             Toggle lobby ready, trigger start_now, & accept prompts\n\
           --command <text>        Send extra raw command text once connected (repeatable)\n\
           --verb <name>           Invoke extra verb via cmd packet if present (repeatable)\n\
           -h, --help              Show this help message"
    );
}

fn parse_cli() -> Result<CliArgs, String> {
    let mut raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.is_empty() || raw.iter().any(|a| a == "-h" || a == "--help") {
        print_usage();
        std::process::exit(if raw.is_empty() { 2 } else { 0 });
    }

    let mut server_url: Option<String> = None;
    let mut player = "NativeProbe".to_string();
    let mut duration_secs: u64 = 12;
    let mut moves: u64 = 16;
    let mut report_json: Option<PathBuf> = None;
    let mut quiet = false;
    let mut auto_observe = false;
    let mut auto_join = false;
    let mut extra_commands = Vec::new();
    let mut extra_verbs = Vec::new();

    let mut i = 0;
    while i < raw.len() {
        let arg = raw[i].as_str();
        match arg {
            "--player" => {
                i += 1;
                player = raw
                    .get(i)
                    .cloned()
                    .ok_or_else(|| "--player requires a value".to_string())?;
            }
            "--duration-secs" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--duration-secs requires a value".to_string())?;
                duration_secs = v
                    .parse::<u64>()
                    .map_err(|_| format!("invalid --duration-secs value: {v}"))?
                    .max(1);
            }
            "--moves" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--moves requires a value".to_string())?;
                moves = v
                    .parse::<u64>()
                    .map_err(|_| format!("invalid --moves value: {v}"))?;
            }
            "--report-json" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--report-json requires a path".to_string())?;
                report_json = Some(PathBuf::from(v));
            }
            "--quiet" => {
                quiet = true;
            }
            "--auto-observe" => {
                auto_observe = true;
            }
            "--auto-join" => {
                auto_join = true;
            }
            "--command" => {
                i += 1;
                let v = raw
                    .get(i)
                    .cloned()
                    .ok_or_else(|| "--command requires a value".to_string())?;
                extra_commands.push(v);
            }
            "--verb" => {
                i += 1;
                let v = raw
                    .get(i)
                    .cloned()
                    .ok_or_else(|| "--verb requires a value".to_string())?;
                extra_verbs.push(v);
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown option: {other}"));
            }
            positional => {
                if server_url.is_none() {
                    server_url = Some(positional.to_string());
                } else {
                    return Err(format!("unexpected positional argument: {positional}"));
                }
            }
        }
        i += 1;
    }

    // Drain unused binding to satisfy lint cleanly.
    raw.clear();

    let server_url =
        server_url.ok_or_else(|| "missing required <server_url> argument".to_string())?;

    Ok(CliArgs {
        server_url,
        player,
        duration_secs,
        moves,
        report_json,
        quiet,
        auto_observe,
        auto_join,
        extra_commands,
        extra_verbs,
    })
}

/// Lightweight `tracing` layer that catches any silent protocol/decode warnings or errors
/// logged inside `dmrun_client::protocol::ws`.
#[derive(Clone, Default)]
struct DecodeWatchLayer {
    decode_errors: Arc<AtomicU64>,
    messages: Arc<Mutex<Vec<String>>>,
}

#[derive(Default)]
struct MessageVisitor {
    message: String,
}

impl Visit for MessageVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.message = format!("{value:?}");
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = value.to_string();
        }
    }
}

impl<S: Subscriber> Layer<S> for DecodeWatchLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let level = *event.metadata().level();
        if level > Level::WARN {
            return;
        }
        let mut visitor = MessageVisitor::default();
        event.record(&mut visitor);
        let msg = visitor.message;
        let lower = msg.to_ascii_lowercase();
        if lower.contains("malformed server json")
            || lower.contains("decode error")
            || lower.contains("desync")
            || lower.contains("invalid utf-8")
        {
            self.decode_errors.fetch_add(1, Ordering::Relaxed);
            self.messages.lock().push(msg);
        }
    }
}

#[derive(Debug, Serialize)]
struct ProbeReport {
    // Target metadata
    server_url: String,
    player: String,
    server_name: String,
    server_map: Option<String>,
    server_mode: Option<String>,
    elapsed_secs: f64,

    // HTTP & Skin
    http_status_ok: bool,
    http_status_raw_ok: bool,
    http_status_error: Option<String>,
    http_status_rtt_ms: Option<f64>,
    skin_loaded_from_http: bool,
    skin_windows_count: usize,
    skin_controls_count: usize,
    skin_ws_events: u64,
    winget_dpi_ok: bool,
    winget_hwmode_ok: bool,

    // WebSocket transport & RTT
    ws_connected: bool,
    compressed: bool,
    binary_view_active: bool,
    rtt_ms_samples: Vec<f32>,
    unexpected_disconnect: bool,
    disconnect_reason: Option<String>,
    denied_reason: Option<String>,

    // Views & Delta decoding
    views_received: u64,
    full_views_received: u64,
    delta_views_received: u64,
    decode_errors: u64,
    decode_error_details: Vec<String>,
    max_atoms_in_view: usize,
    max_screen_hud_in_view: usize,

    // DMI Sprite Sheet AssetManager
    dmi_sheets_requested: usize,
    dmi_sheets_loaded: usize,
    dmi_decode_errors: usize,
    dmi_total_states_parsed: usize,
    dmi_total_pixels: u64,
    dmi_failed_paths: Vec<String>,

    // Chat, WebView / TGUI, Skin Updates, Verbs, Stat Panels, Audio
    chat_messages_received: u64,
    browse_windows_opened: u64,
    browse_window_ids: Vec<String>,
    tgui_windows_detected: usize,
    browse_rsc_cached: usize,
    browse_rsc_names_sample: Vec<String>,
    winset_count: u64,
    verbs_count: usize,
    verbs_sample: Vec<String>,
    stat_panels_count: usize,
    stat_panel_names: Vec<String>,
    sounds_received: u64,
    prompts_answered: u64,
    commands_sent: Vec<String>,
    lobby_actions_sent: Vec<String>,

    // Movement Prediction & Reconciliation
    prediction_moves_sent: u64,
    prediction_predictions_total: u64,
    prediction_ack_count: u64,
    prediction_ack_rate_pct: f64,
    prediction_stationary_loopbacks: u64,
    prediction_mispredictions: u64,
    prediction_snaps_total: u64,
    prediction_max_reconcile_px: f32,
    prediction_pending_at_end: usize,
    prediction_tiles_traveled: u64,
    prediction_mob_moved: bool,
    movement_dirs_nesw: [u64; 4],
    start_tile: Option<[i32; 2]>,
    end_tile: Option<[i32; 2]>,
    walkability_blocked_tiles_max: usize,

    // 3A Spatial Acoustics (Live Station AcousticGrid Raycasts + Live SoundCues)
    acoustics_samples: u64,
    acoustics_open_samples: u64,
    acoustics_wall_occluded_samples: u64,
    acoustics_open_cutoff_hz: Option<f32>,
    acoustics_wall_occluded_cutoff_hz: Option<f32>,
    acoustics_single_wall_cutoff_hz: Option<f32>,
    acoustics_double_wall_cutoff_hz: Option<f32>,
    acoustics_heavy_wall_cutoff_hz: Option<f32>,
    acoustics_min_wall_cutoff_hz: Option<f32>,
    acoustics_reverb_open_avg: Option<f32>,
    acoustics_vacuum_samples: u64,
    acoustics_opaque_tiles_max: usize,
    acoustics_vacuum_tiles_max: usize,
    acoustics_live_sound_spatial_cues: u64,
    acoustics_live_sound_occluded_cues: u64,
    acoustics_live_sound_vacuum_cues: u64,

    // Wire Bandwidth & DEFLATE Compression
    wire_bytes_total: u64,
    inflated_bytes_total: u64,
    compression_ratio: f64,
}

#[derive(Default)]
struct AcousticsAccumulator {
    samples: u64,
    open_samples: u64,
    open_cutoff_sum: f64,
    open_reverb_sum: f64,
    wall_samples: u64,
    wall_cutoff_sum: f64,
    single_wall_sum: f64,
    single_wall_count: u64,
    double_wall_sum: f64,
    double_wall_count: u64,
    heavy_wall_sum: f64,
    heavy_wall_count: u64,
    min_wall_cutoff: Option<f32>,
    vacuum_samples: u64,
    opaque_tiles_max: usize,
    vacuum_tiles_max: usize,
    last_signature: Option<(i32, i32, i32, i32, usize, usize)>,
}

impl AcousticsAccumulator {
    fn sample_grid(&mut self, grid: &AcousticGrid, mixer: &dmrun_client::audio::AudioMixerConfig) {
        let min_x = grid.cx - grid.rx;
        let max_x = grid.cx + grid.rx;
        let min_y = grid.cy - grid.ry;
        let max_y = grid.cy + grid.ry;

        let mut opaque_tiles = 0usize;
        let mut vacuum_tiles = 0usize;
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                if grid.is_opaque(x, y) {
                    opaque_tiles += 1;
                }
                if grid.is_vacuum(x, y) {
                    vacuum_tiles += 1;
                }
            }
        }
        self.opaque_tiles_max = self.opaque_tiles_max.max(opaque_tiles);
        self.vacuum_tiles_max = self.vacuum_tiles_max.max(vacuum_tiles);

        let sig = (grid.cx, grid.cy, grid.rx, grid.ry, opaque_tiles, vacuum_tiles);
        if self.last_signature == Some(sig) {
            return;
        }
        self.last_signature = Some(sig);

        for sy in min_y..=max_y {
            for sx in min_x..=max_x {
                if sx == grid.cx && sy == grid.cy {
                    continue;
                }
                // Sound sources originate on open floor or space tiles, not inside solid walls.
                if grid.is_opaque(sx, sy) {
                    continue;
                }
                let params = compute_spatial_acoustics(
                    grid, grid.cx, grid.cy, sx, sy, 1.0, mixer,
                );
                self.samples += 1;
                if params.in_vacuum {
                    self.vacuum_samples += 1;
                } else if params.walls_occluded == 0 {
                    self.open_samples += 1;
                    self.open_cutoff_sum += f64::from(params.lowpass_cutoff_hz);
                    self.open_reverb_sum += f64::from(params.reverb_mix);
                } else {
                    self.wall_samples += 1;
                    self.wall_cutoff_sum += f64::from(params.lowpass_cutoff_hz);
                    self.min_wall_cutoff = Some(
                        self.min_wall_cutoff
                            .map_or(params.lowpass_cutoff_hz, |m| m.min(params.lowpass_cutoff_hz)),
                    );
                    match params.walls_occluded {
                        1 => {
                            self.single_wall_count += 1;
                            self.single_wall_sum += f64::from(params.lowpass_cutoff_hz);
                        }
                        2 => {
                            self.double_wall_count += 1;
                            self.double_wall_sum += f64::from(params.lowpass_cutoff_hz);
                        }
                        _ => {
                            self.heavy_wall_count += 1;
                            self.heavy_wall_sum += f64::from(params.lowpass_cutoff_hz);
                        }
                    }
                }
            }
        }
    }
}

fn collect_app_icons(app: &App, out: &mut BTreeSet<String>) {
    if let Some(icon) = app.i.as_deref() {
        let trimmed = icon.trim();
        if !trimmed.is_empty() {
            out.insert(trimmed.to_string());
        }
    }
    if let Some(filters) = app.filters.as_deref() {
        for flt in filters {
            if let Some(icon) = flt.icon.as_deref() {
                let trimmed = icon.trim();
                if !trimmed.is_empty() {
                    out.insert(trimmed.to_string());
                }
            }
        }
    }
    if let Some(overlays) = app.o.as_deref() {
        for ov in overlays {
            collect_app_icons(ov, out);
        }
    }
    if let Some(underlays) = app.u.as_deref() {
        for ul in underlays {
            collect_app_icons(ul, out);
        }
    }
}

fn collect_view_icons(view: &DecodedView, out: &mut BTreeSet<String>) {
    for atom in &view.atoms {
        collect_app_icons(&atom.app, out);
    }
    for scr in &view.screen {
        collect_app_icons(&scr.app, out);
    }
}

fn authoritative_eye_coords(view: &DecodedView) -> (i32, i32) {
    if let Some(eye_id) = view.eye_id.or(view.mob_id) {
        if let Some(atom) = view.atoms.iter().find(|a| a.id == eye_id) {
            return (atom.x, atom.y);
        }
    }
    (view.cx, view.cy)
}

fn decode_basic_entities_and_percent(raw: &str) -> String {
    let unescaped = raw.replace("&amp;", "&");
    let bytes = unescaped.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or(unescaped)
}

fn extract_byond_hrefs(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let decoded_scan = decode_basic_entities_and_percent(html);
    for source in [html, decoded_scan.as_str()] {
        let lower = source.to_ascii_lowercase();
        let mut pos = 0usize;
        while let Some(rel) = lower[pos..].find("byond://?") {
            let start = pos + rel;
            let rest = &source[start..];
            let end = rest
                .find(|c: char| c == '\'' || c == '"' || c == '<' || c == '>' || c.is_whitespace())
                .unwrap_or(rest.len());
            let link = rest[..end].replace("&amp;", "&");
            if link.len() > 9 && !out.contains(&link) {
                out.push(link);
            }
            pos = start + end.max(1);
        }
    }
    out
}

fn is_decode_disconnect_reason(reason: &str) -> bool {
    let lower = reason.to_ascii_lowercase();
    lower.contains("desync")
        || lower.contains("decode error")
        || lower.contains("invalid utf-8")
        || lower.contains("malformed")
}

fn verify_winget_invariants(skin: &ClientSkinTree) -> (bool, bool) {
    let req = WingetMsg {
        id: 0,
        controls: vec![String::new()],
        props: vec!["dpi".to_string(), "hwmode".to_string()],
    };
    let values = answer_winget_with_skin(&req, ViewportMetrics::default(), skin);
    let dpi_ok = values.get(".dpi").and_then(|v| v.as_str()) == Some("1");
    let hwmode_ok = values.get(".hwmode").and_then(|v| v.as_str()) == Some("true");
    (dpi_ok, hwmode_ok)
}

fn choose_prompt_reply(choices: &[String], default: Option<&str>) -> Option<String> {
    for pattern in ["yes", "start now", "confirm", "ok", "是", "确认", "立即开始"] {
        if let Some(found) = choices
            .iter()
            .find(|c| c.to_ascii_lowercase().contains(pattern))
        {
            return Some(found.clone());
        }
    }
    if let Some(def) = default.filter(|s| !s.is_empty()) {
        return Some(def.to_string());
    }
    choices.first().cloned()
}

fn run_probe(args: CliArgs) -> Result<ProbeReport, String> {
    let decode_watcher = DecodeWatchLayer::default();
    let _ = tracing_subscriber::registry()
        .with(decode_watcher.clone())
        .try_init();

    let log = |msg: &str| {
        if !args.quiet {
            eprintln!("[dmrun-probe] {msg}");
        }
    };

    let endpoint = match parse_address(&args.server_url)? {
        ParsedAddress::Dmrun(ep) => ep,
        ParsedAddress::Byond { raw, .. } => {
            return Err(format!(
                "byond:// address ({raw}) requires a DMRun HTTP/WS server or dmrun bridge"
            ));
        }
    };

    let config = AppConfig::default();
    let http = HttpClient::new();

    // 1. HTTP /status probe (exercises real HttpClient::fetch_status without masking schema bugs)
    log(&format!("GET {}status ...", endpoint.http_base));
    let (
        http_status_ok,
        http_status_raw_ok,
        http_status_error,
        http_status_rtt_ms,
        server_name,
        server_map,
        server_mode,
    ) = match http.fetch_status(&endpoint) {
        Ok((status, rtt)) => {
            let rtt_ms = rtt.as_secs_f64() * 1000.0;
            log(&format!(
                "/status OK ({rtt_ms:.2} ms): name={:?}, players={}, map={:?}, mode={:?}",
                status.name, status.players, status.map, status.mode
            ));
            (
                true,
                true,
                None,
                Some(rtt_ms),
                status.name,
                status.map,
                status.mode,
            )
        }
        Err(e) => {
            log(&format!("/status typed decode failed: {e}"));
            // Probe raw HTTP /status JSON only for diagnostic metadata (keeps http_status_ok = false).
            let raw_t0 = Instant::now();
            let raw_probe = ureq::get(&endpoint.api_url("/status"))
                .timeout(Duration::from_secs(5))
                .call()
                .ok()
                .and_then(|r| r.into_json::<serde_json::Value>().ok());
            let raw_rtt = raw_probe.as_ref().map(|_| raw_t0.elapsed().as_secs_f64() * 1000.0);
            let raw_name = raw_probe
                .as_ref()
                .and_then(|v| v.get("name").and_then(|s| s.as_str()))
                .unwrap_or("")
                .to_string();
            let raw_map = raw_probe
                .as_ref()
                .and_then(|v| v.get("map").and_then(|s| s.as_str()))
                .map(str::to_owned);
            let raw_mode = raw_probe
                .as_ref()
                .and_then(|v| v.get("mode").and_then(|s| s.as_str()))
                .map(str::to_owned);
            (
                false,
                raw_probe.is_some(),
                Some(e),
                raw_rtt,
                raw_name,
                raw_map,
                raw_mode,
            )
        }
    };

    // 2. HTTP /skin probe -> ClientSkinTree
    log(&format!("GET {}skin ...", endpoint.http_base));
    let mut http_skin_json = None;
    let mut skin_loaded_from_http = false;
    match http.fetch_skin(&endpoint) {
        Ok(skin_val) => {
            if skin_val.is_object() {
                skin_loaded_from_http = true;
                http_skin_json = Some(skin_val);
                log("/skin loaded JSON object");
            } else {
                log("/skin returned null/empty (world has no custom .dmf skin)");
            }
        }
        Err(e) => {
            log(&format!("/skin request failed: {e}"));
        }
    }

    // 3. Build Tokio runtime and start real AssetManager + WsHandle (`spawn_session`)
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .build()
        .map_err(|e| format!("failed to create tokio runtime: {e}"))?;

    let assets = AssetManager::new(4096);
    assets.attach_endpoint(rt.handle(), endpoint.clone());

    let ws_opts = WsConnectOptions {
        key: args.player.clone(),
        locale: config.locale.clone(),
        compress_deflate: true,
        view_delta: true,
        edge_guard: true,
        sight_shade: true,
        poses: true,
        ..WsConnectOptions::default()
    };

    log(&format!(
        "Connecting WebSocket to {} as player {:?} (deflate + view=delta)...",
        endpoint.ws_base, args.player
    ));
    let mut ws = spawn_session(rt.handle(), endpoint.clone(), ws_opts);
    ws.update_viewport(ViewportMetrics::default());

    if let Some(ref skin_val) = http_skin_json {
        ws.skin_tree().write().load_skin_json(skin_val);
    }
    let (winget_dpi_ok, winget_hwmode_ok) = {
        let tree = ws.skin_tree();
        let guard = tree.read();
        log(&format!(
            "Loaded skin tree: {} windows, {} controls (winget dpi=1:{}, hwmode=true:{})",
            guard.windows.len(),
            guard.controls.len(),
            verify_winget_invariants(&guard).0,
            verify_winget_invariants(&guard).1,
        ));
        verify_winget_invariants(&guard)
    };

    let mut prediction = PredictionEngine::new();
    let mut audio = AudioHost::new();
    let mut webview = WebViewHost::new();
    webview.set_http_origin(Some(endpoint.http_base.clone()));
    let mut acoustics_acc = AcousticsAccumulator::default();

    // Telemetry state
    let start_instant = Instant::now();
    let mut last_tick = start_instant;
    let mut ws_connected = false;
    let mut compressed = false;
    let mut rtt_ms_samples: Vec<f32> = Vec::new();
    let mut unexpected_disconnect = false;
    let mut disconnect_reason: Option<String> = None;
    let mut denied_reason: Option<String> = None;

    let mut views_received: u64 = 0;
    let mut full_views_received: u64 = 0;
    let mut delta_views_received: u64 = 0;
    let mut extra_decode_errors: u64 = 0;
    let mut extra_decode_details: Vec<String> = Vec::new();
    let mut max_atoms_in_view: usize = 0;
    let mut max_screen_hud_in_view: usize = 0;

    let mut requested_icons: BTreeSet<String> = BTreeSet::new();
    let mut loaded_icons: BTreeMap<String, (usize, u64)> = BTreeMap::new();

    let mut chat_messages_received: u64 = 0;
    let mut browse_windows_opened: u64 = 0;
    let mut browse_window_ids_seen: BTreeSet<String> = BTreeSet::new();
    let mut tgui_window_ids_seen: BTreeSet<String> = BTreeSet::new();
    let mut winset_count: u64 = 0;
    let mut skin_ws_events: u64 = 0;
    let mut verbs_latest: Vec<String> = Vec::new();
    let mut verbs_count_max: usize = 0;
    let mut stat_panels_count_max: usize = 0;
    let mut stat_panel_names: Vec<String> = Vec::new();
    let mut sounds_received: u64 = 0;
    let mut prompts_answered: u64 = 0;
    let mut commands_sent: Vec<String> = Vec::new();
    let mut lobby_actions_sent: Vec<String> = Vec::new();

    let mut prediction_moves_sent: u64 = 0;
    let mut prediction_ack_count: u64 = 0;
    let mut prediction_stationary_loopbacks: u64 = 0;
    let mut prediction_max_reconcile_px: f32 = 0.0;
    let mut prediction_tiles_traveled: u64 = 0;
    let mut movement_dirs_nesw: [u64; 4] = [0; 4];
    let mut start_tile: Option<[i32; 2]> = None;
    let mut prev_auth_tile: Option<(i32, i32)> = None;
    let mut end_tile: Option<[i32; 2]> = None;
    let mut walkability_blocked_tiles_max: usize = 0;
    let mut prediction_initialized = false;
    let mut spawned_out_of_lobby = false;

    let mut wire_bytes_total: u64 = 0;
    let mut inflated_bytes_total: u64 = 0;

    // Gameplay automation state
    let mut standard_cmds_dispatched = false;
    let mut notebook_topic_sent = false;
    let mut observe_sent = false;
    let mut observe_sent_at: Option<Instant> = None;
    let mut join_ready_sent = false;
    let mut join_start_sent = false;
    let mut join_ready_at: Option<Instant> = None;
    let mut first_view_at: Option<Instant> = None;
    let mut last_move_at: Option<Instant> = None;
    let mut collected_links: Vec<String> = Vec::new();

    let total_duration = Duration::from_secs(args.duration_secs);
    let settle_tail = Duration::from_millis(if args.duration_secs >= 6 { 1800 } else { 700 });
    let move_deadline = start_instant + total_duration.saturating_sub(settle_tail);

    // Pick a realistic SS13 movement cadence so we stay within mob move_delay and still finish all moves.
    let active_move_budget_ms = total_duration
        .saturating_sub(settle_tail)
        .saturating_sub(Duration::from_millis(1200))
        .as_millis() as u64;
    let move_interval_ms = if args.moves > 0 {
        (active_move_budget_ms / args.moves.max(1)).clamp(150, 380)
    } else {
        300
    };
    let move_interval = Duration::from_millis(move_interval_ms);

    while start_instant.elapsed() < total_duration {
        let now = Instant::now();
        let dt_secs = (now - last_tick).as_secs_f32().clamp(0.001, 0.25);
        last_tick = now;
        let now_ms = (now - start_instant).as_secs_f64() * 1000.0;

        prediction.tick_smoothing(dt_secs);

        // Drain all live WS events
        let events = ws.poll_events();
        let mut disconnected_now = false;
        for ev in events {
            match ev {
                SessionEvent::Connecting(url) => {
                    log(&format!("WS connecting: {url}"));
                }
                SessionEvent::Connected {
                    url,
                    compressed: comp,
                } => {
                    ws_connected = true;
                    compressed = comp;
                    log(&format!("WS connected (compressed={comp}): {url}"));
                }
                SessionEvent::Disconnected(reason) => {
                    log(&format!("WS disconnected: {reason}"));
                    disconnect_reason = Some(reason.clone());
                    unexpected_disconnect = true;
                    if is_decode_disconnect_reason(&reason) {
                        extra_decode_errors += 1;
                        extra_decode_details.push(reason);
                    }
                    disconnected_now = true;
                }
                SessionEvent::LatencyMs(ms) => {
                    rtt_ms_samples.push(ms);
                    prediction.set_rtt_ms(ms);
                }
                SessionEvent::TrafficBytes {
                    wire_bytes,
                    inflated_bytes,
                } => {
                    wire_bytes_total += wire_bytes as u64;
                    inflated_bytes_total += inflated_bytes as u64;
                }
                SessionEvent::View(view) => {
                    views_received += 1;
                    if view.is_delta {
                        delta_views_received += 1;
                    } else {
                        full_views_received += 1;
                    }
                    if first_view_at.is_none() {
                        first_view_at = Some(now);
                        log(&format!(
                            "First view received: center=({},{}), r=({},{}), atoms={}, screen={}, delta={}",
                            view.cx,
                            view.cy,
                            view.rx,
                            view.ry,
                            view.atoms.len(),
                            view.screen.len(),
                            view.is_delta
                        ));
                    }
                    max_atoms_in_view = max_atoms_in_view.max(view.atoms.len());
                    max_screen_hud_in_view = max_screen_hud_in_view.max(view.screen.len());

                    // Queue every referenced DMI sprite sheet through the real AssetManager (`/rsc-batch`)
                    let mut view_icons = BTreeSet::new();
                    collect_view_icons(&view, &mut view_icons);
                    for path in view_icons {
                        if requested_icons.insert(path.clone()) {
                            if let Some(sheet) = assets.get_or_request(&path) {
                                loaded_icons.insert(
                                    path,
                                    (
                                        sheet.meta.states.len(),
                                        u64::from(sheet.width) * u64::from(sheet.height),
                                    ),
                                );
                            }
                        }
                    }

                    // Trajectory-matched ack check before updating PredictionEngine.
                    // Distinguish true server movement acks from closed-square loopbacks on stationary mobs.
                    let (eye_x, eye_y) = authoritative_eye_coords(&view);
                    if prediction_initialized {
                        if let Some(matched_idx) = prediction
                            .pending_inputs()
                            .iter()
                            .position(|p| p.predicted_x == eye_x && p.predicted_y == eye_y)
                        {
                            let server_moved = prev_auth_tile.is_some_and(|prev| prev != (eye_x, eye_y));
                            if server_moved {
                                prediction_ack_count += (matched_idx + 1) as u64;
                            } else {
                                prediction_stationary_loopbacks += (matched_idx + 1) as u64;
                            }
                        }
                    }

                    prediction.on_authoritative_view(&view, now_ms);
                    prediction_initialized = true;

                    let auth_tile = prediction.authoritative_tile();
                    if start_tile.is_none() {
                        start_tile = Some([auth_tile.0, auth_tile.1]);
                    }
                    if let Some(prev) = prev_auth_tile {
                        if prev != auth_tile {
                            let step_dist = (auth_tile.0 - prev.0)
                                .abs()
                                .max((auth_tile.1 - prev.1).abs()) as u64;
                            prediction_tiles_traveled += step_dist;
                            if step_dist > 3 {
                                spawned_out_of_lobby = true;
                                log(&format!(
                                    "Detected spawn/teleport transition: ({},{}) -> ({},{}) (atoms={})",
                                    prev.0, prev.1, auth_tile.0, auth_tile.1, view.atoms.len()
                                ));
                            }
                        }
                    }
                    prev_auth_tile = Some(auth_tile);
                    end_tile = Some([auth_tile.0, auth_tile.1]);
                    walkability_blocked_tiles_max = walkability_blocked_tiles_max
                        .max(prediction.walkability().blocked_tile_count());

                    let pstats = prediction.stats();
                    prediction_max_reconcile_px =
                        prediction_max_reconcile_px.max(pstats.reconcile_error_px);

                    // Update real 3A AudioHost AcousticGrid & perform live station raycast survey
                    audio.update_acoustic_grid(&view);
                    if let Some(grid) = audio.acoustic_grid() {
                        acoustics_acc.sample_grid(grid, &config.audio);
                    }
                }
                SessionEvent::ChatOutput { control, text } => {
                    chat_messages_received += 1;
                    if let Some(ref ctrl) = control {
                        let cl = ctrl.to_ascii_lowercase();
                        if cl.contains("browser") || cl.contains("title") || cl.contains("lobby") {
                            for href in extract_byond_hrefs(&text) {
                                if !collected_links.contains(&href) {
                                    collected_links.push(href);
                                }
                            }
                        }
                    }
                }
                SessionEvent::Browse { options, html } => {
                    let prev_rsc = webview.resource_count();
                    let lower_opts = options.to_ascii_lowercase();
                    let is_hidden_rsc = lower_opts.contains("display=0");
                    webview.open_or_update(&options, &html);

                    if !is_hidden_rsc && !html.trim().is_empty() {
                        browse_windows_opened += 1;
                        for wid in webview.visible_window_ids() {
                            browse_window_ids_seen.insert(wid.clone());
                            if let Some(win) = webview.get(&wid) {
                                if win.is_tgui {
                                    tgui_window_ids_seen.insert(wid.clone());
                                }
                                // Exercise notebook Topic() round-trip on hello world!
                                if !notebook_topic_sent && wid == "notebook" {
                                    if let Some((_, href)) = win.extracted_links.first() {
                                        ws.send(ClientPacket::Topic { href: href.clone() });
                                        commands_sent.push(format!("topic:{href}"));
                                        notebook_topic_sent = true;
                                    }
                                }
                            }
                        }
                    } else if webview.resource_count() > prev_rsc {
                        log(&format!(
                            "browse(display=0) cached resource (total cached: {})",
                            webview.resource_count()
                        ));
                    }

                    for href in extract_byond_hrefs(&html) {
                        if !collected_links.contains(&href) {
                            collected_links.push(href);
                        }
                    }
                }
                SessionEvent::BrowseRsc { name, url, data } => {
                    if let Some(v) = url.or(data) {
                        webview.register_resource(name, v);
                    } else if !name.is_empty() {
                        webview.register_resource(name, String::new());
                    }
                }
                SessionEvent::CacheScope { id, .. } => {
                    webview.set_cache_scope(Some(id));
                }
                SessionEvent::FontResource { file, name } => {
                    webview.register_font_resource(file, name);
                }
                SessionEvent::Winset { control, params } => {
                    winset_count += 1;
                    webview.apply_winset(&control, &params);
                }
                SessionEvent::Skin(_) => {
                    skin_ws_events += 1;
                }
                SessionEvent::Verbs(list) => {
                    verbs_count_max = verbs_count_max.max(list.len());
                    verbs_latest = list;
                }
                SessionEvent::StatPanels { panels, .. } => {
                    stat_panels_count_max = stat_panels_count_max.max(panels.len());
                    stat_panel_names = panels.iter().map(|p| p.name.clone()).collect();
                }
                SessionEvent::Sound(cue) => {
                    sounds_received += 1;
                    audio.handle_cue(&cue, &config.audio);
                }
                SessionEvent::Preload { file, .. } => {
                    audio.preload_file(&file);
                }
                SessionEvent::Prompt(p) => {
                    let pick = choose_prompt_reply(&p.choices, p.default.as_deref());
                    log(&format!(
                        "Prompt #{} ({:?}): {:?} -> replying {:?}",
                        p.id, p.kind, p.title, pick
                    ));
                    ws.send(ClientPacket::PromptReply {
                        id: p.id,
                        value: pick,
                    });
                    prompts_answered += 1;
                }
                SessionEvent::Denied { reason, message } => {
                    let detail = match message {
                        Some(m) => format!("{reason}: {m}"),
                        None => reason,
                    };
                    log(&format!("Session denied: {detail}"));
                    denied_reason = Some(detail);
                }
                SessionEvent::Reboot(_) => {
                    log("Server sent reboot event");
                }
                SessionEvent::Replaced => {
                    log("Session replaced by another connection");
                    disconnected_now = true;
                }
                SessionEvent::Token { .. }
                | SessionEvent::Clock { .. }
                | SessionEvent::Flick(_)
                | SessionEvent::Animate(_)
                | SessionEvent::Link(_)
                | SessionEvent::MapCursor(_)
                | SessionEvent::ContextMenu(_)
                | SessionEvent::PopupMode { .. }
                | SessionEvent::Measure(_)
                | SessionEvent::SoundQuery { .. }
                | SessionEvent::RenderIcon(_)
                | SessionEvent::ReloadAssets { .. }
                | SessionEvent::ReloadSkin { .. }
                | SessionEvent::Ftp { .. }
                | SessionEvent::Run { .. }
                | SessionEvent::Winget(_)
                | SessionEvent::ViewEdge { .. }
                | SessionEvent::MapFormat(_)
                | SessionEvent::PovKeyframe(_)
                | SessionEvent::RawUiPacket(_) => {}
            }
        }

        if disconnected_now {
            break;
        }

        // Poll AssetManager for newly decoded DMI sprite sheets
        for path in &requested_icons {
            if !loaded_icons.contains_key(path) {
                if let Some(sheet) = assets.get_or_request(path) {
                    loaded_icons.insert(
                        path.clone(),
                        (
                            sheet.meta.states.len(),
                            u64::from(sheet.width) * u64::from(sheet.height),
                        ),
                    );
                }
            }
        }

        // Optional lobby transition (`--auto-observe` or `--auto-join`)
        if args.auto_observe && !observe_sent {
            if let Some(obs_link) = collected_links
                .iter()
                .find(|l| l.to_ascii_lowercase().contains("observe"))
                .cloned()
            {
                log(&format!("Sending lobby observe topic: {obs_link}"));
                ws.send(ClientPacket::Topic {
                    href: obs_link.clone(),
                });
                lobby_actions_sent.push(format!("observe:{obs_link}"));
                observe_sent = true;
                observe_sent_at = Some(now);
            }
        }
        if args.auto_join && !join_ready_sent {
            if let Some(ready_link) = collected_links
                .iter()
                .find(|l| l.to_ascii_lowercase().contains("ready"))
                .cloned()
            {
                log(&format!("Sending lobby ready topic: {ready_link}"));
                ws.send(ClientPacket::Topic {
                    href: ready_link.clone(),
                });
                lobby_actions_sent.push(format!("ready:{ready_link}"));
                join_ready_sent = true;
                join_ready_at = Some(now);
            }
        }
        if args.auto_join
            && join_ready_sent
            && !join_start_sent
            && join_ready_at.is_some_and(|t| t.elapsed() >= Duration::from_secs(2))
        {
            log("Sending lobby round start command (立即开始)");
            ws.send(ClientPacket::Command {
                text: "立即开始".to_string(),
            });
            lobby_actions_sent.push("command:立即开始".to_string());
            join_start_sent = true;
        }

        // Dispatch safe chat / verb / browse probes once views & verbs have arrived
        if !standard_cmds_dispatched
            && ws_connected
            && first_view_at.is_some_and(|t| t.elapsed() >= Duration::from_millis(600))
            && (!args.auto_observe
                || observe_sent_at.is_some_and(|t| t.elapsed() >= Duration::from_secs(2))
                || start_instant.elapsed() >= Duration::from_secs(6))
        {
            standard_cmds_dispatched = true;

            let find_verb = |candidates: &[&str]| -> Option<String> {
                for cand in candidates {
                    if let Some(v) = verbs_latest
                        .iter()
                        .find(|v| v.eq_ignore_ascii_case(cand))
                    {
                        return Some(v.clone());
                    }
                }
                None
            };

            if let Some(say_verb) = find_verb(&["say"]) {
                let arg = "DMRun native QA probe online.".to_string();
                ws.send(ClientPacket::Cmd {
                    verb: say_verb.clone(),
                    arg: arg.clone(),
                });
                commands_sent.push(format!("cmd:{say_verb} {arg}"));
            }
            for read_only in ["look", "who", "count_cats", "notebook"] {
                if let Some(v) = find_verb(&[read_only]) {
                    ws.send(ClientPacket::Cmd {
                        verb: v.clone(),
                        arg: String::new(),
                    });
                    commands_sent.push(format!("cmd:{v}"));
                }
            }
            for extra_v in &args.extra_verbs {
                if let Some(v) = find_verb(&[extra_v.as_str()]) {
                    ws.send(ClientPacket::Cmd {
                        verb: v.clone(),
                        arg: String::new(),
                    });
                    commands_sent.push(format!("cmd:{v}"));
                }
            }
            for extra_c in &args.extra_commands {
                ws.send(ClientPacket::Command {
                    text: extra_c.clone(),
                });
                commands_sent.push(format!("command:{extra_c}"));
            }
        }

        // Movement loop: drive N/E/S/W steps through PredictionEngine + ClientPacket::Move
        let lobby_wait_done = if args.auto_observe {
            spawned_out_of_lobby
                || observe_sent_at.is_some_and(|t| t.elapsed() >= Duration::from_secs(3))
                || first_view_at.is_some_and(|t| t.elapsed() >= Duration::from_secs(7))
        } else if args.auto_join {
            spawned_out_of_lobby
                || join_ready_at.is_some_and(|t| t.elapsed() >= Duration::from_secs(12))
                || first_view_at.is_some_and(|t| t.elapsed() >= Duration::from_secs(14))
        } else {
            true
        };

        if ws_connected
            && prediction_initialized
            && lobby_wait_done
            && prediction_moves_sent < args.moves
            && now < move_deadline
            && first_view_at.is_some_and(|t| t.elapsed() >= Duration::from_millis(500))
            && last_move_at.is_none_or(|t| t.elapsed() >= move_interval)
        {
            let base_idx = (prediction_moves_sent as usize) % CARDINAL_DIRS.len();
            let (px, py) = prediction.predicted_tile();

            // Prefer the cyclic N/E/S/W direction if walkable; otherwise pick the next walkable cardinal direction.
            let mut chosen_idx = base_idx;
            let mut chosen_dir = CARDINAL_DIRS[base_idx];
            for offset in 0..CARDINAL_DIRS.len() {
                let idx = (base_idx + offset) % CARDINAL_DIRS.len();
                let candidate = CARDINAL_DIRS[idx];
                let (dx, dy) = dir_to_delta(candidate);
                if prediction.walkability().can_step(px, py, dx, dy) {
                    chosen_idx = idx;
                    chosen_dir = candidate;
                    break;
                }
            }

            let seq = prediction.issue_move(chosen_dir, now_ms);
            ws.send(ClientPacket::Move { dir: chosen_dir, seq });
            prediction_moves_sent += 1;
            movement_dirs_nesw[chosen_idx] += 1;
            last_move_at = Some(now);
        }

        std::thread::sleep(Duration::from_millis(20));
    }

    // Brief AssetManager settle window so in-flight `/rsc-batch` requests finish before diagnostics
    let settle_start = Instant::now();
    let mut last_rev = assets.revision();
    let mut last_rev_change = Instant::now();
    while loaded_icons.len() < requested_icons.len() && settle_start.elapsed() < Duration::from_secs(4)
    {
        for path in &requested_icons {
            if !loaded_icons.contains_key(path) {
                if let Some(sheet) = assets.get_or_request(path) {
                    loaded_icons.insert(
                        path.clone(),
                        (
                            sheet.meta.states.len(),
                            u64::from(sheet.width) * u64::from(sheet.height),
                        ),
                    );
                }
            }
        }
        let rev = assets.revision();
        if rev != last_rev {
            last_rev = rev;
            last_rev_change = Instant::now();
        } else if last_rev_change.elapsed() >= Duration::from_millis(1200) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    // Diagnose any unresolved DMI paths
    let mut dmi_failed_paths = Vec::new();
    for path in &requested_icons {
        if !loaded_icons.contains_key(path) {
            let reason = match http.fetch_rsc(&endpoint, path) {
                Ok(raw) => {
                    if decode_sprite_sheet(path, &raw).is_some() {
                        "in-flight timeout (direct decode succeeded)".to_string()
                    } else {
                        format!("decode failed ({} bytes)", raw.len())
                    }
                }
                Err(e) => e,
            };
            dmi_failed_paths.push(format!("{path}: {reason}"));
        }
    }

    // Clean disconnect
    let binary_view_active = ws.binary_view_active();
    let (skin_windows_count, skin_controls_count) = {
        let tree = ws.skin_tree();
        let guard = tree.read();
        (guard.windows.len(), guard.controls.len())
    };
    ws.disconnect();
    assets.detach();
    std::thread::sleep(Duration::from_millis(100));
    for ev in ws.poll_events() {
        if let SessionEvent::Disconnected(r) = ev {
            if disconnect_reason.is_none() {
                disconnect_reason = Some(r);
            }
        }
    }

    // Finalize report metrics
    let pstats = prediction.stats();
    let audio_tel = audio.acoustic_telemetry();

    let mut decode_error_details = decode_watcher.messages.lock().clone();
    decode_error_details.extend(extra_decode_details);
    let decode_errors =
        decode_watcher.decode_errors.load(Ordering::Relaxed) + extra_decode_errors;

    let dmi_total_states_parsed: usize = loaded_icons.values().map(|(s, _)| *s).sum();
    let dmi_total_pixels: u64 = loaded_icons.values().map(|(_, px)| *px).sum();

    let compression_ratio = if wire_bytes_total > 0 {
        inflated_bytes_total as f64 / wire_bytes_total as f64
    } else {
        1.0
    };

    let acoustics_open_cutoff_hz = (acoustics_acc.open_samples > 0)
        .then(|| (acoustics_acc.open_cutoff_sum / acoustics_acc.open_samples as f64) as f32);
    let acoustics_wall_occluded_cutoff_hz = (acoustics_acc.wall_samples > 0)
        .then(|| (acoustics_acc.wall_cutoff_sum / acoustics_acc.wall_samples as f64) as f32);
    let acoustics_single_wall_cutoff_hz = (acoustics_acc.single_wall_count > 0)
        .then(|| (acoustics_acc.single_wall_sum / acoustics_acc.single_wall_count as f64) as f32);
    let acoustics_double_wall_cutoff_hz = (acoustics_acc.double_wall_count > 0)
        .then(|| (acoustics_acc.double_wall_sum / acoustics_acc.double_wall_count as f64) as f32);
    let acoustics_heavy_wall_cutoff_hz = (acoustics_acc.heavy_wall_count > 0)
        .then(|| (acoustics_acc.heavy_wall_sum / acoustics_acc.heavy_wall_count as f64) as f32);
    let acoustics_reverb_open_avg = (acoustics_acc.open_samples > 0)
        .then(|| (acoustics_acc.open_reverb_sum / acoustics_acc.open_samples as f64) as f32);

    let mut browse_rsc_names_sample = webview.resource_names();
    browse_rsc_names_sample.truncate(20);
    let verbs_sample: Vec<String> = verbs_latest.iter().take(25).cloned().collect();

    let prediction_ack_rate_pct = if pstats.predictions_total > 0 {
        (prediction_ack_count as f64 / pstats.predictions_total as f64) * 100.0
    } else {
        0.0
    };

    Ok(ProbeReport {
        server_url: args.server_url,
        player: args.player,
        server_name,
        server_map,
        server_mode,
        elapsed_secs: start_instant.elapsed().as_secs_f64(),

        http_status_ok,
        http_status_raw_ok,
        http_status_error,
        http_status_rtt_ms,
        skin_loaded_from_http,
        skin_windows_count,
        skin_controls_count,
        skin_ws_events,
        winget_dpi_ok,
        winget_hwmode_ok,

        ws_connected,
        compressed,
        binary_view_active,
        rtt_ms_samples,
        unexpected_disconnect,
        disconnect_reason,
        denied_reason,

        views_received,
        full_views_received,
        delta_views_received,
        decode_errors,
        decode_error_details,
        max_atoms_in_view,
        max_screen_hud_in_view,

        dmi_sheets_requested: requested_icons.len(),
        dmi_sheets_loaded: loaded_icons.len(),
        dmi_decode_errors: requested_icons.len().saturating_sub(loaded_icons.len()),
        dmi_total_states_parsed,
        dmi_total_pixels,
        dmi_failed_paths,

        chat_messages_received,
        browse_windows_opened,
        browse_window_ids: browse_window_ids_seen.into_iter().collect(),
        tgui_windows_detected: tgui_window_ids_seen.len(),
        browse_rsc_cached: webview.resource_count(),
        browse_rsc_names_sample,
        winset_count,
        verbs_count: verbs_count_max,
        verbs_sample,
        stat_panels_count: stat_panels_count_max,
        stat_panel_names,
        sounds_received,
        prompts_answered,
        commands_sent,
        lobby_actions_sent,

        prediction_moves_sent,
        prediction_predictions_total: pstats.predictions_total,
        prediction_ack_count,
        prediction_ack_rate_pct,
        prediction_stationary_loopbacks,
        prediction_mispredictions: pstats.mispredictions_total,
        prediction_snaps_total: pstats.snaps_total,
        prediction_max_reconcile_px,
        prediction_pending_at_end: pstats.pending_inputs,
        prediction_tiles_traveled,
        prediction_mob_moved: prediction_tiles_traveled > 0,
        movement_dirs_nesw,
        start_tile,
        end_tile,
        walkability_blocked_tiles_max,

        acoustics_samples: acoustics_acc.samples,
        acoustics_open_samples: acoustics_acc.open_samples,
        acoustics_wall_occluded_samples: acoustics_acc.wall_samples,
        acoustics_open_cutoff_hz,
        acoustics_wall_occluded_cutoff_hz,
        acoustics_single_wall_cutoff_hz,
        acoustics_double_wall_cutoff_hz,
        acoustics_heavy_wall_cutoff_hz,
        acoustics_min_wall_cutoff_hz: acoustics_acc.min_wall_cutoff,
        acoustics_reverb_open_avg,
        acoustics_vacuum_samples: acoustics_acc.vacuum_samples,
        acoustics_opaque_tiles_max: acoustics_acc.opaque_tiles_max,
        acoustics_vacuum_tiles_max: acoustics_acc.vacuum_tiles_max,
        acoustics_live_sound_spatial_cues: audio_tel.spatial_cues_total,
        acoustics_live_sound_occluded_cues: audio_tel.occluded_cues_total,
        acoustics_live_sound_vacuum_cues: audio_tel.vacuum_cues_total,

        wire_bytes_total,
        inflated_bytes_total,
        compression_ratio,
    })
}

fn main() {
    let args = match parse_cli() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {e}");
            print_usage();
            std::process::exit(2);
        }
    };

    let report_path = args.report_json.clone();
    let quiet = args.quiet;

    match run_probe(args) {
        Ok(report) => {
            let json = serde_json::to_string_pretty(&report)
                .expect("ProbeReport serialization must succeed");
            if let Some(path) = report_path {
                if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    if let Err(e) = std::fs::create_dir_all(parent) {
                        eprintln!("failed to create directory {}: {e}", parent.display());
                        std::process::exit(1);
                    }
                }
                if let Err(e) = std::fs::write(&path, format!("{json}\n")) {
                    eprintln!("failed to write report {}: {e}", path.display());
                    std::process::exit(1);
                }
                if !quiet {
                    eprintln!("[dmrun-probe] Report written to {}", path.display());
                }
            }
            println!("{json}");

            if !report.http_status_ok || !report.ws_connected || report.decode_errors > 0 {
                std::process::exit(1);
            }
        }
        Err(e) => {
            eprintln!("dmrun-probe failed: {e}");
            std::process::exit(1);
        }
    }
}
