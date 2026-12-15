use crate::audio::{AudioEngine, AudioHost, BackgroundAudio};
use crate::config::{
    AppConfig, FavoriteServer, SsoDomainSession, SsoProviderConfig, canonical_sso_domain_key,
    decode_hub_passport_summary, default_directory_mirrors,
};
use crate::native_webview::{
    NativeWebViewBackend, NativeWebViewConfig, NativeWebViewEvent, NativeWebViewHost,
    WebViewModifierKeys, WebViewMouseButton, WebViewMouseEventKind, WindowResizeEdge,
    apply_frameless_chrome, default_user_data_dir, hit_test_resize_edge,
    scroll_delta_to_wheel_units, system_cursor_id_to_winit,
};
use crate::protocol::desktop_sso::DesktopSsoListener;
use crate::protocol::http::{
    HubAuthConfig, HubByondPollResult, HubByondStartResult, HubExternalPollResult,
    HubExternalProvider, HubExternalStartResult, HubPassportResult, derive_hub_api_origins,
};
use crate::protocol::{
    App, AtomRow, AuthConfig, ByondStatusProbe, ClientPacket, DecodedView, DirectoryMirrorEntry,
    DirectoryResponse, DirectoryServerEntry, FlickMsg, HttpClient, LocalIdentity, ParsedAddress,
    ServerEndpoint, ServerStatus, SessionEvent, ViewportMetrics, WsConnectOptions, WsHandle,
    fetch_directory_with_fallback, normalize_directory_mirror_url, parse_address,
    probe_byond_status, spawn_session_with_binary_opt_in,
};
use crate::render::compositor::sanitize_gpu_preference;
use crate::render::pipeline::GpuMemoryTier;
use crate::render::{
    DISCRETE_GPU_MAX_OUTPUT_DIM, GpuBackendInfo, GpuContext, GraphicsPreset,
    IGPU_MAX_OUTPUT_DIM, MapScalingMode, MegaAtlasStats, OccluderRect2D, ParticleEmitterDesc,
    PlaneSpec, PointLight2D, RenderGraphStats, RenderTelemetry, SceneExtras, WgpuCompositor,
};
use crate::scene::assets::{DEFAULT_ASSET_RAM_BYTES, LOW_VRAM_ASSET_RAM_BYTES};
use crate::scene::camera::HitTestCache;
use crate::scene::{
    AssetManager, CameraFollow, DecodedSpriteSheet, DmiMetadata, DmiState, DpiScale, LogicalVec2,
    TILE_LOGICAL, ViewportConfig, compute_stage_present_rect,
};
use crate::studio_bridge::{
    DetectedWorkspace, StudioBridge, StudioInstanceSummary, WorkspaceAssetCounts,
    build_studio_view_url, default_studio_workspace_dir, detect_local_workspaces,
    discover_dmrun_binary, discover_starter_workspace, discover_vscode_extension_path,
    pick_native_path, probe_studio_availability, probe_studio_instances, scan_workspace_assets,
    studio_window_title,
};
use crate::ui::launcher::NavSection;
use crate::ui::{
    LauncherAction, LauncherState, Palette, SettingsDrawerState, ToastSeverity, ToastStack,
    UiLocale, WorkspaceAction, WorkspaceState, localize_auth_error,
};
use crate::ui_bridge::{
    NativeMode, NativeStatusPayload, UiBridgeConfig, UiBridgeEvent, UiBridgeHandle, UiBridgeServer,
};
use crate::updater::{
    DownloadStageEvent, PreparedUpdate, STARTUP_CHECK_DELAY, TargetPlatform, UpdateCandidate,
    UpdateCheckOutcome, UpdaterStatePayload, apply_delta_and_relaunch, check_for_updates,
    cleanup_stale_update_artifacts_async, download_and_prepare_update_with_fallback,
    download_and_verify_update, launch_verified_installer,
};
use crate::webview::{WebViewAction, WebViewHost, WebViewViewport};
use crate::{
    config::ThemeMode,
    ui::theme::{apply_theme, install_fonts},
};
use dmrun_client_core::macro_rules::normalize_byond_key_name;
use dmrun_client_core::screen_loc::format_click_screen_loc;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowAttributes, WindowId};

const BENCHMARK_WARMUP_FRAMES: u32 = 24;
const MAX_FRAME_HISTORY_SAMPLES: usize = 120;

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
struct SessionStdinPayload {
    #[serde(default)]
    session_token: Option<String>,
    #[serde(default)]
    player_name: Option<String>,
    #[serde(default)]
    title: Option<String>,
}

#[derive(Debug, Clone)]
struct WebServerProbe {
    online: bool,
    rtt_ms: Option<f32>,
    error: Option<String>,
    status: Option<ServerStatus>,
    auth_config: Option<AuthConfig>,
    byond: Option<ByondStatusProbe>,
}

impl WebServerProbe {
    fn append_status(&self, obj: &mut serde_json::Value) {
        if let Some(st) = &self.status {
            if let Some(open) = st.admission_open {
                obj["admissionOpen"] = serde_json::json!(open);
                if self.online && !open {
                    if let Some(phase) = st.admission_phase {
                        obj["admissionPhase"] = serde_json::json!(phase);
                    }
                }
            }
            obj["name"] = serde_json::json!(st.name);
            obj["players"] = serde_json::json!(st.players);
            obj["tagline"] = serde_json::json!(st.tagline);
            obj["bannerUrl"] = serde_json::json!(st.banner_url);
            obj["codebase"] = serde_json::json!(st.codebase);
            obj["language"] = serde_json::json!(st.language);
            obj["tags"] = serde_json::json!(st.tags);
        }
    }
}

struct RunningLocalDme {
    path: String,
    http_url: String,
    pid: u32,
    child: std::process::Child,
}

impl Drop for RunningLocalDme {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct HubByondPendingState {
    hub_origin: String,
    session_id: String,
    mode: String,
    byond_url: String,
    target_address: String,
    cancel: Arc<AtomicBool>,
}

impl Drop for HubByondPendingState {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

struct HubExternalPendingState {
    hub_origin: String,
    session_id: String,
    provider_id: String,
    mode: String,
    authorize_url: String,
    target_address: String,
    cancel: Arc<AtomicBool>,
}

impl Drop for HubExternalPendingState {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

fn now_unix_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone)]
struct PendingLaunch {
    address: String,
    http_base: String,
    player_name: Option<String>,
    title: Option<String>,
    /// True when inside a `--game-window` that bounced to login on `session_expired`:
    /// reconnect IN-PLACE via `self.connect(...)` instead of spawning another window or staying on Launcher!
    in_place: bool,
}

fn normalize_http_base_key(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match parse_address(trimmed) {
        Ok(ParsedAddress::Dmrun(ep)) => ep.http_base.trim_end_matches('/').to_ascii_lowercase(),
        _ => trimmed.trim_end_matches('/').to_ascii_lowercase(),
    }
}

pub(crate) fn is_loopback_http_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    if parsed.scheme() != "http" || !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    matches!(
        parsed.host_str().map(str::to_ascii_lowercase).as_deref(),
        Some("127.0.0.1" | "localhost" | "[::1]" | "::1")
    )
}

pub(crate) fn resolve_initial_session_token(
    launch_opts: &LaunchOptions,
    ep: &ServerEndpoint,
    stdin_token: Option<&str>,
    config: &AppConfig,
) -> Option<String> {
    if let Some(tok) = stdin_token.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(tok.to_string());
    }
    // When spawned by the Launcher as `--game-window` for a loopback HTTP endpoint without
    // `--session-stdin`, stay strictly in legacy key auth mode so stale tokens cached on a
    // reused loopback port can never trigger `session_expired` / SSO / Hub bounces.
    if launch_opts.game_window && !launch_opts.session_stdin && is_loopback_http_url(&ep.http_base)
    {
        return None;
    }
    config
        .session_tokens
        .get(&ep.http_base)
        .or_else(|| config.session_tokens.get(ep.http_base.trim_end_matches('/')))
        .cloned()
}

pub(crate) fn build_game_window_args(
    address: &str,
    title: &str,
    player_name: &str,
    launch_opts: &LaunchOptions,
    pass_stdin: bool,
) -> Vec<String> {
    let mut args = vec![
        "--game-window".to_string(),
        "--connect".to_string(),
        address.to_string(),
        "--title".to_string(),
        title.to_string(),
    ];
    let trimmed_player = player_name.trim();
    if !trimmed_player.is_empty() {
        args.push("--key".to_string());
        args.push(trimmed_player.to_string());
    }
    if let Some(theme) = launch_opts.theme {
        match theme {
            ThemeMode::Dark => {
                args.push("--theme".to_string());
                args.push("dark".to_string());
            }
            ThemeMode::Light => {
                args.push("--theme".to_string());
                args.push("light".to_string());
            }
            ThemeMode::System => {}
        }
    }
    if launch_opts.radiance_cascades {
        args.push("--radiance-cascades".to_string());
    }
    if launch_opts.require_discrete_gpu {
        args.push("--require-discrete-gpu".to_string());
    }
    if pass_stdin {
        args.push("--session-stdin".to_string());
    }
    args
}

fn fetch_auth_config_fast(ep: &ServerEndpoint, timeout: Duration) -> (Option<AuthConfig>, bool) {
    let url = ep.api_url("/auth/config");
    let is_loopback = url::Url::parse(&url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|h| {
            h == "localhost"
                || h == "127.0.0.1"
                || h == "::1"
                || h == "[::1]"
                || h.starts_with("127.")
        });
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(timeout.min(Duration::from_secs(2)))
        .timeout(timeout)
        .user_agent("DMRun-NativeClient/0.1");
    if is_loopback {
        builder = builder.try_proxy_from_env(false);
    }
    let agent = builder.build();
    match agent.get(&url).set("Cache-Control", "no-store").call() {
        Ok(resp) => (resp.into_json::<AuthConfig>().ok(), true),
        Err(ureq::Error::Status(_, _)) => (None, true),
        Err(ureq::Error::Transport(_)) => (None, false),
    }
}

enum WebLauncherBgMsg {
    Directory {
        request: u64,
        result: Result<(String, DirectoryResponse), String>,
    },
    ServerProbe {
        request: u64,
        address: String,
        probe: WebServerProbe,
    },
    LaunchPreflight {
        address: String,
        http_base: String,
        player_name: Option<String>,
        title: Option<String>,
        auth_config: Option<AuthConfig>,
        reachable: bool,
    },
    PathPicked {
        target: String,
        port: Option<u16>,
        lenient: bool,
        result: Result<Option<PathBuf>, String>,
    },
    AuthDone {
        address: String,
        result: Result<(String, String), String>,
    },
    CodeSent {
        address: String,
        result: Result<(), String>,
    },
    PasswordReset {
        address: String,
        result: Result<(), String>,
    },
    HubByondStarted {
        target_address: String,
        cancel: Arc<AtomicBool>,
        result: Result<HubByondStartResult, String>,
    },
    HubAuthConfigLoaded {
        result: Result<HubAuthConfig, String>,
    },
    HubExternalStarted {
        target_address: String,
        provider_id: String,
        cancel: Arc<AtomicBool>,
        result: Result<HubExternalStartResult, String>,
    },
    PassportSilentReauth {
        ep: ServerEndpoint,
        address: String,
        player_name: Option<String>,
        title: Option<String>,
        friendly_err: String,
        result: Result<(String, String), String>,
    },
    HubPassportDone {
        action: String,
        target_address: String,
        session_id: Option<String>,
        result: Result<HubPassportResult, String>,
    },
    HubCodeSent {
        target_address: String,
        result: Result<u64, String>,
    },
    HubPassportExchanged {
        address: String,
        result: Result<(String, String), String>,
    },
    HubLaunchReady {
        address: String,
        player_name: Option<String>,
        title: Option<String>,
        result: Result<(String, String), String>,
    },
    WorkspaceAssets(WorkspaceAssetCounts),
    StudioInstances {
        remote: bool,
        result: Result<Vec<StudioInstanceSummary>, String>,
    },
    StudioOpenReady {
        persona: String,
        in_webview: bool,
        result: Result<(String, String, String, String), String>,
    },
    UpdaterState {
        state: UpdaterStatePayload,
        candidate: Option<UpdateCandidate>,
        toast_error: Option<String>,
    },
    UpdaterInstallLaunched,
}

#[derive(Default)]
struct ProbeSlot {
    request: u64,
    last_address: Option<String>,
}

struct WebLauncherState {
    directory_request: u64,
    directory_servers: Vec<DirectoryServerEntry>,
    directory_active_mirror: Option<String>,
    discovered_mirrors: Vec<DirectoryMirrorEntry>,
    directory_loading: bool,
    directory_error: Option<String>,
    probe_slots: HashMap<String, ProbeSlot>,
    probes: HashMap<String, WebServerProbe>,
    sso: Option<(String, String, DesktopSsoListener)>,
    hub_byond_pending: Option<HubByondPendingState>,
    hub_byond_starting_cancel: Option<Arc<AtomicBool>>,
    hub_external_providers: Vec<HubExternalProvider>,
    hub_external_pending: Option<HubExternalPendingState>,
    hub_external_starting_cancel: Option<Arc<AtomicBool>>,
    local_identity: Option<Arc<LocalIdentity>>,
    local_dir: PathBuf,
    local_entries: Vec<(String, String, bool)>,
    local_error: Option<String>,
    running_dme: Option<RunningLocalDme>,
    detected_workspaces: Vec<DetectedWorkspace>,
    workspace_assets: WorkspaceAssetCounts,
    studio_remote_mode: bool,
    studio_fleet_loading: bool,
    studio_fleet_error: Option<String>,
    studio_instances: Vec<StudioInstanceSummary>,
    last_picked_path: Option<(String, String, u64)>,
    picked_path_seq: u64,
    bg_tx: std::sync::mpsc::Sender<WebLauncherBgMsg>,
    bg_rx: std::sync::mpsc::Receiver<WebLauncherBgMsg>,
    dirty: bool,
    initialized: bool,
}

impl Drop for WebLauncherState {
    fn drop(&mut self) {
        if let Some(starting) = self.hub_byond_starting_cancel.take() {
            starting.store(true, Ordering::SeqCst);
        }
        if let Some(starting) = self.hub_external_starting_cancel.take() {
            starting.store(true, Ordering::SeqCst);
        }
    }
}

impl WebLauncherState {
    // Deduplicate requests by endpoint, but keep the caller's actual address for SSO lookup.
    fn probe_key(address: &str) -> String {
        match parse_address(address) {
            Ok(ParsedAddress::Dmrun(ep)) => ep.http_base,
            _ => address.trim_end_matches('/').to_owned(),
        }
    }

    fn begin_probe(&mut self, address: &str) -> u64 {
        let slot = self
            .probe_slots
            .entry(Self::probe_key(address))
            .or_default();
        slot.request = slot.request.wrapping_add(1);
        slot.request
    }

    fn finish_probe(&mut self, address: String, request: u64, probe: WebServerProbe) {
        let Some(slot) = self.probe_slots.get_mut(&Self::probe_key(&address)) else {
            return;
        };
        if slot.request != request {
            return;
        }
        if let Some(previous) = slot.last_address.replace(address.clone()) {
            self.probes.remove(&previous);
        }
        self.probes.insert(address, probe);
        self.dirty = true;
    }

    fn begin_directory_refresh(
        &mut self,
        configured: &[String],
        preferred: Option<&str>,
    ) -> (u64, Vec<String>) {
        let mut mirrors = if configured.is_empty() {
            default_directory_mirrors()
        } else {
            configured.to_vec()
        };
        // A manual choice only reorders this lookup. The configured order and
        // the Hub used for authentication must stay independent of discovery.
        if let Some(target) = preferred.and_then(|url| normalize_directory_mirror_url(url).ok()) {
            let same = |url: &str| normalize_directory_mirror_url(url).is_ok_and(|u| u == target);
            // A selected discovery mirror need not list itself in its response.
            if mirrors.iter().any(|m| same(m))
                || self.discovered_mirrors.iter().any(|m| same(&m.url))
                || self.directory_active_mirror.as_deref().is_some_and(same)
            {
                mirrors.retain(|m| !same(m));
                mirrors.insert(0, target);
            }
        }
        self.directory_request = self.directory_request.wrapping_add(1);
        self.directory_active_mirror = mirrors.first().cloned();
        self.directory_loading = true;
        self.directory_error = None;
        self.dirty = true;
        (self.directory_request, mirrors)
    }

    fn finish_directory_refresh(
        &mut self,
        request: u64,
        result: Result<(String, DirectoryResponse), String>,
    ) {
        if request != self.directory_request {
            return;
        }
        self.directory_loading = false;
        self.dirty = true;
        match result {
            Ok((mirror, resp)) => {
                self.directory_active_mirror = Some(mirror);
                self.directory_servers = resp.servers;
                self.discovered_mirrors = resp.mirrors;
                self.directory_error = None;
            }
            Err(error) => self.directory_error = Some(error),
        }
    }

    fn directory_servers_json(&self) -> Vec<serde_json::Value> {
        self.directory_servers
            .iter()
            .map(|s| {
                serde_json::json!({
                    "id": s.id,
                    "name": s.name,
                    "address": s.address,
                    "webUrl": s.web_url,
                    "tagline": s.tagline,
                    "bannerUrl": s.banner_url,
                    "codebase": s.codebase,
                    "language": s.language,
                    "tags": s.tags,
                    "players": s.players,
                    "maxPlayers": s.max_players,
                    "authMode": s.auth_mode,
                    "pubkeyAuth": s.pubkey_auth,
                    "ssoLabel": s.sso_label,
                    "online": s.online,
                    "lastSeenMs": s.last_seen_ms,
                })
            })
            .collect()
    }

    fn new() -> Self {
        let (bg_tx, bg_rx) = std::sync::mpsc::channel();
        let local_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        Self {
            directory_request: 0,
            directory_servers: Vec::new(),
            directory_active_mirror: None,
            discovered_mirrors: Vec::new(),
            directory_loading: false,
            directory_error: None,
            probe_slots: HashMap::new(),
            probes: HashMap::new(),
            sso: None,
            hub_byond_pending: None,
            hub_byond_starting_cancel: None,
            hub_external_providers: Vec::new(),
            hub_external_pending: None,
            hub_external_starting_cancel: None,
            local_identity: None,
            local_dir,
            local_entries: Vec::new(),
            local_error: None,
            running_dme: None,
            detected_workspaces: Vec::new(),
            workspace_assets: WorkspaceAssetCounts::default(),
            studio_remote_mode: false,
            studio_fleet_loading: false,
            studio_fleet_error: None,
            studio_instances: Vec::new(),
            last_picked_path: None,
            picked_path_seq: 0,
            bg_tx,
            bg_rx,
            dirty: true,
            initialized: false,
        }
    }

    fn cancel_hub_byond_pending(&mut self) -> Option<HubByondPendingState> {
        if let Some(starting) = self.hub_byond_starting_cancel.take() {
            starting.store(true, Ordering::SeqCst);
        }
        if let Some(prev) = self.hub_byond_pending.take() {
            prev.cancel.store(true, Ordering::SeqCst);
            self.dirty = true;
            Some(prev)
        } else {
            None
        }
    }

    fn cancel_hub_external_pending(&mut self) -> Option<HubExternalPendingState> {
        if let Some(starting) = self.hub_external_starting_cancel.take() {
            starting.store(true, Ordering::SeqCst);
        }
        if let Some(prev) = self.hub_external_pending.take() {
            prev.cancel.store(true, Ordering::SeqCst);
            self.dirty = true;
            Some(prev)
        } else {
            None
        }
    }

    fn scan_dir(&mut self, dir: PathBuf) {
        self.local_dir = dir.clone();
        match std::fs::read_dir(&dir) {
            Ok(entries) => {
                let mut rows: Vec<(String, String, bool)> = entries
                    .flatten()
                    .filter_map(|entry| {
                        let path = entry.path();
                        let is_dir = path.is_dir();
                        let is_dme = !is_dir
                            && path
                                .extension()
                                .is_some_and(|e| e.eq_ignore_ascii_case("dme"));
                        if !is_dir && !is_dme {
                            return None;
                        }
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        Some((name, path.display().to_string(), is_dir))
                    })
                    .collect();
                rows.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
                self.local_entries = rows;
                self.local_error = None;
            }
            Err(e) => {
                self.local_entries.clear();
                self.local_error = Some(e.to_string());
            }
        }
        self.dirty = true;
    }

    fn ensure_local_identity(&mut self, ephemeral: bool) -> Result<Arc<LocalIdentity>, String> {
        if let Some(id) = &self.local_identity {
            return Ok(Arc::clone(id));
        }
        let id = if ephemeral {
            LocalIdentity::generate_ephemeral()?
        } else {
            LocalIdentity::load_or_create_default()
                .or_else(|_| LocalIdentity::generate_ephemeral())?
        };
        let arc = Arc::new(id);
        self.local_identity = Some(Arc::clone(&arc));
        Ok(arc)
    }

    fn poll_running_dme(&mut self) {
        if let Some(proc) = self.running_dme.as_mut() {
            if let Ok(Some(_)) = proc.child.try_wait() {
                self.running_dme = None;
                self.dirty = true;
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliCommand {
    Help,
    Version,
    Run(LaunchOptions),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchOptions {
    pub theme: Option<ThemeMode>,
    pub initial_address: Option<String>,
    /// Optional Studio persona requested via `dmrun://studio?tool=...` or `dmrun://studio/<tool>`.
    pub initial_studio_persona: Option<String>,
    pub initial_player: Option<String>,
    /// Launch directly in dedicated Game Window mode (spawned by Launcher on Connect).
    pub game_window: bool,
    /// Optional explicit station display title for `--game-window`.
    pub initial_title: Option<String>,
    /// Read one JSON line with ephemeral `{session_token, player_name, title}` from stdin at startup.
    pub session_stdin: bool,
    /// True offscreen headless GPU mode: skips `winit::EventLoop` and creates ZERO OS windows.
    pub headless_gpu: bool,
    /// Fail immediately with an explicit error if the selected wgpu adapter is not a hardware `DiscreteGpu`.
    pub require_discrete_gpu: bool,
    /// Enable optional 2D Radiance Cascades Global Illumination at startup (`F8` toggles at runtime).
    pub radiance_cascades: bool,
    /// Run `N` real GPU-rendered frames, write telemetry JSON / optional PNG screenshot, and exit 0.
    pub benchmark_frames: Option<u32>,
    /// Output path for structured benchmark JSON telemetry report.
    pub report_json: Option<PathBuf>,
    /// Output path for GPU framebuffer PNG capture on the final benchmark frame.
    pub screenshot_path: Option<PathBuf>,
    /// Populate a high-density synthetic SS13 station scene (default 2,000 sprites + GPU particles + GI).
    pub synthetic_scene: bool,
    /// Sprite count for `--synthetic-scene` (default 2000).
    pub synthetic_sprites: Option<usize>,
    /// Active GPU compute particle slots for `--synthetic-scene` (default 2048).
    pub synthetic_particles: Option<u32>,
    /// Optional explicit offscreen viewport size `[width, height]` in headless/benchmark mode.
    pub viewport_size: Option<[u32; 2]>,
    /// Optional settle wait in milliseconds after receiving the first live view before measuring.
    pub live_settle_ms: Option<u64>,
    /// Optional verb/command strings sent once after connecting in automated headless/benchmark runs.
    pub startup_commands: Vec<String>,
    /// Automatically click any `observe=1` lobby link and confirm observe prompts (for headless SS13 station testing).
    pub auto_observe: bool,
    /// Render the AAA Launcher UI offscreen via `--headless-gpu` and save PNG to this path (zero OS windows).
    pub launcher_screenshot: Option<PathBuf>,
    /// Render the redesigned In-Game Workspace UI offscreen via `--headless-gpu` and save PNG to this path (zero OS windows).
    pub workspace_screenshot: Option<PathBuf>,
    /// Open the Account Sign-In modal automatically when rendering `--launcher-screenshot`.
    pub open_auth_preview: bool,
    /// Start the loopback HTTP/JSON Agent Control API (`127.0.0.1:<port>`) in headless GPU mode.
    pub agent_api_port: Option<u16>,
    /// Register OS `dmrun://` & `dmruns://` protocol handlers for the current user and exit 0.
    pub register_protocol: bool,
    /// Force legacy `winit` + `egui` interactive window host on Linux instead of `LinuxGtkOverlayHost`.
    pub legacy_winit: bool,
}

/// Parse a `dmrun://studio` or `dmruns://studio` URI into a Studio persona string
/// (`"atelier"`, `"atelier-dmi"`, `"atelier-gags"`, `"atelier-dmm"`, `"atelier-world"`, `"developer"`, `"operator"`,
/// or `"overview"`). Returns `None` for normal server URLs (including `dmrun://studio:8380` or
/// `dmrun://studio.example.com`).
pub fn parse_studio_deep_link(input: &str) -> Option<String> {
    let raw = input.trim();
    if raw.len() < "dmrun://studio".len() {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    if !(lower.starts_with("dmrun://") || lower.starts_with("dmruns://")) {
        return None;
    }
    let parsed = url::Url::parse(raw).ok()?;
    let host = parsed.host_str()?;
    if !host.eq_ignore_ascii_case("studio") || parsed.port().is_some() {
        return None;
    }

    let query_tool = parsed.query_pairs().find_map(|(k, v)| {
        let key = k.trim();
        if key.eq_ignore_ascii_case("tool") || key.eq_ignore_ascii_case("persona") {
            let val = v.trim();
            (!val.is_empty()).then(|| val.to_string())
        } else {
            None
        }
    });
    let path_tool = parsed
        .path_segments()
        .and_then(|mut segs| segs.find(|s| !s.trim().is_empty()))
        .map(|s| s.trim().to_string());

    let raw_tool = query_tool.or(path_tool).unwrap_or_default();
    Some(normalize_studio_deep_link_persona(&raw_tool).to_string())
}

fn normalize_studio_deep_link_persona(raw: &str) -> &'static str {
    match raw
        .trim()
        .trim_start_matches('#')
        .to_ascii_lowercase()
        .as_str()
    {
        "dmi" | "atelier-dmi" | "sprite" | "sprites" => "atelier-dmi",
        "gags" | "atelier-gags" | "palette" => "atelier-gags",
        "world" | "atelier-world" => "atelier-world",
        "dmm" | "atelier-dmm" | "map" | "maps" => "atelier-dmm",
        "dev" | "developer" | "code" => "developer",
        "operator" | "tgs" | "fleet" | "server" => "operator",
        "overview" | "home" => "overview",
        "atelier" | "" => "atelier",
        _ => "atelier",
    }
}

impl LaunchOptions {
    /// Returns true when this process should boot directly into a dedicated Game Window
    /// rather than the standalone Launcher window.
    pub fn is_game_window_mode(&self) -> bool {
        self.game_window || self.initial_address.is_some() || self.synthetic_scene
    }

    pub fn parse_args<I, S>(args: I) -> Result<CliCommand, String>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut iter = args.into_iter().map(Into::into);
        let mut opts = LaunchOptions::default();

        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "-h" | "--help" => return Ok(CliCommand::Help),
                "-V" | "--version" => return Ok(CliCommand::Version),
                "--connect" | "-c" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "Missing value for --connect".to_string())?;
                    if let Some(persona) = parse_studio_deep_link(&val) {
                        opts.initial_studio_persona = Some(persona);
                    } else {
                        opts.initial_address = Some(val);
                    }
                }
                "--game-window" => {
                    opts.game_window = true;
                }
                "--title" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "Missing value for --title".to_string())?;
                    opts.initial_title = Some(val);
                }
                "--session-stdin" => {
                    opts.session_stdin = true;
                }
                "--key" | "--name" | "-k" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "Missing value for --key".to_string())?;
                    opts.initial_player = Some(val);
                }
                "--theme" => {
                    opts.theme = Some(match iter.next().as_deref() {
                        Some("dark") => ThemeMode::Dark,
                        Some("light") => ThemeMode::Light,
                        _ => return Err("--theme requires dark or light".into()),
                    });
                }
                "--headless-gpu" => {
                    opts.headless_gpu = true;
                }
                "--require-discrete-gpu" => {
                    opts.require_discrete_gpu = true;
                }
                "--radiance-cascades" => {
                    opts.radiance_cascades = true;
                }
                "--synthetic-scene" => {
                    opts.synthetic_scene = true;
                }
                "--benchmark-frames" => {
                    let raw = iter.next().unwrap_or_default();
                    match raw.parse::<u32>() {
                        Ok(n) if n > 0 => opts.benchmark_frames = Some(n),
                        _ => {
                            return Err(format!(
                                "Invalid value for --benchmark-frames: '{raw}' (expected positive integer)"
                            ));
                        }
                    }
                }
                "--synthetic-sprites" => {
                    let raw = iter.next().unwrap_or_default();
                    match raw.parse::<usize>() {
                        Ok(n) if n > 0 => opts.synthetic_sprites = Some(n),
                        _ => {
                            return Err(format!("Invalid value for --synthetic-sprites: '{raw}'"));
                        }
                    }
                }
                "--synthetic-particles" => {
                    let raw = iter.next().unwrap_or_default();
                    match raw.parse::<u32>() {
                        Ok(n) => opts.synthetic_particles = Some(n),
                        _ => {
                            return Err(format!(
                                "Invalid value for --synthetic-particles: '{raw}'"
                            ));
                        }
                    }
                }
                "--report-json" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "Missing value for --report-json".to_string())?;
                    opts.report_json = Some(PathBuf::from(val));
                }
                "--screenshot" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "Missing value for --screenshot".to_string())?;
                    opts.screenshot_path = Some(PathBuf::from(val));
                }
                "--viewport" => {
                    let raw = iter.next().unwrap_or_default();
                    if let Some((w, h)) = raw.split_once('x').or_else(|| raw.split_once('X')) {
                        if let (Ok(wi), Ok(hi)) = (w.parse::<u32>(), h.parse::<u32>()) {
                            if wi >= 64 && hi >= 64 {
                                opts.viewport_size = Some([wi, hi]);
                                continue;
                            }
                        }
                    }
                    return Err(format!(
                        "Invalid value for --viewport: '{raw}' (expected WxH, e.g. 1280x800)"
                    ));
                }
                "--wait-ms" => {
                    let raw = iter.next().unwrap_or_default();
                    match raw.parse::<u64>() {
                        Ok(ms) => opts.live_settle_ms = Some(ms),
                        Err(_) => {
                            return Err(format!("Invalid value for --wait-ms: '{raw}'"));
                        }
                    }
                }
                "--command" => {
                    let cmd = iter
                        .next()
                        .ok_or_else(|| "Missing value for --command".to_string())?;
                    opts.startup_commands.push(cmd);
                }
                "--auto-observe" => {
                    opts.auto_observe = true;
                }
                "--launcher-screenshot" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "Missing value for --launcher-screenshot".to_string())?;
                    opts.launcher_screenshot = Some(PathBuf::from(val));
                }
                "--workspace-screenshot" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "Missing value for --workspace-screenshot".to_string())?;
                    opts.workspace_screenshot = Some(PathBuf::from(val));
                }
                "--open-auth-preview" => {
                    opts.open_auth_preview = true;
                }
                "--agent-api" => {
                    let raw = iter.next().unwrap_or_default();
                    match raw.parse::<u16>() {
                        Ok(port) => opts.agent_api_port = Some(port),
                        Err(_) => {
                            return Err(format!(
                                "Invalid value for --agent-api: '{raw}' (expected TCP port 0..=65535)"
                            ));
                        }
                    }
                }
                "--register-protocol" => {
                    opts.register_protocol = true;
                }
                "--legacy-winit" => {
                    opts.legacy_winit = true;
                }
                other
                    if !other.starts_with('-')
                        && opts.initial_address.is_none()
                        && opts.initial_studio_persona.is_none() =>
                {
                    if let Some(persona) = parse_studio_deep_link(other) {
                        opts.initial_studio_persona = Some(persona);
                    } else {
                        opts.initial_address = Some(other.to_string());
                    }
                }
                other => {
                    return Err(format!("Unknown argument: {other}"));
                }
            }
        }

        Ok(CliCommand::Run(opts))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LatencySummary {
    pub mean: f64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FpsSummary {
    pub mean: f64,
    pub p95_low: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BenchmarkReport {
    pub adapter_name: String,
    pub backend: String,
    pub device_type: String,
    pub driver: String,
    pub is_software_adapter: bool,
    pub headless_gpu: bool,
    pub zero_os_windows_created: bool,
    pub mode: String,
    pub url: Option<String>,
    pub radiance_cascades_enabled: bool,
    pub warmup_frames: u32,
    pub measured_frames: u32,
    pub viewport_physical: [u32; 2],
    pub sprite_instances: usize,
    pub sprite_draw_calls_per_frame: usize,
    pub total_draw_calls_per_frame: usize,
    pub gpu_particles_active: u32,
    pub mega_atlas: MegaAtlasStats,
    pub render_graph: RenderGraphStats,
    pub frame_time_ms: LatencySummary,
    pub fps: FpsSummary,
    pub radiance_cascades_pass_ms: Option<LatencySummary>,
    pub screenshot_path: Option<String>,
    pub screenshot_size: Option<[u32; 2]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppScreen {
    Launcher,
    Workspace,
}

struct BenchmarkDriver {
    target_frames: u32,
    warmup_done: u32,
    measured_ms: Vec<f64>,
    ready_since: Option<Instant>,
    started_at: Instant,
    finished: bool,
    synthetic_extras: Option<SceneExtras>,
}

impl BenchmarkDriver {
    fn new(target_frames: u32, synthetic_extras: Option<SceneExtras>) -> Self {
        Self {
            target_frames: target_frames.max(1),
            warmup_done: 0,
            measured_ms: Vec::with_capacity(target_frames as usize),
            ready_since: None,
            started_at: Instant::now(),
            finished: false,
            synthetic_extras,
        }
    }
}

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
struct StageRectInfo {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    dpr: f64,
    vw: f64,
    vh: f64,
    phys_x: i32,
    phys_y: i32,
    phys_w: u32,
    phys_h: u32,
}

#[derive(Debug, Clone)]
struct ActiveStageButton {
    button_num: i32,
    button_name: &'static str,
    start_x: f64,
    start_y: f64,
    start_logical: [f32; 2],
    dragging: bool,
    last_drag_ms: f64,
    last_target: (u64, i32, i32, String),
}

#[derive(Debug, Clone)]
struct StagePointerState {
    hover_id: u64,
    last_move_send_ms: f64,
    last_move_sent: Option<(u64, i32, i32)>,
    active_button: Option<ActiveStageButton>,
    drag_ghost: Option<crate::scene::flatten::DragGhostState>,
    popup_press: bool,
    popup_menus_enabled: bool,
    next_context_menu_req: u64,
    last_click_ms: f64,
    last_click_id: u64,
    last_click_btn: i32,
}

impl StagePointerState {
    /// Decide whether a `ClientPacket::MouseMove` should be emitted for `(id, ix, iy)`.
    ///
    /// Deduplicates identical `(id, ix, iy)` samples and paces HUD screen objects at 20 Hz
    /// (`50.0 ms`) vs world atoms at 10 Hz (`100.0 ms`) so cursor motion never floods the
    /// upstream TCP window on high-RTT links.
    fn should_send_mouse_move(
        &mut self,
        id: u64,
        ix: i32,
        iy: i32,
        is_hud: bool,
        now_ms: f64,
    ) -> bool {
        if id == 0 {
            return false;
        }
        let pos = (id, ix, iy);
        if self.last_move_sent == Some(pos) {
            return false;
        }
        let min_interval_ms = if is_hud { 50.0 } else { 100.0 };
        if now_ms - self.last_move_send_ms < min_interval_ms {
            return false;
        }
        self.last_move_send_ms = now_ms;
        self.last_move_sent = Some(pos);
        true
    }

    /// Record a non-drag click and emit BYOND-accurate `Click` (always) plus optional `DblClick`.
    ///
    /// In BYOND (and browsers), the second click of a double-click fires normal `Click` first
    /// followed by `DblClick`. SS13's `/mob/proc/DblClickOn()` is a no-op that relies on `Click`
    /// firing on every press, and double-click pairs reset after the second click so rapid 3rd/4th
    /// clicks (e.g. syringe injections / drinking) are never swallowed.
    #[allow(clippy::too_many_arguments)]
    fn push_click_packets(
        &mut self,
        id: u64,
        ix: i32,
        iy: i32,
        button_num: i32,
        button_name: &'static str,
        shift: bool,
        ctrl: bool,
        alt: bool,
        sl: &str,
        now_ms: f64,
        actions: &mut Vec<WorkspaceAction>,
    ) {
        let is_double = id != 0
            && id == self.last_click_id
            && button_num == self.last_click_btn
            && (now_ms - self.last_click_ms) <= 400.0;
        if is_double {
            self.last_click_ms = f64::NEG_INFINITY;
            self.last_click_id = 0;
            self.last_click_btn = -1;
        } else {
            self.last_click_ms = now_ms;
            self.last_click_id = id;
            self.last_click_btn = button_num;
        }
        actions.push(WorkspaceAction::SendPacket(ClientPacket::Click {
            id,
            ix,
            iy,
            button: button_name,
            shift,
            ctrl,
            alt,
            sl: sl.to_string(),
            double: false,
        }));
        if is_double {
            actions.push(WorkspaceAction::SendPacket(ClientPacket::Click {
                id,
                ix,
                iy,
                button: button_name,
                shift,
                ctrl,
                alt,
                sl: sl.to_string(),
                double: true,
            }));
        }
    }

    /// Cancel any active pointer press (focus loss, Escape, `pointercancel`) by emitting a clean
    /// `MouseUp` without synthesizing `Click` or `MouseDrop`.
    fn cancel_active_button(&mut self, actions: &mut Vec<WorkspaceAction>) {
        self.drag_ghost = None;
        if let Some(active) = self.active_button.take() {
            actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseUp {
                id: 0,
                ix: 16,
                iy: 16,
                button: active.button_name,
                shift: false,
                ctrl: false,
                alt: false,
                sl: String::new(),
            }));
        }
    }

    /// Returns `true` when pointer travel exceeds the drag start threshold in BOTH CSS pixels and
    /// BYOND logical pixels (`>= 5 px` at 1×, `>= 10 px` at 2×, `>= 15 px` at 3×), preventing tiny
    /// high-DPI hand twitches during rapid shooting/clicking from swallowing `Click` into `MouseDrop`.
    fn exceeds_drag_threshold(active: &ActiveStageButton, x: f64, y: f64, logical: [f32; 2]) -> bool {
        let dist_css = (x - active.start_x).hypot(y - active.start_y);
        let dist_logical =
            f64::from((logical[0] - active.start_logical[0]).hypot(logical[1] - active.start_logical[1]));
        dist_css > crate::scene::flatten::DRAG_START_THRESHOLD_PX
            && dist_logical > crate::scene::flatten::DRAG_START_THRESHOLD_PX
    }

    /// Complete a matching button release with BYOND/Web-accurate packet ordering:
    /// - Drag release: `MouseDrop` -> `MouseUp` (server looks up `mouse_down` during `MouseDrop`).
    /// - Click release: `MouseUp` -> `Click` [-> `DblClick`] so SS13's `/client/MouseUp`
    ///   `COMPONENT_CLIENT_MOUSEUP_INTERCEPT` (`automatic_fire`) cancels THIS click rather than
    ///   leaving `click_intercept_time` dangling to swallow the next rapid click.
    #[allow(clippy::too_many_arguments)]
    fn finish_button_up(
        &mut self,
        button: i32,
        id: u64,
        ix: i32,
        iy: i32,
        shift: bool,
        ctrl: bool,
        alt: bool,
        sl: String,
        now_ms: f64,
        actions: &mut Vec<WorkspaceAction>,
    ) {
        if !self
            .active_button
            .as_ref()
            .is_some_and(|active| active.button_num == button)
        {
            return;
        }
        self.drag_ghost = None;
        let active = self.active_button.take().unwrap();
        if active.dragging {
            actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseDrop {
                id,
                ix,
                iy,
                button: active.button_name,
                shift,
                ctrl,
                alt,
                sl: sl.clone(),
            }));
            actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseUp {
                id,
                ix,
                iy,
                button: active.button_name,
                shift,
                ctrl,
                alt,
                sl,
            }));
        } else {
            actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseUp {
                id,
                ix,
                iy,
                button: active.button_name,
                shift,
                ctrl,
                alt,
                sl: sl.clone(),
            }));
            self.push_click_packets(
                id,
                ix,
                iy,
                active.button_num,
                active.button_name,
                shift,
                ctrl,
                alt,
                &sl,
                now_ms,
                actions,
            );
        }
    }
}

impl Default for StagePointerState {
    fn default() -> Self {
        Self {
            hover_id: 0,
            last_move_send_ms: f64::NEG_INFINITY,
            last_move_sent: None,
            active_button: None,
            drag_ghost: None,
            popup_press: false,
            popup_menus_enabled: true,
            next_context_menu_req: 1,
            last_click_ms: f64::NEG_INFINITY,
            last_click_id: 0,
            last_click_btn: -1,
        }
    }
}

/// Ensure a DMRun Studio URL carries `embed=1` in its query string while preserving `#hash`.
fn ensure_embed_query_param(raw_url: &str) -> String {
    let (before_hash, hash) = match raw_url.split_once('#') {
        Some((b, h)) => (b, Some(h)),
        None => (raw_url, None),
    };
    let has_embed = before_hash.split_once('?').is_some_and(|(_, q)| {
        q.split('&')
            .any(|kv| kv == "embed=1" || kv.starts_with("embed="))
    });
    let mut out = if has_embed {
        before_hash.to_string()
    } else if before_hash.contains('?') {
        if before_hash.ends_with('?') || before_hash.ends_with('&') {
            format!("{before_hash}embed=1")
        } else {
            format!("{before_hash}&embed=1")
        }
    } else {
        format!("{before_hash}?embed=1")
    };
    if let Some(h) = hash {
        out.push('#');
        out.push_str(h);
    }
    out
}

/// Compute HiDPI offscreen `output_target` dimensions from actual stage presentation rect,
/// scaled by `resolution_scale`, clamped `64..=max_dim`, and at least logical view dimensions.
pub fn compute_hidpi_output_dims_capped(
    stage_bounds: Option<[u32; 4]>,
    logical: [f32; 2],
    cfg: &ViewportConfig,
    resolution_scale: f32,
    max_dim: u32,
) -> (u32, u32) {
    let cap = max_dim.clamp(64, DISCRETE_GPU_MAX_OUTPUT_DIM) as f32;
    let lw = logical[0].max(1.0);
    let lh = logical[1].max(1.0);
    let (pres_w, pres_h) = if let Some(bounds) = stage_bounds {
        let [_, _, pw, ph] = compute_stage_present_rect(bounds, [lw, lh], cfg);
        (pw.max(1) as f32, ph.max(1) as f32)
    } else {
        (lw, lh)
    };
    let scale = if resolution_scale.is_finite() && resolution_scale > 0.0 {
        resolution_scale
    } else {
        1.0
    };
    let out_w = (pres_w * scale)
        .round()
        .max(lw.round())
        .clamp(64.0, cap) as u32;
    let out_h = (pres_h * scale)
        .round()
        .max(lh.round())
        .clamp(64.0, cap) as u32;
    (out_w, out_h)
}

/// Compute HiDPI offscreen `output_target` dimensions from actual stage presentation rect,
/// scaled by `resolution_scale`, clamped `64..=4096`, and at least logical view dimensions.
#[cfg(test)]
fn compute_hidpi_output_dims(
    stage_bounds: Option<[u32; 4]>,
    logical: [f32; 2],
    cfg: &ViewportConfig,
    resolution_scale: f32,
) -> (u32, u32) {
    compute_hidpi_output_dims_capped(
        stage_bounds,
        logical,
        cfg,
        resolution_scale,
        DISCRETE_GPU_MAX_OUTPUT_DIM,
    )
}

/// Compute optimal offscreen `output_target` / `plane_targets` dimensions for a live viewport:
/// - Renders at `1.0×` native logical resolution (`608×480` on 19×15) by default for
///   `GraphicsPreset::Performance`, `GraphicsPreset::CrispPixel`, and `GpuMemoryTier::Low`
///   when `resolution_scale <= 1.0`, letting `fs_present_stage` upscale ONCE to the physical
///   swapchain with crisp Nearest / Sharp-Bilinear / Edge-Directed Pixel-Art AA.
/// - Caps `Balanced` at `<= 1.5×` logical (`<= 960px` on 19×15) and `Ultra` at `<= 2.0×` logical
///   (and never supersamples above the stage presentation size), preserving exact aspect ratio.
/// - Raising `resolution_scale > 1.0` scales uniformly up to the tier cap (`1920` Low / `4096` Standard+).
pub fn compute_optimal_output_dims(
    stage_bounds: Option<[u32; 4]>,
    logical: [f32; 2],
    cfg: &ViewportConfig,
    resolution_scale: f32,
    preset: GraphicsPreset,
    memory_tier: GpuMemoryTier,
) -> (u32, u32) {
    let lw = logical[0].max(1.0);
    let lh = logical[1].max(1.0);
    let scale = if resolution_scale.is_finite() && resolution_scale > 0.0 {
        resolution_scale.clamp(0.5, 2.0)
    } else {
        1.0
    };
    let tier_max = if memory_tier == GpuMemoryTier::Low {
        IGPU_MAX_OUTPUT_DIM
    } else {
        DISCRETE_GPU_MAX_OUTPUT_DIM
    } as f32;

    let stage_mult = if let Some(bounds) = stage_bounds {
        let [_, _, pw, ph] = compute_stage_present_rect(bounds, [lw, lh], cfg);
        ((pw.max(1) as f32) / lw)
            .min((ph.max(1) as f32) / lh)
            .max(1.0)
    } else {
        1.0
    };

    let base_mult = match (preset, memory_tier) {
        (GraphicsPreset::Performance | GraphicsPreset::CrispPixel, _) | (_, GpuMemoryTier::Low) => {
            1.0
        }
        (GraphicsPreset::Balanced, _) => 1.5_f32.min(stage_mult),
        (GraphicsPreset::Ultra, _) => 2.0_f32.min(stage_mult),
    };

    let eff_mult = if scale < 1.0 {
        scale
    } else if scale <= 1.001 {
        base_mult
    } else {
        (base_mult * scale).max(scale)
    };

    let max_logical = lw.max(lh);
    let clamped_mult = eff_mult.min(tier_max / max_logical);
    let out_w = (lw * clamped_mult).round().clamp(64.0, tier_max) as u32;
    let out_h = (lh * clamped_mult).round().clamp(64.0, tier_max) as u32;
    (out_w, out_h)
}

/// Phase-locked frame pacing decision for the Linux GTK3 + WebKitGTK overlay host.
///
/// Prevents the 8 ms software timer vs 16.67 ms (`max_fps = 60`) beat-frequency judder
/// (which previously dropped 60 Hz monitors to ~41.6 FPS / 24 ms cadence) by honoring
/// GTK's VSync frame clock with a 2 ms snap tolerance and advancing a phase-locked deadline.
#[cfg_attr(not(all(target_os = "linux", feature = "webview")), allow(dead_code))]
pub(crate) fn should_render_linux_gtk_frame(
    now: Instant,
    from_vsync: bool,
    effective_vsync: bool,
    target_interval: Option<Duration>,
    last_render: Instant,
    next_present_at: &mut Option<Instant>,
) -> bool {
    match target_interval {
        None => {
            *next_present_at = None;
            if effective_vsync {
                from_vsync || now.saturating_duration_since(last_render) >= Duration::from_millis(16)
            } else {
                true
            }
        }
        Some(interval) => {
            let deadline = next_present_at.unwrap_or(now);
            let vsync_snap = if from_vsync {
                Duration::from_millis(2).min(interval / 4)
            } else {
                Duration::ZERO
            };
            if now + vsync_snap >= deadline {
                // Re-anchor early only at a near-matching cadence (e.g. 61 vs 60 Hz).
                // On 144 Hz every edge is within 2 ms of the preceding edge + 1/120 s.
                // Re-anchoring all of those edges defeats a 120 FPS cap completely.
                let matching = now.saturating_duration_since(last_render).abs_diff(interval)
                    <= interval / 50;
                let next = if (now < deadline && matching) || now >= deadline + interval {
                    now + interval
                } else {
                    deadline + interval
                };
                *next_present_at = Some(next);
                true
            } else {
                false
            }
        }
    }
}

/// Effective hardware swapchain VSync setting:
/// - `vsync == true && sanitize_max_fps(max_fps) == 0`: rely solely on `AutoVsync` with no
///   competing software timer.
/// - `sanitize_max_fps(max_fps) > 0`: always use non-blocking presentation (`Mailbox`/`Immediate`)
///   plus the phase-locked software frame deadline so VSync and `max_fps` never double-pace.
#[inline]
pub fn effective_swapchain_vsync(vsync: bool, max_fps: u32) -> bool {
    vsync && sanitize_max_fps(max_fps) == 0
}

/// Determine whether a map keyboard press should be intercepted by the native app shell instead
/// of reaching `workspace.handle_key_down()`:
/// - Bare `F11` (no modifiers, and no explicit game macro on `F11`) -> `"fullscreen"`.
/// - `Ctrl+Alt+F8` (never bare `F8` or `Ctrl+F8`, which SS13 admins use for Invisimin / Stealth!) -> `"toggle_gi"`.
pub fn should_intercept_app_hotkey(
    byond_key: &str,
    ctrl: bool,
    alt: bool,
    shift: bool,
    has_explicit_f11_macro: bool,
) -> Option<&'static str> {
    if byond_key.eq_ignore_ascii_case("F11") && !ctrl && !alt && !shift && !has_explicit_f11_macro {
        return Some("fullscreen");
    }
    if byond_key.eq_ignore_ascii_case("F8") && ctrl && alt && !shift {
        return Some("toggle_gi");
    }
    None
}

/// Collapse consecutive `UiBridgeEvent::MapPointer { kind: "move", .. }` events into at most one
/// `"move"` per contiguous run while strictly preserving ordering relative to `"down"`, `"up"`,
/// `"wheel"`, `"enter"`, `"leave"`, and all other events.
pub(crate) fn coalesce_ui_bridge_events(events: Vec<UiBridgeEvent>) -> Vec<UiBridgeEvent> {
    let mut out = Vec::with_capacity(events.len());
    for ev in events {
        let is_move = matches!(
            &ev,
            UiBridgeEvent::MapPointer { kind, .. } if kind == "move"
        );
        if is_move
            && matches!(
                out.last(),
                Some(UiBridgeEvent::MapPointer { kind, .. }) if kind == "move"
            )
        {
            *out.last_mut().unwrap() = ev;
        } else {
            out.push(ev);
        }
    }
    out
}

/// Sanitize user-configured FPS limit (`0` = unlimited, otherwise clamped `15..=1000`).
#[inline]
pub fn sanitize_max_fps(raw: u32) -> u32 {
    if raw == 0 { 0 } else { raw.clamp(15, 1000) }
}

/// Compute the minimum interval between rendered GPU frames for the active settings & window state.
///
/// - Enforces user `max_fps` (`0` = unlimited) regardless of display refresh rate (165/240 Hz) or
///   DWM DirectComposition VSync behavior.
/// - Gently trims `0.6 ms` when `vsync == true` so 60 FPS cap never misses a 60.0 Hz VBlank.
/// - Caps unfocused (backgrounded, still visible) game windows at `30 FPS` to save GPU power while
///   keeping network, chat, audio, and animations live.
pub fn compute_target_frame_interval(
    max_fps: u32,
    vsync: bool,
    is_constrained_gpu: bool,
    window_focused: bool,
) -> Option<Duration> {
    let sanitized = sanitize_max_fps(max_fps);
    let mut effective_fps: Option<u32> = if sanitized > 0 {
        Some(sanitized)
    } else if is_constrained_gpu && !vsync {
        Some(120)
    } else {
        None
    };
    if !window_focused {
        effective_fps = Some(effective_fps.map_or(30, |f| f.min(30)));
    }
    effective_fps.map(|fps| {
        let base = Duration::from_secs_f64(1.0 / f64::from(fps));
        if vsync {
            base.saturating_sub(Duration::from_micros(600))
        } else {
            base
        }
    })
}

/// Resolve whether the top-level DMRun window is actively focused by the user.
///
/// On Windows with DirectComposition + WebView2, focusing an element inside the WebView sends
/// `WM_KILLFOCUS` -> `winit::WindowEvent::Focused(false)` to the parent HWND even though the
/// top-level DMRun window is still Windows' foreground window. When the platform host provides
/// authoritative top-level foreground activation (`Some(fg)`), prefer it over raw child focus.
pub fn resolve_effective_window_focus(
    winit_focused: bool,
    os_top_level_foreground: Option<bool>,
) -> bool {
    os_top_level_foreground.unwrap_or(winit_focused)
}

/// Phase-locked frame pacer for fixed FPS caps (`max_fps > 0`).
///
/// - Allows rendering when `now + EARLY_WAKE_TOLERANCE >= deadline` so 1 ms OS timer jitter
///   never triggers an accidental double-sleep drop (e.g. 90 FPS dropping to 45/64 FPS).
/// - Advances the deadline along the fixed interval grid (`due + interval`, resyncing to
///   `now + interval` only if caught behind) so average frame pacing matches the requested
///   30 / 60 / 90 / 120 / 144 / 165 / 240 FPS without drift.
pub fn check_and_advance_frame_deadline(
    now: Instant,
    interval: Duration,
    deadline: &mut Option<Instant>,
) -> Result<Instant, Instant> {
    const EARLY_WAKE_TOLERANCE: Duration = Duration::from_micros(900);
    if let Some(due) = *deadline {
        if now + EARLY_WAKE_TOLERANCE < due {
            return Err(due);
        }
        let mut next = due + interval;
        if next <= now {
            next = now + interval;
        }
        *deadline = Some(next);
        Ok(next)
    } else {
        let next = now + interval;
        *deadline = Some(next);
        Ok(next)
    }
}

/// RAII guard requesting 1 ms Windows multimedia timer resolution (`timeBeginPeriod(1)`) so
/// `winit`'s `ControlFlow::WaitUntil` wakes accurately for 90 / 120 / 144 / 165 / 240 FPS caps
/// instead of quantizing to Windows' default 15.625 ms (64 Hz) scheduler tick.
#[cfg(target_os = "windows")]
struct WindowsHighResTimer(bool);

#[cfg(target_os = "windows")]
impl WindowsHighResTimer {
    fn acquire() -> Self {
        #[link(name = "winmm")]
        unsafe extern "system" {
            fn timeBeginPeriod(uPeriod: u32) -> u32;
        }
        let ok = unsafe { timeBeginPeriod(1) } == 0;
        Self(ok)
    }
}

#[cfg(target_os = "windows")]
impl Drop for WindowsHighResTimer {
    fn drop(&mut self) {
        if self.0 {
            #[link(name = "winmm")]
            unsafe extern "system" {
                fn timeEndPeriod(uPeriod: u32) -> u32;
            }
            unsafe {
                let _ = timeEndPeriod(1);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
struct WindowsHighResTimer;

#[cfg(not(target_os = "windows"))]
impl WindowsHighResTimer {
    fn acquire() -> Self {
        Self
    }
}

/// Choose `SurfaceConfiguration::desired_maximum_frame_latency` by GPU class:
/// `1` on software renderers prevents CPU runaway queuing; `2` on hardware GPUs (including
/// integrated GPUs such as AMD Radeon Vega/680M/780M and Intel Iris Xe) allows CPU/GPU pipelining
/// so VSync frames do not serialize and drop to half-refresh (30/20 FPS).
pub fn desired_frame_latency_for_gpu(is_software_gpu: bool) -> u32 {
    if is_software_gpu { 1 } else { 2 }
}

/// Maximum in-flight GPU command buffers before applying main-thread backpressure.
/// Hardware iGPUs/APUs and discrete GPUs pipeline 2 frames (matching the Web client);
/// only software adapters serialize to 1.
pub fn max_in_flight_frames_for_gpu(is_software_gpu: bool) -> u32 {
    if is_software_gpu { 1 } else { 2 }
}

struct EguiFallbackState {
    ctx: egui::Context,
    winit: egui_winit::State,
    renderer: egui_wgpu::Renderer,
}

impl EguiFallbackState {
    fn new(
        window: &Window,
        gpu: &GpuContext,
        format: wgpu::TextureFormat,
        dark: bool,
        ui_scale: f32,
    ) -> Self {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        apply_theme(&ctx, dark);
        ctx.set_zoom_factor(ui_scale.clamp(0.85, 1.60));
        let winit = egui_winit::State::new(
            ctx.clone(),
            egui::ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            None,
            Some(gpu.device.limits().max_texture_dimension_2d as usize),
        );
        let renderer = egui_wgpu::Renderer::new(&gpu.device, format, None, 1, false);
        Self {
            ctx,
            winit,
            renderer,
        }
    }
}

struct GpuSurfaceState {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    surface_config: wgpu::SurfaceConfiguration,
    present_modes: Vec<wgpu::PresentMode>,
    gpu: GpuContext,
    /// Instantiated lazily ONLY when `native_webview` is unavailable or falls back to egui,
    /// saving ~100–150 MB RAM/VRAM in normal Native WebView mode.
    egui: Option<EguiFallbackState>,
    compositor: Option<WgpuCompositor>,
    native_webview: Option<NativeWebViewHost>,
    pending_gpu_frames: Arc<AtomicU32>,
}

/// Submit a command buffer while tracking in-flight GPU frame count non-blockingly via
/// `queue.on_submitted_work_done`, so heavy GPU contention never blocks the Win32 event loop.
fn submit_frame_tracked(
    queue: &wgpu::Queue,
    cmd: wgpu::CommandBuffer,
    pending_gpu_frames: &Arc<AtomicU32>,
) {
    pending_gpu_frames.fetch_add(1, Ordering::AcqRel);
    let counter = Arc::clone(pending_gpu_frames);
    queue.submit(Some(cmd));
    queue.on_submitted_work_done(move || {
        let mut cur = counter.load(Ordering::Acquire);
        while cur > 0 {
            match counter.compare_exchange_weak(cur, cur - 1, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => break,
                Err(next) => cur = next,
            }
        }
    });
}

/// Select the optimal swapchain `wgpu::PresentMode` for the requested `vsync` preference:
/// - `vsync == false`: prefer `Mailbox` -> `Immediate` -> `AutoNoVsync` -> `AutoVsync`
///   (unlocks 120–240+ FPS instead of capping at 60 FPS).
/// - `vsync == true`: use `AutoVsync`.
pub fn select_present_mode(available: &[wgpu::PresentMode], vsync: bool) -> wgpu::PresentMode {
    if vsync {
        return wgpu::PresentMode::AutoVsync;
    }
    if available.contains(&wgpu::PresentMode::Mailbox) {
        wgpu::PresentMode::Mailbox
    } else if available.contains(&wgpu::PresentMode::Immediate) {
        wgpu::PresentMode::Immediate
    } else if available.contains(&wgpu::PresentMode::AutoNoVsync) {
        wgpu::PresentMode::AutoNoVsync
    } else {
        wgpu::PresentMode::AutoVsync
    }
}

/// Determine whether a map pointer press should open the BYOND right-click verb context menu
/// instead of forwarding `MouseDown`/`Click(button="right")` directly to the server.
pub fn should_open_right_click_context_menu(
    button: i32,
    popup_menus_enabled: bool,
    shift: bool,
    map_right_click_enabled: bool,
) -> bool {
    button == 2 && popup_menus_enabled && (shift || !map_right_click_enabled)
}

/// Tokio runtime wrapper that guarantees bounded shutdown (<=200ms) on drop or quit so
/// lingering `spawn_blocking` threads (HTTP probes, cache writes, audio) NEVER freeze OS exit.
struct BoundedRuntime {
    rt: Option<tokio::runtime::Runtime>,
    handle: tokio::runtime::Handle,
}

impl BoundedRuntime {
    fn new(rt: tokio::runtime::Runtime) -> Self {
        let handle = rt.handle().clone();
        Self {
            rt: Some(rt),
            handle,
        }
    }

    #[inline]
    fn handle(&self) -> &tokio::runtime::Handle {
        &self.handle
    }

    #[inline]
    fn spawn_blocking<F, R>(&self, f: F) -> tokio::task::JoinHandle<R>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        self.handle.spawn_blocking(f)
    }

    fn shutdown_bounded(&mut self) {
        if let Some(rt) = self.rt.take() {
            if tokio::runtime::Handle::try_current().is_ok() {
                rt.shutdown_background();
            } else {
                rt.shutdown_timeout(Duration::from_millis(200));
            }
        }
    }
}

impl Drop for BoundedRuntime {
    fn drop(&mut self) {
        self.shutdown_bounded();
    }
}

/// Core DMRun native desktop application controller driving `winit` + `wgpu` + `egui`.
pub struct DmrunApp {
    rt: BoundedRuntime,
    launch_opts: LaunchOptions,
    config: AppConfig,
    screen: AppScreen,
    launcher: LauncherState,
    workspace: WorkspaceState,
    settings_drawer: SettingsDrawerState,
    toasts: ToastStack,

    // Live game session & engines
    active_endpoint: Option<ServerEndpoint>,
    ws: Option<WsHandle>,
    current_view: Option<DecodedView>,
    view_rev: u64,
    camera: CameraFollow,
    assets: AssetManager,
    audio: AudioHost,
    webview: WebViewHost,
    studio_bridge: Arc<parking_lot::Mutex<StudioBridge>>,
    pending_studio_deep_link: Option<String>,
    initial_launcher_tab: Option<String>,
    updater_state: UpdaterStatePayload,
    updater_candidate: Option<UpdateCandidate>,
    updater_in_flight: Arc<std::sync::atomic::AtomicBool>,
    updater_auto_checked: bool,
    updater_quit_at: Option<Instant>,
    updater_exiting: bool,

    // Timing & pending animation/flick cues queued for compositor flush
    start_instant: Instant,
    last_frame: Instant,
    last_sim_at: Instant,
    server_wt: f64,
    server_wt_anchor: Option<(f64, f64)>,
    server_tl: f64,
    pending_clock_sync: Option<(f64, f64, f64)>,
    pending_flicks: Vec<FlickMsg>,
    pending_animates: Vec<serde_json::Value>,
    _high_res_timer: WindowsHighResTimer,

    // Automated benchmark state
    bench: Option<BenchmarkDriver>,
    bench_error: Option<String>,
    auto_observe_topic_sent: bool,

    // Headless Agent API perception helpers
    known_webview_ids: Vec<String>,
    recent_toast_log: Vec<crate::agent_api::AgentToastInfo>,

    // Unified Single-WebView Shell + Loopback Bridge state
    ui_bridge: Option<UiBridgeHandle>,
    stage_rect: Option<StageRectInfo>,
    stage_pointer: StagePointerState,
    hit_test_cache: HitTestCache,
    last_status_push: Instant,
    last_view_meta: Option<(u32, u32)>,
    submaps_dirty: bool,
    had_submaps: bool,
    cache_scope: Option<String>,
    map_format: Option<i32>,
    pending_font_tx: std::sync::mpsc::Sender<(String, Vec<u8>)>,
    pending_font_rx: std::sync::mpsc::Receiver<(String, Vec<u8>)>,
    pending_invalidate_all: bool,
    pending_invalidate_paths: Vec<String>,
    pending_skin_maptext_style: Option<String>,
    pending_viewport_config: Option<ViewportConfig>,
    last_pointer_phys: [f32; 2],
    pointer_mods: WebViewModifierKeys,
    key_mods_alt: bool,
    last_connect_params: Option<(ServerEndpoint, String, Option<String>, String)>,
    pending_fullscreen_toggle: bool,
    pending_window_drag: bool,
    pending_window_resize: Option<WindowResizeEdge>,
    pending_window_minimize: bool,
    pending_window_toggle_maximize: bool,
    pending_vsync_reconfigure: bool,
    pending_release_gpu_caches: bool,
    pending_quit: bool,
    quitting: bool,
    exit_confirm_pending: bool,
    studio_draft_dirty: bool,
    last_disconnect_intentional: bool,
    last_disconnect_suppressed: bool,
    pending_initial_reveal: Option<Instant>,
    initial_dark_frame_presented: bool,
    initial_webview_nav_completed: bool,
    pending_reconnect: bool,
    pending_open_launcher: bool,
    swapchain_dirty: bool,
    static_present_count: u8,
    next_redraw_at: Option<Instant>,
    frame_deadline: Option<Instant>,
    last_rendered_at: Option<Instant>,
    window_maximized: bool,
    window_fullscreen: bool,
    window_focused: bool,
    window_occluded: bool,
    frameless_active: bool,
    active_resize_edge: Option<WindowResizeEdge>,
    telemetry_stream_enabled: bool,
    last_telemetry_push: Instant,
    frame_history_ms: VecDeque<f32>,
    web_launcher: WebLauncherState,
    pending_launch: Option<PendingLaunch>,
    launch_preflight_in_flight: Option<(String, Instant)>,
    passport_reauth_attempted_for: Option<String>,
    cached_gpu_info: GpuBackendInfo,
    cached_webview_backend: String,
    last_os_theme: Option<winit::window::Theme>,

    // Window & GPU runtime (created on `resumed`)
    gpu_state: Option<GpuSurfaceState>,
}

/// Legacy `dmrun-webview-host` companion process must NEVER be spawned when the unified
/// `native_webview` + `UiBridge` shell is compiled in, and even otherwise requires explicit opt-in.
pub(crate) fn should_enable_legacy_webview_host(
    automated: bool,
    use_unified_shell: bool,
    legacy_opt_in: bool,
) -> bool {
    !automated && !use_unified_shell && legacy_opt_in
}

/// Preserve non-connection CLI flags when reopening the bare Launcher from `LinuxGtkOverlayHost`.
#[cfg_attr(not(all(target_os = "linux", feature = "webview")), allow(dead_code))]
pub(crate) fn launcher_reexec_args(opts: &LaunchOptions) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(theme) = opts.theme {
        let val = match theme {
            ThemeMode::Dark => Some("dark"),
            ThemeMode::Light => Some("light"),
            _ => None,
        };
        if let Some(v) = val {
            args.push("--theme".to_string());
            args.push(v.to_string());
        }
    }
    if opts.radiance_cascades {
        args.push("--radiance-cascades".to_string());
    }
    if opts.require_discrete_gpu {
        args.push("--require-discrete-gpu".to_string());
    }
    if let Some([w, h]) = opts.viewport_size {
        args.push("--viewport".to_string());
        args.push(format!("{w}x{h}"));
    }
    if let Some(key) = opts.initial_player.as_deref().filter(|s| !s.is_empty()) {
        args.push("--key".to_string());
        args.push(key.to_string());
    }
    args
}

fn read_session_stdin_override() -> SessionStdinPayload {
    use std::io::Read;
    let mut raw = String::new();
    let _ = std::io::stdin()
        .take(16 * 1024)
        .read_to_string(&mut raw);
    let line = raw.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    serde_json::from_str(line).unwrap_or_default()
}

impl DmrunApp {
    pub fn new(launch_opts: LaunchOptions) -> Result<Self, String> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(4)
            .thread_name("dmrun-net")
            .build()
            .map_err(|e| format!("Failed to start Tokio runtime: {e}"))?;

        let stdin_override = if launch_opts.session_stdin {
            read_session_stdin_override()
        } else {
            SessionStdinPayload::default()
        };

        let mut config = if launch_opts.launcher_screenshot.is_some()
            || launch_opts.workspace_screenshot.is_some()
            || launch_opts.agent_api_port.is_some()
        {
            AppConfig::default()
        } else {
            AppConfig::load_default()
        };
        if let Some(name) = stdin_override
            .player_name
            .as_deref()
            .or(launch_opts.initial_player.as_deref())
            .filter(|s| !s.trim().is_empty())
        {
            config.player_name = name.trim().to_string();
        }
        // Default OFF preserves 100% faithful classic SS13 lighting; CLI flag turns GI ON.
        if launch_opts.radiance_cascades {
            config.render.radiance_cascades = true;
        }
        if launch_opts.benchmark_frames.is_some()
            || (launch_opts.headless_gpu && launch_opts.agent_api_port.is_none())
        {
            // Keep smooth camera off during deterministic frame-timing benchmarks.
            config.render.smooth_camera = false;
        }
        let smooth_camera = config.render.smooth_camera;

        let automated = launch_opts.headless_gpu
            || launch_opts.benchmark_frames.is_some()
            || launch_opts.launcher_screenshot.is_some()
            || launch_opts.workspace_screenshot.is_some()
            || launch_opts.agent_api_port.is_some();
        let webview_caps = crate::native_webview::capabilities();
        let use_unified_shell = !automated && !launch_opts.legacy_winit && webview_caps.compiled;
        let legacy_companion_opt_in = launch_opts.legacy_winit
            || std::env::var("DMRUN_LEGACY_WEBVIEW_HOST")
                .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let mut launcher = LauncherState::new();
        launcher.set_ephemeral_identity_only(automated);
        if launch_opts.initial_studio_persona.is_some() {
            launcher.active_nav = NavSection::Atelier;
        }
        let mut webview = WebViewHost::new();
        webview.set_native_host_enabled(should_enable_legacy_webview_host(
            automated,
            use_unified_shell,
            legacy_companion_opt_in,
        ));

        let mut workspace = WorkspaceState::new();
        workspace.locale = UiLocale::from_code(&config.locale);
        workspace.prediction.enabled = config.movement_prediction;
        workspace.developer_mode = config.developer_mode;
        let (pending_font_tx, pending_font_rx) = std::sync::mpsc::channel();
        let initial_screen = if launch_opts.is_game_window_mode() {
            AppScreen::Workspace
        } else {
            AppScreen::Launcher
        };
        let mut app = Self {
            rt: BoundedRuntime::new(rt),
            launch_opts: launch_opts.clone(),
            config,
            screen: initial_screen,
            launcher,
            workspace,
            settings_drawer: SettingsDrawerState::new(),
            toasts: ToastStack::default(),
            active_endpoint: None,
            ws: None,
            current_view: None,
            view_rev: 0,
            camera: CameraFollow::new(smooth_camera),
            assets: AssetManager::new(384),
            audio: AudioHost::new(),
            webview,
            studio_bridge: Arc::new(parking_lot::Mutex::new(StudioBridge::new())),
            pending_studio_deep_link: launch_opts.initial_studio_persona.clone(),
            initial_launcher_tab: launch_opts
                .initial_studio_persona
                .as_ref()
                .map(|_| "studio".to_string()),
            updater_state: UpdaterStatePayload::idle(env!("CARGO_PKG_VERSION")),
            updater_candidate: None,
            updater_in_flight: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            updater_auto_checked: false,
            updater_quit_at: None,
            updater_exiting: false,
            start_instant: Instant::now(),
            last_frame: Instant::now(),
            last_sim_at: Instant::now(),
            server_wt: 0.0,
            server_wt_anchor: None,
            server_tl: 0.5,
            pending_clock_sync: None,
            pending_flicks: Vec::new(),
            pending_animates: Vec::new(),
            _high_res_timer: WindowsHighResTimer::acquire(),
            bench: None,
            bench_error: None,
            auto_observe_topic_sent: false,
            known_webview_ids: Vec::new(),
            recent_toast_log: Vec::new(),
            ui_bridge: None,
            stage_rect: None,
            stage_pointer: StagePointerState::default(),
            hit_test_cache: HitTestCache::new(),
            last_status_push: Instant::now(),
            last_view_meta: None,
            submaps_dirty: false,
            had_submaps: false,
            cache_scope: None,
            map_format: None,
            pending_font_tx,
            pending_font_rx,
            pending_invalidate_all: false,
            pending_invalidate_paths: Vec::new(),
            pending_skin_maptext_style: None,
            pending_viewport_config: None,
            last_pointer_phys: [0.0, 0.0],
            pointer_mods: WebViewModifierKeys::default(),
            key_mods_alt: false,
            last_connect_params: None,
            pending_fullscreen_toggle: false,
            pending_window_drag: false,
            pending_window_resize: None,
            pending_window_minimize: false,
            pending_window_toggle_maximize: false,
            pending_vsync_reconfigure: false,
            pending_release_gpu_caches: false,
            pending_quit: false,
            quitting: false,
            exit_confirm_pending: false,
            studio_draft_dirty: false,
            last_disconnect_intentional: false,
            last_disconnect_suppressed: false,
            pending_initial_reveal: None,
            initial_dark_frame_presented: false,
            initial_webview_nav_completed: false,
            pending_reconnect: false,
            pending_open_launcher: false,
            swapchain_dirty: true,
            static_present_count: 0,
            next_redraw_at: None,
            frame_deadline: None,
            last_rendered_at: None,
            window_maximized: false,
            window_fullscreen: false,
            window_focused: true,
            window_occluded: false,
            frameless_active: use_unified_shell,
            active_resize_edge: None,
            telemetry_stream_enabled: false,
            last_telemetry_push: Instant::now(),
            frame_history_ms: VecDeque::with_capacity(MAX_FRAME_HISTORY_SAMPLES),
            web_launcher: WebLauncherState::new(),
            pending_launch: None,
            launch_preflight_in_flight: None,
            passport_reauth_attempted_for: None,
            cached_gpu_info: GpuBackendInfo::default(),
            cached_webview_backend: webview_caps.backend.as_str().to_string(),
            last_os_theme: None,
            gpu_state: None,
        };

        // Pre-start loopback UiBridgeServer for BOTH Launcher and Game Window interactive
        // modes so WebView is ready from frame 0 with zero startup race.
        if use_unified_shell {
            if let Err(err) = app.start_ui_bridge_if_needed() {
                tracing::warn!("Unable to pre-start loopback UI bridge: {err}");
            }
        }

        if launch_opts.synthetic_scene {
            let sprite_count = launch_opts.synthetic_sprites.unwrap_or(2000);
            let particle_count = launch_opts.synthetic_particles.unwrap_or(2048);
            let (view, extras) =
                build_synthetic_station_scene(&app.assets, sprite_count, particle_count);
            app.camera.on_view(&view, 0.0);
            app.current_view = Some(view);
            app.view_rev = app.view_rev.wrapping_add(1);
            app.screen = AppScreen::Workspace;
            app.workspace.server_title = "Synthetic Station 3A Stress".to_string();
            app.workspace.connected = true;
            if let Some(frames) = launch_opts.benchmark_frames {
                app.bench = Some(BenchmarkDriver::new(frames, Some(extras)));
            } else {
                // Keep synthetic extras alive even for interactive inspection.
                app.bench = Some(BenchmarkDriver {
                    target_frames: u32::MAX,
                    warmup_done: 0,
                    measured_ms: Vec::new(),
                    ready_since: Some(Instant::now()),
                    started_at: Instant::now(),
                    finished: false,
                    synthetic_extras: Some(extras),
                });
            }
        } else if let Some(addr) = launch_opts.initial_address.clone() {
            match parse_address(&addr) {
                Ok(ParsedAddress::Dmrun(ep)) => {
                    let key = app.config.player_name.clone();
                    let session = resolve_initial_session_token(
                        &launch_opts,
                        &ep,
                        stdin_override.session_token.as_deref(),
                        &app.config,
                    );
                    let title = stdin_override
                        .title
                        .or_else(|| launch_opts.initial_title.clone())
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| ep.display_host.clone());
                    app.connect(ep, key, session, title);
                }
                Ok(ParsedAddress::Byond { raw, .. }) => {
                    app.toasts.push(
                        format!("BYOND target {raw} requires dmrun bridge or native BYOND"),
                        ToastSeverity::Warning,
                        5.0,
                    );
                }
                Err(e) => {
                    app.toasts.push(e, ToastSeverity::Error, 5.0);
                }
            }
            if let Some(frames) = launch_opts.benchmark_frames {
                app.bench = Some(BenchmarkDriver::new(frames, None));
            }
        } else if let Some(frames) = launch_opts.benchmark_frames.or(
            (launch_opts.headless_gpu && launch_opts.agent_api_port.is_none()).then_some(60),
        ) {
            // `--benchmark-frames` / `--headless-gpu` without URL defaults to the high-density synthetic scene.
            let sprite_count = launch_opts.synthetic_sprites.unwrap_or(2000);
            let particle_count = launch_opts.synthetic_particles.unwrap_or(2048);
            let (view, extras) =
                build_synthetic_station_scene(&app.assets, sprite_count, particle_count);
            app.camera.on_view(&view, 0.0);
            app.current_view = Some(view);
            app.view_rev = app.view_rev.wrapping_add(1);
            app.screen = AppScreen::Workspace;
            app.bench = Some(BenchmarkDriver::new(frames, Some(extras)));
        }

        Ok(app)
    }

    pub fn run(launch_opts: LaunchOptions) -> Result<(), String> {
        cleanup_stale_update_artifacts_async();
        if launch_opts.register_protocol {
            let exe = std::env::current_exe()
                .map_err(|e| format!("Failed to locate current executable: {e}"))?;
            let summary = crate::protocol::register_os_protocol_handler(&exe)?;
            println!("Registered dmrun:// and dmruns:// protocol handlers: {summary}");
            return Ok(());
        }
        if let Some(port) = launch_opts.agent_api_port {
            return Self::run_headless_agent_api(launch_opts, port);
        }
        if launch_opts.headless_gpu {
            return Self::run_headless_gpu(launch_opts);
        }
        #[cfg(all(target_os = "linux", feature = "webview"))]
        {
            let interactive_linux_gtk = !launch_opts.legacy_winit
                && launch_opts.benchmark_frames.is_none()
                && launch_opts.screenshot_path.is_none()
                && launch_opts.launcher_screenshot.is_none()
                && launch_opts.workspace_screenshot.is_none()
                && launch_opts.agent_api_port.is_none();
            if interactive_linux_gtk {
                match Self::run_linux_gtk_overlay(launch_opts.clone()) {
                    Ok(()) => return Ok(()),
                    Err(e) => {
                        tracing::warn!(
                            "Linux GTK overlay unavailable ({e}); falling back to legacy winit host"
                        );
                    }
                }
            }
        }
        let event_loop =
            EventLoop::new().map_err(|e| format!("Failed to create event loop: {e}"))?;
        if launch_opts.benchmark_frames.is_some() {
            event_loop.set_control_flow(ControlFlow::Poll);
        } else {
            event_loop
                .set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(16)));
        }
        let mut app = Self::new(launch_opts)?;
        event_loop
            .run_app(&mut app)
            .map_err(|e| format!("Event loop exited with error: {e}"))?;
        if let Some(err) = app.bench_error.take() {
            return Err(err);
        }
        Ok(())
    }

    /// True headless offscreen Vulkan / DX12 / Metal GPU execution path (`--headless-gpu`).
    ///
    /// Skips `winit::EventLoop` and OS window creation completely (`zero_os_windows_created = true`),
    /// renders directly into an offscreen `Rgba8UnormSrgb` viewport texture via `WgpuCompositor`,
    /// optionally captures a PNG via GPU staging buffer readback, emits JSON telemetry, and exits 0.
    pub fn run_headless_gpu(mut launch_opts: LaunchOptions) -> Result<(), String> {
        if let Some(shot_path) = launch_opts.launcher_screenshot.clone() {
            return Self::run_headless_launcher_screenshot(launch_opts, shot_path);
        }
        if let Some(shot_path) = launch_opts.workspace_screenshot.clone() {
            return Self::run_headless_workspace_screenshot(launch_opts, shot_path);
        }
        let target_frames = launch_opts.benchmark_frames.unwrap_or(60).max(1);
        launch_opts.benchmark_frames = Some(target_frames);

        // 1. Initialize headless GPU strictly preferring hardware DiscreteGpu (ZERO OS windows!).
        let gpu = GpuContext::initialize_headless()?;
        tracing::info!(
            "Initialized HEADLESS 3A GPU compositor (zero OS windows): {} (backend={}, device_type={}, driver={}, software={})",
            gpu.info.adapter_name,
            gpu.info.backend,
            gpu.info.device_type,
            gpu.info.driver,
            gpu.info.is_software()
        );
        if launch_opts.require_discrete_gpu {
            if let Err(err) = gpu.require_discrete_gpu() {
                eprintln!("WARNING/ERROR: {err}");
                return Err(err);
            }
        } else if gpu.info.is_software() {
            tracing::warn!(
                "Headless GPU fell back to software adapter '{}' ({}); pass --require-discrete-gpu to enforce hardware GPU",
                gpu.info.adapter_name,
                gpu.info.device_type
            );
        }

        let target_dims = launch_opts.viewport_size.unwrap_or([1280, 800]);
        let mut app = Self::new(launch_opts.clone())?;
        let mut compositor = WgpuCompositor::new_for_gpu(&gpu, target_dims[0], target_dims[1]);

        if let Some(ws) = app.ws.as_ref() {
            ws.update_viewport(ViewportMetrics {
                map_width: target_dims[0],
                map_height: target_dims[1],
                window_width: target_dims[0],
                window_height: target_dims[1],
            });
        }

        // 2. If running against a live DMRun server, wait for initial view, optional settle/commands,
        //    and background `/rsc-batch` DMI sprite sheet downloads.
        let is_live = !app.launch_opts.synthetic_scene && app.launch_opts.initial_address.is_some();
        if is_live {
            let wait_start = Instant::now();
            let mut first_view_at: Option<Instant> = None;
            let mut commands_sent = false;
            let settle_ms = app.launch_opts.live_settle_ms.unwrap_or(
                if app.launch_opts.startup_commands.is_empty() {
                    1200
                } else {
                    2500
                },
            );

            loop {
                let now_ms = app.start_instant.elapsed().as_secs_f64() * 1000.0;
                app.drain_network_events(now_ms);

                if app.current_view.is_some() {
                    if first_view_at.is_none() {
                        first_view_at = Some(Instant::now());
                    }
                    if !commands_sent && !app.launch_opts.startup_commands.is_empty() {
                        if let Some(ws) = app.ws.as_ref() {
                            for cmd in &app.launch_opts.startup_commands {
                                ws.send(ClientPacket::Command { text: cmd.clone() });
                            }
                        }
                        commands_sent = true;
                        first_view_at = Some(Instant::now());
                    }
                    let (needed, loaded, failed) = app.live_view_assets_stats();
                    let settled =
                        first_view_at.is_some_and(|t| t.elapsed().as_millis() as u64 >= settle_ms);
                    let assets_done = needed == 0 || (loaded + failed) >= needed;
                    let view_populated = app.current_view.as_ref().is_some_and(|v| {
                        if app.launch_opts.auto_observe {
                            v.atoms.len() > 50
                        } else {
                            !v.atoms.is_empty() || !v.screen.is_empty()
                        }
                    });

                    if settled
                        && assets_done
                        && (view_populated || wait_start.elapsed().as_secs() >= 15)
                    {
                        tracing::info!(
                            "Headless live scene ready: atoms={}, screen={}, sheets_needed={}, loaded={}, failed={}",
                            app.current_view.as_ref().map_or(0, |v| v.atoms.len()),
                            app.current_view.as_ref().map_or(0, |v| v.screen.len()),
                            needed,
                            loaded,
                            failed
                        );
                        break;
                    }
                    if settled && wait_start.elapsed().as_secs() >= 35 {
                        tracing::warn!(
                            "Headless asset wait reached 35s cap (needed={needed}, loaded={loaded}, failed={failed}); proceeding with loaded sheets"
                        );
                        break;
                    }
                } else if wait_start.elapsed().as_secs() >= 45 {
                    if let Some(ws) = app.ws.take() {
                        ws.disconnect();
                    }
                    return Err("Timed out (45s) waiting for initial live server view frame in --headless-gpu mode".to_string());
                }

                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }

        // Resolve final viewport size (honors explicit `--viewport WxH`, default 1280x800).
        compositor.resize_output(&gpu.device, target_dims[0], target_dims[1]);

        let dpi_scale = DpiScale::new(1.0);
        let live_default_extras = SceneExtras {
            dt: 1.0 / 60.0,
            ..SceneExtras::default()
        };

        // 3. Execute warmup + measured real GPU frames with hardware completion synchronization.
        let mut measured_ms = Vec::with_capacity(target_frames as usize);
        let total_iters = BENCHMARK_WARMUP_FRAMES + target_frames;
        for frame_idx in 0..total_iters {
            let now_s = app.start_instant.elapsed().as_secs_f64();
            let now_ms = now_s * 1000.0;
            let time_ds = app.server_wt + now_s * 10.0;
            if is_live {
                app.drain_network_events(now_ms);
            }
            app.flush_pending_animations(&mut compositor, 1.0 / 60.0, now_s);

            let extras_ref: &SceneExtras = app
                .bench
                .as_ref()
                .and_then(|b| b.synthetic_extras.as_ref())
                .unwrap_or(&live_default_extras);

            let frame_t0 = Instant::now();
            {
                let mut encoder =
                    gpu.device
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("dmrun_headless_gpu_frame_encoder"),
                        });
                compositor.notify_view_revision(app.view_rev);
                compositor.render_scene_with_extras(
                    &gpu.device,
                    &gpu.queue,
                    &mut encoder,
                    app.current_view.as_ref(),
                    &app.camera,
                    &app.assets,
                    &app.config.render,
                    dpi_scale,
                    now_ms,
                    time_ds,
                    Some(extras_ref),
                );
                gpu.queue.submit(Some(encoder.finish()));
                gpu.device.poll(wgpu::Maintain::Wait);
            }
            let elapsed_ms = frame_t0.elapsed().as_secs_f64() * 1000.0;
            if frame_idx >= BENCHMARK_WARMUP_FRAMES {
                measured_ms.push(elapsed_ms);
            }
        }

        // 4. Optional isolated Radiance Cascades 2D GI pass benchmark + clean final composite.
        let now_s = app.start_instant.elapsed().as_secs_f64();
        let now_ms = now_s * 1000.0;
        let time_ds = app.server_wt + now_s * 10.0;
        let rc_summary = if app.config.render.radiance_cascades {
            let extras_ref: &SceneExtras = app
                .bench
                .as_ref()
                .and_then(|b| b.synthetic_extras.as_ref())
                .unwrap_or(&live_default_extras);
            let samples = compositor.benchmark_radiance_cascades_ms(
                &gpu.device,
                &gpu.queue,
                app.current_view.as_ref(),
                &app.camera,
                &app.config.render,
                now_ms,
                Some(extras_ref),
                24,
            );
            let mut enc = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("dmrun_headless_final_frame"),
                });
            compositor.notify_view_revision(app.view_rev);
            compositor.render_scene_with_extras(
                &gpu.device,
                &gpu.queue,
                &mut enc,
                app.current_view.as_ref(),
                &app.camera,
                &app.assets,
                &app.config.render,
                dpi_scale,
                now_ms,
                time_ds,
                Some(extras_ref),
            );
            gpu.queue.submit(Some(enc.finish()));
            gpu.device.poll(wgpu::Maintain::Wait);
            Some(summarize_latencies(&samples))
        } else {
            None
        };

        // 5. Optional PNG capture via GPU staging buffer readback.
        let mut screenshot_size = None;
        if let Some(shot_path) = &app.launch_opts.screenshot_path {
            let (w, h) = compositor.capture_output_png(&gpu.device, &gpu.queue, shot_path)?;
            screenshot_size = Some([w, h]);
            tracing::info!(
                "Saved headless GPU screenshot to {} ({w}x{h})",
                shot_path.display()
            );
        }

        // 6. Emit structured JSON telemetry and disconnect cleanly.
        let telemetry = &compositor.telemetry;
        let frame_summary = summarize_latencies(&measured_ms);
        let fps = FpsSummary {
            mean: if frame_summary.mean > 1e-6 {
                1000.0 / frame_summary.mean
            } else {
                0.0
            },
            p95_low: if frame_summary.p95 > 1e-6 {
                1000.0 / frame_summary.p95
            } else {
                0.0
            },
        };

        let report = BenchmarkReport {
            adapter_name: gpu.info.adapter_name.clone(),
            backend: gpu.info.backend.clone(),
            device_type: gpu.info.device_type.clone(),
            driver: gpu.info.driver.clone(),
            is_software_adapter: gpu.info.is_software(),
            headless_gpu: true,
            zero_os_windows_created: true,
            mode: if app.launch_opts.synthetic_scene || app.launch_opts.initial_address.is_none() {
                "synthetic".to_string()
            } else {
                "live".to_string()
            },
            url: app.launch_opts.initial_address.clone(),
            radiance_cascades_enabled: app.config.render.radiance_cascades,
            warmup_frames: BENCHMARK_WARMUP_FRAMES,
            measured_frames: measured_ms.len() as u32,
            viewport_physical: [telemetry.physical_size.0, telemetry.physical_size.1],
            sprite_instances: telemetry.sprite_instances,
            sprite_draw_calls_per_frame: telemetry.sprite_draw_calls,
            total_draw_calls_per_frame: telemetry.draw_calls,
            gpu_particles_active: telemetry.gpu_particles_active,
            mega_atlas: telemetry.mega_atlas.clone(),
            render_graph: telemetry.render_graph.clone(),
            frame_time_ms: frame_summary,
            fps,
            radiance_cascades_pass_ms: rc_summary,
            screenshot_path: app
                .launch_opts
                .screenshot_path
                .as_ref()
                .map(|p| p.display().to_string()),
            screenshot_size,
        };

        let json_str = serde_json::to_string_pretty(&report)
            .map_err(|e| format!("Failed to serialize benchmark JSON: {e}"))?;
        if let Some(report_path) = &app.launch_opts.report_json {
            if let Some(parent) = report_path.parent().filter(|p| !p.as_os_str().is_empty()) {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(report_path, &json_str).map_err(|e| {
                format!(
                    "Failed to write benchmark JSON {}: {e}",
                    report_path.display()
                )
            })?;
        }
        println!("{json_str}");

        if let Some(ws) = app.ws.take() {
            ws.disconnect();
        }
        Ok(())
    }

    fn is_automated_run(&self) -> bool {
        self.launch_opts.headless_gpu
            || self.launch_opts.benchmark_frames.is_some()
            || self.launch_opts.launcher_screenshot.is_some()
            || self.launch_opts.workspace_screenshot.is_some()
            || self.launch_opts.agent_api_port.is_some()
    }

    /// Apply a targeted mutation to `AppConfig`: in interactive desktop runs, merges
    /// against the latest on-disk `config.json` before atomically saving so concurrent
    /// Launcher and `--game-window` processes never clobber each other's settings.
    fn mutate_config_persisted(
        &mut self,
        mutate: impl FnOnce(&mut AppConfig),
    ) -> Result<(), String> {
        if self.is_automated_run() {
            mutate(&mut self.config);
            Ok(())
        } else {
            self.config.update_default_merged(mutate)
        }
    }

    fn record_webview_candidate(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let mut push_unique = |s: &str| {
            if !s.is_empty() && !self.known_webview_ids.iter().any(|k| k == s) {
                self.known_webview_ids.push(s.to_string());
            }
        };
        push_unique(trimmed);
        if let Some(leaf) = trimmed.rsplit('.').next() {
            push_unique(leaf);
        }
        if let Some(prefix) = trimmed.split('.').next() {
            push_unique(prefix);
        }
    }

    fn sync_recent_toasts(&mut self) {
        for toast in self.toasts.items() {
            if !self.recent_toast_log.iter().any(|t| t.id == toast.id) {
                self.recent_toast_log.push(crate::agent_api::AgentToastInfo {
                    id: toast.id,
                    message: toast.message.clone(),
                    severity: crate::agent_api::toast_severity_label(toast.severity),
                });
            }
        }
        if self.recent_toast_log.len() > 20 {
            let excess = self.recent_toast_log.len() - 20;
            self.recent_toast_log.drain(..excess);
        }
    }

    /// Current smoothly interpolated server time in deciseconds (`10 ds/s`) anchored to
    /// monotonic wall clock `now_ms`, avoiding double-counting `server_wt + now_s * 10.0`.
    #[inline]
    fn current_time_ds(&self, now_ms: f64, now_s: f64) -> f64 {
        if let Some((wt, anchor_ms)) = self.server_wt_anchor {
            wt + (now_ms - anchor_ms).max(0.0) / 100.0
        } else {
            self.server_wt + now_s * 10.0
        }
    }

    fn flush_pending_animations(
        &mut self,
        compositor: &mut WgpuCompositor,
        dt_sec: f64,
        now_s: f64,
    ) {
        if let Some((wt, tl, anchored_ms)) = self.pending_clock_sync.take() {
            compositor.sync_clock_at(wt, tl, anchored_ms);
        }
        for flick in self.pending_flicks.drain(..) {
            compositor.apply_flick_with_assets(
                &flick,
                self.current_view.as_ref(),
                &self.assets,
                now_s,
            );
        }
        for anim_pkt in self.pending_animates.drain(..) {
            compositor.anim_mut().apply_animate_packet(&anim_pkt);
        }
        if !compositor.anim().is_wall_clock_anchored() {
            compositor.advance_animation_clock(dt_sec);
        }
    }

    /// Render the AAA Launcher UI offscreen on a real GPU via `egui_wgpu::Renderer`
    /// with ZERO OS windows created, and save a PNG screenshot for visual inspection.
    fn run_headless_launcher_screenshot(
        launch_opts: LaunchOptions,
        shot_path: PathBuf,
    ) -> Result<(), String> {
        let gpu = GpuContext::initialize_headless()?;
        if launch_opts.require_discrete_gpu {
            gpu.require_discrete_gpu()?;
        }
        let dims = launch_opts.viewport_size.unwrap_or([1920, 1080]);
        let w = dims[0].max(320);
        let h = dims[1].max(240);

        let mut app = Self::new(launch_opts.clone())?;
        app.screen = AppScreen::Launcher;
        if let Some(name) = launch_opts.initial_player.clone() {
            app.config.player_name = name;
        }
        app.launcher
            .prepare_offline_preview(&app.config, launch_opts.open_auth_preview);

        let format = wgpu::TextureFormat::Rgba8Unorm;
        let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dmrun_headless_launcher_target"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());

        let egui_ctx = egui::Context::default();
        install_fonts(&egui_ctx);
        apply_theme(
            &egui_ctx,
            launch_opts
                .theme
                .unwrap_or(app.config.theme_mode)
                .is_dark(true),
        );
        egui_ctx.set_zoom_factor(app.config.ui_scale);
        let mut egui_renderer = egui_wgpu::Renderer::new(&gpu.device, format, None, 1, false);
        let gpu_info = gpu.info.clone();

        // Let egui settle font atlases and panel layout without network probes.
        for frame_idx in 0..8u32 {
            let raw_input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(w as f32, h as f32) / app.config.ui_scale,
                )),
                ..Default::default()
            };
            let full_output = egui_ctx.run(raw_input, |ctx| {
                let _ = app.launcher.show(
                    ctx,
                    app.rt.handle(),
                    &mut app.config,
                    &gpu_info,
                    0.016,
                    frame_idx as f64 * 0.2,
                );
            });
            let tris = egui_ctx.tessellate(full_output.shapes, full_output.pixels_per_point);
            for (id, delta) in &full_output.textures_delta.set {
                egui_renderer.update_texture(&gpu.device, &gpu.queue, *id, delta);
            }
            let screen_desc = egui_wgpu::ScreenDescriptor {
                size_in_pixels: [w, h],
                pixels_per_point: full_output.pixels_per_point,
            };
            let mut encoder = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("dmrun_headless_launcher_enc"),
                });
            egui_renderer.update_buffers(
                &gpu.device,
                &gpu.queue,
                &mut encoder,
                &tris,
                &screen_desc,
            );
            {
                let rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("dmrun_headless_launcher_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.063,
                                g: 0.071,
                                b: 0.098,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                let mut rpass = rpass.forget_lifetime();
                egui_renderer.render(&mut rpass, &tris, &screen_desc);
            }
            for id in &full_output.textures_delta.free {
                egui_renderer.free_texture(id);
            }
            gpu.queue.submit(Some(encoder.finish()));
            gpu.device.poll(wgpu::Maintain::Wait);
        }

        // Read back GPU texture to PNG via staging buffer
        let unpadded_bpr = w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bpr = unpadded_bpr.div_ceil(align) * align;
        let buf_size = (padded_bpr as u64) * (h as u64);
        let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("dmrun_launcher_readback"),
            size: buf_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("dmrun_launcher_copy"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bpr),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        gpu.queue.submit(Some(encoder.finish()));
        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        gpu.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| format!("readback recv error: {e}"))?
            .map_err(|e| format!("readback map error: {e}"))?;
        let data = slice.get_mapped_range();
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for row in 0..h {
            let start = (row * padded_bpr) as usize;
            rgba.extend_from_slice(&data[start..start + unpadded_bpr as usize]);
        }
        drop(data);
        staging.unmap();

        if let Some(parent) = shot_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating screenshot dir: {e}"))?;
        }
        image::save_buffer(&shot_path, &rgba, w, h, image::ColorType::Rgba8)
            .map_err(|e| format!("Failed writing launcher screenshot: {e}"))?;
        println!(
            "Saved headless launcher screenshot to {} ({w}x{h}, adapter={})",
            shot_path.display(),
            gpu.info.adapter_name
        );
        Ok(())
    }

    /// Render the redesigned In-Game Workspace UI + live offscreen GPU map canvas via
    /// `egui_wgpu::Renderer` into a `Bgra8UnormSrgb` swapchain-equivalent target with ZERO
    /// OS windows created, and save a PNG screenshot for visual inspection.
    fn run_headless_workspace_screenshot(
        launch_opts: LaunchOptions,
        shot_path: PathBuf,
    ) -> Result<(), String> {
        let gpu = GpuContext::initialize_headless()?;
        if launch_opts.require_discrete_gpu {
            gpu.require_discrete_gpu()?;
        }
        let dims = launch_opts.viewport_size.unwrap_or([1600, 960]);
        let w = dims[0].max(640);
        let h = dims[1].max(480);

        let mut app = Self::new(launch_opts.clone())?;
        app.screen = AppScreen::Workspace;
        app.workspace.locale = UiLocale::from_code(&app.config.locale);
        app.workspace.server_title = "DMRun Station · Preview".to_string();
        app.workspace.connected = true;
        app.workspace.compressed = true;
        app.workspace.rtt_ms = Some(28.0);
        app.workspace.show_perf_hud = true;

        // Populate realistic synthetic station GPU scene.
        let (view, extras) = build_synthetic_station_scene(&app.assets, 900, 1024);
        app.camera.on_view(&view, 0.0);
        app.current_view = Some(view);
        app.view_rev = app.view_rev.wrapping_add(1);

        // Populate realistic TG/SPLURT `.dmf` top buttons, rich CSS+icon chat, and categorized verbs.
        let demo_skin = serde_json::json!({
            "windows": {
                "mainwindow": {
                    "elems": [
                        { "id": "mainwindow", "type": "MAIN" },
                        { "id": "mainvsplit", "type": "CHILD", "left": "mapwindow", "right": "info_and_buttons" }
                    ]
                },
                "info_and_buttons": {
                    "elems": [
                        { "id": "info_and_buttons", "type": "PANE", "is-pane": "true" },
                        { "id": "infobuttonsplit", "type": "CHILD", "left": "infobuttons", "right": "infowindow" }
                    ]
                },
                "infobuttons": {
                    "elems": [
                        { "id": "infobuttons", "type": "PANE", "is-pane": "true" },
                        { "id": "menubtn", "type": "BUTTON", "text": "Menu", "command": ".winset \"escape_menu.is-visible=true\"", "is-visible": "true" },
                        { "id": "hotkeysbtn", "type": "BUTTON", "text": "Hotkeys", "command": "Hotkeys-Help", "is-visible": "true" },
                        { "id": "emotebtn", "type": "BUTTON", "text": "Emotes", "command": "Emote-Panel", "is-visible": "true" },
                        { "id": "reconnectbtn", "type": "BUTTON", "text": "Reconnect", "command": ".reconnect", "is-visible": "true" },
                        { "id": "rulesbtn", "type": "BUTTON", "text": "Rules", "command": "Rules", "is-visible": "true" }
                    ]
                }
            }
        });
        app.workspace.handle_skin_packet(&demo_skin);

        // Seed an inline 16x16 PNG data URI icon + rich SS13 CSS classes + percent-decoded UTF-8!
        let mut badge_rgba = image::RgbaImage::new(16, 16);
        for (x, y, px) in badge_rgba.enumerate_pixels_mut() {
            let border = x == 0 || y == 0 || x == 15 || y == 15;
            *px = if border {
                image::Rgba([255, 224, 130, 255])
            } else {
                image::Rgba([48, 175, 255, 255])
            };
        }
        let mut png_bytes = Vec::new();
        let _ = image::DynamicImage::ImageRgba8(badge_rgba)
            .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png);
        let badge_b64 = crate::webview_ipc::encode_base64(&png_bytes);
        let img_tag = format!("<img src=\"data:image/png;base64,{badge_b64}\" width=\"16\" height=\"16\">");

        app.workspace.handle_chat_output(
            None,
            &format!(
                "{img_tag} <span class=\"notice\">欢迎来到 <b>DMRun 空间站</b> · <a href=\"byond://?topic=welcome\">%E9%A6%96%E9%A1%B5%E5%85%AC%E5%91%8A</a></span>"
            ),
        );
        app.workspace.handle_chat_output(
            None,
            &format!(
                "{img_tag} <span class=\"engineering\">[工程频道] <b>轮机长 Lyra Q</b> 说，\"超物质核心温度稳定，主走廊供电已恢复。\"</span>"
            ),
        );
        app.workspace.handle_chat_output(
            None,
            "<span class=\"userdanger\">警告：2号气闸检测到失压警报，请立即检查密封阀！</span>",
        );
        app.workspace.handle_chat_output(
            None,
            "<span class=\"ooc\">[OOC] <b>Spaceman</b>: Smooth frame pacing, rich chat styling, and icons are back!</span>",
        );
        app.workspace.verbs = vec![
            "Say".into(),
            "Me".into(),
            "Whisper".into(),
            "OOC".into(),
            "LOOC".into(),
            "Emote".into(),
            "Flip".into(),
            "Spin".into(),
            "Ghost".into(),
            "Orbit".into(),
            "Adminhelp".into(),
            "Rules".into(),
        ];

        let format = wgpu::TextureFormat::Rgba8Unorm;
        let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dmrun_headless_workspace_target"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view_tex = tex.create_view(&wgpu::TextureViewDescriptor::default());

        let egui_ctx = egui::Context::default();
        install_fonts(&egui_ctx);
        let dark = launch_opts
            .theme
            .unwrap_or(app.config.theme_mode)
            .is_dark(true);
        apply_theme(&egui_ctx, dark);
        egui_ctx.set_zoom_factor(app.config.ui_scale);
        let mut egui_renderer = egui_wgpu::Renderer::new(&gpu.device, format, None, 1, false);
        let mut compositor = WgpuCompositor::new_for_gpu(&gpu, 960, 720);
        let gpu_info = gpu.info.clone();

        for frame_idx in 0..8u32 {
            let dpi_scale = DpiScale::new(app.config.ui_scale);
            let phys = app.camera.logical_view_size().to_physical(dpi_scale);
            let map_tex_id = compositor.ensure_viewport_texture(
                &gpu.device,
                &mut egui_renderer,
                phys,
                false,
            );
            let mut encoder = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("dmrun_headless_workspace_enc"),
                });
            compositor.notify_view_revision(app.view_rev);
            compositor.render_scene_with_extras(
                &gpu.device,
                &gpu.queue,
                &mut encoder,
                app.current_view.as_ref(),
                &app.camera,
                &app.assets,
                &app.config.render,
                dpi_scale,
                frame_idx as f64 * 16.0,
                frame_idx as f64 * 0.2,
                Some(&extras),
            );
            let telemetry = compositor.telemetry.clone();
            let raw_input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(w as f32, h as f32) / app.config.ui_scale,
                )),
                ..Default::default()
            };
            let full_output = egui_ctx.run(raw_input, |ctx| {
                let _ = app.workspace.show(
                    ctx,
                    0.016,
                    240.0,
                    &gpu_info,
                    &telemetry,
                    Some(map_tex_id),
                    app.current_view.as_ref(),
                    &app.camera,
                    &app.assets,
                    &mut app.webview,
                    app.config.side_pane_width,
                    frame_idx as f64 * 16.0,
                    frame_idx as f64 * 0.2,
                );
            });
            let tris = egui_ctx.tessellate(full_output.shapes, full_output.pixels_per_point);
            for (id, delta) in &full_output.textures_delta.set {
                egui_renderer.update_texture(&gpu.device, &gpu.queue, *id, delta);
            }
            let screen_desc = egui_wgpu::ScreenDescriptor {
                size_in_pixels: [w, h],
                pixels_per_point: full_output.pixels_per_point,
            };
            egui_renderer.update_buffers(&gpu.device, &gpu.queue, &mut encoder, &tris, &screen_desc);
            {
                let rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("dmrun_headless_workspace_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view_tex,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: if dark { 0.01 } else { 0.92 },
                                g: if dark { 0.01 } else { 0.90 },
                                b: if dark { 0.02 } else { 0.86 },
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                let mut rpass = rpass.forget_lifetime();
                egui_renderer.render(&mut rpass, &tris, &screen_desc);
            }
            for id in &full_output.textures_delta.free {
                egui_renderer.free_texture(id);
            }
            gpu.queue.submit(Some(encoder.finish()));
            gpu.device.poll(wgpu::Maintain::Wait);
        }

        let unpadded_bpr = w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bpr = unpadded_bpr.div_ceil(align) * align;
        let buf_size = (padded_bpr as u64) * (h as u64);
        let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("dmrun_workspace_readback"),
            size: buf_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("dmrun_workspace_copy"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bpr),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        gpu.queue.submit(Some(encoder.finish()));
        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        gpu.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| format!("readback recv error: {e}"))?
            .map_err(|e| format!("readback map error: {e}"))?;
        let data = slice.get_mapped_range();
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for row in 0..h {
            let start = (row * padded_bpr) as usize;
            rgba.extend_from_slice(&data[start..start + unpadded_bpr as usize]);
        }
        drop(data);
        staging.unmap();

        if let Some(parent) = shot_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating screenshot dir: {e}"))?;
        }
        image::save_buffer(&shot_path, &rgba, w, h, image::ColorType::Rgba8)
            .map_err(|e| format!("Failed writing workspace screenshot: {e}"))?;
        println!(
            "Saved headless workspace screenshot to {} ({w}x{h}, adapter={})",
            shot_path.display(),
            gpu.info.adapter_name
        );
        Ok(())
    }

    /// Run the real headless GPU desktop client controlled via loopback HTTP/JSON (`--agent-api <port>`).
    ///
    /// Creates ZERO OS windows, runs the exact `WgpuCompositor` + `egui_wgpu::Renderer`
    /// (`Bgra8UnormSrgb` swapchain-equivalent color fidelity) + `LauncherState` + `WorkspaceState`
    /// + `SettingsDrawerState` + `ToastStack` + `WebViewHost` + `AudioHost` + `AssetManager` +
    /// `WsHandle` stack on real GPU hardware, and ticks at ~30 Hz when idle.
    pub fn run_headless_agent_api(mut launch_opts: LaunchOptions, port: u16) -> Result<(), String> {
        use std::io::Write;
        use std::time::Duration;

        launch_opts.headless_gpu = true;
        launch_opts.agent_api_port = Some(port);

        let gpu = GpuContext::initialize_headless()?;
        tracing::info!(
            "Initialized HEADLESS AGENT-API GPU compositor (zero OS windows): {} (backend={}, device_type={}, driver={}, software={})",
            gpu.info.adapter_name,
            gpu.info.backend,
            gpu.info.device_type,
            gpu.info.driver,
            gpu.info.is_software()
        );
        if launch_opts.require_discrete_gpu {
            if let Err(err) = gpu.require_discrete_gpu() {
                eprintln!("WARNING/ERROR: {err}");
                return Err(err);
            }
        }

        let dims = launch_opts.viewport_size.unwrap_or([1600, 960]);
        let w = dims[0].max(320);
        let h = dims[1].max(240);

        let app = Self::new(launch_opts)?;
        let mut runtime = HeadlessAgentRuntime::new(gpu, app, w, h);

        // Warm up fonts, initial egui layout, and map_rect before accepting agent HTTP commands.
        let mut warmup_pkts = Vec::new();
        for _ in 0..3 {
            runtime.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut warmup_pkts);
        }

        let (server, cmd_rx) = crate::agent_api::AgentApiServer::bind(port)?;
        let bound_port = server.port();

        let ready_json = serde_json::json!({
            "ready": true,
            "port": bound_port,
            "adapter": runtime.gpu.info.adapter_name,
            "backend": runtime.gpu.info.backend,
            "device_type": runtime.gpu.info.device_type,
            "viewport": [w, h],
            "pid": std::process::id(),
        });
        println!("{ready_json}");
        let _ = std::io::stdout().flush();

        let tick_period = Duration::from_millis(33);
        let mut next_tick = Instant::now() + tick_period;

        loop {
            let wait = next_tick.saturating_duration_since(Instant::now());
            match cmd_rx.recv_timeout(wait) {
                Ok(req) => {
                    let mut should_shutdown = false;
                    let resp = runtime.handle_command(req.command, &mut should_shutdown);
                    let _ = req.reply.send(resp);
                    if should_shutdown {
                        std::thread::sleep(Duration::from_millis(35));
                        break;
                    }
                    while let Ok(more) = cmd_rx.try_recv() {
                        let resp = runtime.handle_command(more.command, &mut should_shutdown);
                        let _ = more.reply.send(resp);
                        if should_shutdown {
                            std::thread::sleep(Duration::from_millis(35));
                            break;
                        }
                    }
                    if should_shutdown {
                        break;
                    }
                    if Instant::now() >= next_tick {
                        next_tick = Instant::now() + tick_period;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    let mut idle_pkts = Vec::new();
                    runtime.step_frame(Vec::new(), egui::Modifiers::NONE, None, &mut idle_pkts);
                    next_tick = Instant::now() + tick_period;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }

        runtime.app.disconnect();
        server.stop();
        Ok(())
    }

    fn start_ui_bridge_if_needed(&mut self) -> Result<&UiBridgeHandle, String> {
        if self.ui_bridge.is_none() {
            let remote = self.active_endpoint.as_ref().map(|e| e.http_base.clone());
            let bridge = UiBridgeServer::start(
                self.rt.handle(),
                UiBridgeConfig {
                    remote_server_url: remote.clone(),
                    ..Default::default()
                },
            )
            .map_err(|e| format!("Failed starting loopback UiBridgeServer: {e}"))?;
            if let Some(ep) = self.active_endpoint.as_ref() {
                let player = self
                    .last_connect_params
                    .as_ref()
                    .map(|p| p.1.as_str())
                    .unwrap_or(self.config.player_name.as_str());
                bridge.send_init(
                    &ep.http_base,
                    &self.workspace.server_title,
                    player,
                    &self.config.locale,
                    env!("CARGO_PKG_VERSION"),
                );
                bridge.send_mode(NativeMode::InGame);
                if let Some(ws) = self.ws.as_ref() {
                    ws.set_delegate_winget_to_ui(true);
                }
            } else if matches!(self.screen, AppScreen::Workspace) {
                bridge.send_init(
                    "",
                    &self.workspace.server_title,
                    &self.config.player_name,
                    &self.config.locale,
                    env!("CARGO_PKG_VERSION"),
                );
                bridge.send_mode(NativeMode::InGame);
            } else {
                bridge.send_mode(NativeMode::Launcher);
            }
            self.ui_bridge = Some(bridge);
        }
        Ok(self.ui_bridge.as_ref().expect("ui_bridge initialized"))
    }

    fn sync_native_webview_visibility(&mut self) {
        // WebView-first desktop architecture: NEVER hide the unified WebView shell for Launcher
        // or Settings — both Launcher and the Settings/Telemetry drawer render inside the WebView
        // so the legacy egui workspace never leaks through.
        if let Some(state) = self.gpu_state.as_mut() {
            if let Some(host) = state.native_webview.as_mut() {
                if !host.is_visible() {
                    let _ = host.set_visible(true);
                    host.commit();
                }
            }
        }
    }

    fn spawn_font_resource_fetch(&self, file: String, name: String) {
        let Some(ep) = self.active_endpoint.clone() else {
            return;
        };
        let scope = self.cache_scope.clone();
        let tx = self.pending_font_tx.clone();
        let file_norm = file.trim().replace('\\', "/").trim_start_matches('/').to_string();
        if file_norm.is_empty() {
            return;
        }
        self.rt.spawn_blocking(move || {
            let http = crate::protocol::HttpClient::new();
            let fetched = if let Some(sc) = scope.as_deref().filter(|s| !s.is_empty()) {
                http.fetch_cache(&ep, &format!("{sc}/{file_norm}"))
                    .or_else(|_| http.fetch_rsc(&ep, &file_norm))
            } else {
                http.fetch_rsc(&ep, &file_norm)
                    .or_else(|_| http.fetch_cache(&ep, &file_norm))
            };
            if let Ok(bytes) = fetched {
                if !bytes.is_empty() {
                    let _ = tx.send((name, bytes));
                }
            }
        });
    }

    fn connect(
        &mut self,
        endpoint: ServerEndpoint,
        player_name: String,
        session_token: Option<String>,
        title: String,
    ) {
        self.disconnect_inner(false);
        self.last_disconnect_intentional = false;
        self.last_disconnect_suppressed = false;
        self.exit_confirm_pending = false;
        self.pending_viewport_config = Some(self.effective_viewport_config());
        self.last_connect_params = Some((
            endpoint.clone(),
            player_name.clone(),
            session_token.clone(),
            title.clone(),
        ));
        let token_key = AppConfig::token_key(&endpoint.http_base, &player_name);
        let saved_name_token = self
            .config
            .name_tokens
            .get(&token_key)
            .cloned()
            .unwrap_or_default();

        let opts = WsConnectOptions {
            key: player_name.clone(),
            token: saved_name_token,
            session: session_token,
            locale: self.config.locale.clone(),
            ..WsConnectOptions::default()
        };

        self.workspace.reset_for_connection(title.clone());
        self.workspace
            .set_http_origin(Some(endpoint.http_base.clone()));
        self.webview
            .set_http_origin(Some(endpoint.http_base.clone()));
        self.assets
            .attach_endpoint(self.rt.handle(), endpoint.clone());
        self.audio
            .attach_endpoint(self.rt.handle(), endpoint.clone());
        let prefer_bin = match std::env::var("DMRUN_VIEW_BIN") {
            Ok(v) if v == "0" || v.eq_ignore_ascii_case("false") => false,
            Ok(v) if v == "1" || v.eq_ignore_ascii_case("true") => true,
            _ => self.config.prefer_binary_view,
        };
        let handle =
            spawn_session_with_binary_opt_in(self.rt.handle(), endpoint.clone(), opts, prefer_bin);
        if let Some(bridge) = self.ui_bridge.as_ref() {
            handle.set_delegate_winget_to_ui(true);
            bridge.set_remote_server(Some(endpoint.http_base.clone()));
            bridge.send_init(
                &endpoint.http_base,
                &title,
                &player_name,
                &self.config.locale,
                env!("CARGO_PKG_VERSION"),
            );
            bridge.send_mode(NativeMode::InGame);
        }
        self.active_endpoint = Some(endpoint);
        self.ws = Some(handle);
        self.screen = AppScreen::Workspace;
        self.swapchain_dirty = true;
        self.static_present_count = 0;
        self.next_redraw_at = None;
        self.sync_native_webview_visibility();
    }

    fn open_external_url(url: &str) -> Result<(), String> {
        let trimmed = url.trim();
        let lower = trimmed.to_ascii_lowercase();
        let valid_http = lower.starts_with("http://") || lower.starts_with("https://");
        let valid_byond =
            lower.starts_with("byond://") && !trimmed["byond://".len()..].trim().is_empty();
        if !(valid_http || valid_byond)
            || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(format!("Unsupported URL scheme: '{trimmed}'"));
        }
        #[cfg(target_os = "linux")]
        {
            std::process::Command::new("xdg-open")
                .arg(trimmed)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map(|_| ())
                .map_err(|e| format!("xdg-open failed: {e}"))
        }
        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("open")
                .arg(trimmed)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map(|_| ())
                .map_err(|e| format!("open failed: {e}"))
        }
        #[cfg(all(target_os = "windows", feature = "webview"))]
        {
            use windows::Win32::UI::Shell::ShellExecuteW;
            use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
            use windows_core::{HSTRING, PCWSTR};

            let verb_h = HSTRING::from("open");
            let url_h = HSTRING::from(trimmed);
            let res = unsafe {
                ShellExecuteW(
                    None,
                    PCWSTR(verb_h.as_ptr()),
                    PCWSTR(url_h.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                )
            };
            let code = res.0 as isize;
            if code <= 32 {
                return Err(format!("ShellExecuteW failed (code {code})"));
            }
            Ok(())
        }
        #[cfg(all(target_os = "windows", not(feature = "webview")))]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            std::process::Command::new("rundll32.exe")
                .args(["url.dll,FileProtocolHandler", trimmed])
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map(|_| ())
                .map_err(|e| format!("rundll32.exe failed: {e}"))
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        {
            Err(format!(
                "Opening URLs is unsupported on OS '{}'",
                std::env::consts::OS
            ))
        }
    }

    fn open_url_in_os_browser(url: &str) {
        if let Err(err) = Self::open_external_url(url) {
            tracing::warn!("open_external_url({url}) failed: {err}");
        }
    }

    fn emit_toast(&mut self, msg: impl Into<String>, severity: ToastSeverity, ttl_secs: f32) {
        let msg_str = msg.into();
        let sev_str = match severity {
            ToastSeverity::Info => "info",
            ToastSeverity::Success => "success",
            ToastSeverity::Warning => "warning",
            ToastSeverity::Error => "error",
        };
        let effective_ttl = ttl_secs.max(1.0);
        let ttl_ms = (effective_ttl * 1000.0).round() as u64;
        if let Some(bridge) = self.ui_bridge.as_ref() {
            bridge.send_json(&serde_json::json!({
                "t": "launcher_toast",
                "message": &msg_str,
                "severity": sev_str,
                "ttlMs": ttl_ms,
                "dismissible": true,
                "persistent": false,
            }));
        }
        self.toasts.push(msg_str, severity, effective_ttl);
    }

    /// Resolve the local Studio workspace directory without EVER falling back to `dirs::home_dir()`.
    /// Priority: explicit arg -> saved `config.studio_workspace` -> detected `.dme` workspace
    /// (which prioritizes `examples/station-starter`) -> bundled `examples/station-starter`
    /// -> lightweight empty `StudioBridge::default_data_dir()/default-workspace`.
    fn resolve_studio_workspace(&self, explicit: &str) -> String {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
        let cfg_ws = self.config.studio_workspace.trim();
        if !cfg_ws.is_empty() {
            return cfg_ws.to_string();
        }
        if let Some(dme_ws) = self
            .web_launcher
            .detected_workspaces
            .iter()
            .find(|w| w.has_dme)
        {
            return dme_ws.path.clone();
        }
        if let Some(starter) = discover_starter_workspace() {
            return starter.display().to_string();
        }
        default_studio_workspace_dir().display().to_string()
    }

    fn handle_open_studio(
        &mut self,
        persona: String,
        workspace: String,
        remote_url: String,
        remote_token: String,
        in_webview: bool,
    ) {
        let locale = UiLocale::from_code(&self.config.locale);
        let is_zh = locale.is_zh();

        // Immediately notify the user so clicking Studio cards never feels silent or stuck.
        self.emit_toast(
            locale.tr("正在启动创作者工坊…", "Starting Creator Studio…"),
            ToastSeverity::Info,
            3.5,
        );

        let resolved_ws = self.resolve_studio_workspace(&workspace);

        let bridge_arc = Arc::clone(&self.studio_bridge);
        let tx = self.web_launcher.bg_tx.clone();
        self.rt.spawn_blocking(move || {
            let resolved = if !remote_url.trim().is_empty() {
                let trimmed = remote_url.trim().to_string();
                if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                    Ok((trimmed, remote_token.trim().to_string()))
                } else {
                    Err(if is_zh {
                        format!("远程工坊地址必须以 http:// 或 https:// 开头：{trimmed}")
                    } else {
                        format!("Remote Studio URL must start with http:// or https://: {trimmed}")
                    })
                }
            } else {
                bridge_arc
                    .lock()
                    .ensure_local_started_localized(&resolved_ws, is_zh)
                    .map(|ep| (ep.base_url, ep.token))
            };
            let result = resolved.map(|(base_url, token)| {
                let raw_url = build_studio_view_url(&base_url, &token, &persona);
                let title = studio_window_title(&persona, is_zh);
                (base_url, token, raw_url, title)
            });
            let _ = tx.send(WebLauncherBgMsg::StudioOpenReady {
                persona,
                in_webview,
                result,
            });
        });
    }

    fn push_updater_state(&self) {
        if let Some(bridge) = self.ui_bridge.as_ref() {
            bridge.send_updater_state(&self.updater_state);
        }
    }

    fn trigger_update_check(&mut self, delayed_auto: bool) {
        use std::sync::atomic::Ordering;

        let current_version = env!("CARGO_PKG_VERSION").to_string();
        let mirrors = if self.config.directory_mirrors.is_empty() {
            default_directory_mirrors()
        } else {
            self.config.directory_mirrors.clone()
        };
        let tx = self.web_launcher.bg_tx.clone();
        let in_flight = Arc::clone(&self.updater_in_flight);

        if delayed_auto {
            self.updater_auto_checked = true;
            let _ = std::thread::Builder::new()
                .name("dmrun-updater-boot".to_string())
                .spawn(move || {
                    std::thread::sleep(STARTUP_CHECK_DELAY);
                    if in_flight
                        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                        .is_err()
                    {
                        return;
                    }
                    let _ = tx.send(WebLauncherBgMsg::UpdaterState {
                        state: UpdaterStatePayload::checking(current_version.clone()),
                        candidate: None,
                        toast_error: None,
                    });
                    match check_for_updates(&current_version, &mirrors, TargetPlatform::current()) {
                        Ok(UpdateCheckOutcome::UpToDate {
                            latest_version,
                            release_notes,
                            ..
                        }) => {
                            in_flight.store(false, Ordering::Release);
                            let _ = tx.send(WebLauncherBgMsg::UpdaterState {
                                state: UpdaterStatePayload::up_to_date(
                                    current_version,
                                    latest_version,
                                    release_notes,
                                ),
                                candidate: None,
                                toast_error: None,
                            });
                        }
                        Ok(UpdateCheckOutcome::Available(cand)) => {
                            in_flight.store(false, Ordering::Release);
                            let st = UpdaterStatePayload::available(current_version, &cand);
                            let _ = tx.send(WebLauncherBgMsg::UpdaterState {
                                state: st,
                                candidate: Some(cand),
                                toast_error: None,
                            });
                        }
                        Err(err) => {
                            tracing::debug!("Background startup update check skipped/failed: {err}");
                            in_flight.store(false, Ordering::Release);
                            let _ = tx.send(WebLauncherBgMsg::UpdaterState {
                                state: UpdaterStatePayload::idle(current_version),
                                candidate: None,
                                toast_error: None,
                            });
                        }
                    }
                });
            return;
        }

        if in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            self.push_updater_state();
            return;
        }

        self.updater_state = UpdaterStatePayload::checking(current_version.clone());
        self.push_updater_state();
        let _ = std::thread::Builder::new()
            .name("dmrun-updater-check".to_string())
            .spawn(move || {
                match check_for_updates(&current_version, &mirrors, TargetPlatform::current()) {
                    Ok(UpdateCheckOutcome::UpToDate {
                        latest_version,
                        release_notes,
                        ..
                    }) => {
                        in_flight.store(false, Ordering::Release);
                        let _ = tx.send(WebLauncherBgMsg::UpdaterState {
                            state: UpdaterStatePayload::up_to_date(
                                current_version,
                                latest_version,
                                release_notes,
                            ),
                            candidate: None,
                            toast_error: None,
                        });
                    }
                    Ok(UpdateCheckOutcome::Available(cand)) => {
                        in_flight.store(false, Ordering::Release);
                        let st = UpdaterStatePayload::available(current_version, &cand);
                        let _ = tx.send(WebLauncherBgMsg::UpdaterState {
                            state: st,
                            candidate: Some(cand),
                            toast_error: None,
                        });
                    }
                    Err(err) => {
                        in_flight.store(false, Ordering::Release);
                        let _ = tx.send(WebLauncherBgMsg::UpdaterState {
                            state: UpdaterStatePayload::error(current_version, None, err.clone()),
                            candidate: None,
                            toast_error: Some(err),
                        });
                    }
                }
            });
    }

    fn trigger_update_install(&mut self) {
        use std::sync::atomic::Ordering;

        let locale = UiLocale::from_code(&self.config.locale);
        let Some(candidate) = self.updater_candidate.clone() else {
            let msg = locale
                .tr(
                    "暂无可安装的更新，请先检查更新。",
                    "No update is ready to install; check for updates first.",
                )
                .to_string();
            self.emit_toast(msg, ToastSeverity::Warning, 4.0);
            return;
        };

        let in_flight = Arc::clone(&self.updater_in_flight);
        if in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            self.push_updater_state();
            return;
        }

        let current_version = env!("CARGO_PKG_VERSION").to_string();
        let initial_use_delta = candidate.delta.is_some();
        let initial_total = candidate
            .delta
            .as_ref()
            .map(|d| d.size_bytes)
            .filter(|&n| n > 0)
            .or_else(|| (candidate.total_bytes > 0).then_some(candidate.total_bytes));
        self.updater_state = UpdaterStatePayload::downloading_for_mode(
            current_version.clone(),
            &candidate,
            0,
            initial_total,
            initial_use_delta,
        );
        self.push_updater_state();

        let tx = self.web_launcher.bg_tx.clone();
        let _ = std::thread::Builder::new()
            .name("dmrun-updater-install".to_string())
            .spawn(move || {
                let current_exe = std::env::current_exe().ok();
                let emit_stage = |tx_prog: &std::sync::mpsc::Sender<WebLauncherBgMsg>,
                                  cur_prog: &str,
                                  cand_prog: &UpdateCandidate,
                                  stage: DownloadStageEvent| {
                    let st = match stage {
                        DownloadStageEvent::Downloading {
                            downloaded_bytes,
                            total_bytes,
                            is_delta,
                        } => UpdaterStatePayload::downloading_for_mode(
                            cur_prog.to_string(),
                            cand_prog,
                            downloaded_bytes,
                            total_bytes,
                            is_delta,
                        ),
                        DownloadStageEvent::Verifying {
                            downloaded_bytes,
                            total_bytes,
                            is_delta,
                        } => UpdaterStatePayload::verifying_for_mode(
                            cur_prog.to_string(),
                            cand_prog,
                            downloaded_bytes,
                            total_bytes,
                            is_delta,
                        ),
                    };
                    let _ = tx_prog.send(WebLauncherBgMsg::UpdaterState {
                        state: st,
                        candidate: Some(cand_prog.clone()),
                        toast_error: None,
                    });
                };

                let tx_prog = tx.clone();
                let cand_prog = candidate.clone();
                let cur_prog = current_version.clone();
                let prepared = download_and_prepare_update_with_fallback(
                    &candidate,
                    current_exe.as_deref(),
                    &std::env::temp_dir(),
                    move |stage| emit_stage(&tx_prog, &cur_prog, &cand_prog, stage),
                );

                let prepared = match prepared {
                    Ok(p) => p,
                    Err(err) => {
                        in_flight.store(false, Ordering::Release);
                        let _ = tx.send(WebLauncherBgMsg::UpdaterState {
                            state: UpdaterStatePayload::error(
                                current_version,
                                Some(&candidate),
                                err.clone(),
                            ),
                            candidate: Some(candidate),
                            toast_error: Some(err),
                        });
                        return;
                    }
                };

                match prepared {
                    PreparedUpdate::DeltaBinary {
                        target_exe,
                        staged_exe,
                        patch_file,
                        ..
                    } => {
                        let _ = tx.send(WebLauncherBgMsg::UpdaterState {
                            state: UpdaterStatePayload::installing_for_mode(
                                current_version.clone(),
                                &candidate,
                                true,
                            ),
                            candidate: Some(candidate.clone()),
                            toast_error: None,
                        });
                        match apply_delta_and_relaunch(&target_exe, &staged_exe, &patch_file) {
                            Ok(()) => {
                                let _ = tx.send(WebLauncherBgMsg::UpdaterInstallLaunched);
                            }
                            Err(swap_err) => {
                                let _ = std::fs::remove_file(&staged_exe);
                                let _ = std::fs::remove_file(&patch_file);
                                tracing::warn!(
                                    "Delta atomic self-replace failed ({swap_err}); falling back to full installer"
                                );
                                let tx_fb = tx.clone();
                                let cand_fb = candidate.clone();
                                let cur_fb = current_version.clone();
                                let fb_path = match download_and_verify_update(
                                    &candidate,
                                    &std::env::temp_dir(),
                                    move |stage| emit_stage(&tx_fb, &cur_fb, &cand_fb, stage),
                                ) {
                                    Ok(p) => p,
                                    Err(err) => {
                                        in_flight.store(false, Ordering::Release);
                                        let _ = tx.send(WebLauncherBgMsg::UpdaterState {
                                            state: UpdaterStatePayload::error(
                                                current_version,
                                                Some(&candidate),
                                                err.clone(),
                                            ),
                                            candidate: Some(candidate),
                                            toast_error: Some(err),
                                        });
                                        return;
                                    }
                                };
                                let _ = tx.send(WebLauncherBgMsg::UpdaterState {
                                    state: UpdaterStatePayload::installing_for_mode(
                                        current_version.clone(),
                                        &candidate,
                                        false,
                                    ),
                                    candidate: Some(candidate.clone()),
                                    toast_error: None,
                                });
                                match launch_verified_installer(&fb_path) {
                                    Ok(()) => {
                                        let _ = tx.send(WebLauncherBgMsg::UpdaterInstallLaunched);
                                    }
                                    Err(err) => {
                                        in_flight.store(false, Ordering::Release);
                                        let _ = tx.send(WebLauncherBgMsg::UpdaterState {
                                            state: UpdaterStatePayload::error(
                                                current_version,
                                                Some(&candidate),
                                                err.clone(),
                                            ),
                                            candidate: Some(candidate),
                                            toast_error: Some(err),
                                        });
                                    }
                                }
                            }
                        }
                    }
                    PreparedUpdate::FullInstaller { installer_path } => {
                        let _ = tx.send(WebLauncherBgMsg::UpdaterState {
                            state: UpdaterStatePayload::installing_for_mode(
                                current_version.clone(),
                                &candidate,
                                false,
                            ),
                            candidate: Some(candidate.clone()),
                            toast_error: None,
                        });
                        match launch_verified_installer(&installer_path) {
                            Ok(()) => {
                                let _ = tx.send(WebLauncherBgMsg::UpdaterInstallLaunched);
                            }
                            Err(err) => {
                                in_flight.store(false, Ordering::Release);
                                let _ = tx.send(WebLauncherBgMsg::UpdaterState {
                                    state: UpdaterStatePayload::error(
                                        current_version,
                                        Some(&candidate),
                                        err.clone(),
                                    ),
                                    candidate: Some(candidate),
                                    toast_error: Some(err),
                                });
                            }
                        }
                    }
                }
            });
    }

    fn record_frame_sample(&mut self, frame_ms: f32) {
        self.settings_drawer.record_frame_time(frame_ms);
        if self.frame_history_ms.len() >= MAX_FRAME_HISTORY_SAMPLES {
            self.frame_history_ms.pop_front();
        }
        self.frame_history_ms.push_back(frame_ms);
    }

    fn push_window_state(&self) {
        let Some(bridge) = self.ui_bridge.as_ref() else {
            return;
        };
        bridge.send_window_state(
            self.window_maximized,
            self.window_fullscreen,
            self.window_focused,
            self.frameless_active,
            self.launch_opts.is_game_window_mode(),
        );
    }

    fn graphics_preset_str(preset: GraphicsPreset) -> &'static str {
        match preset {
            GraphicsPreset::Performance => "performance",
            GraphicsPreset::CrispPixel => "crisp_pixel",
            GraphicsPreset::Balanced => "balanced",
            GraphicsPreset::Ultra => "ultra",
        }
    }

    fn current_display_refresh_hz(&self) -> Option<u32> {
        let state = self.gpu_state.as_ref()?;
        let monitor = state
            .window
            .current_monitor()
            .or_else(|| state.window.primary_monitor())?;
        let mhz = monitor.refresh_rate_millihertz()?;
        let hz = (mhz + 500) / 1000;
        (24..=1000).contains(&hz).then_some(hz)
    }

    fn push_settings_state(&self) {
        let Some(bridge) = self.ui_bridge.as_ref() else {
            return;
        };
        let gpu_adapter = if self.cached_gpu_info.adapter_name.is_empty() {
            "Unknown GPU".to_string()
        } else {
            self.cached_gpu_info.adapter_name.clone()
        };
        let gpu_backend = if self.cached_gpu_info.backend.is_empty() {
            "wgpu".to_string()
        } else {
            self.cached_gpu_info.backend.clone()
        };
        let gpu_device_type = if self.cached_gpu_info.device_type.is_empty() {
            "Unknown".to_string()
        } else {
            self.cached_gpu_info.device_type.clone()
        };
        let system_theme = match self
            .last_os_theme
            .or_else(|| self.gpu_state.as_ref().and_then(|s| s.window.theme()))
        {
            Some(winit::window::Theme::Light) => "light",
            _ => "dark",
        };
        let display_refresh_hz = self.current_display_refresh_hz();
        let payload = serde_json::json!({
            "t": "native_settings_state",
            "themeMode": self.config.theme_mode.as_str(),
            "systemTheme": system_theme,
            "uiScale": self.config.ui_scale,
            "locale": self.config.locale,
            "playerName": self.config.player_name,
            "preferBinaryView": self.config.prefer_binary_view,
            "movementPrediction": self.config.movement_prediction,
            "developerMode": self.config.developer_mode,
            "render": {
                "preset": Self::graphics_preset_str(self.config.render.preset),
                "resolutionScale": self.config.render.resolution_scale,
                "smoothCamera": self.config.render.smooth_camera,
                "antiAliasing": self.config.render.anti_aliasing,
                "fogOfWar": self.config.render.fog_of_war,
                "radianceCascades": self.config.render.radiance_cascades,
                "giIntensity": self.config.render.gi_intensity,
                "vsync": self.config.render.vsync,
                "maxFps": self.config.render.max_fps,
                "mapScaling": self.config.render.map_scaling.as_str(),
                "displayRefreshHz": display_refresh_hz,
                "reducePlaneFilters": self.config.render.reduce_plane_filters,
                "gpuPreference": sanitize_gpu_preference(&self.config.render.gpu_preference),
            },
            "audio": {
                "muted": self.config.audio.muted,
                "master": self.config.audio.master,
                "music": self.config.audio.music,
                "sfx": self.config.audio.sfx,
                "ambience": self.config.audio.ambience,
                "backgroundAudio": self.config.audio.background_audio.as_str(),
                "spatialAcoustics": self.config.audio.spatial_acoustics,
                "occlusionStrength": self.config.audio.occlusion_strength,
                "reverbAmount": self.config.audio.reverb_amount,
            },
            "directoryMirrors": self.config.directory_mirrors,
            "ssoProviders": self.config.sso_providers,
            "backends": {
                "audio": self.audio.backend_name(),
                "webview": self.cached_webview_backend,
                "gpu": gpu_adapter,
                "gpuAdapter": gpu_adapter,
                "gpuBackend": gpu_backend,
                "gpuDeviceType": gpu_device_type,
            },
        });
        bridge.send_settings_state(&payload);
    }

    fn push_telemetry_if_enabled(
        &mut self,
        gpu_info: &GpuBackendInfo,
        render_tel: Option<&RenderTelemetry>,
    ) {
        if !self.telemetry_stream_enabled && !self.workspace.show_perf_hud {
            return;
        }
        if self.last_telemetry_push.elapsed() < Duration::from_millis(250) {
            return;
        }
        self.last_telemetry_push = Instant::now();
        let Some(bridge) = self.ui_bridge.as_ref() else {
            return;
        };

        let samples: Vec<f32> = self.frame_history_ms.iter().copied().collect();
        let avg_ms = if samples.is_empty() {
            0.0f32
        } else {
            samples.iter().sum::<f32>() / samples.len() as f32
        };
        let p99_ms = if samples.is_empty() {
            0.0f32
        } else {
            let mut sorted = samples.clone();
            sorted.sort_by(f32::total_cmp);
            let idx = ((sorted.len() as f32 * 0.99).ceil() as usize)
                .saturating_sub(1)
                .min(sorted.len() - 1);
            sorted[idx]
        };
        let fps = if avg_ms > 1e-4 {
            1000.0 / avg_ms
        } else {
            self.settings_drawer.last_fps
        };

        let default_tel = RenderTelemetry::default();
        let tel = render_tel.unwrap_or(&default_tel);
        let acoustic = self.audio.acoustic_telemetry();
        let p = acoustic.last_params;
        let payload = serde_json::json!({
            "t": "native_telemetry",
            "fps": fps,
            "avgFrameMs": avg_ms,
            "p99FrameMs": p99_ms,
            "frameHistoryMs": samples,
            "frameTimesMs": samples,
            "gpu": gpu_info.adapter_name,
            "backend": gpu_info.backend,
            "deviceType": gpu_info.device_type,
            "drawCalls": tel.draw_calls,
            "spriteInstances": tel.sprite_instances,
            "uploadedTextures": tel.uploaded_textures,
            "activePlanes": tel.active_planes,
            "gpuParticlesActive": tel.gpu_particles_active,
            "radianceCascadesEnabled": tel.radiance_cascades_enabled,
            "radianceCascadesMs": tel.radiance_cascades_ms,
            "megaAtlas": {
                "activeLayers": tel.mega_atlas.active_layers,
                "maxLayers": tel.mega_atlas.max_layers,
                "entries": tel.mega_atlas.entries,
                "utilization": tel.mega_atlas.utilization,
                "evictions": tel.mega_atlas.evictions,
            },
            "acoustic": {
                "inVacuum": p.in_vacuum,
                "listenerInVacuum": acoustic.listener_in_vacuum,
                "wallsOccluded": p.walls_occluded,
                "lowpassCutoffHz": p.lowpass_cutoff_hz,
                "reverbMix": p.reverb_mix,
                "vacuumAttenuation": p.vacuum_attenuation,
                "pan": p.pan,
                "occludedCuesTotal": acoustic.occluded_cues_total,
                "spatialCuesTotal": acoustic.spatial_cues_total,
            },
        });
        bridge.send_telemetry(&payload);
    }

    fn init_web_launcher_if_needed(&mut self) {
        if self.web_launcher.initialized {
            return;
        }
        self.web_launcher.initialized = true;
        let _ = self.web_launcher.ensure_local_identity(self.is_automated_run());
        let dir = self.web_launcher.local_dir.clone();
        self.web_launcher.scan_dir(dir);
        self.web_launcher.detected_workspaces = detect_local_workspaces();
        if self.config.studio_workspace.trim().is_empty() {
            if let Some(first) = self.web_launcher.detected_workspaces.first() {
                self.config.studio_workspace = first.path.clone();
            }
        }
        if !self.is_automated_run() {
            self.refresh_directory_async(None);
            self.refresh_hub_auth_config_async();
            self.refresh_studio_async(false);
            if !self.updater_auto_checked && !self.launch_opts.is_game_window_mode() {
                self.trigger_update_check(true);
            }
        }
        self.web_launcher.dirty = true;
    }

    fn refresh_hub_auth_config_async(&mut self) {
        let origins = derive_hub_api_origins(&self.config.directory_mirrors);
        let tx = self.web_launcher.bg_tx.clone();
        self.rt.spawn_blocking(move || {
            let result = HttpClient::new().hub_auth_config(&origins);
            let _ = tx.send(WebLauncherBgMsg::HubAuthConfigLoaded { result });
        });
    }

    fn refresh_directory_async(&mut self, preferred: Option<&str>) {
        let (request, mirrors) = self.web_launcher.begin_directory_refresh(
            &self.config.directory_mirrors,
            preferred,
        );
        let tx = self.web_launcher.bg_tx.clone();
        self.rt.spawn_blocking(move || {
            let result = fetch_directory_with_fallback(&mirrors);
            let _ = tx.send(WebLauncherBgMsg::Directory { request, result });
        });
    }

    fn probe_server_async(&mut self, address: String) {
        let trimmed = address.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        let request = self.web_launcher.begin_probe(&trimmed);
        match parse_address(&trimmed) {
            Ok(ParsedAddress::Dmrun(ep)) => {
                let tx = self.web_launcher.bg_tx.clone();
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let status_res = http.fetch_status(&ep);
                    let auth_cfg = http.fetch_auth_config(&ep).ok();
                    let byond = auth_cfg
                        .as_ref()
                        .filter(|a| a.byond_native_enabled)
                        .and_then(|a| a.byond_port)
                        .and_then(|port| {
                            let host = url::Url::parse(&ep.http_base)
                                .ok()
                                .and_then(|u| u.host_str().map(str::to_string))?;
                            probe_byond_status(&host, port, Duration::from_secs(3)).ok()
                        });
                    let probe = match status_res {
                        Ok((status, rtt)) => WebServerProbe {
                            online: true,
                            rtt_ms: Some(rtt.as_secs_f32() * 1000.0),
                            error: None,
                            status: Some(status),
                            auth_config: auth_cfg,
                            byond,
                        },
                        Err(err) => WebServerProbe {
                            online: false,
                            rtt_ms: None,
                            error: Some(err),
                            status: None,
                            auth_config: auth_cfg,
                            byond,
                        },
                    };
                    let _ = tx.send(WebLauncherBgMsg::ServerProbe {
                        request,
                        address: trimmed,
                        probe,
                    });
                });
            }
            Ok(ParsedAddress::Byond { host, port, .. }) => {
                let tx = self.web_launcher.bg_tx.clone();
                self.rt.spawn_blocking(move || {
                    let probe = match probe_byond_status(&host, port, Duration::from_secs(3)) {
                        Ok(info) => WebServerProbe {
                            online: true,
                            rtt_ms: Some(info.rtt_ms as f32),
                            error: None,
                            status: None,
                            auth_config: None,
                            byond: Some(info),
                        },
                        Err(err) => WebServerProbe {
                            online: false,
                            rtt_ms: None,
                            error: Some(err),
                            status: None,
                            auth_config: None,
                            byond: None,
                        },
                    };
                    let _ = tx.send(WebLauncherBgMsg::ServerProbe {
                        request,
                        address: trimmed,
                        probe,
                    });
                });
            }
            Err(err) => {
                self.web_launcher.finish_probe(
                    trimmed,
                    request,
                    WebServerProbe {
                        online: false,
                        rtt_ms: None,
                        error: Some(err),
                        status: None,
                        auth_config: None,
                        byond: None,
                    },
                );
            }
        }
    }

    fn refresh_studio_async(&mut self, remote: bool) {
        self.web_launcher.detected_workspaces = detect_local_workspaces();
        let ws = self.resolve_studio_workspace("");
        let tx = self.web_launcher.bg_tx.clone();
        self.rt.spawn_blocking(move || {
            let counts = scan_workspace_assets(&ws);
            let _ = tx.send(WebLauncherBgMsg::WorkspaceAssets(counts));
        });

        self.web_launcher.studio_remote_mode = remote;
        let target = if remote {
            let url = self.config.studio_remote_url.trim().to_string();
            if url.is_empty() {
                None
            } else {
                Some((url, self.config.studio_remote_token.trim().to_string()))
            }
        } else {
            self.studio_bridge
                .lock()
                .endpoint()
                .map(|ep| (ep.base_url.clone(), ep.token.clone()))
        };

        if let Some((base_url, token)) = target {
            self.web_launcher.studio_fleet_loading = true;
            self.web_launcher.studio_fleet_error = None;
            let tx2 = self.web_launcher.bg_tx.clone();
            self.rt.spawn_blocking(move || {
                let result = probe_studio_instances(&base_url, &token);
                let _ = tx2.send(WebLauncherBgMsg::StudioInstances { remote, result });
            });
        } else {
            self.web_launcher.studio_fleet_loading = false;
            self.web_launcher.studio_fleet_error = None;
            self.web_launcher.studio_instances.clear();
        }
        self.web_launcher.dirty = true;
    }

    fn push_launcher_state(&mut self) {
        let Some(bridge) = self.ui_bridge.as_ref() else {
            return;
        };
        let is_zh = UiLocale::from_code(&self.config.locale).is_zh();
        let servers_json = self.web_launcher.directory_servers_json();
        let mirrors_json: Vec<serde_json::Value> = self
            .web_launcher
            .discovered_mirrors
            .iter()
            .map(|m| {
                serde_json::json!({
                    "url": m.url,
                    "operator": m.operator,
                    "region": m.region,
                    "lastVerifiedMs": m.last_verified_ms,
                })
            })
            .collect();

        let mut probes_map = serde_json::Map::new();
        for (addr, probe) in &self.web_launcher.probes {
            let auth_cfg = probe.auth_config.as_ref().map(|a| {
                let sso = a.sso.as_ref().map(|s| {
                    serde_json::json!({
                        "enabled": s.enabled,
                        "providerId": s.provider_id,
                        "domain": s.domain,
                        "entryUrl": s.entry_url,
                        "loginUrl": s.login_url,
                        "label": s.label,
                        "labelEn": s.label_en,
                    })
                });
                let passport_hub = a.passport_hub.as_ref().map(|p| {
                    serde_json::json!({
                        "enabled": p.enabled,
                        "issuer": p.issuer,
                        "url": p.url,
                    })
                });
                serde_json::json!({
                    "mode": a.mode,
                    "pubkeyAuth": a.pubkey_auth,
                    "allowGuest": a.allow_guest,
                    "mailEnabled": a.mail_enabled,
                    "mailAvailable": a.mail_available,
                    "byondNativeEnabled": a.byond_native_enabled,
                    "byondPort": a.byond_port,
                    "sso": sso,
                    "passportHub": passport_hub,
                })
            });
            let byond = probe.byond.as_ref().map(|b| {
                serde_json::json!({
                    "version": b.version,
                    "players": b.players,
                    "mode": b.mode,
                    "rttMs": b.rtt_ms,
                })
            });
            let mut obj = serde_json::json!({
                "online": probe.online,
                "rttMs": probe.rtt_ms,
                "error": probe.error,
                "authConfig": auth_cfg,
                "byond": byond,
            });
            probe.append_status(&mut obj);
            let trimmed = addr.trim_end_matches('/');
            if !trimmed.is_empty() && trimmed != addr.as_str() {
                probes_map.insert(trimmed.to_string(), obj.clone());
            }
            probes_map.insert(addr.clone(), obj);
        }

        let mut sessions_map = serde_json::Map::new();
        for (base, tok) in &self.config.session_tokens {
            if !tok.trim().is_empty() {
                sessions_map.insert(base.clone(), serde_json::Value::Bool(true));
                let trimmed = base.trim_end_matches('/');
                if !trimmed.is_empty() && trimmed != base.as_str() {
                    sessions_map.insert(trimmed.to_string(), serde_json::Value::Bool(true));
                }
            }
        }

        let sso_pending = self
            .web_launcher
            .sso
            .as_ref()
            .map(|(addr, provider_id, _)| {
                serde_json::json!({
                    "address": addr,
                    "providerId": provider_id,
                })
            });

        let hub_account = self
            .config
            .hub_passport
            .as_deref()
            .and_then(decode_hub_passport_summary)
            .map(|s| {
                serde_json::json!({
                    "sub": s.sub,
                    "key": s.key,
                    "ckey": s.ckey,
                    "email": s.email,
                    "emailVerified": s.email_verified,
                    "byondCkey": s.byond_ckey,
                    "byondDisplayKey": s.byond_display_key,
                    "byondVerified": s.byond_verified,
                    "hasDmrunAccount": s.has_dmrun_account,
                    "exp": s.exp,
                })
            });

        let hub_byond_pending = self.web_launcher.hub_byond_pending.as_ref().map(|p| {
            serde_json::json!({
                "sessionId": p.session_id,
                "mode": p.mode,
                "byondUrl": p.byond_url,
                "hubOrigin": p.hub_origin,
                "address": p.target_address,
            })
        });

        let hub_external_providers: Vec<serde_json::Value> = self
            .web_launcher
            .hub_external_providers
            .iter()
            .map(|p| {
                serde_json::json!({
                    "id": p.id,
                    "label": p.label,
                    "labelEn": p.label_en,
                    "protocol": p.protocol,
                    "iconUrl": p.icon_url,
                })
            })
            .collect();

        let hub_external_pending = self.web_launcher.hub_external_pending.as_ref().map(|p| {
            serde_json::json!({
                "sessionId": p.session_id,
                "providerId": p.provider_id,
                "mode": p.mode,
                "authorizeUrl": p.authorize_url,
                "hubOrigin": p.hub_origin,
                "address": p.target_address,
            })
        });

        let sso_domains: Vec<serde_json::Value> = self
            .config
            .sso_domain_sessions
            .values()
            .map(|d| {
                serde_json::json!({
                    "domainKey": d.domain_key,
                    "providerId": d.provider_id,
                    "label": d.label,
                    "labelEn": d.label_en,
                    "key": d.key,
                    "ckey": d.ckey,
                    "lastVerifiedAt": d.last_verified_at,
                    "stations": d.stations,
                })
            })
            .collect();

        let local_entries: Vec<serde_json::Value> = self
            .web_launcher
            .local_entries
            .iter()
            .map(|(name, path, is_dir)| {
                serde_json::json!({
                    "name": name,
                    "path": path,
                    "isDir": is_dir,
                })
            })
            .collect();
        let running_dme = self.web_launcher.running_dme.as_ref().map(|r| {
            serde_json::json!({
                "path": r.path,
                "httpUrl": r.http_url,
                "pid": r.pid,
            })
        });

        let studio_avail = probe_studio_availability();
        let detected_ws: Vec<serde_json::Value> = self
            .web_launcher
            .detected_workspaces
            .iter()
            .map(|w| {
                serde_json::json!({
                    "label": w.label,
                    "path": w.path,
                    "hasDme": w.has_dme,
                })
            })
            .collect();
        let instances_json: Vec<serde_json::Value> = self
            .web_launcher
            .studio_instances
            .iter()
            .map(|i| {
                serde_json::json!({
                    "id": i.id,
                    "name": i.name,
                    "state": i.state,
                    "online": i.online,
                    "branch": i.branch,
                    "commit": i.commit,
                    "players": i.players,
                    "httpPort": i.http_port,
                    "connectUrl": i.connect_url,
                    "pendingDeploy": i.pending_deploy,
                    "activeTestMerges": i.active_test_merges,
                })
            })
            .collect();

        let mut payload = serde_json::json!({
            "t": "launcher_state",
            "version": env!("CARGO_PKG_VERSION"),
            "presetBrand": {
                "name": self.config.preset_brand.name,
                "tagline": self.config.preset_brand.tagline,
                "heroBanner": self.config.preset_brand.hero_banner,
            },
            "favorites": self.config.favorites,
            "recentAddresses": self.config.recent_addresses,
            "directory": {
                "loading": self.web_launcher.directory_loading,
                "activeMirror": self.web_launcher.directory_active_mirror,
                "error": self.web_launcher.directory_error,
                "servers": servers_json,
                "discoveredMirrors": mirrors_json,
            },
            "probes": probes_map,
            "sessions": sessions_map,
            "ssoPending": sso_pending,
            "ssoDomains": sso_domains,
            "hubAccount": hub_account,
            "hubByondPending": hub_byond_pending,
            "hubExternalProviders": hub_external_providers,
            "hubExternalPending": hub_external_pending,
            "localIdentityFingerprint": self.web_launcher.local_identity.as_ref().map(|id| id.fingerprint()),
            "local": {
                "dir": self.web_launcher.local_dir.display().to_string(),
                "entries": local_entries,
                "error": self.web_launcher.local_error,
                "runningDme": running_dme,
            },
            "studio": {
                "workspace": self.config.studio_workspace,
                "remoteUrl": self.config.studio_remote_url,
                "remoteTokenSet": !self.config.studio_remote_token.trim().is_empty(),
                "detectedWorkspaces": detected_ws,
                "assetCounts": {
                    "dmi": self.web_launcher.workspace_assets.dmi_files,
                    "dmm": self.web_launcher.workspace_assets.dmm_files,
                    "dme": self.web_launcher.workspace_assets.dme_files,
                    "gags": self.web_launcher.workspace_assets.gags_json_files,
                    "truncated": self.web_launcher.workspace_assets.truncated,
                },
                "ready": studio_avail.ready,
                "engineAvailable": studio_avail.engine_ready,
                "enginePath": studio_avail.engine_path,
                "studioDistAvailable": studio_avail.web_ready,
                "webDir": studio_avail.web_dir,
                "availabilityMessage": studio_avail.friendly_error(is_zh),
                "vscodeExtPath": discover_vscode_extension_path().map(|p| p.display().to_string()),
                "fleet": {
                    "remote": self.web_launcher.studio_remote_mode,
                    "loading": self.web_launcher.studio_fleet_loading,
                    "error": self.web_launcher.studio_fleet_error,
                    "instances": instances_json,
                },
            },
        });
        if let Some((target, path, seq)) = self.web_launcher.last_picked_path.as_ref() {
            if let Some(obj) = payload.as_object_mut() {
                obj.insert(
                    "pickedPath".to_string(),
                    serde_json::json!({
                        "target": target,
                        "path": path,
                        "seq": seq,
                    }),
                );
            }
        }
        if let Some(tab) = self.initial_launcher_tab.clone() {
            if let Some(obj) = payload.as_object_mut() {
                obj.insert("initialTab".to_string(), serde_json::Value::String(tab));
            }
            if bridge.is_shell_ready() {
                self.initial_launcher_tab = None;
            }
        }
        bridge.send_launcher_state(&payload);
        self.web_launcher.dirty = false;
    }

    fn poll_web_launcher_bg(&mut self) {
        self.web_launcher.poll_running_dme();

        if let Some(quit_at) = self.updater_quit_at {
            if Instant::now() >= quit_at {
                self.updater_quit_at = None;
                self.updater_exiting = true;
                self.pending_quit = true;
            }
        }

        // Fallback trigger for `dmrun://studio` deep links in legacy winit mode without UiBridge.
        if self.ui_bridge.is_none() && !self.is_automated_run() {
            if let Some(persona) = self.pending_studio_deep_link.take() {
                let ws = self.config.studio_workspace.clone();
                self.handle_open_studio(persona, ws, String::new(), String::new(), true);
            }
        }

        // Poll pending desktop SSO callback listener.
        let sso_callback = if let Some((_, _, listener)) = self.web_launcher.sso.as_ref() {
            match listener.receiver.try_recv() {
                Ok(cb) => Some(Ok(cb)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err(())),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
            }
        } else {
            None
        };
        if let Some(res) = sso_callback {
            let (addr, provider_id, _) = self.web_launcher.sso.take().expect("sso checked");
            let locale = UiLocale::from_code(&self.config.locale);
            match res {
                Ok(cb) => {
                    // Plan A: Hub External Community SSO callback delivering a global `dmrp1.*` Passport!
                    let passport_candidate = cb
                        .passport
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| s.starts_with("dmrp1."))
                        .or_else(|| {
                            (cb.kind.as_deref() == Some("hub_passport"))
                                .then_some(cb.token.trim())
                                .filter(|s| s.starts_with("dmrp1."))
                        })
                        .map(str::to_string);
                    if let Some(passport_trimmed) = passport_candidate {
                        self.web_launcher.cancel_hub_external_pending();
                        let decoded = decode_hub_passport_summary(&passport_trimmed);
                        let key_trimmed = decoded
                            .as_ref()
                            .map(|d| d.key.clone())
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| cb.key.trim().to_string());
                        let _ = self.mutate_config_persisted(|cfg| {
                            cfg.hub_passport = Some(passport_trimmed.clone());
                            if !key_trimmed.is_empty()
                                && (cfg.player_name.trim().is_empty()
                                    || cfg.player_name.trim().eq_ignore_ascii_case("Spaceman"))
                            {
                                cfg.player_name = key_trimmed.clone();
                            }
                        });
                        let ok_msg = format!(
                            "{} {}",
                            locale.tr("DMRun 全局通行证登录成功：", "Signed in to DMRun Passport as:"),
                            if !key_trimmed.is_empty() {
                                key_trimmed.as_str()
                            } else {
                                self.config.player_name.as_str()
                            }
                        );
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&addr, &ok_msg, false, None);
                        }
                        self.emit_toast(ok_msg, ToastSeverity::Success, 4.0);
                        self.push_settings_state();
                        self.web_launcher.dirty = true;
                        self.push_launcher_state();

                        let exchange_target = if !addr.trim().is_empty() {
                            addr.trim().to_string()
                        } else if let Some(pending) = self.pending_launch.as_ref() {
                            pending.http_base.clone()
                        } else {
                            String::new()
                        };
                        if !exchange_target.is_empty() {
                            if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(&exchange_target) {
                                let explicitly_disabled = self
                                    .lookup_server_probe(&exchange_target, &ep.http_base)
                                    .and_then(|p| p.auth_config.as_ref())
                                    .is_some_and(|a| {
                                        !a.passport_hub.as_ref().is_some_and(|ph| ph.enabled)
                                    });
                                if !explicitly_disabled {
                                    let tx = self.web_launcher.bg_tx.clone();
                                    let addr_clone = exchange_target;
                                    let passport_clone = passport_trimmed.clone();
                                    self.rt.spawn_blocking(move || {
                                        let http = HttpClient::new();
                                        let res = http
                                            .auth_passport_exchange(&ep, &passport_clone)
                                            .map(|s| (s.key, s.session_token));
                                        let _ = tx.send(WebLauncherBgMsg::HubPassportExchanged {
                                            address: addr_clone,
                                            result: res,
                                        });
                                    });
                                }
                            }
                        }
                        self.web_launcher.dirty = true;
                    } else {
                        let raw_base = if !cb.server_address.trim().is_empty() {
                        cb.server_address.trim()
                    } else {
                        addr.trim()
                    };
                    let base = match parse_address(raw_base) {
                        Ok(ParsedAddress::Dmrun(ep)) => ep.http_base,
                        _ => raw_base.to_string(),
                    };
                    let token = cb.token.trim().to_string();
                    let key = cb.key.trim().to_string();
                    let ckey = cb.ckey.trim().to_string();
                    // Plan B: Record verified Community SSO domain session so sibling servers
                    // under the same SSO provider/origin can auto-reuse without popping up login.
                    let domain_meta =
                        self.resolve_sso_domain_for_server(&addr, &base, &provider_id);
                    let norm_station = normalize_http_base_key(&base);
                    let verified_now = now_unix_secs();
                    let _ = self.mutate_config_persisted(|cfg| {
                        if !token.is_empty() {
                            cfg.session_tokens.insert(base.clone(), token.clone());
                        }
                        if !key.is_empty() {
                            cfg.player_name = key.clone();
                        }
                        if !token.is_empty() {
                            if let Some((domain_key, pid, label, label_en)) = domain_meta {
                                let entry = cfg
                                    .sso_domain_sessions
                                    .entry(domain_key.clone())
                                    .or_insert_with(|| SsoDomainSession {
                                        domain_key: domain_key.clone(),
                                        provider_id: pid.clone(),
                                        label: label.clone(),
                                        label_en: label_en.clone(),
                                        key: String::new(),
                                        ckey: String::new(),
                                        last_verified_at: verified_now,
                                        stations: Vec::new(),
                                    });
                                entry.provider_id = pid;
                                if !label.is_empty() {
                                    entry.label = label;
                                }
                                if label_en.is_some() {
                                    entry.label_en = label_en;
                                }
                                if !key.is_empty() {
                                    entry.key = key.clone();
                                }
                                if !ckey.is_empty() {
                                    entry.ckey = ckey.clone();
                                }
                                entry.last_verified_at = verified_now;
                                if !norm_station.is_empty()
                                    && !entry
                                        .stations
                                        .iter()
                                        .any(|s| s.eq_ignore_ascii_case(&norm_station))
                                {
                                    entry.stations.push(norm_station.clone());
                                }
                            }
                        }
                    });
                    let msg = format!(
                        "{} {}",
                        locale.tr("登录成功：", "Signed in as:"),
                        self.config.player_name
                    );
                    self.push_settings_state();
                    self.web_launcher.dirty = true;
                    self.push_launcher_state();
                    let effective_player = if !key.is_empty() {
                        key.clone()
                    } else {
                        self.config.player_name.clone()
                    };
                    let resumed = !token.is_empty()
                        && self.complete_pending_launch_if_matching(
                            &base,
                            &effective_player,
                            &token,
                            &msg,
                        );
                    if !resumed {
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            if !token.is_empty() {
                                bridge.send_launcher_auth_success_close(&addr, &msg);
                            } else {
                                bridge.send_launcher_auth_feedback(&addr, &msg, false, None);
                            }
                        }
                        self.toasts.push(msg, ToastSeverity::Success, 4.0);
                    }
                    }
                }
                Err(()) => {
                    let msg = locale
                        .tr(
                            "浏览器登录回调已超时或取消。",
                            "Browser sign-in timed out or was cancelled.",
                        )
                        .to_string();
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_launcher_auth_feedback(&addr, &msg, true, None);
                    }
                }
            }
            self.web_launcher.dirty = true;
        }

        while let Ok(msg) = self.web_launcher.bg_rx.try_recv() {
            let locale = UiLocale::from_code(&self.config.locale);
            match msg {
                WebLauncherBgMsg::Directory { request, result } => {
                    self.web_launcher.finish_directory_refresh(request, result);
                }
                WebLauncherBgMsg::ServerProbe {
                    request,
                    address,
                    probe,
                } => self.web_launcher.finish_probe(address, request, probe),
                WebLauncherBgMsg::LaunchPreflight {
                    address,
                    http_base,
                    player_name,
                    title,
                    auth_config,
                    reachable,
                } => {
                    let norm_key = normalize_http_base_key(&http_base);
                    if self
                        .launch_preflight_in_flight
                        .as_ref()
                        .is_some_and(|(k, _)| k == &norm_key)
                    {
                        self.launch_preflight_in_flight = None;
                    }
                    let is_loopback_probe = is_loopback_http_url(&http_base);
                    if let Some(existing) = self.web_launcher.probes.get_mut(&http_base) {
                        if is_loopback_probe {
                            existing.online = reachable;
                            existing.auth_config = auth_config;
                            self.web_launcher.dirty = true;
                        } else if existing.auth_config.is_none() && auth_config.is_some() {
                            existing.auth_config = auth_config;
                            self.web_launcher.dirty = true;
                        }
                    } else {
                        self.web_launcher.probes.insert(
                            http_base.clone(),
                            WebServerProbe {
                                online: reachable,
                                rtt_ms: None,
                                error: None,
                                status: None,
                                auth_config,
                                byond: None,
                            },
                        );
                        self.web_launcher.dirty = true;
                    }
                    if self.web_launcher.dirty {
                        self.push_launcher_state();
                    }
                    self.launch_game_with_hub_passport_inner(
                        &address,
                        player_name.as_deref(),
                        None,
                        title.as_deref(),
                        false,
                    );
                }
                WebLauncherBgMsg::PathPicked {
                    target,
                    port,
                    lenient,
                    result,
                } => match result {
                    Ok(None) => {}
                    Err(err) => {
                        self.emit_toast(err, ToastSeverity::Warning, 5.0);
                    }
                    Ok(Some(picked_path)) => {
                        let picked_str = picked_path.display().to_string();
                        self.web_launcher.picked_path_seq =
                            self.web_launcher.picked_path_seq.wrapping_add(1).max(1);
                        let seq = self.web_launcher.picked_path_seq;
                        match target.as_str() {
                            "studio_workspace" => {
                                let ws_clone = picked_str.clone();
                                let _ = self.mutate_config_persisted(|cfg| {
                                    cfg.studio_workspace = ws_clone;
                                });
                                self.web_launcher.last_picked_path =
                                    Some((target, picked_str, seq));
                                self.refresh_studio_async(false);
                                self.push_launcher_state();
                            }
                            "local_dir" => {
                                self.web_launcher.scan_dir(picked_path);
                                self.web_launcher.last_picked_path =
                                    Some((target, picked_str, seq));
                                self.push_launcher_state();
                            }
                            "local_dme" => {
                                if let Some(parent) = picked_path.parent() {
                                    self.web_launcher.scan_dir(parent.to_path_buf());
                                }
                                self.web_launcher.last_picked_path =
                                    Some((target, picked_str.clone(), seq));
                                self.start_local_dme(&picked_str, port, lenient, &[]);
                                self.push_launcher_state();
                            }
                            _ => {}
                        }
                    }
                },
                WebLauncherBgMsg::AuthDone { address, result } => match result {
                    Ok((key, token)) => {
                        let ep_base = parse_address(&address).ok().and_then(|p| match p {
                            ParsedAddress::Dmrun(ep) => Some(ep.http_base),
                            _ => None,
                        });
                        let token_trimmed = token.trim().to_string();
                        let key_trimmed = key.trim().to_string();
                        let _ = self.mutate_config_persisted(|cfg| {
                            if let Some(base) = ep_base.as_ref() {
                                if !token_trimmed.is_empty() {
                                    cfg.session_tokens
                                        .insert(base.clone(), token_trimmed.clone());
                                }
                            }
                            if !key_trimmed.is_empty() {
                                cfg.player_name = key_trimmed.clone();
                            }
                        });
                        let ok_msg = format!(
                            "{} {}",
                            locale.tr("认证成功：", "Authenticated as:"),
                            self.config.player_name
                        );
                        self.push_settings_state();
                        self.web_launcher.dirty = true;
                        self.push_launcher_state();
                        let auth_base = ep_base.as_deref().unwrap_or(&address);
                        let effective_player = if !key_trimmed.is_empty() {
                            key_trimmed.clone()
                        } else {
                            self.config.player_name.clone()
                        };
                        let resumed = !token_trimmed.is_empty()
                            && self.complete_pending_launch_if_matching(
                                auth_base,
                                &effective_player,
                                &token_trimmed,
                                &ok_msg,
                            );
                        if !resumed {
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                if !token_trimmed.is_empty() {
                                    bridge.send_launcher_auth_success_close(&address, &ok_msg);
                                } else {
                                    bridge.send_launcher_auth_feedback(
                                        &address, &ok_msg, false, None,
                                    );
                                }
                            }
                            self.toasts.push(ok_msg, ToastSeverity::Success, 4.0);
                        }
                    }
                    Err(err) => {
                        let nice = crate::ui::launcher::localize_launcher_auth_error(locale, &err);
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &nice, true, None);
                        }
                        self.emit_toast(nice, ToastSeverity::Error, 5.0);
                    }
                },
                WebLauncherBgMsg::CodeSent { address, result } => match result {
                    Ok(()) => {
                        let msg = locale
                            .tr("验证码已发送至邮箱。", "Verification code sent to your email.")
                            .to_string();
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &msg, false, Some(60));
                        }
                        self.emit_toast(msg, ToastSeverity::Success, 4.0);
                    }
                    Err(err) => {
                        let nice = crate::ui::launcher::localize_launcher_auth_error(locale, &err);
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &nice, true, None);
                        }
                        self.emit_toast(nice, ToastSeverity::Error, 5.0);
                    }
                },
                WebLauncherBgMsg::PasswordReset { address, result } => match result {
                    Ok(()) => {
                        let msg = locale
                            .tr("密码已重置，请使用新密码登录。", "Password reset; you can sign in now.")
                            .to_string();
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &msg, false, None);
                        }
                        self.emit_toast(msg, ToastSeverity::Success, 4.0);
                    }
                    Err(err) => {
                        let nice = crate::ui::launcher::localize_launcher_auth_error(locale, &err);
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &nice, true, None);
                        }
                        self.emit_toast(nice, ToastSeverity::Error, 5.0);
                    }
                },
                WebLauncherBgMsg::HubByondStarted {
                    target_address,
                    cancel,
                    result,
                } => {
                    if cancel.load(Ordering::SeqCst) {
                        continue;
                    }
                    if self
                        .web_launcher
                        .hub_byond_starting_cancel
                        .as_ref()
                        .is_some_and(|c| Arc::ptr_eq(c, &cancel))
                    {
                        self.web_launcher.hub_byond_starting_cancel = None;
                    }
                    match result {
                        Ok(started) => {
                            if !self.is_automated_run() {
                                if let Err(err) = Self::open_external_url(&started.byond_url) {
                                    tracing::warn!(
                                        "open_external_url({}) failed: {err}",
                                        started.byond_url
                                    );
                                }
                            }
                            self.web_launcher.hub_byond_pending = Some(HubByondPendingState {
                                hub_origin: started.hub_origin,
                                session_id: started.session_id,
                                mode: started.mode,
                                byond_url: started.byond_url,
                                target_address: target_address.clone(),
                                cancel,
                            });
                            let msg = locale
                                .tr(
                                    "已唤起 BYOND DreamSeeker，请在客户端中完成验证…",
                                    "Launched BYOND DreamSeeker; waiting for verification...",
                                )
                                .to_string();
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.send_launcher_auth_feedback(
                                    &target_address,
                                    &msg,
                                    false,
                                    None,
                                );
                            }
                            self.emit_toast(msg, ToastSeverity::Info, 5.0);
                            self.web_launcher.dirty = true;
                            self.push_launcher_state();
                        }
                        Err(err) => {
                            let nice = localize_auth_error(locale, &err);
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.send_launcher_auth_feedback(
                                    &target_address,
                                    &nice,
                                    true,
                                    None,
                                );
                            }
                            self.emit_toast(nice, ToastSeverity::Error, 5.0);
                            self.web_launcher.dirty = true;
                            self.push_launcher_state();
                        }
                    }
                }
                WebLauncherBgMsg::HubAuthConfigLoaded { result } => {
                    if let Ok(cfg) = result {
                        if self.web_launcher.hub_external_providers != cfg.external_providers {
                            self.web_launcher.hub_external_providers = cfg.external_providers;
                            self.web_launcher.dirty = true;
                        }
                    }
                }
                WebLauncherBgMsg::HubExternalStarted {
                    target_address,
                    provider_id,
                    cancel,
                    result,
                } => {
                    if cancel.load(Ordering::SeqCst) {
                        continue;
                    }
                    if self
                        .web_launcher
                        .hub_external_starting_cancel
                        .as_ref()
                        .is_some_and(|c| Arc::ptr_eq(c, &cancel))
                    {
                        self.web_launcher.hub_external_starting_cancel = None;
                    }
                    match result {
                        Ok(started) => {
                            if !self.is_automated_run() {
                                Self::open_url_in_os_browser(&started.authorize_url);
                            }
                            self.web_launcher.hub_external_pending = Some(HubExternalPendingState {
                                hub_origin: started.hub_origin,
                                session_id: started.session_id,
                                provider_id: started.provider_id,
                                mode: started.mode,
                                authorize_url: started.authorize_url,
                                target_address: target_address.clone(),
                                cancel,
                            });
                            let msg = locale
                                .tr(
                                    "已在浏览器打开社区通行证认证页，完成后将自动签发 DMRun 全局通行证…",
                                    "Opened community sign-in page in browser; waiting for DMRun Passport...",
                                )
                                .to_string();
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.send_launcher_auth_feedback(
                                    &target_address,
                                    &msg,
                                    false,
                                    None,
                                );
                            }
                            self.emit_toast(msg, ToastSeverity::Info, 5.0);
                            self.web_launcher.dirty = true;
                            self.push_launcher_state();
                        }
                        Err(err) => {
                            if let Some((_, pid, mut listener)) = self.web_launcher.sso.take() {
                                if pid == format!("hub_ext:{provider_id}") {
                                    listener.cancel();
                                } else {
                                    self.web_launcher.sso = Some((target_address.clone(), pid, listener));
                                }
                            }
                            let nice = localize_auth_error(locale, &err);
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.send_launcher_auth_feedback(
                                    &target_address,
                                    &nice,
                                    true,
                                    None,
                                );
                            }
                            self.emit_toast(nice, ToastSeverity::Error, 5.0);
                            self.web_launcher.dirty = true;
                            self.push_launcher_state();
                        }
                    }
                }
                WebLauncherBgMsg::PassportSilentReauth {
                    ep,
                    address,
                    player_name,
                    title,
                    friendly_err,
                    result,
                } => match result {
                    Ok((key, token)) if !token.trim().is_empty() => {
                        let tok = token.trim().to_string();
                        let k = key.trim().to_string();
                        let base_key = ep.http_base.clone();
                        let _ = self.mutate_config_persisted(|cfg| {
                            cfg.session_tokens.insert(base_key.clone(), tok.clone());
                            if !k.is_empty() {
                                cfg.player_name = k.clone();
                            }
                        });
                        let effective_player = if !k.is_empty() {
                            k
                        } else {
                            player_name
                                .filter(|p| !p.trim().is_empty())
                                .unwrap_or_else(|| self.config.player_name.clone())
                        };
                        let resolved_title = title
                            .filter(|t| !t.trim().is_empty())
                            .unwrap_or_else(|| ep.display_host.clone());
                        let msg = locale.tr(
                            "已使用 DMRun 全局通行证自动续期会话，正在重连…",
                            "Session renewed automatically via DMRun Passport — reconnecting...",
                        );
                        self.toasts.push(msg.to_string(), ToastSeverity::Success, 3.5);
                        self.connect(ep, effective_player, Some(tok), resolved_title);
                    }
                    _ => {
                        let station_label = title
                            .clone()
                            .filter(|t| !t.trim().is_empty())
                            .unwrap_or_else(|| ep.display_host.clone());
                        self.pending_launch = Some(PendingLaunch {
                            address,
                            http_base: ep.http_base.clone(),
                            player_name,
                            title: Some(station_label.clone()),
                            in_place: true,
                        });
                        self.disconnect();
                        if self.lookup_server_probe(&ep.http_base, &ep.http_base).is_none() {
                            self.probe_server_async(ep.http_base.clone());
                        }
                        self.prompt_launcher_login(
                            &ep.http_base,
                            &station_label,
                            &friendly_err,
                            true,
                        );
                    }
                },
                WebLauncherBgMsg::HubPassportDone {
                    action,
                    target_address,
                    session_id,
                    result,
                } => {
                    if let Some(sid) = session_id.as_deref() {
                        let matches_byond = self
                            .web_launcher
                            .hub_byond_pending
                            .as_ref()
                            .is_some_and(|p| p.session_id == sid);
                        let matches_external = self
                            .web_launcher
                            .hub_external_pending
                            .as_ref()
                            .is_some_and(|p| p.session_id == sid);
                        if !matches_byond && !matches_external {
                            continue;
                        }
                        if matches_byond {
                            self.web_launcher.hub_byond_pending = None;
                        }
                        if matches_external {
                            self.web_launcher.hub_external_pending = None;
                            if let Some((_, pid, mut listener)) = self.web_launcher.sso.take() {
                                if pid.starts_with("hub_ext:") {
                                    listener.cancel();
                                } else {
                                    self.web_launcher.sso = Some((target_address.clone(), pid, listener));
                                }
                            }
                        }
                    } else if result.is_ok() {
                        self.web_launcher.cancel_hub_byond_pending();
                        self.web_launcher.cancel_hub_external_pending();
                    }
                    match result {
                        Ok(res) => {
                            let passport_trimmed = res.passport.trim().to_string();
                            let key_trimmed = res.key.trim().to_string();
                            let _ = self.mutate_config_persisted(|cfg| {
                                if !passport_trimmed.is_empty() {
                                    cfg.hub_passport = Some(passport_trimmed.clone());
                                }
                                if !key_trimmed.is_empty()
                                    && (cfg.player_name.trim().is_empty()
                                        || cfg.player_name.trim().eq_ignore_ascii_case("Spaceman"))
                                {
                                    cfg.player_name = key_trimmed.clone();
                                }
                            });
                            let label_identity = if action == "hub_bind_dmrun" {
                                res.email
                                    .as_deref()
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or(key_trimmed.as_str())
                            } else if action == "hub_byond_link" {
                                res.byond_ckey
                                    .as_deref()
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or(key_trimmed.as_str())
                            } else if !key_trimmed.is_empty() {
                                key_trimmed.as_str()
                            } else {
                                self.config.player_name.as_str()
                            };
                            let ok_msg = match action.as_str() {
                                "hub_bind_dmrun" => format!(
                                    "{} {label_identity}",
                                    locale.tr("已绑定 DMRun 账号：", "Bound DMRun account:")
                                ),
                                "hub_byond_link" => format!(
                                    "{} {label_identity}",
                                    locale.tr("已绑定 BYOND 账号：", "Linked BYOND account:")
                                ),
                                _ => format!(
                                    "{} {label_identity}",
                                    locale.tr(
                                        "DMRun Hub 登录成功：",
                                        "Signed in to DMRun Hub as:",
                                    )
                                ),
                            };
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.send_launcher_auth_feedback(
                                    &target_address,
                                    &ok_msg,
                                    false,
                                    None,
                                );
                            }
                            self.emit_toast(ok_msg, ToastSeverity::Success, 4.0);
                            self.push_settings_state();
                            self.web_launcher.dirty = true;
                            self.push_launcher_state();

                            // Best-effort automatic exchange against `target_address` (or active `pending_launch`)
                            // so BYOND One-Click / Hub Email sign-in flows straight into the pending game launch!
                            let exchange_target = if !target_address.trim().is_empty() {
                                target_address.trim().to_string()
                            } else if let Some(pending) = self.pending_launch.as_ref() {
                                pending.http_base.clone()
                            } else {
                                String::new()
                            };
                            if !exchange_target.is_empty() && !passport_trimmed.is_empty() {
                                if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(&exchange_target)
                                {
                                    let explicitly_disabled = self
                                        .lookup_server_probe(&exchange_target, &ep.http_base)
                                        .and_then(|p| p.auth_config.as_ref())
                                        .is_some_and(|a| {
                                            !a.passport_hub.as_ref().is_some_and(|ph| ph.enabled)
                                        });
                                    if !explicitly_disabled {
                                        let tx = self.web_launcher.bg_tx.clone();
                                        let addr_clone = exchange_target;
                                        let passport_clone = passport_trimmed.clone();
                                        self.rt.spawn_blocking(move || {
                                            let http = HttpClient::new();
                                            let res = http
                                                .auth_passport_exchange(&ep, &passport_clone)
                                                .map(|s| (s.key, s.session_token));
                                            let _ = tx.send(
                                                WebLauncherBgMsg::HubPassportExchanged {
                                                    address: addr_clone,
                                                    result: res,
                                                },
                                            );
                                        });
                                    }
                                }
                            }
                        }
                        Err(err) => {
                            let nice = if err == "byond_session_expired" {
                                locale
                                    .tr(
                                        "BYOND 验证会话已过期，请重新发起或改用 8 位验证码。",
                                        "BYOND verification session expired. Please retry or use the 8-character code.",
                                    )
                                    .to_string()
                            } else {
                                localize_auth_error(locale, &err)
                            };
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.send_launcher_auth_feedback(
                                    &target_address,
                                    &nice,
                                    true,
                                    None,
                                );
                            }
                            self.emit_toast(nice, ToastSeverity::Error, 5.0);
                            self.web_launcher.dirty = true;
                            self.push_launcher_state();
                        }
                    }
                }
                WebLauncherBgMsg::HubCodeSent {
                    target_address,
                    result,
                } => match result {
                    Ok(cooldown) => {
                        let msg = locale
                            .tr("验证码已发送至邮箱。", "Verification code sent to your email.")
                            .to_string();
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(
                                &target_address,
                                &msg,
                                false,
                                Some(cooldown),
                            );
                        }
                        self.emit_toast(msg, ToastSeverity::Success, 4.0);
                    }
                    Err(err) => {
                        let nice = localize_auth_error(locale, &err);
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(
                                &target_address,
                                &nice,
                                true,
                                None,
                            );
                        }
                        self.emit_toast(nice, ToastSeverity::Error, 5.0);
                    }
                },
                WebLauncherBgMsg::HubPassportExchanged { address, result } => match result {
                    Ok((key, token)) => {
                        let ep_base = parse_address(&address).ok().and_then(|p| match p {
                            ParsedAddress::Dmrun(ep) => Some(ep.http_base),
                            _ => None,
                        });
                        let token_trimmed = token.trim().to_string();
                        let key_trimmed = key.trim().to_string();
                        if !token_trimmed.is_empty() {
                            let _ = self.mutate_config_persisted(|cfg| {
                                if let Some(base) = ep_base.as_ref() {
                                    cfg.session_tokens
                                        .insert(base.clone(), token_trimmed.clone());
                                }
                                if !key_trimmed.is_empty()
                                    && (cfg.player_name.trim().is_empty()
                                        || cfg.player_name.trim().eq_ignore_ascii_case("Spaceman"))
                                {
                                    cfg.player_name = key_trimmed.clone();
                                }
                            });
                            self.push_settings_state();
                            self.web_launcher.dirty = true;
                            self.push_launcher_state();
                            let auth_base = ep_base.as_deref().unwrap_or(&address);
                            let effective_player = if !key_trimmed.is_empty() {
                                key_trimmed.clone()
                            } else {
                                self.config.player_name.clone()
                            };
                            let ok_msg = format!(
                                "{} {}",
                                locale.tr("登录成功：", "Signed in as:"),
                                effective_player
                            );
                            self.complete_pending_launch_if_matching(
                                auth_base,
                                &effective_player,
                                &token_trimmed,
                                &ok_msg,
                            );
                        }
                    }
                    Err(err) => {
                        let matches_pending = self.pending_launch.as_ref().is_some_and(|p| {
                            let a = normalize_http_base_key(&address);
                            let b = normalize_http_base_key(&p.http_base);
                            !a.is_empty() && a == b
                        });
                        if matches_pending {
                            let nice = localize_auth_error(locale, &err);
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.send_launcher_auth_feedback(&address, &nice, true, None);
                            }
                        } else {
                            tracing::debug!(
                                "Best-effort Hub Passport exchange for {address} skipped/failed: {err}"
                            );
                        }
                    }
                },
                WebLauncherBgMsg::HubLaunchReady {
                    address,
                    player_name,
                    title,
                    result,
                } => match result {
                    Ok((key, token)) => {
                        let token_trimmed = token.trim();
                        let key_trimmed = key.trim();
                        let parsed_ep = parse_address(address.trim()).ok().and_then(|p| match p {
                            ParsedAddress::Dmrun(ep) => Some(ep),
                            _ => None,
                        });
                        if !token_trimmed.is_empty() {
                            if let Some(ep) = parsed_ep.as_ref() {
                                let base_key = ep.http_base.clone();
                                let tok_owned = token_trimmed.to_string();
                                let key_owned = key_trimmed.to_string();
                                let _ = self.mutate_config_persisted(|cfg| {
                                    cfg.session_tokens.insert(base_key.clone(), tok_owned);
                                    if !key_owned.is_empty() {
                                        cfg.player_name = key_owned;
                                    }
                                });
                                self.web_launcher.dirty = true;
                            }
                        }
                        if self.pending_launch.as_ref().is_some_and(|p| {
                            let a = normalize_http_base_key(&address);
                            let b = normalize_http_base_key(&p.http_base);
                            !a.is_empty() && a == b
                        }) {
                            self.pending_launch = None;
                        }
                        let effective_player = player_name
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("Spaceman"))
                            .or_else(|| (!key_trimmed.is_empty()).then_some(key_trimmed))
                            .or(player_name.as_deref());
                        if self.launch_opts.is_game_window_mode()
                            && self.screen == AppScreen::Launcher
                        {
                            if let Some(ep) = parsed_ep {
                                self.connect_in_place_from_launcher(
                                    ep,
                                    &address,
                                    effective_player,
                                    (!token_trimmed.is_empty()).then_some(token_trimmed),
                                    title.as_deref(),
                                );
                                continue;
                            }
                        }
                        self.spawn_game_window(
                            &address,
                            effective_player,
                            (!token_trimmed.is_empty()).then_some(token_trimmed),
                            title.as_deref(),
                        );
                    }
                    Err(err) => {
                        if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(address.trim()) {
                            if self.server_requires_login(&address, &ep.http_base) {
                                tracing::warn!(
                                    "Auto Hub Passport exchange before launching {address} failed: {err}; opening in-launcher login modal"
                                );
                                self.pending_launch = Some(PendingLaunch {
                                    address: address.clone(),
                                    http_base: ep.http_base.clone(),
                                    player_name: player_name.clone(),
                                    title: title.clone(),
                                    in_place: self.launch_opts.is_game_window_mode(),
                                });
                                let msg = format!(
                                    "{} ({err})",
                                    locale.tr(
                                        "通行证自动登录失败，请先登录账号后再进入空间站。",
                                        "Automatic passport sign-in failed. Please sign in before entering this station.",
                                    )
                                );
                                self.prompt_launcher_login(
                                    &ep.http_base,
                                    title.as_deref().unwrap_or(&ep.display_host),
                                    &msg,
                                    true,
                                );
                                continue;
                            }
                        }
                        tracing::warn!(
                            "Auto Hub Passport exchange before launching {address} failed: {err}; continuing standard launch"
                        );
                        self.spawn_game_window(
                            &address,
                            player_name.as_deref(),
                            None,
                            title.as_deref(),
                        );
                    }
                },
                WebLauncherBgMsg::WorkspaceAssets(counts) => {
                    self.web_launcher.workspace_assets = counts;
                    self.web_launcher.dirty = true;
                }
                WebLauncherBgMsg::StudioInstances { remote, result } => {
                    self.web_launcher.studio_remote_mode = remote;
                    self.web_launcher.studio_fleet_loading = false;
                    match result {
                        Ok(list) => {
                            self.web_launcher.studio_instances = list;
                            self.web_launcher.studio_fleet_error = None;
                        }
                        Err(err) => {
                            self.web_launcher.studio_fleet_error = Some(err);
                        }
                    }
                    self.web_launcher.dirty = true;
                }
                WebLauncherBgMsg::StudioOpenReady {
                    persona,
                    in_webview,
                    result,
                } => match result {
                    Ok((base_url, token, raw_url, title)) => {
                        let win_id = format!("dmrun_studio_{}", persona.replace('-', "_"));
                        if self.is_automated_run() {
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.set_studio_upstream(
                                    Some(base_url.clone()),
                                    Some(token.clone()),
                                );
                            }
                            self.emit_toast(
                                format!("Studio ready ({persona}): {base_url}"),
                                ToastSeverity::Success,
                                4.0,
                            );
                        } else if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.set_studio_upstream(Some(base_url.clone()), Some(token.clone()));
                            let proxy_url = bridge.studio_proxy_url(&persona);
                            bridge.send_studio_embed_open(&proxy_url, &persona, &title, &raw_url);
                        } else {
                            let embed_url = ensure_embed_query_param(&raw_url);
                            if in_webview
                                && self
                                    .webview
                                    .open_studio_url(&win_id, &title, &embed_url, 1380, 880)
                            {
                                self.emit_toast(
                                    format!(
                                        "{} {title}",
                                        locale.tr("已在原生窗口打开", "Opened native window:")
                                    ),
                                    ToastSeverity::Success,
                                    3.5,
                                );
                            } else {
                                self.emit_toast(
                                    format!(
                                        "{} ({embed_url})",
                                        locale.tr(
                                            "无法在应用内打开创作者工坊（内嵌 WebView 不可用）。",
                                            "Unable to open Creator Studio in-app (embedded WebView unavailable).",
                                        )
                                    ),
                                    ToastSeverity::Error,
                                    7.0,
                                );
                            }
                        }
                        self.web_launcher.dirty = true;
                    }
                    Err(err) => {
                        self.emit_toast(
                            format!(
                                "{} {err}",
                                locale.tr("无法启动 DMRun Studio：", "Failed to start DMRun Studio:")
                            ),
                            ToastSeverity::Error,
                            7.0,
                        );
                        self.web_launcher.dirty = true;
                    }
                },
                WebLauncherBgMsg::UpdaterState {
                    state,
                    candidate,
                    toast_error,
                } => {
                    if let Some(cand) = candidate {
                        self.updater_candidate = Some(cand);
                    }
                    self.updater_state = state;
                    self.push_updater_state();
                    if let Some(err) = toast_error {
                        self.emit_toast(
                            format!(
                                "{} {err}",
                                locale.tr("自动更新失败：", "Auto-update error:")
                            ),
                            ToastSeverity::Error,
                            6.0,
                        );
                    }
                }
                WebLauncherBgMsg::UpdaterInstallLaunched => {
                    self.emit_toast(
                        locale.tr(
                            "正在安装新版本，客户端即将自动重启…",
                            "Installing update — restarting DMRun Client…",
                        ),
                        ToastSeverity::Info,
                        4.0,
                    );
                    // Allow ~300ms for the WebView to render the `installing` state before clean exit.
                    self.updater_quit_at = Some(Instant::now() + Duration::from_millis(300));
                }
            }
        }

        if self.web_launcher.dirty && self.ui_bridge.is_some() {
            self.push_launcher_state();
        }
    }

    fn lookup_server_probe(&self, address: &str, http_base: &str) -> Option<&WebServerProbe> {
        let trimmed = address.trim();
        let no_slash = trimmed.trim_end_matches('/');
        let base_no_slash = http_base.trim_end_matches('/');
        self.web_launcher
            .probes
            .get(trimmed)
            .or_else(|| self.web_launcher.probes.get(no_slash))
            .or_else(|| self.web_launcher.probes.get(http_base))
            .or_else(|| self.web_launcher.probes.get(base_no_slash))
            .or_else(|| {
                self.web_launcher.probes.iter().find_map(|(k, v)| {
                    let kn = k.trim().trim_end_matches('/');
                    (!kn.is_empty()
                        && (kn.eq_ignore_ascii_case(no_slash)
                            || kn.eq_ignore_ascii_case(base_no_slash)))
                        .then_some(v)
                })
            })
    }

    fn cached_session_token_for(&self, address: &str, http_base: &str) -> Option<String> {
        let trimmed = address.trim();
        let no_slash = trimmed.trim_end_matches('/');
        let base_no_slash = http_base.trim_end_matches('/');
        [http_base, base_no_slash, trimmed, no_slash]
            .into_iter()
            .filter(|k| !k.is_empty())
            .find_map(|k| {
                self.config
                    .session_tokens
                    .get(k)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
    }

    fn resolve_sso_domain_for_server(
        &self,
        address: &str,
        http_base: &str,
        explicit_provider_id: &str,
    ) -> Option<(String, String, String, Option<String>)> {
        let probed_sso = self
            .lookup_server_probe(address, http_base)
            .and_then(|p| p.auth_config.as_ref())
            .and_then(|a| a.sso.as_ref())
            .filter(|s| s.enabled);
        let matched_provider = if !explicit_provider_id.trim().is_empty() {
            self.config
                .sso_providers
                .iter()
                .find(|p| p.id.eq_ignore_ascii_case(explicit_provider_id.trim()))
        } else {
            self.config
                .sso_providers
                .iter()
                .find(|p| p.matches_server(address) || p.matches_server(http_base))
        };
        if probed_sso.is_none() && matched_provider.is_none() {
            return None;
        }
        let sso_pid = probed_sso
            .and_then(|s| s.provider_id.as_deref())
            .or_else(|| {
                let p = explicit_provider_id.trim();
                (!p.is_empty()).then_some(p)
            });
        let sso_domain = probed_sso.and_then(|s| s.domain.as_deref());
        let sso_login_url = probed_sso.map(|s| s.login_url.as_str());
        let domain_key = canonical_sso_domain_key(
            http_base,
            sso_pid,
            sso_domain,
            sso_login_url,
            matched_provider,
        )?;
        let provider_id = matched_provider
            .map(|p| p.id.clone())
            .or_else(|| sso_pid.map(str::to_string))
            .unwrap_or_else(|| "community-sso".to_string());
        let label = probed_sso
            .map(|s| s.label.trim())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                matched_provider
                    .map(|p| p.label.trim())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or("SSO")
            .to_string();
        let label_en = probed_sso
            .and_then(|s| s.label_en.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                matched_provider
                    .and_then(|p| p.label_en.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .map(str::to_string);
        Some((domain_key, provider_id, label, label_en))
    }

    /// Plan B: Look up a fresh (< 30 days) Community SSO domain session matching this server's
    /// advertised SSO provider/origin so sibling servers auto-reuse login state without popping up
    /// the manual login modal again.
    fn find_reusable_sso_domain_session(
        &self,
        address: &str,
        http_base: &str,
    ) -> Option<SsoDomainSession> {
        const MAX_AGE_SECS: i64 = 30 * 86_400;
        let (domain_key, _, _, _) = self.resolve_sso_domain_for_server(address, http_base, "")?;
        let session = self.config.sso_domain_sessions.get(&domain_key)?;
        if session.key.trim().is_empty() && session.ckey.trim().is_empty() {
            return None;
        }
        let age = now_unix_secs().saturating_sub(session.last_verified_at);
        if session.last_verified_at > 0 && age > MAX_AGE_SECS {
            return None;
        }
        Some(session.clone())
    }

    fn start_desktop_sso_handoff(
        &mut self,
        ep: &ServerEndpoint,
        addr: &str,
        provider_id: &str,
        sso_action: &str,
        auto_reused_label: Option<&str>,
    ) -> bool {
        let locale = UiLocale::from_code(&self.config.locale);
        let provider = if !provider_id.trim().is_empty() {
            self.config
                .sso_providers
                .iter()
                .find(|p| p.id == provider_id.trim())
                .cloned()
        } else {
            self.config
                .sso_providers
                .iter()
                .find(|p| p.matches_server(addr) || p.matches_server(&ep.http_base))
                .cloned()
        };
        let mut origins = vec![ep.http_base.clone()];
        if let Some(p) = &provider {
            origins.extend(p.allowed_origins.clone());
            if !p.entry_url.trim().is_empty() {
                origins.push(p.entry_url.clone());
            }
            if let Some(login) = p.login_url.as_ref().filter(|s| !s.trim().is_empty()) {
                origins.push(login.clone());
            }
        }
        if let Some(probed_sso) = self
            .lookup_server_probe(addr, &ep.http_base)
            .and_then(|p| p.auth_config.as_ref())
            .and_then(|a| a.sso.as_ref())
        {
            if !probed_sso.entry_url.trim().is_empty() {
                origins.push(probed_sso.entry_url.clone());
            }
            if !probed_sso.login_url.trim().is_empty() {
                origins.push(probed_sso.login_url.clone());
            }
        }
        match DesktopSsoListener::start_with_origins(self.rt.handle(), &ep.http_base, &origins) {
            Ok(listener) => {
                let url = if let Some(p) = &provider {
                    listener.build_provider_url(p, &ep.http_base, sso_action)
                } else {
                    listener.build_browser_url(&ep.http_base, sso_action)
                };
                let active_provider_id = provider
                    .as_ref()
                    .map(|p| p.id.clone())
                    .unwrap_or_else(|| provider_id.trim().to_string());
                if let Some((_, _, mut prev_listener)) = self.web_launcher.sso.take() {
                    prev_listener.cancel();
                }
                if !self.is_automated_run() {
                    Self::open_url_in_os_browser(&url);
                }
                self.web_launcher.sso =
                    Some((addr.to_string(), active_provider_id, listener));
                let toast_msg = if let Some(reused) = auto_reused_label {
                    if locale.is_zh() {
                        format!("正在复用「{reused}」登录态自动认证，完成后将直接进入空间站…")
                    } else {
                        format!("Reusing '{reused}' SSO session — launching automatically once verified...")
                    }
                } else {
                    locale
                        .tr(
                            "已在浏览器打开登录页面，完成后将自动返回。",
                            "Opened sign-in page in browser; waiting for callback...",
                        )
                        .to_string()
                };
                self.emit_toast(toast_msg, ToastSeverity::Info, 5.0);
                self.web_launcher.dirty = true;
                self.push_launcher_state();
                true
            }
            Err(err) => {
                self.emit_toast(
                    format!(
                        "{} {err}",
                        locale.tr("无法启动本地回调监听：", "Failed to start SSO listener:")
                    ),
                    ToastSeverity::Error,
                    5.0,
                );
                false
            }
        }
    }

    fn server_requires_login(&self, address: &str, http_base: &str) -> bool {
        if let Some(auth_cfg) = self
            .lookup_server_probe(address, http_base)
            .and_then(|p| p.auth_config.as_ref())
        {
            return !auth_cfg.mode.eq_ignore_ascii_case("legacy") && !auth_cfg.allow_guest;
        }
        let no_slash = address.trim().trim_end_matches('/');
        let base_no_slash = http_base.trim().trim_end_matches('/');
        if let Some(dir) = self.web_launcher.directory_servers.iter().find(|d| {
            let da = d.address.trim().trim_end_matches('/');
            !da.is_empty()
                && (da.eq_ignore_ascii_case(no_slash) || da.eq_ignore_ascii_case(base_no_slash))
        }) {
            let mode = dir.auth_mode.trim();
            return !mode.is_empty() && !mode.eq_ignore_ascii_case("legacy");
        }
        false
    }

    fn prompt_launcher_login(
        &mut self,
        http_base: &str,
        station_name: &str,
        message: &str,
        is_error: bool,
    ) {
        if let Some(bridge) = self.ui_bridge.as_ref() {
            bridge.send_launcher_auth_open(http_base, message, is_error);
        } else {
            self.launcher.open_auth_modal_with_notice(
                self.rt.handle(),
                http_base.to_string(),
                station_name.to_string(),
                message.to_string(),
                is_error,
            );
        }
    }

    fn connect_in_place_from_launcher(
        &mut self,
        ep: ServerEndpoint,
        address: &str,
        player_name: Option<&str>,
        session_token: Option<&str>,
        title: Option<&str>,
    ) {
        let trimmed = address.trim();
        let name_override = player_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let token_override = session_token
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let mut resolved_token: Option<String> = None;
        let _ = self.mutate_config_persisted(|cfg| {
            if let Some(name) = name_override.as_ref() {
                cfg.player_name = name.clone();
            }
            if !trimmed.is_empty() {
                cfg.recent_addresses
                    .retain(|a| !a.eq_ignore_ascii_case(trimmed));
                cfg.recent_addresses.insert(0, trimmed.to_string());
                cfg.recent_addresses.truncate(12);
            }
            if let Some(tok) = token_override.as_ref() {
                cfg.session_tokens.insert(ep.http_base.clone(), tok.clone());
                resolved_token = Some(tok.clone());
            } else {
                resolved_token = cfg
                    .session_tokens
                    .get(&ep.http_base)
                    .or_else(|| cfg.session_tokens.get(ep.http_base.trim_end_matches('/')))
                    .cloned();
            }
        });
        self.push_settings_state();
        let effective_player = name_override.unwrap_or_else(|| self.config.player_name.clone());
        let resolved_title = title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| ep.display_host.clone());
        self.connect(ep, effective_player, resolved_token, resolved_title);
    }

    /// If a server launch was paused waiting for authentication against `auth_http_base`,
    /// auto-close the Auth modal and immediately resume entering the game (reconnecting IN-PLACE
    /// when bounced from `--game-window`, or spawning a game window from the Launcher).
    fn complete_pending_launch_if_matching(
        &mut self,
        auth_http_base: &str,
        player_name: &str,
        session_token: &str,
        close_toast_msg: &str,
    ) -> bool {
        let Some(pending) = self.pending_launch.as_ref() else {
            return false;
        };
        let auth_norm = normalize_http_base_key(auth_http_base);
        let pending_norm = normalize_http_base_key(&pending.http_base);
        if auth_norm.is_empty() || pending_norm.is_empty() || auth_norm != pending_norm {
            return false;
        }
        let pending = self.pending_launch.take().expect("pending_launch checked");
        if let Some(bridge) = self.ui_bridge.as_ref() {
            bridge.send_launcher_auth_success_close(&pending.http_base, close_toast_msg);
        }
        self.toasts
            .push(close_toast_msg.to_string(), ToastSeverity::Success, 4.0);

        let effective_player = {
            let trimmed = player_name.trim();
            if !trimmed.is_empty() {
                trimmed.to_string()
            } else if let Some(p) = pending
                .player_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                p.to_string()
            } else {
                self.config.player_name.trim().to_string()
            }
        };
        let token_opt = {
            let t = session_token.trim();
            (!t.is_empty()).then(|| t.to_string())
        };

        if pending.in_place {
            if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(pending.address.trim())
                .or_else(|_| parse_address(pending.http_base.trim()))
            {
                self.connect_in_place_from_launcher(
                    ep,
                    &pending.address,
                    (!effective_player.is_empty()).then_some(effective_player.as_str()),
                    token_opt.as_deref(),
                    pending.title.as_deref(),
                );
                return true;
            }
        }
        self.spawn_game_window(
            &pending.address,
            (!effective_player.is_empty()).then_some(effective_player.as_str()),
            token_opt.as_deref(),
            pending.title.as_deref(),
        );
        true
    }

    fn launch_game_with_hub_passport(
        &mut self,
        address: &str,
        player_name: Option<&str>,
        session_token: Option<&str>,
        title: Option<&str>,
    ) {
        self.launch_game_with_hub_passport_inner(address, player_name, session_token, title, true);
    }

    fn launch_game_with_hub_passport_inner(
        &mut self,
        address: &str,
        player_name: Option<&str>,
        session_token: Option<&str>,
        title: Option<&str>,
        allow_preflight: bool,
    ) {
        if !self.is_automated_run() {
            self.config.refresh_all_from_default();
        }
        let has_override_token = session_token.is_some_and(|s| !s.trim().is_empty());
        if !has_override_token {
            if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(address.trim()) {
                let is_loopback_http = is_loopback_http_url(&ep.http_base);
                let has_cached_session = self
                    .cached_session_token_for(address, &ep.http_base)
                    .is_some();
                // Preflight unprobed servers (and loopback HTTP endpoints, whose ephemeral
                // ports may switch between legacy/auth runs) via fast GET /auth/config (3s
                // timeout) BEFORE spawning `--game-window` so we never bounce on stale probes.
                if allow_preflight
                    && !self.is_automated_run()
                    && (is_loopback_http
                        || (!has_cached_session
                            && self.lookup_server_probe(address, &ep.http_base).is_none()))
                {
                    let norm_key = normalize_http_base_key(&ep.http_base);
                    let duplicate = self
                        .launch_preflight_in_flight
                        .as_ref()
                        .is_some_and(|(k, at)| {
                            k == &norm_key && at.elapsed() < Duration::from_secs(4)
                        });
                    if duplicate {
                        return;
                    }
                    self.launch_preflight_in_flight = Some((norm_key, Instant::now()));
                    let tx = self.web_launcher.bg_tx.clone();
                    let addr_owned = address.to_string();
                    let http_base_owned = ep.http_base.clone();
                    let player_owned = player_name.map(str::to_string);
                    let title_owned = title.map(str::to_string);
                    let ep_clone = ep.clone();
                    self.rt.spawn_blocking(move || {
                        let (auth_config, reachable) =
                            fetch_auth_config_fast(&ep_clone, Duration::from_secs(3));
                        let _ = tx.send(WebLauncherBgMsg::LaunchPreflight {
                            address: addr_owned,
                            http_base: http_base_owned,
                            player_name: player_owned,
                            title: title_owned,
                            auth_config,
                            reachable,
                        });
                    });
                    return;
                }

                if !has_cached_session {
                    let probe_auth = self
                        .lookup_server_probe(address, &ep.http_base)
                        .and_then(|p| p.auth_config.as_ref());
                    let known_legacy =
                        probe_auth.is_some_and(|a| a.mode.eq_ignore_ascii_case("legacy"));
                    let auth_required = self.server_requires_login(address, &ep.http_base);
                    let passport_hub_enabled = !known_legacy
                        && !(is_loopback_http && !auth_required)
                        && probe_auth
                            .and_then(|a| a.passport_hub.as_ref())
                            .is_some_and(|ph| ph.enabled);
                    if passport_hub_enabled {
                        if let Some(passport) = self
                            .config
                            .hub_passport
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty() && decode_hub_passport_summary(s).is_some())
                            .map(str::to_string)
                        {
                            let tx = self.web_launcher.bg_tx.clone();
                            let addr_owned = address.to_string();
                            let player_owned = player_name.map(str::to_string);
                            let title_owned = title.map(str::to_string);
                            self.rt.spawn_blocking(move || {
                                let http = HttpClient::new();
                                let res = http
                                    .auth_passport_exchange(&ep, &passport)
                                    .map(|s| (s.key, s.session_token));
                                let _ = tx.send(WebLauncherBgMsg::HubLaunchReady {
                                    address: addr_owned,
                                    player_name: player_owned,
                                    title: title_owned,
                                    result: res,
                                });
                            });
                            return;
                        }
                    }
                    if auth_required {
                        // Plan B: If the user already authenticated on a sibling station sharing
                        // the exact same Community SSO domain/provider, auto-initiate silent SSO
                        // handoff (`action=entry`) directly without popping up the login modal!
                        if let Some(domain_session) =
                            self.find_reusable_sso_domain_session(address, &ep.http_base)
                        {
                            self.pending_launch = Some(PendingLaunch {
                                address: address.to_string(),
                                http_base: ep.http_base.clone(),
                                player_name: player_name.map(str::to_string),
                                title: title.map(str::to_string),
                                in_place: self.launch_opts.is_game_window_mode(),
                            });
                            let locale = UiLocale::from_code(&self.config.locale);
                            let reused_label = if locale.is_zh() {
                                domain_session.label.as_str()
                            } else {
                                domain_session
                                    .label_en
                                    .as_deref()
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or(domain_session.label.as_str())
                            };
                            if self.start_desktop_sso_handoff(
                                &ep,
                                address,
                                &domain_session.provider_id,
                                "entry",
                                Some(reused_label),
                            ) {
                                return;
                            }
                        }

                        // Do NOT spawn a second `--game-window` process that will only bounce
                        // back to a duplicate Launcher on `session_expired`: remember PendingLaunch
                        // and open the Sign-In modal directly inside the existing window!
                        self.pending_launch = Some(PendingLaunch {
                            address: address.to_string(),
                            http_base: ep.http_base.clone(),
                            player_name: player_name.map(str::to_string),
                            title: title.map(str::to_string),
                            in_place: self.launch_opts.is_game_window_mode(),
                        });
                        let locale = UiLocale::from_code(&self.config.locale);
                        let notice = locale.tr(
                            "请先登录账号（支持 DMRun 通行证、社区 SSO 或邮箱）后再进入该空间站。",
                            "Please sign in first (DMRun Passport, Community SSO, or Email) before entering this station.",
                        );
                        self.prompt_launcher_login(
                            &ep.http_base,
                            title.unwrap_or(&ep.display_host),
                            notice,
                            false,
                        );
                        return;
                    }
                }
            }
        }
        if self.launch_opts.is_game_window_mode() && self.screen == AppScreen::Launcher {
            if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(address.trim()) {
                self.connect_in_place_from_launcher(ep, address, player_name, session_token, title);
                return;
            }
        }
        self.spawn_game_window(address, player_name, session_token, title);
    }

    fn spawn_game_window(
        &mut self,
        address: &str,
        player_name: Option<&str>,
        session_token: Option<&str>,
        title: Option<&str>,
    ) {
        if !self.is_automated_run() {
            self.config.refresh_all_from_default();
        }
        let locale = UiLocale::from_code(&self.config.locale);
        let trimmed = address.trim();
        if trimmed.is_empty() {
            self.emit_toast(
                locale.tr("请输入有效的服务器地址。", "Please enter a valid server address."),
                ToastSeverity::Warning,
                4.0,
            );
            return;
        }
        if let Some(persona) = parse_studio_deep_link(trimmed) {
            let ws = self.config.studio_workspace.clone();
            self.handle_open_studio(persona, ws, String::new(), String::new(), false);
            return;
        }
        match parse_address(trimmed) {
            Ok(ParsedAddress::Dmrun(ep)) => {
                let is_loopback_http = is_loopback_http_url(&ep.http_base);
                let known_legacy = self
                    .lookup_server_probe(trimmed, &ep.http_base)
                    .and_then(|p| p.auth_config.as_ref())
                    .is_some_and(|a| a.mode.eq_ignore_ascii_case("legacy"));
                let skip_cached_session = known_legacy
                    || (is_loopback_http && !self.server_requires_login(trimmed, &ep.http_base));
                let name_override = player_name
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let token_override = session_token
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let mut resolved_token: Option<String> = None;
                let save_res = self.mutate_config_persisted(|cfg| {
                    if let Some(name) = name_override.as_ref() {
                        // Do not clobber a user's saved multiplayer name when launching an
                        // ephemeral loopback Live Mapping window with e.g. `Mapper`.
                        if !is_loopback_http || cfg.player_name.trim().is_empty() {
                            cfg.player_name = name.clone();
                        }
                    }
                    cfg.recent_addresses
                        .retain(|a| !a.eq_ignore_ascii_case(trimmed));
                    cfg.recent_addresses.insert(0, trimmed.to_string());
                    cfg.recent_addresses.truncate(12);
                    if let Some(tok) = token_override.as_ref() {
                        cfg.session_tokens.insert(ep.http_base.clone(), tok.clone());
                        resolved_token = Some(tok.clone());
                    } else if !skip_cached_session {
                        resolved_token = cfg
                            .session_tokens
                            .get(&ep.http_base)
                            .or_else(|| cfg.session_tokens.get(ep.http_base.trim_end_matches('/')))
                            .cloned();
                    }
                });
                if let Err(err) = save_res {
                    tracing::warn!("Atomic config save before spawning game window failed: {err}");
                }
                self.push_settings_state();
                let effective_player = name_override
                    .as_deref()
                    .unwrap_or_else(|| self.config.player_name.trim())
                    .to_string();
                let resolved_title = title
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| ep.display_host.clone());

                let exe = match std::env::current_exe() {
                    Ok(p) => p,
                    Err(err) => {
                        self.emit_toast(
                            format!("Failed to locate client binary: {err}"),
                            ToastSeverity::Error,
                            5.0,
                        );
                        return;
                    }
                };
                // Pass any session token strictly over stdin pipe (NEVER via CLI args).
                let pass_stdin = resolved_token.is_some();
                let args = build_game_window_args(
                    trimmed,
                    &resolved_title,
                    &effective_player,
                    &self.launch_opts,
                    pass_stdin,
                );
                let mut cmd = std::process::Command::new(&exe);
                cmd.args(&args);
                if pass_stdin {
                    cmd.stdin(std::process::Stdio::piped());
                } else {
                    cmd.stdin(std::process::Stdio::null());
                }
                cmd.stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null());

                match cmd.spawn() {
                    Ok(mut child) => {
                        if pass_stdin {
                            if let Some(mut stdin) = child.stdin.take() {
                                use std::io::Write;
                                let payload = SessionStdinPayload {
                                    session_token: resolved_token,
                                    player_name: Some(effective_player.clone()),
                                    title: Some(resolved_title.clone()),
                                };
                                if let Ok(line) = serde_json::to_string(&payload) {
                                    let _ = writeln!(stdin, "{line}");
                                }
                                // Dropping `stdin` closes the pipe so the child finishes reading immediately.
                            }
                        }
                        self.emit_toast(
                            format!(
                                "{} {resolved_title}",
                                locale.tr("已启动独立游戏窗口：", "Launched game window:")
                            ),
                            ToastSeverity::Success,
                            3.5,
                        );
                        self.web_launcher.dirty = true;
                    }
                    Err(err) => {
                        self.emit_toast(
                            format!(
                                "{} {err}",
                                locale.tr("无法启动游戏窗口：", "Failed to launch game window:")
                            ),
                            ToastSeverity::Error,
                            5.0,
                        );
                    }
                }
            }
            Ok(ParsedAddress::Byond { raw, host, port }) => {
                self.emit_toast(
                    format!(
                        "byond://{host}:{port} ({raw}) — {}",
                        locale.tr(
                            "请先启动 `dmrun bridge` 桥接进程后再连接。",
                            "Start `dmrun bridge` to join BYOND servers via DMRun.",
                        )
                    ),
                    ToastSeverity::Warning,
                    6.0,
                );
            }
            Err(err) => {
                self.emit_toast(err, ToastSeverity::Error, 5.0);
            }
        }
    }

    fn spawn_launcher_window(&mut self) {
        let locale = UiLocale::from_code(&self.config.locale);
        if !self.is_automated_run() {
            let _ = self.config.save_window_layout_default();
        }
        let exe = match std::env::current_exe() {
            Ok(p) => p,
            Err(err) => {
                self.emit_toast(
                    format!("Failed to locate client binary: {err}"),
                    ToastSeverity::Error,
                    5.0,
                );
                return;
            }
        };
        let mut cmd = std::process::Command::new(exe);
        cmd.args(launcher_reexec_args(&self.launch_opts))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        if let Err(err) = cmd.spawn() {
            self.emit_toast(
                format!(
                    "{} {err}",
                    locale.tr("无法打开启动器窗口：", "Failed to open Launcher window:")
                ),
                ToastSeverity::Error,
                5.0,
            );
        }
    }

    fn apply_settings_patch(
        &mut self,
        payload: &serde_json::Value,
        ws_actions: &mut Vec<WorkspaceAction>,
    ) {
        let mut launcher_dirty = false;
        let prev_vsync = self.config.render.vsync;
        let prev_effective_vsync =
            effective_swapchain_vsync(self.config.render.vsync, self.config.render.max_fps);
        let prev_prefer_binary = self.config.prefer_binary_view;
        let prev_locale = self.config.locale.clone();
        let prev_dev_mode = self.config.developer_mode;
        let local_window_size = self.config.window_size;
        let local_side_pane_width = self.config.side_pane_width;

        // Reload fresh on-disk config BEFORE applying patch fields so concurrent Launcher
        // and `--game-window` processes never clobber each other's render/audio/favorites/SSO edits.
        if !self.is_automated_run() {
            self.config.refresh_all_from_default();
        }

        if let Some(theme_str) = payload
            .get("themeMode")
            .or_else(|| payload.get("theme_mode"))
            .and_then(serde_json::Value::as_str)
        {
            if let Some(mode) = ThemeMode::parse_str(theme_str) {
                self.config.theme_mode = mode;
            }
        }
        if let Some(scale) = payload
            .get("uiScale")
            .or_else(|| payload.get("ui_scale"))
            .and_then(serde_json::Value::as_f64)
        {
            self.config.ui_scale = (scale as f32).clamp(0.85, 1.60);
        }
        if let Some(loc) = payload.get("locale").and_then(serde_json::Value::as_str) {
            let trimmed = loc.trim();
            if !trimmed.is_empty() {
                let parsed = UiLocale::from_code(trimmed);
                let canonical = parsed.as_code();
                if canonical != self.config.locale || canonical != prev_locale {
                    self.config.locale = canonical.to_string();
                    self.workspace.locale = parsed;
                    ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::Locale {
                        locale: canonical.to_string(),
                    }));
                    launcher_dirty = true;
                }
            }
        }
        if let Some(name) = payload
            .get("playerName")
            .or_else(|| payload.get("player_name"))
            .and_then(serde_json::Value::as_str)
        {
            self.config.player_name = name.trim().to_string();
        }
        let mut binary_view_toggled = false;
        if let Some(bin) = payload
            .get("preferBinaryView")
            .or_else(|| payload.get("prefer_binary_view"))
            .and_then(serde_json::Value::as_bool)
        {
            self.config.prefer_binary_view = bin;
            if bin {
                crate::protocol::clear_all_dmrb_fallbacks();
            }
            if bin != prev_prefer_binary {
                binary_view_toggled = true;
            }
        }
        if let Some(pred) = payload
            .get("movementPrediction")
            .or_else(|| payload.get("movement_prediction"))
            .and_then(serde_json::Value::as_bool)
        {
            self.config.movement_prediction = pred;
            self.workspace.prediction.enabled = pred;
        }
        if let Some(dev) = payload
            .get("developerMode")
            .or_else(|| payload.get("developer_mode"))
            .and_then(serde_json::Value::as_bool)
        {
            if (prev_dev_mode || self.config.developer_mode) && !dev {
                self.workspace.show_perf_hud = false;
            }
            self.config.developer_mode = dev;
            self.workspace.developer_mode = dev;
        }
        if let Some(ws_dir) = payload
            .get("studioWorkspace")
            .or_else(|| payload.get("studio_workspace"))
            .and_then(serde_json::Value::as_str)
        {
            self.config.studio_workspace = ws_dir.trim().to_string();
            launcher_dirty = true;
        }
        if let Some(url) = payload
            .get("studioRemoteUrl")
            .or_else(|| payload.get("studio_remote_url"))
            .and_then(serde_json::Value::as_str)
        {
            self.config.studio_remote_url = url.trim().to_string();
            launcher_dirty = true;
        }
        if let Some(tok) = payload
            .get("studioRemoteToken")
            .or_else(|| payload.get("studio_remote_token"))
            .and_then(serde_json::Value::as_str)
        {
            self.config.studio_remote_token = tok.trim().to_string();
            launcher_dirty = true;
        }

        if let Some(mirrors_val) = payload
            .get("directoryMirrors")
            .or_else(|| payload.get("directory_mirrors"))
            .and_then(serde_json::Value::as_array)
        {
            let mut normalized = Vec::new();
            for item in mirrors_val {
                if let Some(raw) = item.as_str() {
                    if let Ok(url) = normalize_directory_mirror_url(raw) {
                        if !normalized.contains(&url) {
                            normalized.push(url);
                        }
                    }
                }
            }
            self.config.directory_mirrors = if normalized.is_empty() {
                default_directory_mirrors()
            } else {
                normalized
            };
            launcher_dirty = true;
        }

        if let Some(sso_val) = payload
            .get("ssoProviders")
            .or_else(|| payload.get("sso_providers"))
        {
            if let Ok(providers) = serde_json::from_value::<Vec<SsoProviderConfig>>(sso_val.clone())
            {
                self.config.sso_providers = providers;
                launcher_dirty = true;
            }
        }

        if let Some(render) = payload.get("render").and_then(serde_json::Value::as_object) {
            if let Some(p) = render.get("preset").and_then(serde_json::Value::as_str) {
                match p.trim().to_ascii_lowercase().replace([' ', '-'], "_").as_str() {
                    "performance" | "low" | "fast" | "low_end" => {
                        self.config.render.preset = GraphicsPreset::Performance;
                        self.config.render.resolution_scale =
                            self.config.render.resolution_scale.min(1.0);
                        self.config.render.anti_aliasing = false;
                        self.config.render.fog_of_war = false;
                        self.config.render.radiance_cascades = false;
                        self.config.render.reduce_plane_filters = true;
                    }
                    "crisp_pixel" | "crisp" => {
                        self.config.render.preset = GraphicsPreset::CrispPixel;
                        self.config.render.anti_aliasing = false;
                        self.config.render.radiance_cascades = false;
                        self.config.render.reduce_plane_filters = false;
                    }
                    "balanced" | "medium" | "high" => {
                        self.config.render.preset = GraphicsPreset::Balanced;
                        self.config.render.anti_aliasing = true;
                        self.config.render.radiance_cascades = false;
                        self.config.render.reduce_plane_filters = false;
                    }
                    "ultra" | "ultragi" => {
                        self.config.render.preset = GraphicsPreset::Ultra;
                        self.config.render.anti_aliasing = true;
                        self.config.render.fog_of_war = true;
                        self.config.render.radiance_cascades = true;
                        self.config.render.reduce_plane_filters = false;
                    }
                    _ => {}
                }
            }
            if let Some(v) = render
                .get("resolutionScale")
                .or_else(|| render.get("resolution_scale"))
                .and_then(serde_json::Value::as_f64)
            {
                self.config.render.resolution_scale = (v as f32).clamp(0.5, 2.0);
            }
            if let Some(v) = render
                .get("smoothCamera")
                .or_else(|| render.get("smooth_camera"))
                .and_then(serde_json::Value::as_bool)
            {
                self.config.render.smooth_camera = v;
                self.camera.smooth_camera = v;
            }
            if let Some(v) = render
                .get("antiAliasing")
                .or_else(|| render.get("anti_aliasing"))
                .and_then(serde_json::Value::as_bool)
            {
                self.config.render.anti_aliasing = v;
            }
            if let Some(v) = render
                .get("fogOfWar")
                .or_else(|| render.get("fog_of_war"))
                .and_then(serde_json::Value::as_bool)
            {
                self.config.render.fog_of_war = v;
            }
            if let Some(v) = render
                .get("radianceCascades")
                .or_else(|| render.get("radiance_cascades"))
                .and_then(serde_json::Value::as_bool)
            {
                self.config.render.radiance_cascades = v;
            }
            if let Some(v) = render
                .get("reducePlaneFilters")
                .or_else(|| render.get("reduce_plane_filters"))
                .and_then(serde_json::Value::as_bool)
            {
                self.config.render.reduce_plane_filters = v;
            }
            if let Some(v) = render
                .get("gpuPreference")
                .or_else(|| render.get("gpu_preference"))
                .and_then(serde_json::Value::as_str)
            {
                self.config.render.gpu_preference = sanitize_gpu_preference(v).to_string();
            }
            if let Some(v) = render
                .get("giIntensity")
                .or_else(|| render.get("gi_intensity"))
                .and_then(serde_json::Value::as_f64)
            {
                self.config.render.gi_intensity = (v as f32).clamp(0.25, 2.0);
            }
            if let Some(v) = render
                .get("mapScaling")
                .or_else(|| render.get("map_scaling"))
                .and_then(serde_json::Value::as_str)
            {
                if let Some(mode) = MapScalingMode::parse_str(v) {
                    self.config.render.map_scaling = mode;
                    self.pending_viewport_config = Some(self.effective_viewport_config());
                }
            }
            let patched_vsync = render.get("vsync").and_then(serde_json::Value::as_bool);
            let patched_max_fps = render
                .get("maxFps")
                .or_else(|| render.get("max_fps"))
                .and_then(serde_json::Value::as_u64)
                .map(|v| sanitize_max_fps(v.min(u64::from(u32::MAX)) as u32));
            if let Some(v) = patched_vsync {
                self.config.render.vsync = v;
                if v && patched_max_fps.is_none() {
                    self.config.render.max_fps = 0;
                }
            }
            if let Some(fps) = patched_max_fps {
                self.config.render.max_fps = fps;
                if fps > 0 {
                    self.config.render.vsync = false;
                }
                self.last_rendered_at = None;
                self.frame_deadline = None;
            }
            self.swapchain_dirty = true;
            self.static_present_count = 0;
            self.next_redraw_at = None;
            self.frame_deadline = None;
        }

        if let Some(audio) = payload.get("audio").and_then(serde_json::Value::as_object) {
            if let Some(v) = audio.get("muted").and_then(serde_json::Value::as_bool) {
                self.config.audio.muted = v;
            }
            if let Some(v) = audio.get("master").and_then(serde_json::Value::as_f64) {
                self.config.audio.master = (v as f32).clamp(0.0, 1.0);
            }
            if let Some(v) = audio.get("music").and_then(serde_json::Value::as_f64) {
                self.config.audio.music = (v as f32).clamp(0.0, 1.0);
            }
            if let Some(v) = audio.get("sfx").and_then(serde_json::Value::as_f64) {
                self.config.audio.sfx = (v as f32).clamp(0.0, 1.0);
            }
            if let Some(v) = audio.get("ambience").and_then(serde_json::Value::as_f64) {
                self.config.audio.ambience = (v as f32).clamp(0.0, 1.0);
            }
            if let Some(v) = audio
                .get("backgroundAudio")
                .or_else(|| audio.get("background_audio"))
                .or_else(|| audio.get("background"))
                .and_then(serde_json::Value::as_str)
            {
                if let Some(policy) = BackgroundAudio::parse_str(v) {
                    self.config.audio.background_audio = policy;
                }
            }
            if let Some(v) = audio
                .get("spatialAcoustics")
                .or_else(|| audio.get("spatial_acoustics"))
                .and_then(serde_json::Value::as_bool)
            {
                self.config.audio.spatial_acoustics = v;
            }
            if let Some(v) = audio
                .get("occlusionStrength")
                .or_else(|| audio.get("occlusion_strength"))
                .and_then(serde_json::Value::as_f64)
            {
                self.config.audio.occlusion_strength = (v as f32).clamp(0.0, 1.0);
            }
            if let Some(v) = audio
                .get("reverbAmount")
                .or_else(|| audio.get("reverb_amount"))
                .and_then(serde_json::Value::as_f64)
            {
                self.config.audio.reverb_amount = (v as f32).clamp(0.0, 1.0);
            }
            self.audio.update_mixer(&self.config.audio);
        }

        self.workspace.locale = UiLocale::from_code(&self.config.locale);
        self.workspace.prediction.enabled = self.config.movement_prediction;
        self.workspace.developer_mode = self.config.developer_mode;
        self.camera.smooth_camera = self.config.render.smooth_camera;
        if self.config.render.vsync != prev_vsync
            || effective_swapchain_vsync(self.config.render.vsync, self.config.render.max_fps)
                != prev_effective_vsync
        {
            self.pending_vsync_reconfigure = true;
        }
        if !self.is_automated_run() {
            let _ = self.config.save_default();
            self.config.window_size = local_window_size;
            self.config.side_pane_width = local_side_pane_width;
        }
        self.push_settings_state();
        if binary_view_toggled
            && matches!(self.screen, AppScreen::Workspace)
            && self.ws.is_some()
        {
            let loc = UiLocale::from_code(&self.config.locale);
            let (msg, action_lbl) = match loc {
                UiLocale::ZhHans => ("已切换二进制视野协议，重连后生效。", "重连"),
                UiLocale::ZhHant => ("已切換二進位視野協定，重連後生效。", "重連"),
                UiLocale::En => ("Binary view protocol updated. Reconnect to apply.", "Reconnect"),
                UiLocale::Ja => ("バイナリ視野プロトコルを変更しました。再接続後に反映されます。", "再接続"),
                UiLocale::Ko => ("바이너리 시야 프로토콜이 변경되었습니다. 재연결 후 적용됩니다.", "재연결"),
                UiLocale::Ru => ("Бинарный протокол обзора изменён. Переподключитесь для применения.", "Переподключиться"),
                UiLocale::Es => ("Protocolo de vista binario actualizado. Reconecta para aplicarlo.", "Reconectar"),
            };
            if let Some(bridge) = self.ui_bridge.as_ref() {
                bridge.send_launcher_toast_with_action(
                    msg,
                    "info",
                    Some("reconnect"),
                    Some(action_lbl),
                    Some(8000),
                );
            } else {
                self.emit_toast(msg, ToastSeverity::Info, 5.0);
            }
        }
        if launcher_dirty {
            self.web_launcher.dirty = true;
        }
    }

    fn handle_launcher_auth_action(&mut self, kind: &str, payload: &serde_json::Value) {
        let locale = UiLocale::from_code(&self.config.locale);
        let address = payload
            .get("address")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let tx = self.web_launcher.bg_tx.clone();

        // Global DMRun Hub Passport actions work even when `address` is empty.
        match kind {
            "hub_byond_start" => {
                let mode = payload
                    .get("mode")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| {
                        if s.eq_ignore_ascii_case("link") {
                            "link".to_string()
                        } else {
                            "login".to_string()
                        }
                    })
                    .unwrap_or_else(|| "login".to_string());
                let bearer = if mode == "link" {
                    let valid_passport = self
                        .config
                        .hub_passport
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && decode_hub_passport_summary(s).is_some())
                        .map(str::to_string);
                    if valid_passport.is_none() {
                        let msg = locale
                            .tr(
                                "请先登录 DMRun Hub 账号后再绑定 BYOND。",
                                "Please sign in to your DMRun Hub account before linking BYOND.",
                            )
                            .to_string();
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                        }
                        self.emit_toast(msg, ToastSeverity::Error, 4.0);
                        return;
                    }
                    valid_passport
                } else {
                    None
                };

                self.web_launcher.cancel_hub_byond_pending();
                let cancel = Arc::new(AtomicBool::new(false));
                self.web_launcher.hub_byond_starting_cancel = Some(Arc::clone(&cancel));
                let origins = derive_hub_api_origins(&self.config.directory_mirrors);

                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let start_res = http.hub_byond_start(&origins, &mode, bearer.as_deref());
                    if cancel.load(Ordering::SeqCst) {
                        return;
                    }
                    match start_res {
                        Err(err) => {
                            let _ = tx.send(WebLauncherBgMsg::HubByondStarted {
                                target_address: address,
                                cancel,
                                result: Err(err),
                            });
                        }
                        Ok(started) => {
                            let hub_origin = started.hub_origin.clone();
                            let session_id = started.session_id.clone();
                            let action = if started.mode == "link" {
                                "hub_byond_link".to_string()
                            } else {
                                "hub_byond_login".to_string()
                            };
                            let max_secs = started.expires_in.clamp(30, 300);
                            let _ = tx.send(WebLauncherBgMsg::HubByondStarted {
                                target_address: address.clone(),
                                cancel: Arc::clone(&cancel),
                                result: Ok(started),
                            });

                            let deadline = Instant::now() + Duration::from_secs(max_secs);
                            let mut consecutive_errors = 0u32;
                            while Instant::now() < deadline {
                                for _ in 0..10 {
                                    if cancel.load(Ordering::SeqCst) {
                                        return;
                                    }
                                    std::thread::sleep(Duration::from_millis(150));
                                }
                                if cancel.load(Ordering::SeqCst) {
                                    return;
                                }
                                match http.hub_byond_poll(&hub_origin, &session_id) {
                                    Ok(HubByondPollResult::Pending) => {
                                        consecutive_errors = 0;
                                    }
                                    Ok(HubByondPollResult::Verified(passport_res)) => {
                                        if !cancel.load(Ordering::SeqCst) {
                                            let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                                                action,
                                                target_address: address,
                                                session_id: Some(session_id),
                                                result: Ok(passport_res),
                                            });
                                        }
                                        return;
                                    }
                                    Ok(HubByondPollResult::Expired) => {
                                        if !cancel.load(Ordering::SeqCst) {
                                            let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                                                action,
                                                target_address: address,
                                                session_id: Some(session_id),
                                                result: Err("byond_session_expired".to_string()),
                                            });
                                        }
                                        return;
                                    }
                                    Ok(HubByondPollResult::Error(err)) => {
                                        if !cancel.load(Ordering::SeqCst) {
                                            let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                                                action,
                                                target_address: address,
                                                session_id: Some(session_id),
                                                result: Err(err),
                                            });
                                        }
                                        return;
                                    }
                                    Err(err) => {
                                        consecutive_errors += 1;
                                        if consecutive_errors >= 10 {
                                            if !cancel.load(Ordering::SeqCst) {
                                                let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                                                    action,
                                                    target_address: address,
                                                    session_id: Some(session_id),
                                                    result: Err(err),
                                                });
                                            }
                                            return;
                                        }
                                    }
                                }
                            }
                            if !cancel.load(Ordering::SeqCst) {
                                let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                                    action,
                                    target_address: address,
                                    session_id: Some(session_id),
                                    result: Err("byond_session_expired".to_string()),
                                });
                            }
                        }
                    }
                });
                return;
            }
            "hub_byond_cancel" => {
                let prev = self.web_launcher.cancel_hub_byond_pending();
                let feedback_addr = prev
                    .as_ref()
                    .map(|p| p.target_address.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(address);
                let msg = locale
                    .tr("已取消 BYOND 验证。", "BYOND verification cancelled.")
                    .to_string();
                if let Some(bridge) = self.ui_bridge.as_ref() {
                    bridge.send_launcher_auth_feedback(&feedback_addr, &msg, false, None);
                }
                self.emit_toast(msg, ToastSeverity::Info, 3.0);
                self.web_launcher.dirty = true;
                self.push_launcher_state();
                return;
            }
            "hub_byond_redeem" => {
                let code = payload
                    .get("code")
                    .or_else(|| payload.get("value"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if code.is_empty() {
                    let msg = locale
                        .tr(
                            "请输入 8 位 BYOND 验证码。",
                            "Please enter the 8-character BYOND verification code.",
                        )
                        .to_string();
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                    }
                    return;
                }
                let mode = payload
                    .get("mode")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| {
                        if s.eq_ignore_ascii_case("link") {
                            "link".to_string()
                        } else {
                            "login".to_string()
                        }
                    })
                    .unwrap_or_else(|| "login".to_string());
                let bearer = if mode == "link" {
                    let valid_passport = self
                        .config
                        .hub_passport
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && decode_hub_passport_summary(s).is_some())
                        .map(str::to_string);
                    if valid_passport.is_none() {
                        let msg = locale
                            .tr(
                                "请先登录 DMRun Hub 账号后再绑定 BYOND。",
                                "Please sign in to your DMRun Hub account before linking BYOND.",
                            )
                            .to_string();
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                        }
                        return;
                    }
                    valid_passport
                } else {
                    None
                };
                let mut origins = derive_hub_api_origins(&self.config.directory_mirrors);
                if let Some(pref) = self
                    .web_launcher
                    .hub_byond_pending
                    .as_ref()
                    .map(|p| p.hub_origin.trim())
                    .filter(|s| !s.is_empty())
                {
                    if let Some(pos) = origins.iter().position(|o| o.eq_ignore_ascii_case(pref)) {
                        origins.remove(pos);
                    }
                    origins.insert(0, pref.to_string());
                }
                let action = if mode == "link" {
                    "hub_byond_link".to_string()
                } else {
                    "hub_byond_redeem".to_string()
                };
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.hub_byond_redeem(&origins, &code, &mode, bearer.as_deref());
                    let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                        action,
                        target_address: address,
                        session_id: None,
                        result: res,
                    });
                });
                return;
            }
            "hub_send_code" => {
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let purpose = payload
                    .get("purpose")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("register")
                    .to_string();
                let origins = derive_hub_api_origins(&self.config.directory_mirrors);
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.hub_send_code(&origins, &email, &purpose);
                    let _ = tx.send(WebLauncherBgMsg::HubCodeSent {
                        target_address: address,
                        result: res,
                    });
                });
                return;
            }
            "hub_bind_dmrun" => {
                let Some(bearer) = self
                    .config
                    .hub_passport
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && decode_hub_passport_summary(s).is_some())
                    .map(str::to_string)
                else {
                    let msg = locale
                        .tr(
                            "请先登录 BYOND 获取通行证后再绑定 DMRun 账号。",
                            "Please sign in with BYOND first before binding a DMRun account.",
                        )
                        .to_string();
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                    }
                    self.emit_toast(msg, ToastSeverity::Error, 4.0);
                    return;
                };
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let code = payload
                    .get("code")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let password = payload
                    .get("password")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let key = payload
                    .get("key")
                    .or_else(|| payload.get("playerName"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let origins = derive_hub_api_origins(&self.config.directory_mirrors);
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.hub_bind_dmrun(
                        &origins,
                        &bearer,
                        &email,
                        &code,
                        &password,
                        key.as_deref(),
                    );
                    let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                        action: "hub_bind_dmrun".to_string(),
                        target_address: address,
                        session_id: None,
                        result: res,
                    });
                });
                return;
            }
            "hub_email_login" => {
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let password = payload
                    .get("password")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let origins = derive_hub_api_origins(&self.config.directory_mirrors);
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.hub_email_login(&origins, &email, &password);
                    let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                        action: "hub_email_login".to_string(),
                        target_address: address,
                        session_id: None,
                        result: res,
                    });
                });
                return;
            }
            "hub_email_register" => {
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let code = payload
                    .get("code")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let key = payload
                    .get("key")
                    .or_else(|| payload.get("playerName"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let password = payload
                    .get("password")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let origins = derive_hub_api_origins(&self.config.directory_mirrors);
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.hub_email_register(&origins, &email, &code, &key, &password);
                    let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                        action: "hub_email_register".to_string(),
                        target_address: address,
                        session_id: None,
                        result: res,
                    });
                });
                return;
            }
            "hub_reset_password" => {
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let code = payload
                    .get("code")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let password = payload
                    .get("password")
                    .or_else(|| payload.get("new_password"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let origins = derive_hub_api_origins(&self.config.directory_mirrors);
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.hub_reset_password(&origins, &email, &code, &password);
                    let _ = tx.send(WebLauncherBgMsg::PasswordReset {
                        address,
                        result: res,
                    });
                });
                return;
            }
            "hub_external_start" => {
                let provider_id = payload
                    .get("providerId")
                    .or_else(|| payload.get("provider_id"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if provider_id.is_empty() {
                    let msg = locale
                        .tr("未指定社区通行证认证源。", "Missing external SSO provider.")
                        .to_string();
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                    }
                    return;
                }
                let mode = payload
                    .get("mode")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| s.eq_ignore_ascii_case("link"))
                    .map(|_| "link".to_string())
                    .unwrap_or_else(|| "login".to_string());
                let bearer = if mode == "link" {
                    let valid_passport = self
                        .config
                        .hub_passport
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && decode_hub_passport_summary(s).is_some())
                        .map(str::to_string);
                    if valid_passport.is_none() {
                        let msg = locale
                            .tr(
                                "请先登录 DMRun 全局通行证后再绑定社区账号。",
                                "Please sign in to DMRun Passport before linking a community account.",
                            )
                            .to_string();
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                        }
                        self.emit_toast(msg, ToastSeverity::Error, 4.0);
                        return;
                    }
                    valid_passport
                } else {
                    None
                };

                self.web_launcher.cancel_hub_external_pending();
                let origins = derive_hub_api_origins(&self.config.directory_mirrors);
                let mut cb_origins = origins.clone();
                cb_origins.push("http://127.0.0.1".to_string());
                let listener = match DesktopSsoListener::start_with_origins(
                    self.rt.handle(),
                    &address,
                    &cb_origins,
                ) {
                    Ok(l) => l,
                    Err(err) => {
                        let msg = format!(
                            "{} {err}",
                            locale.tr("无法启动本地回调监听：", "Failed to start SSO listener:")
                        );
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                        }
                        self.emit_toast(msg, ToastSeverity::Error, 5.0);
                        return;
                    }
                };
                let desktop_port = listener.port;
                let desktop_state = listener.state.clone();
                if let Some((_, _, mut prev)) = self.web_launcher.sso.take() {
                    prev.cancel();
                }
                self.web_launcher.sso = Some((
                    address.clone(),
                    format!("hub_ext:{provider_id}"),
                    listener,
                ));

                let cancel = Arc::new(AtomicBool::new(false));
                self.web_launcher.hub_external_starting_cancel = Some(Arc::clone(&cancel));
                let pid_clone = provider_id.clone();
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let start_res = http.hub_external_start(
                        &origins,
                        &pid_clone,
                        &mode,
                        bearer.as_deref(),
                        desktop_port,
                        &desktop_state,
                    );
                    if cancel.load(Ordering::SeqCst) {
                        return;
                    }
                    match start_res {
                        Err(err) => {
                            let _ = tx.send(WebLauncherBgMsg::HubExternalStarted {
                                target_address: address,
                                provider_id: pid_clone,
                                cancel,
                                result: Err(err),
                            });
                        }
                        Ok(started) => {
                            let hub_origin = started.hub_origin.clone();
                            let session_id = started.session_id.clone();
                            let action = if started.mode == "link" {
                                "hub_external_link".to_string()
                            } else {
                                "hub_external_login".to_string()
                            };
                            let max_secs = started.expires_in.clamp(30, 600);
                            let _ = tx.send(WebLauncherBgMsg::HubExternalStarted {
                                target_address: address.clone(),
                                provider_id: pid_clone,
                                cancel: Arc::clone(&cancel),
                                result: Ok(started),
                            });

                            // Resilient fallback poll in case the OS browser blocks localhost redirect.
                            let deadline = Instant::now() + Duration::from_secs(max_secs);
                            let mut consecutive_errors = 0u32;
                            while Instant::now() < deadline {
                                for _ in 0..10 {
                                    if cancel.load(Ordering::SeqCst) {
                                        return;
                                    }
                                    std::thread::sleep(Duration::from_millis(200));
                                }
                                if cancel.load(Ordering::SeqCst) {
                                    return;
                                }
                                match http.hub_external_poll(&hub_origin, &session_id) {
                                    Ok(HubExternalPollResult::Pending) => {
                                        consecutive_errors = 0;
                                    }
                                    Ok(HubExternalPollResult::Verified(passport_res)) => {
                                        if !cancel.load(Ordering::SeqCst) {
                                            let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                                                action,
                                                target_address: address,
                                                session_id: Some(session_id),
                                                result: Ok(passport_res),
                                            });
                                        }
                                        return;
                                    }
                                    Ok(HubExternalPollResult::Expired) => {
                                        return;
                                    }
                                    Ok(HubExternalPollResult::Error(err)) => {
                                        if !cancel.load(Ordering::SeqCst) {
                                            let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                                                action,
                                                target_address: address,
                                                session_id: Some(session_id),
                                                result: Err(err),
                                            });
                                        }
                                        return;
                                    }
                                    Err(err) => {
                                        consecutive_errors += 1;
                                        if consecutive_errors >= 10 {
                                            if !cancel.load(Ordering::SeqCst) {
                                                let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                                                    action,
                                                    target_address: address,
                                                    session_id: Some(session_id),
                                                    result: Err(err),
                                                });
                                            }
                                            return;
                                        }
                                    }
                                }
                            }
                        }
                    }
                });
                return;
            }
            "hub_external_cancel" => {
                let prev = self.web_launcher.cancel_hub_external_pending();
                if let Some((addr, pid, mut listener)) = self.web_launcher.sso.take() {
                    if pid.starts_with("hub_ext:") {
                        listener.cancel();
                    } else {
                        self.web_launcher.sso = Some((addr, pid, listener));
                    }
                }
                let feedback_addr = prev
                    .as_ref()
                    .map(|p| p.target_address.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(address);
                let msg = locale
                    .tr("已取消社区通行证登录。", "External SSO sign-in cancelled.")
                    .to_string();
                if let Some(bridge) = self.ui_bridge.as_ref() {
                    bridge.send_launcher_auth_feedback(&feedback_addr, &msg, false, None);
                }
                self.emit_toast(msg, ToastSeverity::Info, 3.0);
                self.web_launcher.dirty = true;
                self.push_launcher_state();
                return;
            }
            "hub_logout" => {
                self.web_launcher.cancel_hub_byond_pending();
                self.web_launcher.cancel_hub_external_pending();
                let _ = self.mutate_config_persisted(|cfg| {
                    cfg.hub_passport = None;
                });
                let msg = locale
                    .tr("已退出 DMRun Hub 全局账号。", "Signed out of DMRun Hub account.")
                    .to_string();
                if let Some(bridge) = self.ui_bridge.as_ref() {
                    bridge.send_launcher_auth_feedback(&address, &msg, false, None);
                }
                self.emit_toast(msg, ToastSeverity::Info, 3.0);
                self.push_settings_state();
                self.web_launcher.dirty = true;
                self.push_launcher_state();
                return;
            }
            _ => {}
        }

        let Ok(ParsedAddress::Dmrun(ep)) = parse_address(&address) else {
            let msg = locale
                .tr("服务器地址无效。", "Invalid server address.")
                .to_string();
            if let Some(bridge) = self.ui_bridge.as_ref() {
                bridge.send_launcher_auth_feedback(&address, &msg, true, None);
            }
            return;
        };
        match kind {
            "login" | "email_login" => {
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let password = payload
                    .get("password")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http
                        .auth_login(&ep, &email, &password)
                        .map(|s| (s.key, s.session_token));
                    let _ = tx.send(WebLauncherBgMsg::AuthDone {
                        address,
                        result: res,
                    });
                });
            }
            "send_code" => {
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let purpose = payload
                    .get("purpose")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("register")
                    .to_string();
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.auth_send_code(&ep, &email, &purpose);
                    let _ = tx.send(WebLauncherBgMsg::CodeSent {
                        address,
                        result: res,
                    });
                });
            }
            "register" | "email_register" => {
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let password = payload
                    .get("password")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let key = payload
                    .get("key")
                    .or_else(|| payload.get("playerName"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let code = payload
                    .get("code")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string);
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http
                        .auth_register(&ep, &email, &password, &key, code.as_deref())
                        .map(|s| (s.key, s.session_token));
                    let _ = tx.send(WebLauncherBgMsg::AuthDone {
                        address,
                        result: res,
                    });
                });
            }
            "reset_password" => {
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let code = payload
                    .get("code")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let password = payload
                    .get("password")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.auth_reset_password(&ep, &email, &code, &password);
                    let _ = tx.send(WebLauncherBgMsg::PasswordReset {
                        address,
                        result: res,
                    });
                });
            }
            "pubkey" => {
                let cached_auth_cfg = self
                    .lookup_server_probe(&address, &ep.http_base)
                    .and_then(|p| p.auth_config.as_ref());
                if cached_auth_cfg
                    .is_some_and(|cfg| !crate::ui::launcher::auth_config_allows_pubkey(cfg))
                {
                    let msg = crate::ui::launcher::localize_launcher_auth_error(
                        locale,
                        "pubkey_disabled",
                    );
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                    }
                    self.emit_toast(msg, ToastSeverity::Warning, 5.0);
                    return;
                }
                let check_cfg = cached_auth_cfg.is_none();
                let key = payload
                    .get("key")
                    .or_else(|| payload.get("playerName"))
                    .and_then(serde_json::Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(self.config.player_name.as_str())
                    .to_string();
                let id = match self.web_launcher.ensure_local_identity(self.is_automated_run()) {
                    Ok(id) => id,
                    Err(err) => {
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &err, true, None);
                        }
                        return;
                    }
                };
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = if check_cfg
                        && http
                            .fetch_auth_config(&ep)
                            .ok()
                            .is_some_and(|cfg| !crate::ui::launcher::auth_config_allows_pubkey(&cfg))
                    {
                        Err("pubkey_disabled".to_string())
                    } else {
                        http.auth_pubkey_tofu_login(&ep, &key, &id)
                            .map(|s| (s.key, s.session_token))
                            .map_err(crate::ui::launcher::map_pubkey_auth_error)
                    };
                    let _ = tx.send(WebLauncherBgMsg::AuthDone {
                        address,
                        result: res,
                    });
                });
            }
            "token" | "paste_token" => {
                let token = payload
                    .get("token")
                    .or_else(|| payload.get("value"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http
                        .auth_me(&ep, &token)
                        .map(|s| (s.key, s.session_token));
                    let _ = tx.send(WebLauncherBgMsg::AuthDone {
                        address,
                        result: res,
                    });
                });
            }
            "passport" | "paste_passport" => {
                let mut passport = payload
                    .get("passport")
                    .or_else(|| payload.get("value"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if passport.is_empty()
                    && payload
                        .get("useHubPassport")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false)
                {
                    if let Some(saved) = self.config.hub_passport.as_deref() {
                        passport = saved.trim().to_string();
                    }
                }
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http
                        .auth_passport_exchange(&ep, &passport)
                        .map(|s| (s.key, s.session_token));
                    let _ = tx.send(WebLauncherBgMsg::AuthDone {
                        address,
                        result: res,
                    });
                });
            }
            other => {
                let msg = format!(
                    "{} ({other})",
                    locale.tr("不支持的认证操作类型。", "Unsupported authentication action.")
                );
                if let Some(bridge) = self.ui_bridge.as_ref() {
                    bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                }
            }
        }
    }

    fn start_local_dme(
        &mut self,
        dme_path: &str,
        port_override: Option<u16>,
        lenient: bool,
        defines: &[String],
    ) {
        let locale = UiLocale::from_code(&self.config.locale);
        let trimmed = dme_path.trim();
        if trimmed.is_empty() {
            self.emit_toast(
                locale.tr("请先选择 .dme 工程文件。", "Select a .dme project file first."),
                ToastSeverity::Warning,
                4.0,
            );
            return;
        }
        let Some(dmrun_bin) = discover_dmrun_binary() else {
            let avail = probe_studio_availability();
            let is_zh = locale.is_zh();
            self.emit_toast(avail.friendly_error(is_zh), ToastSeverity::Error, 6.0);
            return;
        };
        let port = port_override.filter(|&p| p > 0).unwrap_or_else(|| {
            std::net::TcpListener::bind(("127.0.0.1", 0))
                .and_then(|l| l.local_addr())
                .map(|a| a.port())
                .unwrap_or(8380)
        });
        self.web_launcher.running_dme = None;
        let mut cmd = std::process::Command::new(&dmrun_bin);
        cmd.arg("run")
            .arg(trimmed)
            .arg("--http")
            .arg(port.to_string());
        if lenient {
            cmd.arg("--lenient");
        }
        for d in defines {
            let s = d.trim();
            if !s.is_empty() {
                cmd.arg("-D").arg(s);
            }
        }
        cmd.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        match cmd.spawn() {
            Ok(child) => {
                let pid = child.id();
                let http_url = format!("http://127.0.0.1:{port}");
                self.web_launcher.running_dme = Some(RunningLocalDme {
                    path: trimmed.to_string(),
                    http_url: http_url.clone(),
                    pid,
                    child,
                });
                self.emit_toast(
                    format!(
                        "{} {http_url}",
                        locale.tr("本地世界已启动：", "Local world started at:")
                    ),
                    ToastSeverity::Success,
                    4.0,
                );
                self.web_launcher.dirty = true;
            }
            Err(err) => {
                self.emit_toast(
                    format!(
                        "{} {err}",
                        locale.tr("无法启动本地世界：", "Failed to start local world:")
                    ),
                    ToastSeverity::Error,
                    5.0,
                );
            }
        }
    }

    fn handle_launcher_native_action(&mut self, action: &str, payload: &serde_json::Value) -> bool {
        let locale = UiLocale::from_code(&self.config.locale);
        match action {
            "launcher_refresh_directory" => {
                self.refresh_directory_async(payload.get("mirror").and_then(|m| m.as_str()));
                true
            }
            "launcher_probe_server" => {
                if let Some(addr) = payload.get("address").and_then(serde_json::Value::as_str) {
                    self.probe_server_async(addr.to_string());
                }
                true
            }
            "launcher_launch_game" => {
                let addr = payload
                    .get("address")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                let player = payload
                    .get("playerName")
                    .or_else(|| payload.get("player_name"))
                    .and_then(serde_json::Value::as_str);
                let token = payload
                    .get("sessionToken")
                    .or_else(|| payload.get("session_token"))
                    .and_then(serde_json::Value::as_str);
                let title = payload.get("title").and_then(serde_json::Value::as_str);
                self.launch_game_with_hub_passport(addr, player, token, title);
                true
            }
            "launcher_save_favorite" => {
                let addr = payload
                    .get("address")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                if !addr.is_empty() {
                    let name = payload
                        .get("name")
                        .and_then(serde_json::Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(addr);
                    let desc = payload
                        .get("description")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                        .trim();
                    let featured = payload
                        .get("featured")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false);
                    let addr_s = addr.to_string();
                    let name_s = name.to_string();
                    let desc_s = desc.to_string();
                    let _ = self.mutate_config_persisted(|cfg| {
                        if let Some(existing) = cfg
                            .favorites
                            .iter_mut()
                            .find(|f| f.address.eq_ignore_ascii_case(&addr_s))
                        {
                            existing.name = name_s;
                            existing.description = desc_s;
                            existing.featured = featured;
                        } else {
                            cfg.favorites.push(FavoriteServer {
                                name: name_s,
                                address: addr_s,
                                description: desc_s,
                                featured,
                            });
                        }
                    });
                    self.emit_toast(
                        locale.tr("已保存至收藏站点。", "Saved to favorites."),
                        ToastSeverity::Success,
                        3.0,
                    );
                    self.web_launcher.dirty = true;
                }
                true
            }
            "launcher_remove_favorite" => {
                if let Some(addr) = payload
                    .get("address")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                {
                    let addr_s = addr.to_string();
                    let mut removed = false;
                    let _ = self.mutate_config_persisted(|cfg| {
                        let before = cfg.favorites.len();
                        cfg.favorites
                            .retain(|f| !f.address.eq_ignore_ascii_case(&addr_s));
                        removed = cfg.favorites.len() != before;
                    });
                    if removed {
                        self.emit_toast(
                            locale.tr("已移除收藏站点。", "Removed favorite server."),
                            ToastSeverity::Info,
                            3.0,
                        );
                        self.web_launcher.dirty = true;
                    }
                }
                true
            }
            "launcher_start_sso" => {
                let addr = payload
                    .get("address")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
                let provider_id = payload
                    .get("providerId")
                    .or_else(|| payload.get("provider_id"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
                let sso_action = payload
                    .get("action")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("login");
                let Ok(ParsedAddress::Dmrun(ep)) = parse_address(&addr) else {
                    self.emit_toast(
                        locale.tr("服务器地址无效。", "Invalid server address."),
                        ToastSeverity::Error,
                        4.0,
                    );
                    return true;
                };
                let _ = self.start_desktop_sso_handoff(&ep, &addr, &provider_id, sso_action, None);
                true
            }
            "launcher_cancel_sso" => {
                self.pending_launch = None;
                let payload_addr = payload
                    .get("address")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
                let cancelled_addr =
                    if let Some((addr, _, mut listener)) = self.web_launcher.sso.take() {
                        listener.cancel();
                        addr
                    } else {
                        payload_addr
                    };
                let msg = locale
                    .tr("已取消浏览器登录。", "Browser sign-in cancelled.")
                    .to_string();
                if let Some(bridge) = self.ui_bridge.as_ref() {
                    bridge.send_launcher_auth_feedback(&cancelled_addr, &msg, false, None);
                }
                self.emit_toast(msg, ToastSeverity::Info, 3.0);
                self.web_launcher.dirty = true;
                self.push_launcher_state();
                true
            }
            "launcher_close_auth_modal" => {
                self.pending_launch = None;
                true
            }
            "launcher_pick_path" => {
                if self.is_automated_run() {
                    return true;
                }
                let target = payload
                    .get("target")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("studio_workspace")
                    .to_string();
                let kind = payload
                    .get("kind")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(if target == "local_dme" { "dme" } else { "folder" })
                    .to_string();
                let initial_dir = payload
                    .get("initialDir")
                    .or_else(|| payload.get("initial_dir"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
                    .or_else(|| match target.as_str() {
                        "studio_workspace" => {
                            let ws = self.config.studio_workspace.trim();
                            (!ws.is_empty()).then(|| PathBuf::from(ws))
                        }
                        "local_dir" | "local_dme" => Some(self.web_launcher.local_dir.clone()),
                        _ => None,
                    });
                let port = payload
                    .get("port")
                    .and_then(serde_json::Value::as_u64)
                    .map(|p| p as u16)
                    .filter(|&p| p > 0);
                let lenient = payload
                    .get("lenient")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(true);
                let title = match target.as_str() {
                    "studio_workspace" => locale
                        .tr("选择工坊工作区文件夹", "Select Studio Workspace Folder")
                        .to_string(),
                    "local_dir" => locale
                        .tr("选择本地世界文件夹", "Select Local Worlds Folder")
                        .to_string(),
                    "local_dme" => locale
                        .tr("选择 .dme 项目文件", "Select .dme Project File")
                        .to_string(),
                    _ => locale.tr("选择路径", "Select Path").to_string(),
                };
                let tx = self.web_launcher.bg_tx.clone();
                self.rt.spawn_blocking(move || {
                    let result =
                        pick_native_path(&kind, initial_dir.as_deref(), Some(&title));
                    let _ = tx.send(WebLauncherBgMsg::PathPicked {
                        target,
                        port,
                        lenient,
                        result,
                    });
                });
                true
            }
            "launcher_logout_sso" => {
                let raw_addr = payload
                    .get("address")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                let domain_key = payload
                    .get("domainKey")
                    .or_else(|| payload.get("domain_key"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                let logout_all = payload
                    .get("all")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false)
                    || (domain_key.is_empty()
                        && (raw_addr.is_empty()
                            || raw_addr.eq_ignore_ascii_case("all")
                            || raw_addr == "*"));
                if !domain_key.is_empty() {
                    let mut revoked_tokens: Vec<(String, String)> = Vec::new();
                    let _ = self.mutate_config_persisted(|cfg| {
                        if let Some(removed) = cfg.sso_domain_sessions.remove(domain_key) {
                            for st in &removed.stations {
                                let norm = normalize_http_base_key(st);
                                let keys_to_drop: Vec<String> = cfg
                                    .session_tokens
                                    .keys()
                                    .filter(|k| normalize_http_base_key(k) == norm)
                                    .cloned()
                                    .collect();
                                for k in keys_to_drop {
                                    if let Some(tok) = cfg.session_tokens.remove(&k) {
                                        if !tok.trim().is_empty() {
                                            revoked_tokens.push((k, tok));
                                        }
                                    }
                                }
                            }
                        }
                    });
                    for (addr_key, token) in revoked_tokens {
                        if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(&addr_key) {
                            self.rt.spawn_blocking(move || {
                                let _ = HttpClient::new().auth_logout(&ep, &token);
                            });
                        }
                    }
                    let msg = locale.tr("已退出该社区 SSO 登录态。", "Signed out of community SSO domain.");
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_launcher_auth_feedback(raw_addr, msg, false, None);
                    }
                    self.emit_toast(msg, ToastSeverity::Info, 3.0);
                    self.web_launcher.dirty = true;
                    self.push_launcher_state();
                } else if logout_all {
                    let mut drained = std::collections::HashMap::new();
                    let _ = self.mutate_config_persisted(|cfg| {
                        drained = std::mem::take(&mut cfg.session_tokens);
                        cfg.sso_domain_sessions.clear();
                    });
                    let mut revoked_any = false;
                    for (addr_key, token) in drained {
                        if token.trim().is_empty() {
                            continue;
                        }
                        revoked_any = true;
                        if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(&addr_key) {
                            self.rt.spawn_blocking(move || {
                                let _ = HttpClient::new().auth_logout(&ep, &token);
                            });
                        }
                    }
                    let msg = if revoked_any {
                        locale.tr("已退出全部站点登录。", "Signed out of all stations.")
                    } else {
                        locale.tr("当前没有已保存的登录会话。", "No saved sessions to sign out.")
                    };
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_launcher_auth_feedback("", msg, false, None);
                    }
                    self.emit_toast(msg, ToastSeverity::Info, 3.0);
                    self.web_launcher.dirty = true;
                    self.push_launcher_state();
                } else {
                    let (base, ep_opt) = match parse_address(raw_addr) {
                        Ok(ParsedAddress::Dmrun(ep)) => (ep.http_base.clone(), Some(ep)),
                        _ => (raw_addr.to_string(), None),
                    };
                    let stripped = base.trim_end_matches('/').to_string();
                    let with_slash = if stripped.is_empty() {
                        base.clone()
                    } else {
                        format!("{stripped}/")
                    };
                    let norm_station = normalize_http_base_key(&base);
                    let keys = [raw_addr.to_string(), base, stripped, with_slash];
                    let mut tokens_to_revoke: Vec<String> = Vec::new();
                    let _ = self.mutate_config_persisted(|cfg| {
                        for key in &keys {
                            if let Some(tok) = cfg.session_tokens.remove(key) {
                                if !tok.trim().is_empty() && !tokens_to_revoke.contains(&tok) {
                                    tokens_to_revoke.push(tok);
                                }
                            }
                        }
                        cfg.sso_domain_sessions.retain(|_, dom| {
                            dom.stations
                                .retain(|s| !s.eq_ignore_ascii_case(&norm_station));
                            !dom.stations.is_empty()
                        });
                    });
                    if let Some(ep) = ep_opt {
                        for token in tokens_to_revoke {
                            let ep_clone = ep.clone();
                            self.rt.spawn_blocking(move || {
                                let _ = HttpClient::new().auth_logout(&ep_clone, &token);
                            });
                        }
                    }
                    let msg = locale.tr("已退出当前站点登录。", "Signed out of station.");
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_launcher_auth_feedback(raw_addr, msg, false, None);
                    }
                    self.emit_toast(msg, ToastSeverity::Info, 3.0);
                    self.web_launcher.dirty = true;
                    self.push_launcher_state();
                }
                true
            }
            "launcher_auth_submit" => {
                if let Some(kind) = payload.get("kind").and_then(serde_json::Value::as_str) {
                    self.handle_launcher_auth_action(kind, payload);
                }
                true
            }
            "launcher_auth_login" => {
                self.handle_launcher_auth_action("login", payload);
                true
            }
            "launcher_auth_send_code" => {
                self.handle_launcher_auth_action("send_code", payload);
                true
            }
            "launcher_auth_register" => {
                self.handle_launcher_auth_action("register", payload);
                true
            }
            "launcher_auth_reset_password" => {
                self.handle_launcher_auth_action("reset_password", payload);
                true
            }
            "launcher_auth_pubkey" => {
                self.handle_launcher_auth_action("pubkey", payload);
                true
            }
            "launcher_auth_token" => {
                self.handle_launcher_auth_action("token", payload);
                true
            }
            "launcher_auth_passport" => {
                self.handle_launcher_auth_action("passport", payload);
                true
            }
            "launcher_scan_local" => {
                let req = payload
                    .get("dir")
                    .or_else(|| payload.get("path"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                let go_parent = payload
                    .get("parent")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                let base_dir = if req.is_empty() {
                    self.web_launcher.local_dir.clone()
                } else {
                    PathBuf::from(req)
                };
                let target = if go_parent || req == ".." {
                    base_dir
                        .parent()
                        .map(PathBuf::from)
                        .unwrap_or(base_dir)
                } else {
                    base_dir
                };
                self.web_launcher.scan_dir(target);
                true
            }
            "launcher_run_local_dme" => {
                let dme_path = payload
                    .get("dmePath")
                    .or_else(|| payload.get("path"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                let port = payload
                    .get("port")
                    .and_then(serde_json::Value::as_u64)
                    .map(|p| p as u16)
                    .filter(|&p| p > 0);
                let lenient = payload
                    .get("lenient")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(true);
                let defines: Vec<String> = payload
                    .get("defines")
                    .and_then(serde_json::Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|d| d.as_str().map(str::trim))
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                self.start_local_dme(dme_path, port, lenient, &defines);
                true
            }
            "launcher_stop_local_dme" => {
                if self.web_launcher.running_dme.take().is_some() {
                    self.emit_toast(
                        locale.tr("已停止本地世界进程。", "Stopped local world server."),
                        ToastSeverity::Info,
                        3.0,
                    );
                    self.web_launcher.dirty = true;
                }
                true
            }
            "launcher_open_studio" => {
                let persona = payload
                    .get("persona")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("atelier")
                    .to_string();
                let workspace = payload
                    .get("workspace")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| self.config.studio_workspace.clone());
                let force_local = payload
                    .get("remote")
                    .and_then(serde_json::Value::as_bool)
                    == Some(false);
                let remote_url = if force_local {
                    String::new()
                } else {
                    payload
                        .get("remoteUrl")
                        .or_else(|| payload.get("remote_url"))
                        .and_then(serde_json::Value::as_str)
                        .map(str::trim)
                        .map(str::to_string)
                        .unwrap_or_else(|| self.config.studio_remote_url.clone())
                };
                let remote_token = if force_local {
                    String::new()
                } else {
                    payload
                        .get("remoteToken")
                        .or_else(|| payload.get("remote_token"))
                        .and_then(serde_json::Value::as_str)
                        .map(str::trim)
                        .map(str::to_string)
                        .unwrap_or_else(|| self.config.studio_remote_token.clone())
                };
                let in_webview = payload
                    .get("inWebview")
                    .or_else(|| payload.get("in_webview"))
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(true);
                let save_ws = !workspace.trim().is_empty();
                let save_remote_url = !force_local
                    && (payload.get("remoteUrl").is_some() || payload.get("remote_url").is_some());
                let save_remote_token = !force_local
                    && (payload.get("remoteToken").is_some()
                        || payload.get("remote_token").is_some());
                if save_ws || save_remote_url || save_remote_token {
                    let ws_clone = workspace.clone();
                    let url_clone = remote_url.clone();
                    let tok_clone = remote_token.clone();
                    let _ = self.mutate_config_persisted(|cfg| {
                        if save_ws {
                            cfg.studio_workspace = ws_clone;
                        }
                        if save_remote_url {
                            cfg.studio_remote_url = url_clone;
                        }
                        if save_remote_token {
                            cfg.studio_remote_token = tok_clone;
                        }
                    });
                }
                self.handle_open_studio(persona, workspace, remote_url, remote_token, in_webview);
                self.web_launcher.dirty = true;
                true
            }
            "launcher_close_studio" => {
                if let Some(bridge) = self.ui_bridge.as_ref() {
                    bridge.send_studio_embed_close();
                }
                true
            }
            "launcher_refresh_studio" => {
                if let Some(ws) = payload
                    .get("workspace")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    self.config.studio_workspace = ws.to_string();
                }
                if let Some(url) = payload
                    .get("remoteUrl")
                    .or_else(|| payload.get("remote_url"))
                    .and_then(serde_json::Value::as_str)
                {
                    self.config.studio_remote_url = url.trim().to_string();
                }
                if let Some(tok) = payload
                    .get("remoteToken")
                    .or_else(|| payload.get("remote_token"))
                    .and_then(serde_json::Value::as_str)
                {
                    self.config.studio_remote_token = tok.trim().to_string();
                }
                let remote = payload
                    .get("remote")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(!self.config.studio_remote_url.trim().is_empty());
                self.refresh_studio_async(remote);
                true
            }
            "save_sso_providers" => {
                if let Some(val) = payload
                    .get("providers")
                    .or_else(|| payload.get("ssoProviders"))
                {
                    match serde_json::from_value::<Vec<SsoProviderConfig>>(val.clone()) {
                        Ok(list) => {
                            let _ = self.mutate_config_persisted(|cfg| {
                                cfg.sso_providers = list;
                            });
                            self.push_settings_state();
                            self.web_launcher.dirty = true;
                            self.emit_toast(
                                locale.tr("已更新 SSO 登录配置。", "Saved SSO providers."),
                                ToastSeverity::Success,
                                4.0,
                            );
                        }
                        Err(err) => {
                            self.emit_toast(
                                format!("Invalid SSO providers payload: {err}"),
                                ToastSeverity::Error,
                                5.0,
                            );
                        }
                    }
                }
                true
            }
            "save_directory_mirrors" => {
                if let Some(arr) = payload
                    .get("mirrors")
                    .or_else(|| payload.get("directoryMirrors"))
                    .and_then(serde_json::Value::as_array)
                {
                    let mut out = Vec::new();
                    for item in arr {
                        if let Some(raw) = item.as_str() {
                            if let Ok(u) = normalize_directory_mirror_url(raw) {
                                if !out.contains(&u) {
                                    out.push(u);
                                }
                            }
                        }
                    }
                    let next_mirrors = if out.is_empty() {
                        default_directory_mirrors()
                    } else {
                        out
                    };
                    let _ = self.mutate_config_persisted(|cfg| {
                        cfg.directory_mirrors = next_mirrors;
                    });
                    self.push_settings_state();
                    self.refresh_directory_async(None);
                    self.emit_toast(
                        locale.tr("已更新站点目录镜像源。", "Updated directory mirrors."),
                        ToastSeverity::Success,
                        4.0,
                    );
                }
                true
            }
            "register_protocol" => {
                if !self.is_automated_run() {
                    match std::env::current_exe()
                        .map_err(|e| format!("Failed to locate executable: {e}"))
                        .and_then(|exe| crate::protocol::register_os_protocol_handler(&exe))
                    {
                        Ok(detail) => {
                            self.emit_toast(
                                format!(
                                    "{} {detail}",
                                    locale.tr(
                                        "已注册 dmrun:// 与 dmruns:// 协议：",
                                        "Registered dmrun:// & dmruns:// handlers:",
                                    )
                                ),
                                ToastSeverity::Success,
                                5.0,
                            );
                        }
                        Err(err) => {
                            self.emit_toast(
                                format!(
                                    "{} {err}",
                                    locale.tr("协议注册失败：", "Protocol registration failed:")
                                ),
                                ToastSeverity::Error,
                                6.0,
                            );
                        }
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn effective_viewport_config(&self) -> ViewportConfig {
        self.config
            .render
            .map_scaling
            .apply_to_viewport(self.workspace.map_viewport_config())
    }

    fn exit_needs_confirmation(&self, shell_ready: bool) -> bool {
        if !shell_ready || self.quitting || self.is_automated_run() || self.updater_exiting {
            return false;
        }
        // A second game close keeps its existing fast-exit behavior. In the
        // editor, repeated close events must not discard a user's draft.
        if self.studio_draft_dirty && matches!(self.screen, AppScreen::Launcher) {
            return true;
        }
        matches!(self.screen, AppScreen::Workspace)
            && self.workspace.connected
            && !self.exit_confirm_pending
    }

    fn should_confirm_window_exit(&self) -> bool {
        self.exit_needs_confirmation(self.ui_bridge.as_ref().is_some_and(|b| b.is_shell_ready()))
    }

    fn disconnect(&mut self) {
        self.disconnect_inner(true);
    }

    fn disconnect_inner(&mut self, send_launcher_mode: bool) {
        self.last_disconnect_intentional = true;
        self.exit_confirm_pending = false;
        if let Some(ws) = self.ws.take() {
            ws.disconnect();
        }
        self.active_endpoint = None;
        self.current_view = None;
        self.hit_test_cache.clear();
        self.view_rev = self.view_rev.wrapping_add(1);
        self.assets.detach();
        self.audio.detach();
        self.webview.clear();
        self.known_webview_ids.clear();
        self.workspace.set_http_origin(None);
        self.workspace.set_cache_scope(None);
        self.pending_clock_sync = None;
        self.server_wt_anchor = None;
        self.pending_flicks.clear();
        self.pending_animates.clear();
        self.stage_pointer = StagePointerState::default();
        self.last_view_meta = None;
        self.submaps_dirty = false;
        self.had_submaps = false;
        self.cache_scope = None;
        self.map_format = None;
        self.hit_test_cache.set_map_format(None);
        if let Some(bridge) = self.ui_bridge.as_ref() {
            bridge.set_remote_server(None);
            bridge.send_session_reset();
            if send_launcher_mode {
                bridge.send_mode(NativeMode::Launcher);
            }
        }
        if send_launcher_mode {
            self.screen = AppScreen::Launcher;
            if self.ui_bridge.is_some() {
                // Always initialize & push launcher data when entering Launcher mode so a
                // game-window process can NEVER display a bare buttonless launcher backdrop.
                self.init_web_launcher_if_needed();
                self.push_launcher_state();
            }
        }
        self.pending_release_gpu_caches = true;
        self.swapchain_dirty = true;
        self.static_present_count = 0;
        self.next_redraw_at = None;
        if let Some(state) = self.gpu_state.as_mut() {
            if let Some(comp) = state.compositor.as_mut() {
                comp.release_transient_caches(&state.gpu.device);
                self.pending_release_gpu_caches = false;
            }
        }
        if send_launcher_mode {
            self.sync_native_webview_visibility();
        }
    }

    /// Synchronize both the wgpu swapchain and the WebView2 composition bounds to the live
    /// physical client rectangle (`GetClientRect(hwnd)` on Windows) so zero black right/bottom
    /// margin can appear during startup, reveal, resize, or DPI scale changes.
    fn sync_window_and_webview_bounds(&mut self, state: &mut GpuSurfaceState) {
        let win_size = state.window.inner_size();
        #[cfg(all(target_os = "windows", feature = "webview"))]
        let (w, h) =
            crate::native_webview::windows_dcomp::client_rect_physical_size_for_window(&state.window)
                .unwrap_or((win_size.width, win_size.height));
        #[cfg(not(all(target_os = "windows", feature = "webview")))]
        let (w, h) = (win_size.width, win_size.height);

        if w > 0 && h > 0 {
            if state.surface_config.width != w || state.surface_config.height != h {
                state.surface_config.width = w;
                state.surface_config.height = h;
                state
                    .surface
                    .configure(&state.gpu.device, &state.surface_config);
                self.swapchain_dirty = true;
                self.static_present_count = 0;
            }
            if let Some(host) = state.native_webview.as_mut() {
                let _ = host.resize(w, h, state.window.scale_factor());
                host.commit();
            }
        }
    }

    /// Pure decision helper for revealing an initially-hidden Win11 DComp window.
    ///
    /// Prevents both startup white-flash (waits for the first dark wgpu frame + WebView2 readiness
    /// when healthy) AND hidden-window deadlocks (when a hidden HWND swapchain returns
    /// `Lost`/`Outdated`/`Timeout` before `ShowWindow(SW_SHOW)` or when DComp falls back to egui,
    /// where `GCLP_HBRBACKGROUND` is already painted dark `#0d1017`).
    fn should_reveal_initial_window(
        elapsed: Duration,
        initial_dark_frame_presented: bool,
        webview_ready: bool,
        no_webview: bool,
        surface_acquire_failed: bool,
    ) -> bool {
        if elapsed >= Duration::from_millis(1200) {
            return true;
        }
        if initial_dark_frame_presented && (webview_ready || no_webview) {
            return true;
        }
        if surface_acquire_failed
            && (webview_ready || no_webview || elapsed >= Duration::from_millis(200))
        {
            return true;
        }
        if webview_ready && elapsed >= Duration::from_millis(150) {
            return true;
        }
        false
    }

    /// Reveal the initially-hidden Win11 DComp window once the first dark wgpu frame has been
    /// presented AND the WebView2 shell is ready (or on swapchain error / 1.2s safety deadline).
    fn maybe_reveal_initial_window(&mut self, state: &mut GpuSurfaceState) {
        self.maybe_reveal_initial_window_ex(state, false);
    }

    fn maybe_reveal_initial_window_ex(
        &mut self,
        state: &mut GpuSurfaceState,
        surface_acquire_failed: bool,
    ) {
        let Some(started_at) = self.pending_initial_reveal else {
            return;
        };
        let shell_ready = self
            .ui_bridge
            .as_ref()
            .is_some_and(|b| b.is_shell_ready());
        let webview_ready = shell_ready || self.initial_webview_nav_completed;
        let no_webview = state.native_webview.is_none();

        if Self::should_reveal_initial_window(
            started_at.elapsed(),
            self.initial_dark_frame_presented,
            webview_ready,
            no_webview,
            surface_acquire_failed,
        ) {
            self.pending_initial_reveal = None;
            self.sync_window_and_webview_bounds(state);
            state.window.set_visible(true);
            state.window.focus_window();
            if let Some(fg) = state
                .native_webview
                .as_ref()
                .and_then(|h| h.is_parent_window_foreground())
            {
                self.window_focused = fg;
                self.audio.set_window_focused(fg, &self.config.audio);
            }
            // Re-sync after ShowWindow in case DWM/DPI adjusts the client rect on first show.
            self.sync_window_and_webview_bounds(state);
            self.swapchain_dirty = true;
            self.static_present_count = 0;
            self.next_redraw_at = None;
            state.window.request_redraw();
        }
    }

    /// Fast, hang-free, flash-free window exit used by BOTH `pending_quit` and `CloseRequested`.
    ///
    /// 1. Immediately hides the OS window (`ShowWindow(SW_HIDE)` + `set_visible(false)`) BEFORE
    ///    tearing down WebView/WS so zero white flash or buttonless backdrop can ever appear.
    /// 2. Persists window layout locally (no blocking network I/O).
    /// 3. Stops WS, audio, studio, and UI bridge WITHOUT switching WebView to `NativeMode::Launcher`.
    /// 4. Drops the native WebView host cleanly while the HWND is hidden, shuts down Tokio with a
    ///    bounded 200ms timeout (never blocking indefinitely on `spawn_blocking`), and exits.
    fn begin_fast_quit(
        &mut self,
        event_loop: &ActiveEventLoop,
        mut active_state: Option<&mut GpuSurfaceState>,
    ) {
        if self.quitting {
            event_loop.exit();
            return;
        }
        self.quitting = true;
        self.pending_quit = false;
        self.pending_initial_reveal = None;

        if let Some(st) = active_state.as_deref_mut().or(self.gpu_state.as_mut()) {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            crate::native_webview::windows_dcomp::hide_window_before_close(&st.window);
            st.window.set_visible(false);
        }

        if !self.is_automated_run() {
            let _ = self.config.save_window_layout_default();
        }

        self.studio_bridge.lock().stop();
        self.disconnect_inner(false);
        self.last_disconnect_intentional = false;
        self.last_disconnect_suppressed = false;
        self.exit_confirm_pending = false;
        self.pending_viewport_config = Some(self.effective_viewport_config());
        if let Some(bridge) = self.ui_bridge.take() {
            bridge.shutdown();
        }

        if let Some(st) = active_state.as_deref_mut().or(self.gpu_state.as_mut()) {
            let _ = st.native_webview.take();
        }

        self.rt.shutdown_bounded();

        if self.updater_exiting {
            std::process::exit(0);
        }
        event_loop.exit();
    }

    /// The server ended this session even if the transport stays open during
    /// shutdown. A periodic status packet in that interval must not revive
    /// the old connection or cancel the shell's pending reboot recovery.
    fn mark_server_session_ended(&mut self) {
        self.workspace.connected = false;
        self.last_disconnect_suppressed = true;
        self.exit_confirm_pending = false;
    }

    fn drain_network_events(&mut self, now_ms: f64) {
        let Some(ws) = self.ws.as_mut() else {
            return;
        };
        let events = ws.poll_events();
        let last_view_idx = events
            .iter()
            .rposition(|ev| matches!(ev, SessionEvent::View(_)));
        let mut iter = events.into_iter().enumerate().peekable();
        while let Some((idx, ev)) = iter.next() {
            // Peek immediately following `ViewEdge` for `View` so `on_view_with_edge_forget`
            // receives this exact frame's `edgeForget` coordinates with zero frame lag.
            let next_edge_forget: Vec<(i32, i32)> = if matches!(ev, SessionEvent::View(_)) {
                match iter.peek() {
                    Some((_, SessionEvent::ViewEdge { edge_forget, .. })) => {
                        edge_forget.iter().map(|&[x, y]| (x, y)).collect()
                    }
                    _ => Vec::new(),
                }
            } else {
                Vec::new()
            };
            // Coalesce backlogged `SessionEvent::View` packets to the newest view in the batch
            // while draining every event by move (zero `Box<DecodedView>` clones).
            if matches!(ev, SessionEvent::View(_))
                && last_view_idx.is_some_and(|last| idx < last)
            {
                continue;
            }
            match ev {
                SessionEvent::Connecting(url) => {
                    self.workspace.connection_status = format!("Connecting to {url}...");
                }
                SessionEvent::Connected { compressed, .. } => {
                    let locale = UiLocale::from_code(&self.config.locale);
                    self.workspace.connected = true;
                    self.workspace.compressed = compressed;
                    self.passport_reauth_attempted_for = None;
                    self.last_disconnect_intentional = false;
                    self.last_disconnect_suppressed = false;
                    self.exit_confirm_pending = false;
                    self.workspace.connection_status =
                        locale.tr("已连接", "Connected").to_string();
                    self.workspace.push_system_note(
                        if compressed {
                            locale.tr(
                                "已连接空间站（已启用 raw-DEFLATE 与增量视野）。",
                                "Connected to station (raw-DEFLATE + view_delta active).",
                            )
                        } else {
                            locale.tr("已连接空间站。", "Connected to station.")
                        },
                        Palette::STATUS_ONLINE,
                    );
                    self.toasts.push(
                        format!(
                            "{} {}",
                            locale.tr("已连接至", "Connected to"),
                            self.workspace.server_title
                        ),
                        ToastSeverity::Success,
                        3.0,
                    );
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_json(&serde_json::json!({
                            "t": "native_session_connected",
                        }));
                    }
                }
                SessionEvent::Disconnected(reason) => {
                    self.workspace.connected = false;
                    self.exit_confirm_pending = false;
                    self.workspace.connection_status = reason.clone();
                    self.workspace.push_system_note(
                        &format!("Disconnected: {reason}"),
                        Palette::STATUS_CORAL,
                    );
                    self.toasts.push(reason.clone(), ToastSeverity::Error, 4.5);
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_json(&serde_json::json!({
                            "t": "native_disconnected",
                            "reason": reason,
                            "intentional": self.last_disconnect_intentional,
                            "suppressed": self.last_disconnect_suppressed,
                        }));
                    }
                }
                SessionEvent::View(view) => {
                    if self
                        .stage_pointer
                        .drag_ghost
                        .as_ref()
                        .is_some_and(|g| g.should_cancel_for_view(&view))
                    {
                        self.stage_pointer.drag_ghost = None;
                    }
                    if let Some(wt) = view.wt {
                        self.server_wt = wt;
                        self.server_wt_anchor = Some((wt, now_ms));
                        self.pending_clock_sync = Some((wt, view.tl, now_ms));
                        self.camera.sync_clock(wt, now_ms);
                    }
                    self.server_tl = view.tl;
                    self.camera.smooth_camera = self.config.render.smooth_camera;
                    self.camera
                        .on_view_with_edge_forget(&view, now_ms, &next_edge_forget);
                    self.workspace.set_server_tl(view.tl);
                    if self.config.movement_prediction
                        && (self.workspace.show_perf_hud
                            || self.telemetry_stream_enabled
                            || self.workspace.prediction.stats().pending_inputs > 0)
                    {
                        self.workspace.on_authoritative_view(&view, now_ms);
                    }
                    self.audio.update_acoustic_grid(&view);
                    self.settings_drawer
                        .set_acoustic_telemetry(self.audio.acoustic_telemetry());
                    let logical = self.camera.logical_view_size();
                    let vm = (
                        logical.x.get().round().max(32.0) as u32,
                        logical.y.get().round().max(32.0) as u32,
                    );
                    if self.last_view_meta != Some(vm) {
                        self.last_view_meta = Some(vm);
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_json(&serde_json::json!({
                                "t": "view_meta",
                                "width": vm.0,
                                "height": vm.1,
                                "iconSize": TILE_LOGICAL.get().round() as u32,
                            }));
                        }
                    }
                    self.current_view = Some(*view);
                    self.view_rev = self.view_rev.wrapping_add(1);
                    self.submaps_dirty = true;
                    self.next_redraw_at = None;
                }
                SessionEvent::ChatOutput { control, text } => {
                    let dispatched_to_webview = control
                        .as_deref()
                        .is_some_and(|ctrl| self.webview.dispatch_window_js(ctrl, &text));
                    if !dispatched_to_webview {
                        self.workspace.handle_chat_output(control.as_deref(), &text);
                    }
                }
                SessionEvent::Browse { options, html } => {
                    let parsed_opts = crate::webview::parse_browse_options(&options);
                    if parsed_opts.get("display").map(String::as_str) == Some("0") {
                        if let Some(file) = parsed_opts.get("file").filter(|s| !s.is_empty()) {
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.register_browse_display_zero_text(file, &html);
                            }
                        }
                    }
                    if let Some(win_id) = parsed_opts.get("window") {
                        self.record_webview_candidate(win_id);
                    } else if parsed_opts.get("display").map(String::as_str) != Some("0") {
                        self.record_webview_candidate("browser");
                    }
                    if self.launch_opts.auto_observe && !self.auto_observe_topic_sent {
                        if let Some(href) = extract_observe_topic(&html) {
                            if let Some(ws) = &self.ws {
                                tracing::info!("--auto-observe sending topic: {href}");
                                ws.send(ClientPacket::Topic { href });
                                self.auto_observe_topic_sent = true;
                            }
                        }
                    }
                    self.webview.open_or_update(&options, &html);
                }
                SessionEvent::BrowseRsc { name, url, data } => {
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        if let Some(b64) = data.as_deref() {
                            let _ = bridge.register_browse_rsc_base64(&name, b64, None);
                        }
                    }
                    if let Some(v) = url.or(data) {
                        self.webview.register_resource(name, v);
                    }
                }
                SessionEvent::CacheScope { id, .. } => {
                    self.cache_scope = Some(id.clone());
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.set_cache_scope(id.clone());
                    }
                    self.webview.set_cache_scope(Some(id.clone()));
                    self.workspace.set_cache_scope(Some(id));
                }
                SessionEvent::FontResource { file, name } => {
                    self.spawn_font_resource_fetch(file.clone(), name.clone());
                    self.webview.register_font_resource(file, name);
                }
                SessionEvent::Winset { control, params } => {
                    if control.trim().is_empty() {
                        for key in crate::webview::parse_browse_options(&params).keys() {
                            if let Some((target, _)) = key.rsplit_once('.') {
                                self.record_webview_candidate(target);
                            }
                        }
                    } else {
                        self.record_webview_candidate(&control);
                    }
                    self.webview.apply_winset(&control, &params);
                    self.workspace.handle_winset(&control, &params);
                    self.pending_viewport_config = Some(self.effective_viewport_config());
                    if let Some(css) = self.workspace.map_text_style() {
                        self.pending_skin_maptext_style = Some(css);
                    }
                }
                SessionEvent::Verbs(list) => {
                    self.workspace.verbs = list;
                }
                SessionEvent::StatPanels { active, panels } => {
                    if let Some(act) = active {
                        if let Some(idx) = panels.iter().position(|p| p.name == act) {
                            self.workspace.active_stat_panel = idx;
                        }
                    }
                    self.workspace.stat_panels = panels;
                }
                SessionEvent::Sound(cue) => {
                    self.audio.handle_cue(&cue, &self.config.audio);
                    self.settings_drawer
                        .set_acoustic_telemetry(self.audio.acoustic_telemetry());
                }
                SessionEvent::Prompt(p) => {
                    if self.launch_opts.auto_observe {
                        if let Some(ws) = &self.ws {
                            let choice = p
                                .choices
                                .iter()
                                .find(|c| c.eq_ignore_ascii_case("yes"))
                                .or_else(|| p.choices.first())
                                .cloned()
                                .unwrap_or_else(|| "Yes".to_string());
                            tracing::info!(
                                "--auto-observe replying to prompt id={} with '{}'",
                                p.id,
                                choice
                            );
                            ws.send(ClientPacket::PromptReply {
                                id: p.id,
                                value: Some(choice),
                            });
                        }
                    } else {
                        self.workspace.prompt_text_input = p.default.clone().unwrap_or_default();
                        self.workspace.pending_prompt = Some(p);
                    }
                }
                SessionEvent::Token { key, token } => {
                    if let Some(ep) = &self.active_endpoint {
                        let k = AppConfig::token_key(&ep.http_base, &key);
                        let _ = self.mutate_config_persisted(|cfg| {
                            cfg.name_tokens.insert(k, token);
                        });
                    }
                }
                SessionEvent::Denied { reason, message } => {
                    self.mark_server_session_ended();
                    let locale = UiLocale::from_code(&self.config.locale);
                    let raw = message.clone().unwrap_or_else(|| reason.clone());
                    let friendly = localize_auth_error(locale, &raw);
                    self.toasts
                        .push(friendly.clone(), ToastSeverity::Error, 6.0);
                    self.workspace
                        .push_system_note(&friendly, Palette::STATUS_CORAL);

                    // If authentication failed or session expired, clear stale token, return
                    // cleanly to the Launcher, and pop open the Sign-In / Register modal!
                    if !self.is_automated_run()
                        && matches!(
                            reason.as_str(),
                            "session_expired" | "invalid_login" | "invalid_credentials"
                        )
                    {
                        if let Some(ep) = self.active_endpoint.clone() {
                            let title = self.workspace.server_title.clone();
                            let base_key = ep.http_base.clone();
                            let station_label = if title.is_empty() {
                                ep.display_host.clone()
                            } else {
                                title.clone()
                            };
                            let player_opt = self
                                .last_connect_params
                                .as_ref()
                                .map(|(_, p, _, _)| p.clone())
                                .filter(|p| !p.trim().is_empty())
                                .or_else(|| {
                                    let cfg_p = self.config.player_name.trim();
                                    (!cfg_p.is_empty()).then(|| cfg_p.to_string())
                                });
                            let _ = self.mutate_config_persisted(|cfg| {
                                cfg.session_tokens.remove(&base_key);
                                cfg.session_tokens
                                    .remove(base_key.trim_end_matches('/'));
                            });
                            // Plan A: If the player holds a valid DMRun Hub Passport and we have
                            // not yet tried silent Passport renewal for this server, silently
                            // exchange the Passport and reconnect in-place with ZERO login modal!
                            let valid_passport = self
                                .config
                                .hub_passport
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty() && decode_hub_passport_summary(s).is_some())
                                .map(str::to_string);
                            if let Some(passport) = valid_passport {
                                if self.passport_reauth_attempted_for.as_deref()
                                    != Some(base_key.as_str())
                                {
                                    self.passport_reauth_attempted_for = Some(base_key.clone());
                                    let renew_msg = locale.tr(
                                        "本地会话已过期，正在使用 DMRun 全局通行证静默续期…",
                                        "Local session expired; renewing silently via DMRun Passport...",
                                    );
                                    self.toasts.push(
                                        renew_msg.to_string(),
                                        ToastSeverity::Info,
                                        4.0,
                                    );
                                    let tx = self.web_launcher.bg_tx.clone();
                                    let ep_clone = ep.clone();
                                    let addr_clone = base_key;
                                    let player_clone = player_opt;
                                    let title_clone = Some(station_label);
                                    let friendly_clone = friendly;
                                    self.rt.spawn_blocking(move || {
                                        let res = HttpClient::new()
                                            .auth_passport_exchange(&ep_clone, &passport)
                                            .map(|s| (s.key, s.session_token));
                                        let _ = tx.send(WebLauncherBgMsg::PassportSilentReauth {
                                            ep: ep_clone,
                                            address: addr_clone,
                                            player_name: player_clone,
                                            title: title_clone,
                                            friendly_err: friendly_clone,
                                            result: res,
                                        });
                                    });
                                    break;
                                }
                            }
                            self.pending_launch = Some(PendingLaunch {
                                address: base_key.clone(),
                                http_base: ep.http_base.clone(),
                                player_name: player_opt,
                                title: Some(station_label.clone()),
                                in_place: true,
                            });
                            self.disconnect();
                            if self.lookup_server_probe(&ep.http_base, &ep.http_base).is_none() {
                                self.probe_server_async(ep.http_base.clone());
                            }
                            self.prompt_launcher_login(
                                &ep.http_base,
                                &station_label,
                                &friendly,
                                true,
                            );
                            break;
                        }
                    }
                }
                SessionEvent::Clock { wt, tl } => {
                    self.server_wt = wt;
                    self.server_wt_anchor = Some((wt, now_ms));
                    self.server_tl = tl;
                    self.pending_clock_sync = Some((wt, tl, now_ms));
                    self.camera.sync_clock(wt, now_ms);
                    if let Some(view) = self.current_view.as_mut() {
                        view.wt = Some(wt);
                        if tl.is_finite() && tl > 0.0 {
                            view.tl = tl;
                        }
                    }
                    if tl.is_finite() && tl > 0.0 {
                        self.workspace.server_tl = tl;
                    }
                }
                SessionEvent::LatencyMs(ms) => {
                    self.workspace.rtt_ms = Some(ms);
                }
                SessionEvent::TrafficBytes {
                    wire_bytes,
                    inflated_bytes,
                } => {
                    self.workspace.total_wire_bytes += wire_bytes as u64;
                    self.workspace.total_inflated_bytes += inflated_bytes as u64;
                }
                SessionEvent::Reboot => {
                    self.mark_server_session_ended();
                    self.toasts
                        .push("Server is rebooting...", ToastSeverity::Warning, 5.0);
                    self.workspace
                        .push_system_note("World is rebooting...", Palette::STATUS_AMBER);
                }
                SessionEvent::Replaced => {
                    self.mark_server_session_ended();
                    self.toasts.push(
                        "Session replaced by another connection.",
                        ToastSeverity::Warning,
                        5.0,
                    );
                }
                SessionEvent::Skin(val) => {
                    if val.get("t").and_then(|v| v.as_str()) == Some("winclone") {
                        if let (Some(src), Some(dst)) = (
                            val.get("src").and_then(|v| v.as_str()),
                            val.get("id").and_then(|v| v.as_str()),
                        ) {
                            self.workspace.handle_winclone(src, dst);
                        }
                    } else {
                        self.webview.apply_skin_defaults(&val);
                        self.workspace.handle_skin_packet(&val);
                        self.assets.request_skin_fonts(&val);
                        self.pending_viewport_config = Some(self.effective_viewport_config());
                        if let Some(css) = self.workspace.map_text_style() {
                            self.pending_skin_maptext_style = Some(css);
                        }
                    }
                }
                SessionEvent::Flick(flick) => {
                    self.pending_flicks.push(flick);
                }
                SessionEvent::Animate(val) => {
                    self.pending_animates.push(val);
                }
                SessionEvent::Link(url) => {
                    // When the Unified Native UI Shell is active, `RawUiPacket` already delivered
                    // `link` to `native-shell.ts` (which handles `?`/`byond://?` -> `topic` and
                    // `https://` -> `open_external`). Handle directly only when no UI bridge is running.
                    if self.ui_bridge.is_none() {
                        let trimmed = url.trim();
                        if let Some(q) = trimmed
                            .strip_prefix("byond://")
                            .filter(|s| s.starts_with('?'))
                            .or_else(|| trimmed.starts_with('?').then_some(trimmed))
                        {
                            if let Some(ws) = self.ws.as_ref() {
                                ws.send(ClientPacket::topic(q));
                            }
                        } else if trimmed.starts_with("http://") || trimmed.starts_with("https://")
                        {
                            Self::open_url_in_os_browser(trimmed);
                        }
                    }
                }
                SessionEvent::PopupMode { enabled } => {
                    self.stage_pointer.popup_menus_enabled = enabled;
                }
                SessionEvent::SoundQuery { id } => {
                    let sounds = self.audio.query_active_channels();
                    if let Some(ws) = self.ws.as_ref() {
                        ws.send(ClientPacket::soundquery_reply(id, sounds));
                    }
                }
                SessionEvent::ReloadAssets { paths, .. } => {
                    if paths.is_empty() {
                        self.pending_invalidate_all = true;
                    } else {
                        self.pending_invalidate_paths.extend(paths.clone());
                    }
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.invalidate_cached_assets(&paths);
                    }
                }
                SessionEvent::RawUiPacket(val) => {
                    if self.launch_opts.auto_observe
                        && val.get("t").and_then(|v| v.as_str()) == Some("prompt")
                    {
                        continue;
                    }
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_server_packet(&val);
                    }
                }
                SessionEvent::MapFormat(fmt) => {
                    if self.map_format != Some(fmt) {
                        self.map_format = Some(fmt);
                        self.hit_test_cache.set_map_format(Some(fmt));
                        self.view_rev = self.view_rev.wrapping_add(1);
                    }
                }
                SessionEvent::MapCursor(_)
                | SessionEvent::ContextMenu(_)
                | SessionEvent::Measure(_)
                | SessionEvent::RenderIcon(_)
                | SessionEvent::ReloadSkin { .. }
                | SessionEvent::Ftp { .. }
                | SessionEvent::Run { .. }
                | SessionEvent::Winget(_)
                | SessionEvent::ViewEdge { .. } => {}
            }
        }
    }

    fn flush_compositor_updates(
        &mut self,
        compositor: &mut WgpuCompositor,
        now_s: f64,
        time_ds: f64,
    ) {
        while let Ok((name, bytes)) = self.pending_font_rx.try_recv() {
            compositor.register_font_resource(name, bytes);
        }
        for font in self.assets.take_loaded_fonts() {
            compositor.register_font_with_aliases(&font.name, &font.aliases, font.bytes);
        }
        if let Some(css) = self.pending_skin_maptext_style.take() {
            compositor.set_skin_maptext_style(&css);
        }
        if let Some(cfg) = self.pending_viewport_config.take() {
            compositor.set_viewport_config(cfg);
        }
        compositor.set_map_format(self.map_format);
        if self.pending_invalidate_all {
            self.pending_invalidate_all = false;
            self.pending_invalidate_paths.clear();
            self.assets.invalidate_all();
            compositor.invalidate_assets();
        } else if !self.pending_invalidate_paths.is_empty() {
            let paths = std::mem::take(&mut self.pending_invalidate_paths);
            self.assets.invalidate_paths(&paths);
            compositor.invalidate_assets();
        }
        if self.submaps_dirty {
            self.submaps_dirty = false;
            if let Some(bridge) = self.ui_bridge.as_ref() {
                if let Some(view) = self.current_view.as_ref() {
                    let batches = compositor.extract_submap_batches(view, now_s, time_ds);
                    if !batches.is_empty() || self.had_submaps {
                        self.had_submaps = !batches.is_empty();
                        bridge.send_submap_ops(&batches);
                    }
                } else if self.had_submaps {
                    self.had_submaps = false;
                    let empty: HashMap<String, crate::scene::SubmapBatch> = HashMap::new();
                    bridge.send_submap_ops(&empty);
                }
            }
        }
    }

    fn push_status_telemetry(&mut self, gpu_info: &GpuBackendInfo, dt: f32) {
        if !matches!(self.screen, AppScreen::Workspace) {
            return;
        }
        let interval_ms = if self.workspace.show_perf_hud || self.config.developer_mode {
            250
        } else {
            500
        };
        if self.last_status_push.elapsed().as_millis() < interval_ms {
            return;
        }
        self.last_status_push = Instant::now();
        let Some(bridge) = self.ui_bridge.as_ref() else {
            return;
        };
        let protocol = if self.ws.as_ref().is_some_and(WsHandle::binary_view_active) {
            "DMRB"
        } else if self.workspace.compressed {
            "DEFLATE"
        } else {
            "JSON"
        };
        let status = NativeStatusPayload {
            connected: self.workspace.connected,
            fps: self.settings_drawer.last_fps,
            gpu: gpu_info.adapter_name.clone(),
            backend: gpu_info.backend.clone(),
            frame_ms: dt * 1000.0,
            ping_ms: self.workspace.rtt_ms.unwrap_or(0.0),
            protocol: protocol.to_string(),
        };
        bridge.send_status(&status);
    }

    fn drain_ui_bridge_events(
        &mut self,
        mut compositor: Option<&mut WgpuCompositor>,
        now_ms: f64,
        now_s: f64,
        time_ds: f64,
    ) {
        let events = match self.ui_bridge.as_mut() {
            Some(b) => coalesce_ui_bridge_events(b.poll_events()),
            None => return,
        };
        let mut ws_actions: Vec<WorkspaceAction> = Vec::new();
        for ev in events {
            match ev {
                UiBridgeEvent::ShellReady => {
                    self.submaps_dirty = true;
                    if let Some(vm) = self.last_view_meta {
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_json(&serde_json::json!({
                                "t": "view_meta",
                                "width": vm.0,
                                "height": vm.1,
                                "iconSize": TILE_LOGICAL.get().round() as u32,
                            }));
                        }
                    }
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        let mode = if matches!(self.screen, AppScreen::Workspace) {
                            NativeMode::InGame
                        } else {
                            NativeMode::Launcher
                        };
                        bridge.send_mode(mode);
                    }
                    self.push_window_state();
                    self.push_settings_state();
                    self.push_updater_state();
                    if matches!(self.screen, AppScreen::Launcher) {
                        self.init_web_launcher_if_needed();
                        self.push_launcher_state();
                        if !self.is_automated_run() {
                            if let Some(persona) = self.pending_studio_deep_link.take() {
                                let ws = self.config.studio_workspace.clone();
                                self.handle_open_studio(
                                    persona,
                                    ws,
                                    String::new(),
                                    String::new(),
                                    false,
                                );
                            }
                        }
                    }
                }
                UiBridgeEvent::StageRect {
                    x,
                    y,
                    w,
                    h,
                    dpr,
                    vw,
                    vh,
                    phys_x,
                    phys_y,
                    phys_w,
                    phys_h,
                } => {
                    self.stage_rect = Some(StageRectInfo {
                        x,
                        y,
                        w,
                        h,
                        dpr,
                        vw,
                        vh,
                        phys_x,
                        phys_y,
                        phys_w,
                        phys_h,
                    });
                    self.swapchain_dirty = true;
                    self.static_present_count = 0;
                    self.next_redraw_at = None;
                    if let Some(comp) = compositor.as_deref_mut() {
                        comp.set_stage_viewport(
                            phys_x.max(0) as u32,
                            phys_y.max(0) as u32,
                            phys_w,
                            phys_h,
                        );
                    }
                    self.workspace.set_last_map_geometry(
                        [0, 0],
                        [w.round().max(1.0) as i32, h.round().max(1.0) as i32],
                    );
                    if let Some(ws) = self.ws.as_ref() {
                        ws.update_viewport(ViewportMetrics {
                            map_width: w.round().max(64.0) as u32,
                            map_height: h.round().max(64.0) as u32,
                            window_width: (x + w).round().max(320.0) as u32,
                            window_height: (y + h).round().max(240.0) as u32,
                        });
                    }
                }
                UiBridgeEvent::StageFocus { focused } => {
                    if !focused {
                        self.workspace.release_all_keys(&mut ws_actions);
                        self.stage_pointer.cancel_active_button(&mut ws_actions);
                    }
                }
                UiBridgeEvent::MapPointer {
                    kind,
                    x,
                    y,
                    button,
                    buttons: _,
                    delta_x,
                    delta_y,
                    shift,
                    ctrl,
                    alt,
                } => {
                    if let Some(comp) = compositor.as_deref() {
                        self.handle_stage_pointer(
                            comp,
                            &kind,
                            x,
                            y,
                            button,
                            delta_x,
                            delta_y,
                            shift,
                            ctrl,
                            alt,
                            now_ms,
                            now_s,
                            time_ds,
                            &mut ws_actions,
                        );
                    }
                }
                UiBridgeEvent::MapKey {
                    kind,
                    code,
                    key,
                    shift,
                    ctrl,
                    alt,
                    repeat,
                } => {
                    let byond_key = normalize_byond_key_name(&key, Some(&code));
                    if kind == "down" {
                        if !repeat
                            && (byond_key.eq_ignore_ascii_case("Escape")
                                || byond_key.eq_ignore_ascii_case("Esc"))
                        {
                            self.stage_pointer.cancel_active_button(&mut ws_actions);
                        }
                        if !repeat {
                            match should_intercept_app_hotkey(
                                &byond_key,
                                ctrl,
                                alt,
                                shift,
                                self.workspace.has_explicit_macro("F11", false, false, false),
                            ) {
                                Some("fullscreen") => {
                                    self.pending_fullscreen_toggle = true;
                                    continue;
                                }
                                Some("toggle_gi") => {
                                    let next_gi = !self.config.render.radiance_cascades;
                                    let _ = self.mutate_config_persisted(|cfg| {
                                        cfg.render.radiance_cascades = next_gi;
                                    });
                                    self.push_settings_state();
                                    continue;
                                }
                                _ => {}
                            }
                            self.workspace.handle_key_down(
                                &byond_key,
                                alt,
                                ctrl,
                                shift,
                                now_ms,
                                &mut ws_actions,
                            );
                        }
                    } else if kind == "up" {
                        self.workspace.handle_key_up(&byond_key, &mut ws_actions);
                    }
                }
                UiBridgeEvent::Topic { href, .. } => {
                    ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::topic(href)));
                }
                UiBridgeEvent::Command { text } => {
                    ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::command(text)));
                }
                UiBridgeEvent::WinsetSync { control, params } => {
                    self.workspace.handle_winset(&control, &params);
                    self.pending_viewport_config = Some(self.effective_viewport_config());
                    if let Some(css) = self.workspace.map_text_style() {
                        self.pending_skin_maptext_style = Some(css);
                    }
                }
                UiBridgeEvent::WingetReply { id, values } => {
                    ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::winget_reply(
                        id, values,
                    )));
                }
                UiBridgeEvent::PromptReply { id, value } => {
                    ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::prompt_reply(
                        id, value,
                    )));
                }
                UiBridgeEvent::ContextMenuSelect {
                    id, proc, holder, ..
                } => {
                    ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::InvokeObjVerb {
                        id,
                        proc,
                        holder,
                    }));
                }
                UiBridgeEvent::MeasureReply { id, width, height } => {
                    ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::measure_reply(
                        id, width, height,
                    )));
                }
                UiBridgeEvent::RenderIconReply { id, data_url, png } => {
                    let payload = if !png.is_empty() {
                        png.as_str()
                    } else {
                        data_url.as_str()
                    };
                    ws_actions.push(WorkspaceAction::SendPacket(
                        ClientPacket::render_icon_reply(id, payload),
                    ));
                }
                UiBridgeEvent::StatPanel { name } => {
                    ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::StatPanel { name }));
                }
                UiBridgeEvent::StatClick { id } => {
                    ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::StatClick { id }));
                }
                UiBridgeEvent::OpenExternal { url } => {
                    let trimmed = url.trim();
                    let lower = trimmed.to_ascii_lowercase();
                    if lower.starts_with("http://")
                        || lower.starts_with("https://")
                        || (matches!(self.screen, AppScreen::Launcher)
                            && lower.starts_with("byond://"))
                    {
                        Self::open_url_in_os_browser(trimmed);
                    }
                }
                UiBridgeEvent::NativeAction { action, payload } => match action.as_str() {
                    "studio_draft_dirty" => {
                        if let Some(dirty) = payload.get("dirty").and_then(serde_json::Value::as_bool) {
                            self.studio_draft_dirty = dirty;
                        }
                    }
                    "window_drag" => {
                        self.pending_window_drag = true;
                    }
                    "window_resize" => {
                        if let Some(dir) = payload
                            .get("dir")
                            .or_else(|| payload.get("edge"))
                            .and_then(serde_json::Value::as_str)
                        {
                            self.pending_window_resize = WindowResizeEdge::from_dir_str(dir);
                        }
                    }
                    "window_minimize" => {
                        self.pending_window_minimize = true;
                    }
                    "window_toggle_maximize" => {
                        self.pending_window_toggle_maximize = true;
                    }
                    "window_close" => {
                        let cancel = payload
                            .get("cancel")
                            .and_then(serde_json::Value::as_bool)
                            .unwrap_or(false);
                        let confirmed = payload
                            .get("confirmed")
                            .and_then(serde_json::Value::as_bool)
                            .unwrap_or(false);
                        if cancel {
                            self.exit_confirm_pending = false;
                        } else if !confirmed && self.should_confirm_window_exit() {
                            self.exit_confirm_pending = true;
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.send_json(&serde_json::json!({ "t": "confirm_exit" }));
                            }
                        } else {
                            self.exit_confirm_pending = false;
                            self.pending_quit = true;
                        }
                    }
                    "quit" => {
                        self.exit_confirm_pending = false;
                        self.pending_quit = true;
                    }
                    "open_launcher_window" => {
                        self.pending_open_launcher = true;
                    }
                    "open_launcher" => {
                        if self.launch_opts.is_game_window_mode() {
                            // Spawn a dedicated Launcher process and close this game window
                            // cleanly so a bare unpopulated launcher shell never flashes.
                            self.pending_open_launcher = true;
                            self.pending_quit = true;
                        } else {
                            self.disconnect();
                        }
                    }
                    "reconnect" => {
                        self.pending_reconnect = true;
                    }
                    "fullscreen" => {
                        self.pending_fullscreen_toggle = true;
                    }
                    "toggle_f3" => {
                        if let Some(v) = payload.get("visible").and_then(serde_json::Value::as_bool)
                        {
                            self.workspace.show_perf_hud = v;
                        } else {
                            self.workspace.toggle_f3();
                        }
                        if self.workspace.show_perf_hud {
                            self.last_telemetry_push =
                                Instant::now() - Duration::from_secs(1);
                        }
                    }
                    "set_telemetry_stream" => {
                        self.telemetry_stream_enabled = payload
                            .get("enabled")
                            .and_then(serde_json::Value::as_bool)
                            .unwrap_or(false);
                        if self.telemetry_stream_enabled {
                            self.last_telemetry_push =
                                Instant::now() - Duration::from_secs(1);
                        }
                    }
                    "toggle_settings" => {
                        // Never hide WebView or open legacy egui Settings drawer! Refresh all
                        // cross-window settings (render/audio/theme/locale/mirrors/SSO/sessions)
                        // and push authoritative state.
                        if !self.is_automated_run() {
                            self.config.refresh_shared_from_default();
                            self.workspace.locale = UiLocale::from_code(&self.config.locale);
                            self.workspace.prediction.enabled = self.config.movement_prediction;
                            self.camera.smooth_camera = self.config.render.smooth_camera;
                            self.audio.update_mixer(&self.config.audio);
                        }
                        self.push_settings_state();
                    }
                    "update_settings" => {
                        self.apply_settings_patch(&payload, &mut ws_actions);
                    }
                    "set_quality" => {
                        if let Some(p) = payload.get("preset").and_then(serde_json::Value::as_str) {
                            let patch = serde_json::json!({ "render": { "preset": p } });
                            self.apply_settings_patch(&patch, &mut ws_actions);
                        }
                    }
                    "set_volume" => {
                        let patch = serde_json::json!({ "audio": payload });
                        self.apply_settings_patch(&patch, &mut ws_actions);
                    }
                    "set_locale" => {
                        if let Some(loc) =
                            payload.get("locale").and_then(serde_json::Value::as_str)
                        {
                            let patch = serde_json::json!({ "locale": loc });
                            self.apply_settings_patch(&patch, &mut ws_actions);
                        }
                    }
                    "check_update" => {
                        if !self.is_automated_run() {
                            self.trigger_update_check(false);
                        }
                    }
                    "install_update" => {
                        if !self.is_automated_run() {
                            self.trigger_update_install();
                        }
                    }
                    other => {
                        let _ = self.handle_launcher_native_action(other, &payload);
                    }
                },
            }
        }

        // Advance continuous held movement (for servers without `.dmf` `Any` macros).
        self.workspace.tick_held_movement(now_ms, &mut ws_actions);

        // Forward any `.winset` mutations emitted by local `.dmf` key macros to the Shell.
        let macro_winsets = self.workspace.drain_macro_winsets();
        if !macro_winsets.is_empty() {
            for (control, params) in macro_winsets {
                if let Some(bridge) = self.ui_bridge.as_ref() {
                    bridge.send_server_packet(&serde_json::json!({
                        "t": "winset",
                        "control": control,
                        "params": params,
                    }));
                }
            }
            self.pending_viewport_config = Some(self.effective_viewport_config());
        }

        for act in ws_actions {
            match act {
                WorkspaceAction::SendPacket(pkt) => {
                    if let Some(ws) = self.ws.as_ref() {
                        ws.send(pkt);
                    }
                }
                WorkspaceAction::Disconnect => self.disconnect(),
                WorkspaceAction::ToggleSettingsDrawer => {
                    self.settings_drawer.toggle();
                    self.sync_native_webview_visibility();
                }
            }
        }

        if self.pending_reconnect {
            self.pending_reconnect = false;
            if let Some((ep, player, token, title)) = self.last_connect_params.clone() {
                self.connect(ep, player, token, title);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_stage_pointer(
        &mut self,
        compositor: &WgpuCompositor,
        kind: &str,
        x: f64,
        y: f64,
        button: i32,
        delta_x: f64,
        delta_y: f64,
        shift: bool,
        ctrl: bool,
        alt: bool,
        now_ms: f64,
        now_s: f64,
        time_ds: f64,
        actions: &mut Vec<WorkspaceAction>,
    ) {
        let stage = self.stage_rect.unwrap_or(StageRectInfo {
            x: 0.0,
            y: 0.0,
            w: 960.0,
            h: 640.0,
            dpr: 1.0,
            vw: 0.0,
            vh: 0.0,
            phys_x: 0,
            phys_y: 0,
            phys_w: 960,
            phys_h: 640,
        });
        let size = self.camera.logical_view_size();
        let lw = size.x.get().max(1.0);
        let lh = size.y.get().max(1.0);
        let cfg = compositor.viewport_config();
        let [px, py, pw, ph] =
            compute_stage_present_rect([0, 0, stage.phys_w.max(1), stage.phys_h.max(1)], [lw, lh], &cfg);
        let phys_cursor_x = (x * stage.dpr) as f32;
        let phys_cursor_y = (y * stage.dpr) as f32;
        let rel_x = (phys_cursor_x - px as f32) / (pw.max(1) as f32);
        let rel_y = ((py + ph) as f32 - phys_cursor_y) / (ph.max(1) as f32);
        let inside = (0.0..=1.0).contains(&rel_x) && (0.0..=1.0).contains(&rel_y);
        let point = LogicalVec2::new(rel_x.clamp(0.0, 1.0) * lw, rel_y.clamp(0.0, 1.0) * lh);
        let sl = format_click_screen_loc(point.x.get(), point.y.get());

        self.workspace.set_last_map_geometry(
            [x.round() as i32, y.round() as i32],
            [stage.w.round().max(1.0) as i32, stage.h.round().max(1.0) as i32],
        );

        let anim_wt = self.current_view.as_ref().map_or(time_ds, |v| {
            if v.wt.is_some() {
                compositor.anim().world_time()
            } else {
                time_ds
            }
        });
        let cached_hit = |cache: &mut HitTestCache,
                          view_opt: Option<&DecodedView>,
                          view_rev: u64,
                          camera: &CameraFollow,
                          assets: &AssetManager|
         -> Option<crate::scene::HitResult> {
            if !inside {
                return None;
            }
            let view = view_opt?;
            cache.hit_test(
                view,
                view_rev,
                compositor.anim(),
                anim_wt,
                now_s,
                camera,
                point,
                now_ms,
                time_ds,
                |p| assets.get_or_request(p),
            )
        };

        let btn_name = |b: i32| -> &'static str {
            match b {
                1 => "middle",
                2 => "right",
                _ => "left",
            }
        };

        match kind {
            "leave" => {
                self.stage_pointer.last_move_sent = None;
                if self.stage_pointer.hover_id != 0 {
                    let prev = self.stage_pointer.hover_id;
                    self.stage_pointer.hover_id = 0;
                    actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseExited {
                        id: prev,
                        ix: 16,
                        iy: 16,
                        button: "left",
                        shift,
                        ctrl,
                        alt,
                        sl,
                    }));
                }
            }
            "enter" | "move" => {
                let hit = cached_hit(
                    &mut self.hit_test_cache,
                    self.current_view.as_ref(),
                    self.view_rev,
                    &self.camera,
                    &self.assets,
                );
                let (id, ix, iy, is_hud) = hit
                    .as_ref()
                    .map_or((0, 16, 16, false), |h| (h.id, h.ix + 1, h.iy + 1, h.screen));
                if id != self.stage_pointer.hover_id {
                    let prev = self.stage_pointer.hover_id;
                    self.stage_pointer.hover_id = id;
                    self.stage_pointer.last_move_sent = None;
                    if prev != 0 {
                        actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseExited {
                            id: prev,
                            ix,
                            iy,
                            button: "left",
                            shift,
                            ctrl,
                            alt,
                            sl: sl.clone(),
                        }));
                    }
                    if id != 0 {
                        actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseEntered {
                            id,
                            ix,
                            iy,
                            button: "left",
                            shift,
                            ctrl,
                            alt,
                            sl: sl.clone(),
                        }));
                    }
                }
                if let Some(drag) = self.stage_pointer.active_button.as_mut() {
                    if !drag.dragging
                        && StagePointerState::exceeds_drag_threshold(
                            drag,
                            x,
                            y,
                            [point.x.get(), point.y.get()],
                        )
                    {
                        drag.dragging = true;
                    }
                    if drag.dragging {
                        if let Some(ghost) = self.stage_pointer.drag_ghost.as_mut() {
                            ghost.update_cursor([point.x.get(), point.y.get()]);
                            ghost.activate();
                        }
                    }
                    if drag.dragging
                        && (id != drag.last_target.0 || now_ms - drag.last_drag_ms >= 1000.0 / 30.0)
                    {
                        drag.last_drag_ms = now_ms;
                        actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseDrag {
                            id,
                            ix,
                            iy,
                            button: drag.button_name,
                            shift,
                            ctrl,
                            alt,
                            sl: sl.clone(),
                        }));
                    }
                    drag.last_target = (id, ix, iy, sl);
                } else if self
                    .stage_pointer
                    .should_send_mouse_move(id, ix, iy, is_hud, now_ms)
                {
                    actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseMove {
                        id,
                        ix,
                        iy,
                        button: "left",
                        shift,
                        ctrl,
                        alt,
                        sl,
                    }));
                }
            }
            "down" => {
                if !(0..=2).contains(&button) {
                    return;
                }
                let wants_menu = should_open_right_click_context_menu(
                    button,
                    self.stage_pointer.popup_menus_enabled,
                    shift,
                    self.workspace.map_right_click_enabled(),
                );
                if wants_menu {
                    if self
                        .stage_pointer
                        .active_button
                        .as_ref()
                        .is_some_and(|active| active.button_num == 0)
                    {
                        self.stage_pointer.cancel_active_button(actions);
                    }
                } else if let Some(prev_btn) =
                    self.stage_pointer.active_button.as_ref().map(|a| a.button_num)
                {
                    if prev_btn != button {
                        return;
                    }
                    // Same button pressed again after a missed OS release: cleanly close the
                    // stale press before starting the new one so input never wedges.
                    self.stage_pointer.cancel_active_button(actions);
                }
                // Any fresh press (including right-click) cancels any prior drag ghost.
                self.stage_pointer.drag_ghost = None;
                self.stage_pointer.popup_press = wants_menu;
                let hit = cached_hit(
                    &mut self.hit_test_cache,
                    self.current_view.as_ref(),
                    self.view_rev,
                    &self.camera,
                    &self.assets,
                );
                if wants_menu {
                    if let Some(view) = self.current_view.as_ref() {
                        let tile_px = TILE_LOGICAL.get();
                        let cam_off = self.camera.camera_offset(now_ms);
                        let wx = point.x.get() + cam_off.x.get().round();
                        let wy = point.y.get() + cam_off.y.get().round();
                        let tx = view.cx - view.rx + (wx / tile_px).floor() as i32;
                        let ty = view.cy - view.ry + (wy / tile_px).floor() as i32;
                        let req_id = self.stage_pointer.next_context_menu_req;
                        self.stage_pointer.next_context_menu_req += 1;
                        actions.push(WorkspaceAction::SendPacket(
                            ClientPacket::ContextMenuRequest {
                                request: req_id,
                                id: hit.map_or(0, |h| h.id),
                                tile: Some([tx, ty]),
                                x: (stage.x + x).round() as i32,
                                y: (stage.y + y).round() as i32,
                            },
                        ));
                    }
                    return;
                }
                if button == 0 {
                    if let (Some(h), Some(view)) = (hit.as_ref(), self.current_view.as_ref()) {
                        let ops = self.hit_test_cache.get_ops(
                            view,
                            self.view_rev,
                            compositor.anim(),
                            anim_wt,
                            now_s,
                        );
                        let tile = TILE_LOGICAL.get();
                        let cam_off = self.camera.camera_offset(now_ms);
                        let cam_x = cam_off.x.get();
                        let cam_y = cam_off.y.get();
                        let origin_x = self.camera.cx - self.camera.rx;
                        let origin_y = self.camera.cy - self.camera.ry;
                        let has_atom_glides = self.camera.has_active_glides(now_ms);
                        self.stage_pointer.drag_ghost =
                            crate::scene::flatten::DragGhostState::capture_from_ops(
                                view,
                                ops,
                                h.id,
                                h.screen,
                                h.plane,
                                h.layer,
                                [point.x.get(), point.y.get()],
                                |op| {
                                    if let Some([ax, ay]) = op.abs {
                                        [ax + op.px, ay + op.py]
                                    } else {
                                        let [gx, gy] = if has_atom_glides {
                                            self.camera.atom_offset(op.id, now_ms)
                                        } else {
                                            [0.0, 0.0]
                                        };
                                        [
                                            ((op.tx - origin_x) as f32) * tile + op.px + gx - cam_x,
                                            ((op.ty - origin_y) as f32) * tile + op.py + gy - cam_y,
                                        ]
                                    }
                                },
                            );
                    }
                }
                let (id, ix, iy) = hit.map_or((0, 16, 16), |h| (h.id, h.ix + 1, h.iy + 1));
                let bname = btn_name(button);
                actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseDown {
                    id,
                    ix,
                    iy,
                    button: bname,
                    shift,
                    ctrl,
                    alt,
                    sl: sl.clone(),
                }));
                self.stage_pointer.active_button = Some(ActiveStageButton {
                    button_num: button,
                    button_name: bname,
                    start_x: x,
                    start_y: y,
                    start_logical: [point.x.get(), point.y.get()],
                    dragging: false,
                    last_drag_ms: f64::NEG_INFINITY,
                    last_target: (id, ix, iy, sl),
                });
            }
            "up" => {
                if self.stage_pointer.popup_press && button == 2 {
                    self.stage_pointer.popup_press = false;
                    return;
                }
                let hit = cached_hit(
                    &mut self.hit_test_cache,
                    self.current_view.as_ref(),
                    self.view_rev,
                    &self.camera,
                    &self.assets,
                );
                let (id, ix, iy) = hit.map_or((0, 16, 16), |h| (h.id, h.ix + 1, h.iy + 1));
                self.stage_pointer.finish_button_up(
                    button,
                    id,
                    ix,
                    iy,
                    shift,
                    ctrl,
                    alt,
                    sl,
                    now_ms,
                    actions,
                );
            }
            "cancel" => {
                self.stage_pointer.popup_press = false;
                self.stage_pointer.cancel_active_button(actions);
            }
            "wheel" => {
                let hit = cached_hit(
                    &mut self.hit_test_cache,
                    self.current_view.as_ref(),
                    self.view_rev,
                    &self.camera,
                    &self.assets,
                );
                let (id, ix, iy) = hit.map_or((0, 16, 16), |h| (h.id, h.ix + 1, h.iy + 1));
                let ticks = |v: f64| if v == 0.0 { 0.0 } else { -120.0 * v.signum() as f32 };
                actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseWheel {
                    id,
                    dx: ticks(delta_x),
                    dy: ticks(delta_y),
                    ix,
                    iy,
                    shift,
                    ctrl,
                    alt,
                    sl,
                }));
            }
            _ => {}
        }
    }

    #[cfg(all(target_os = "linux", feature = "webview"))]
    fn run_linux_gtk_overlay(launch_opts: LaunchOptions) -> Result<(), String> {
        use crate::native_webview::StageViewportRect;
        use crate::native_webview::linux_gtk::{LinuxGtkOverlayHost, LinuxTickControl};

        let mut app = Self::new(launch_opts.clone())?;
        app.frameless_active = true;
        app.cached_webview_backend = "linux-gtk-webkit".to_string();
        let initial_mode = if launch_opts.is_game_window_mode() {
            NativeMode::InGame
        } else {
            NativeMode::Launcher
        };
        let bridge_url = app.start_ui_bridge_if_needed()?.url_for_mode(initial_mode);
        if !launch_opts.is_game_window_mode() {
            app.init_web_launcher_if_needed();
        }

        let mut gpu_and_comp = if launch_opts.is_game_window_mode() {
            let gpu = GpuContext::initialize_headless_with_preference(
                app.config.render.gpu_preference.as_str(),
            )?;
            if launch_opts.require_discrete_gpu {
                gpu.require_discrete_gpu()?;
            }
            app.assets.set_ram_budget_bytes(if gpu.info.is_low_vram() {
                LOW_VRAM_ASSET_RAM_BYTES
            } else {
                DEFAULT_ASSET_RAM_BYTES
            });
            if !app.is_automated_run()
                && app.config.auto_tune_for_low_vram_v5(gpu.info.memory_tier())
            {
                app.camera.smooth_camera = app.config.render.smooth_camera;
                let _ = app.config.save_default();
            }
            let comp = WgpuCompositor::new_for_gpu(&gpu, 480, 480);
            app.cached_gpu_info = gpu.info.clone();
            Some((gpu, comp))
        } else {
            // Launcher mode renders strictly via WebKitGTK; skip eager 3A WGSL shader compilation at startup.
            None
        };

        let init_w = launch_opts
            .viewport_size
            .map_or(app.config.window_size[0] as u32, |s| s[0])
            .max(640);
        let init_h = launch_opts
            .viewport_size
            .map_or(app.config.window_size[1] as u32, |s| s[1])
            .max(480);

        let window_title = if launch_opts.is_game_window_mode() {
            let t = app.workspace.server_title.trim();
            if t.is_empty() {
                "DMRun — Game Window".to_string()
            } else {
                format!("{t} — DMRun")
            }
        } else {
            let brand = app.config.preset_brand.name.trim();
            if brand.is_empty() || brand.eq_ignore_ascii_case("DMRun") {
                "DMRun Launcher".to_string()
            } else {
                format!("{brand} — DMRun")
            }
        };

        let profile_subdir = if launch_opts.is_game_window_mode() {
            "game"
        } else {
            "launcher"
        };
        let user_data_dir = default_user_data_dir("webkit").join(profile_subdir);

        let is_game_window = launch_opts.is_game_window_mode();
        let host = LinuxGtkOverlayHost::new(
            &window_title,
            NativeWebViewConfig {
                initial_url: Some(bridge_url),
                initial_visible: true,
                width: init_w,
                height: init_h,
                scale_factor: 1.0,
                user_data_dir: Some(user_data_dir),
                transparent: is_game_window,
                ..Default::default()
            },
        )?;

        let gpu_info = app.cached_gpu_info.clone();
        tracing::info!(
            "Linux GTK Frameless Overlay + WebKitGTK 4.1 active (mode={}, gpu={} [{} / {}])",
            if launch_opts.is_game_window_mode() {
                "game-window"
            } else {
                "launcher"
            },
            gpu_info.adapter_name,
            gpu_info.backend,
            gpu_info.device_type
        );

        let mut last_stage: Option<StageViewportRect> = None;
        let mut stage_changed_since_present = true;
        let mut presented_size: Option<(u32, u32)> = None;
        let mut last_render = Instant::now() - Duration::from_millis(20);
        let mut last_fps_sample = Instant::now();
        let mut next_present_at: Option<Instant> = None;

        host.run_with_frame_timing(is_game_window, Duration::from_millis(16), move |gtk_handle, timing| {
            let from_vsync = timing.is_some();
            let now = Instant::now();
            let dt = (now - app.last_frame).as_secs_f32().clamp(0.0005, 0.1);
            app.last_frame = now;
            let now_s = (now - app.start_instant).as_secs_f64();
            let now_ms = now_s * 1000.0;
            let time_ds = app.current_time_ds(now_ms, now_s);

            // Drain any finished non-blocking GPU->CPU readback slot first (zero GTK stall!).
            let mut presented_async = false;
            if let Some((gpu, compositor)) = gpu_and_comp.as_mut() {
                presented_async = compositor.poll_async_readback_with(
                    &gpu.device,
                    |w, h, padded_bpr, rgba| {
                        gtk_handle.present_rgba_mapped(w, h, padded_bpr, rgba);
                    },
                );
            }
            if presented_async {
                let sample_ms = (now - last_fps_sample).as_secs_f32() * 1000.0;
                last_fps_sample = now;
                if sample_ms > 0.25 {
                    app.record_frame_sample(sample_ms);
                }
            }

            for ev in gtk_handle.poll_events() {
                match ev {
                    NativeWebViewEvent::WindowStateChanged {
                        maximized,
                        fullscreen,
                        focused,
                    } => {
                        app.window_maximized = maximized;
                        app.window_fullscreen = fullscreen;
                        app.window_focused = focused;
                        app.audio.set_window_focused(focused, &app.config.audio);
                        app.push_window_state();
                    }
                    NativeWebViewEvent::Error(err) => {
                        tracing::warn!("Linux WebKitGTK event error: {err}");
                    }
                    _ => {}
                }
            }

            app.drain_network_events(now_ms);
            app.poll_web_launcher_bg();
            app.drain_ui_bridge_events(
                gpu_and_comp.as_mut().map(|(_, c)| c),
                now_ms,
                now_s,
                time_ds,
            );
            app.audio.poll_playback(&app.config.audio);
            if app.current_view.is_some() {
                if let Some(rtt) = app.workspace.rtt_ms {
                    app.workspace.prediction.set_rtt_ms(rtt);
                }
                app.workspace.prediction.tick_smoothing(dt);
            }
            if let Some((_, compositor)) = gpu_and_comp.as_mut() {
                app.flush_pending_animations(compositor, dt as f64, now_s);
                app.flush_compositor_updates(compositor, now_s, time_ds);
            }
            app.push_status_telemetry(&gpu_info, dt);
            let render_tel = gpu_and_comp.as_ref().map(|(_, c)| c.telemetry.clone());
            app.push_telemetry_if_enabled(&gpu_info, render_tel.as_ref());

            if app.pending_window_drag {
                app.pending_window_drag = false;
                gtk_handle.begin_drag();
            }
            if let Some(edge) = app.pending_window_resize.take() {
                gtk_handle.begin_resize(edge);
            }
            if app.pending_window_minimize {
                app.pending_window_minimize = false;
                gtk_handle.minimize();
            }
            if app.pending_window_toggle_maximize {
                app.pending_window_toggle_maximize = false;
                gtk_handle.toggle_maximize();
            }
            if app.pending_fullscreen_toggle {
                app.pending_fullscreen_toggle = false;
                gtk_handle.set_fullscreen(!gtk_handle.is_fullscreen());
            }
            if app.pending_open_launcher {
                app.pending_open_launcher = false;
                // Keep active Game Window connected and open Launcher in its own process!
                app.spawn_launcher_window();
            }
            if app.pending_quit {
                app.pending_quit = false;
                if !app.is_automated_run() {
                    let _ = app.config.save_window_layout_default();
                }
                app.studio_bridge.lock().stop();
                app.disconnect_inner(false);
                if let Some(bridge) = app.ui_bridge.take() {
                    bridge.shutdown();
                }
                app.rt.shutdown_bounded();
                return LinuxTickControl {
                    keep_running: false,
                    wants_high_rate_poll: false,
                };
            }

            if let Some((gpu, compositor)) = gpu_and_comp.as_mut() {
                if let Some(sr) = app.stage_rect {
                    let logical = app.camera.logical_view_size();
                    let cfg = compositor.viewport_config();
                    let [px, py, pw, ph] = compute_stage_present_rect(
                        [
                            sr.phys_x.max(0) as u32,
                            sr.phys_y.max(0) as u32,
                            sr.phys_w.max(1),
                            sr.phys_h.max(1),
                        ],
                        [logical.x.get().max(1.0), logical.y.get().max(1.0)],
                        &cfg,
                    );
                    let rect = StageViewportRect::from_physical_dpr_and_viewport(
                        px as i32,
                        py as i32,
                        pw,
                        ph,
                        sr.dpr,
                        sr.vw,
                        sr.vh,
                    );
                    if last_stage != Some(rect) {
                        last_stage = Some(rect);
                        stage_changed_since_present = true;
                        gtk_handle.set_stage_rect(Some(rect));
                    }
                }

                // Phase-locked pacing aligned to Wayland/X11 VSync frame clock + user `max_fps`.
                let memory_tier = gpu.info.memory_tier();
                let is_low_vram = gpu.info.is_low_vram();
                let effective_vsync = effective_swapchain_vsync(
                    app.config.render.vsync,
                    app.config.render.max_fps,
                );
                let target_interval = compute_target_frame_interval(
                    app.config.render.max_fps,
                    effective_vsync,
                    is_low_vram,
                    app.window_focused,
                );
                // GDK owns the cadence even with an explicit cap. Timer callbacks
                // only reach here when the frame clock has stopped.
                let edge = timing.map_or(now, |tick| tick.edge);
                let should_draw = app.current_view.is_some()
                    && compositor.has_idle_readback_slot()
                    && should_render_linux_gtk_frame(
                        edge,
                        from_vsync,
                        effective_vsync,
                        target_interval,
                        last_render,
                        &mut next_present_at,
                    );

                if should_draw {
                    // This submission is eligible for Cairo at the NEXT tick. Sample
                    // the confirmed trajectory there, including the final settled pose.
                    let sample = timing.map_or(now, |tick| tick.edge + tick.refresh);
                    let sample_s = sample.saturating_duration_since(app.start_instant).as_secs_f64();
                    let sample_ms = sample_s * 1000.0;
                    let sample_ds = app.current_time_ds(sample_ms, sample_s);
                    let dt = edge.saturating_duration_since(last_render).as_secs_f32().min(0.1);
                    last_render = edge;
                    let logical = app.camera.logical_view_size();
                    let stage_bounds = app.stage_rect.map(|sr| {
                        [
                            sr.phys_x.max(0) as u32,
                            sr.phys_y.max(0) as u32,
                            sr.phys_w.max(1),
                            sr.phys_h.max(1),
                        ]
                    });
                    let cfg = compositor.viewport_config();
                    let (target_w, target_h) = compute_optimal_output_dims(
                        stage_bounds,
                        [logical.x.get(), logical.y.get()],
                        &cfg,
                        app.config.render.resolution_scale,
                        app.config.render.preset,
                        memory_tier,
                    );
                    compositor.resize_output(&gpu.device, target_w, target_h);

                    let mut live_extras = app
                        .bench
                        .as_ref()
                        .and_then(|b| b.synthetic_extras.clone())
                        .map(|mut ex| {
                            ex.dt = dt;
                            ex
                        })
                        .unwrap_or(SceneExtras {
                            dt,
                            ..SceneExtras::default()
                        });
                    if let Some(ghost) = app
                        .stage_pointer
                        .drag_ghost
                        .as_ref()
                        .filter(|g| g.is_active())
                    {
                        let use_group = app.current_view.as_ref().map_or(true, |v| v.pipeline);
                        live_extras.extra_overlay_ops = ghost.build_draw_ops(use_group);
                    }

                    let mut encoder =
                        gpu.device
                            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                                label: Some("dmrun_linux_gtk_frame"),
                            });
                    compositor.notify_view_revision(app.view_rev);
                    compositor.render_scene_with_extras(
                        &gpu.device,
                        &gpu.queue,
                        &mut encoder,
                        app.current_view.as_ref(),
                        &app.camera,
                        &app.assets,
                        &app.config.render,
                        DpiScale::new(1.0),
                        sample_ms,
                        sample_ds,
                        Some(&live_extras),
                    );

                    // Skip GPU copy, queue submit, and Cairo repaint entirely when the
                    // offscreen output was reused statically at the same size & stage rect.
                    let need_present = !compositor.telemetry.frame_cache_hit
                        || presented_size != Some((target_w, target_h))
                        || stage_changed_since_present;

                    if need_present {
                        let slot = compositor.encode_async_readback(&gpu.device, &mut encoder);
                        gpu.queue.submit(Some(encoder.finish()));
                        if let Some(slot_idx) = slot {
                            compositor.begin_async_readback_map(slot_idx);
                            presented_size = Some((target_w, target_h));
                            stage_changed_since_present = false;
                            // Never overwrite the surface queued at tick entry with a
                            // faster same-tick map. Poll once before the next submission.
                        }
                    } else if from_vsync && !presented_async {
                        // Static frame reused cleanly on VSync; keep FPS readout steady.
                        let sample_ms = (now - last_fps_sample).as_secs_f32() * 1000.0;
                        last_fps_sample = now;
                        if sample_ms > 0.25 {
                            app.record_frame_sample(sample_ms);
                        }
                    }
                }
            }
            LinuxTickControl {
                keep_running: true,
                wants_high_rate_poll: false,
            }
        });
        Ok(())
    }

    fn live_view_assets_stats(&self) -> (usize, usize, usize) {
        let Some(view) = self.current_view.as_ref() else {
            return (0, 0, 0);
        };
        let mut seen = std::collections::HashSet::<&str>::new();
        fn collect<'a>(app: &'a App, out: &mut std::collections::HashSet<&'a str>) {
            if let Some(icon) = app.i.as_deref().filter(|s| !s.is_empty()) {
                out.insert(icon);
            }
            if let Some(ov) = &app.o {
                for child in ov {
                    collect(child, out);
                }
            }
            if let Some(un) = &app.u {
                for child in un {
                    collect(child, out);
                }
            }
        }
        for atom in &view.atoms {
            collect(&atom.app, &mut seen);
        }
        for scr in &view.screen {
            collect(&scr.app, &mut seen);
        }
        let mut loaded = 0usize;
        let mut failed = 0usize;
        for icon in &seen {
            if self.assets.get_or_request(icon).is_some() {
                loaded += 1;
            } else if self.assets.is_failed(icon) {
                failed += 1;
            }
        }
        (seen.len(), loaded, failed)
    }

    fn live_view_assets_ready(&self) -> bool {
        let (needed, loaded, failed) = self.live_view_assets_stats();
        needed == 0 || (loaded + failed) >= needed
    }

    fn render_frame(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().clamp(0.0005, 0.1);
        self.last_frame = now;
        let now_s = (now - self.start_instant).as_secs_f64();
        let now_ms = now_s * 1000.0;

        self.drain_network_events(now_ms);
        let time_ds = self.current_time_ds(now_ms, now_s);
        self.poll_web_launcher_bg();
        self.audio.poll_playback(&self.config.audio);
        self.toasts.step(dt);

        // Automated benchmark mode check
        let is_benchmark_run = self.launch_opts.benchmark_frames.is_some();
        if is_benchmark_run {
            self.record_frame_sample(dt * 1000.0);
            self.render_benchmark_frame(event_loop, dt, now_ms, time_ds);
            return;
        }

        if self.quitting {
            return;
        }
        let Some(mut state) = self.gpu_state.take() else {
            return;
        };
        self.render_frame_with_state(event_loop, &mut state, dt, now_s, now_ms, time_ds);
        if !self.quitting {
            self.gpu_state = Some(state);
        }
    }

    fn render_frame_with_state(
        &mut self,
        event_loop: &ActiveEventLoop,
        state: &mut GpuSurfaceState,
        dt: f32,
        now_s: f64,
        now_ms: f64,
        time_ds: f64,
    ) {
        // 0. Poll async native WebView lifecycle / cursor events.
        let mut window_state_dirty = false;
        let mut need_bounds_sync = false;
        if let Some(host) = state.native_webview.as_mut() {
            for ev in host.poll_events() {
                match ev {
                    NativeWebViewEvent::Ready => {
                        need_bounds_sync = true;
                        host.commit();
                    }
                    NativeWebViewEvent::NavigationCompleted { ok } => {
                        self.initial_webview_nav_completed = true;
                        need_bounds_sync = true;
                        if !ok {
                            tracing::warn!("Native WebView shell navigation reported failure");
                        }
                    }
                    NativeWebViewEvent::CursorChanged { system_cursor_id } => {
                        if self.active_resize_edge.is_none() {
                            state
                                .window
                                .set_cursor(system_cursor_id_to_winit(system_cursor_id));
                        }
                    }
                    NativeWebViewEvent::WindowStateChanged {
                        maximized,
                        fullscreen,
                        focused,
                    } => {
                        self.window_maximized = maximized;
                        self.window_fullscreen = fullscreen;
                        self.window_focused = focused;
                        self.audio.set_window_focused(focused, &self.config.audio);
                        window_state_dirty = true;
                    }
                    NativeWebViewEvent::Error(err) => {
                        tracing::warn!("Native WebView error: {err}");
                    }
                }
            }
        }
        if need_bounds_sync {
            self.sync_window_and_webview_bounds(state);
        }
        if window_state_dirty {
            self.push_window_state();
        }

        // Drain UI bridge events, flush pending fonts/invalidation/submaps, and push ~4 Hz telemetry.
        self.drain_ui_bridge_events(state.compositor.as_mut(), now_ms, now_s, time_ds);
        if let Some(comp) = state.compositor.as_mut() {
            self.flush_compositor_updates(comp, now_s, time_ds);
        }
        self.push_status_telemetry(&state.gpu.info, dt);
        self.push_telemetry_if_enabled(
            &state.gpu.info,
            state.compositor.as_ref().map(|c| &c.telemetry),
        );

        if self.pending_window_drag {
            self.pending_window_drag = false;
            self.pointer_mods.left_button = false;
            if let Some(host) = state.native_webview.as_mut() {
                host.release_pointer_for_window_drag(
                    self.last_pointer_phys[0],
                    self.last_pointer_phys[1],
                );
            }
            let _ = state.window.drag_window();
        }
        if let Some(edge) = self.pending_window_resize.take() {
            self.pointer_mods.left_button = false;
            if let Some(host) = state.native_webview.as_mut() {
                host.release_pointer_for_window_drag(
                    self.last_pointer_phys[0],
                    self.last_pointer_phys[1],
                );
            }
            let _ = state.window.drag_resize_window(edge.to_winit());
        }
        if self.pending_window_minimize {
            self.pending_window_minimize = false;
            state.window.set_minimized(true);
        }
        if self.pending_window_toggle_maximize {
            self.pending_window_toggle_maximize = false;
            let next = !state.window.is_maximized();
            state.window.set_maximized(next);
            self.window_maximized = next;
            self.push_window_state();
        }
        if self.pending_fullscreen_toggle {
            self.pending_fullscreen_toggle = false;
            let next_fs = state.window.fullscreen().is_none();
            state.window.set_fullscreen(
                next_fs.then_some(winit::window::Fullscreen::Borderless(None)),
            );
            self.window_fullscreen = next_fs;
            self.push_window_state();
        }
        if self.pending_open_launcher {
            self.pending_open_launcher = false;
            self.spawn_launcher_window();
        }
        if self.pending_release_gpu_caches {
            self.pending_release_gpu_caches = false;
            if let Some(comp) = state.compositor.as_mut() {
                comp.release_transient_caches(&state.gpu.device);
            } else {
                state.gpu.device.poll(wgpu::Maintain::Poll);
            }
            self.swapchain_dirty = true;
            self.static_present_count = 0;
        }
        if self.pending_vsync_reconfigure {
            self.pending_vsync_reconfigure = false;
            let desired_mode = select_present_mode(
                &state.present_modes,
                effective_swapchain_vsync(self.config.render.vsync, self.config.render.max_fps),
            );
            if state.surface_config.present_mode != desired_mode {
                state.surface_config.present_mode = desired_mode;
                state
                    .surface
                    .configure(&state.gpu.device, &state.surface_config);
                if let Some(host) = state.native_webview.as_ref() {
                    host.commit();
                }
                self.swapchain_dirty = true;
                self.static_present_count = 0;
                tracing::info!("Updated swapchain present mode to {:?}", desired_mode);
            }
        }
        if self.pending_quit {
            self.begin_fast_quit(event_loop, Some(state));
            return;
        }

        // WebView-first desktop architecture: NEVER hide DirectComposition WebView for
        // Launcher or Settings — zero legacy egui workspace leakage!
        if let Some(host) = state.native_webview.as_mut() {
            if !host.is_visible() {
                let _ = host.set_visible(true);
                host.commit();
            }
        }

        let dark = self
            .launch_opts
            .theme
            .unwrap_or(self.config.theme_mode)
            .is_dark(
                self.last_os_theme
                    .or_else(|| state.window.theme())
                    != Some(winit::window::Theme::Light),
            );
        if let Some(egui) = state.egui.as_ref() {
            if egui.ctx.style().visuals.dark_mode != dark {
                apply_theme(&egui.ctx, dark);
            }
            egui.ctx
                .set_zoom_factor(self.config.ui_scale.clamp(0.85, 1.60));
        }
        let dpi_scale = DpiScale::new(state.window.scale_factor() as f32 * self.config.ui_scale);
        let gpu_info: GpuBackendInfo = state.gpu.info.clone();
        let audio_backend = self.audio.backend_name();
        let webview_backend = state
            .native_webview
            .as_ref()
            .map(|h| h.backend().as_str())
            .unwrap_or_else(|| self.webview.backend_name());

        if let Some(ws) = self.ws.as_ref() {
            let win_size = state.window.inner_size();
            let logical_w = ((win_size.width as f32) / dpi_scale.get()).max(320.0);
            let logical_h = ((win_size.height as f32) / dpi_scale.get()).max(240.0);
            let (map_w, map_h) = if let Some(sr) = self.stage_rect {
                (sr.w.max(64.0) as u32, sr.h.max(64.0) as u32)
            } else {
                (
                    self.workspace.last_viewport_logical.x.max(64.0) as u32,
                    self.workspace.last_viewport_logical.y.max(64.0) as u32,
                )
            };
            ws.update_viewport(ViewportMetrics {
                map_width: map_w,
                map_height: map_h,
                window_width: logical_w as u32,
                window_height: logical_h as u32,
            });
            self.webview.set_viewport(WebViewViewport {
                x: 0,
                y: 0,
                width: logical_w as u32,
                height: logical_h as u32,
            });
        }

        // Skip all GPU work while minimized, occluded, or zero-sized (network/UI/audio already polled above).
        if state.window.is_minimized() == Some(true)
            || self.window_occluded
            || state.surface_config.width == 0
            || state.surface_config.height == 0
        {
            self.maybe_reveal_initial_window(state);
            state.gpu.device.poll(wgpu::Maintain::Poll);
            self.next_redraw_at = Some(Instant::now() + Duration::from_millis(50));
            return;
        }

        let memory_tier = state.gpu.info.memory_tier();
        let is_low_vram = state.gpu.info.is_low_vram();
        let is_software_gpu = state.gpu.info.is_software();
        // Sync top-level OS foreground state on Windows DirectComposition + WebView2 so child
        // WebView2 focus transfers (`MoveFocus` -> `WM_KILLFOCUS`) NEVER lock the game to the
        // background 30 FPS throttle, while real OS Alt-Tab deactivation is still detected promptly.
        if let Some(os_fg) = state
            .native_webview
            .as_ref()
            .and_then(|h| h.is_parent_window_foreground())
        {
            if os_fg != self.window_focused {
                self.window_focused = os_fg;
                self.audio.set_window_focused(os_fg, &self.config.audio);
                if os_fg {
                    self.swapchain_dirty = true;
                    self.static_present_count = 0;
                    self.last_rendered_at = None;
                } else {
                    let mut acts = Vec::new();
                    self.workspace.release_all_keys(&mut acts);
                    for act in acts {
                        if let WorkspaceAction::SendPacket(pkt) = act {
                            if let Some(ws) = self.ws.as_ref() {
                                ws.send(pkt);
                            }
                        }
                    }
                }
            }
        }
        let effective_vsync =
            effective_swapchain_vsync(self.config.render.vsync, self.config.render.max_fps);
        // Non-blocking GPU backpressure: drive completed work callbacks and skip encoding/present
        // if the GPU already has `max_in_flight` frames queued so the Win32 main thread NEVER blocks
        // inside `get_current_texture()`/`present()`.
        state.gpu.device.poll(wgpu::Maintain::Poll);
        let max_in_flight: u32 = max_in_flight_frames_for_gpu(is_software_gpu);
        if self.launch_opts.benchmark_frames.is_none()
            && state.pending_gpu_frames.load(Ordering::Acquire) >= max_in_flight
        {
            self.maybe_reveal_initial_window(state);
            self.next_redraw_at = Some(Instant::now() + Duration::from_millis(1));
            return;
        }

        let frame_start = Instant::now();
        let target_frame_interval = compute_target_frame_interval(
            self.config.render.max_fps,
            effective_vsync,
            is_low_vram,
            self.window_focused,
        );
        // Enforce user FPS limit / background throttle BEFORE advancing simulation or encoding
        // GPU work, even when high-rate mouse or WebSocket events wake the event loop early.
        // Importantly, early returns NEVER touch `self.last_sim_at` so animations, movement
        // smoothing, and particles always receive 100% of real wall-clock elapsed time!
        if self.pending_initial_reveal.is_some() {
            self.maybe_reveal_initial_window(state);
        }
        let mut scheduled_next_deadline: Option<Instant> = None;
        if !matches!(self.screen, AppScreen::Launcher)
            && !self.swapchain_dirty
            && self.pending_initial_reveal.is_none()
        {
            if let Some(interval) = target_frame_interval {
                match check_and_advance_frame_deadline(frame_start, interval, &mut self.frame_deadline) {
                    Ok(next_due) => {
                        scheduled_next_deadline = Some(next_due);
                    }
                    Err(due) => {
                        self.next_redraw_at = Some(due);
                        return;
                    }
                }
            } else {
                self.frame_deadline = None;
            }
        } else if let Some(interval) = target_frame_interval {
            let next_due = frame_start + interval;
            self.frame_deadline = Some(next_due);
            scheduled_next_deadline = Some(next_due);
        } else {
            self.frame_deadline = None;
        }
        let sim_dt = frame_start
            .saturating_duration_since(self.last_sim_at)
            .as_secs_f32()
            .clamp(0.0005, 0.1);
        self.last_sim_at = frame_start;
        if let Some(last_at) = self.last_rendered_at {
            let rendered_ms = frame_start
                .saturating_duration_since(last_at)
                .as_secs_f32()
                * 1000.0;
            self.record_frame_sample(rendered_ms.clamp(0.5, 250.0));
        } else {
            self.record_frame_sample(sim_dt * 1000.0);
        }

        let mut live_extras = self
            .bench
            .as_ref()
            .and_then(|b| b.synthetic_extras.clone())
            .map(|mut ex| {
                ex.dt = sim_dt;
                ex
            })
            .unwrap_or(SceneExtras {
                dt: sim_dt,
                ..SceneExtras::default()
            });
        if let Some(ghost) = self
            .stage_pointer
            .drag_ghost
            .as_ref()
            .filter(|g| g.is_active())
        {
            let use_group = self.current_view.as_ref().map_or(true, |v| v.pipeline);
            live_extras.extra_overlay_ops = ghost.build_draw_ops(use_group);
        }

        // Fast-path: When the hardware-composited transparent Native WebView shell is visible
        // (BOTH Launcher and In-Game modes — including when the WebView Settings drawer is open!),
        // never run egui passes so zero legacy chrome leaks through.
        if state
            .native_webview
            .as_ref()
            .is_some_and(|h| h.is_visible())
        {
            let awaiting_first_view = matches!(self.screen, AppScreen::Workspace)
                && state.compositor.is_none()
                && self.current_view.is_none()
                && self.bench.is_none()
                && self.launch_opts.benchmark_frames.is_none();
            if matches!(self.screen, AppScreen::Launcher) || awaiting_first_view {
                // In Launcher mode (and while a newly launched game window awaits its first
                // server view frame), the transparent WebView covers the chrome; present the
                // solid backdrop immediately so the window reveals without blocking on DX12
                // shader compilation, then idle at ~0% GPU until the first view arrives.
                if !self.swapchain_dirty && self.static_present_count >= 2 {
                    self.maybe_reveal_initial_window(state);
                    state.gpu.device.poll(wgpu::Maintain::Poll);
                    self.next_redraw_at = Some(Instant::now() + Duration::from_millis(16));
                    return;
                }
                let surface_texture = match state.surface.get_current_texture() {
                    Ok(tex) => tex,
                    Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                        state
                            .surface
                            .configure(&state.gpu.device, &state.surface_config);
                        if let Some(host) = state.native_webview.as_ref() {
                            host.commit();
                        }
                        self.swapchain_dirty = true;
                        self.static_present_count = 0;
                        self.maybe_reveal_initial_window_ex(state, true);
                        self.next_redraw_at = Some(Instant::now() + Duration::from_millis(16));
                        return;
                    }
                    Err(wgpu::SurfaceError::Timeout) => {
                        self.maybe_reveal_initial_window_ex(state, true);
                        self.next_redraw_at = Some(Instant::now() + Duration::from_millis(16));
                        return;
                    }
                    Err(e) => {
                        tracing::error!("Surface acquire error: {e}");
                        self.maybe_reveal_initial_window_ex(state, true);
                        self.next_redraw_at = Some(Instant::now() + Duration::from_millis(16));
                        return;
                    }
                };
                let swapchain_view = surface_texture
                    .texture
                    .create_view(&wgpu::TextureViewDescriptor::default());
                let mut encoder =
                    state
                        .gpu
                        .device
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("dmrun_launcher_frame_encoder"),
                        });
                let clear_color = if awaiting_first_view {
                    wgpu::Color::BLACK
                } else {
                    wgpu::Color {
                        r: 0.063,
                        g: 0.071,
                        b: 0.098,
                        a: 1.0,
                    }
                };
                {
                    let _rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_webview_launcher_clear"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &swapchain_view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(clear_color),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                }
                submit_frame_tracked(
                    &state.gpu.queue,
                    encoder.finish(),
                    &state.pending_gpu_frames,
                );
                surface_texture.present();
                self.initial_dark_frame_presented = true;
                self.maybe_reveal_initial_window(state);
                state.gpu.device.poll(wgpu::Maintain::Poll);
                self.swapchain_dirty = false;
                self.static_present_count = self.static_present_count.saturating_add(1);
                self.next_redraw_at = Some(Instant::now() + Duration::from_millis(16));
                return;
            }
            if let Some(rtt) = self.workspace.rtt_ms {
                self.workspace.prediction.set_rtt_ms(rtt);
            }
            self.workspace.prediction.tick_smoothing(sim_dt);
            let mut freshly_created_compositor = false;
            let comp = state.compositor.get_or_insert_with(|| {
                freshly_created_compositor = true;
                let mut c = WgpuCompositor::new_for_gpu(
                    &state.gpu,
                    state.surface_config.width.max(480),
                    state.surface_config.height.max(480),
                );
                if let Some(sr) = self.stage_rect {
                    c.set_stage_viewport(
                        sr.phys_x.max(0) as u32,
                        sr.phys_y.max(0) as u32,
                        sr.phys_w,
                        sr.phys_h,
                    );
                }
                c
            });
            if freshly_created_compositor {
                self.flush_compositor_updates(comp, now_s, time_ds);
            }
            self.flush_pending_animations(comp, sim_dt as f64, now_s);
            let logical = self.camera.logical_view_size();
            let stage_bounds = if let Some(sv) = comp.stage_viewport() {
                [sv.x, sv.y, sv.width.max(1), sv.height.max(1)]
            } else {
                [
                    0,
                    0,
                    state.surface_config.width.max(1),
                    state.surface_config.height.max(1),
                ]
            };
            let cfg = comp.viewport_config();
            let (out_w, out_h) = compute_optimal_output_dims(
                Some(stage_bounds),
                [logical.x.get(), logical.y.get()],
                &cfg,
                self.config.render.resolution_scale,
                self.config.render.preset,
                memory_tier,
            );
            if comp.resize_output(&state.gpu.device, out_w, out_h) {
                self.swapchain_dirty = true;
                self.static_present_count = 0;
            }
            comp.notify_view_revision(self.view_rev);
            let mut encoder =
                state
                    .gpu
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("dmrun_frame_encoder"),
                    });
            comp.render_scene_with_extras(
                &state.gpu.device,
                &state.gpu.queue,
                &mut encoder,
                self.current_view.as_ref(),
                &self.camera,
                &self.assets,
                &self.config.render,
                DpiScale::new(state.window.scale_factor() as f32),
                now_ms,
                time_ds,
                Some(&live_extras),
            );
            let cache_hit = comp.telemetry.frame_cache_hit;
            let client_anim_active = self.camera.has_active_client_anim(comp.anim().world_time());
            // When the SS13 scene is completely static and both swapchain buffers already hold
            // this frame, skip swapchain acquire/submit/present completely so idle GPU 3D drops to ~0%.
            if cache_hit && !client_anim_active && !self.swapchain_dirty && self.static_present_count >= 2 {
                self.maybe_reveal_initial_window(state);
                drop(encoder);
                state.gpu.device.poll(wgpu::Maintain::Poll);
                self.last_rendered_at = Some(frame_start);
                self.next_redraw_at = Some(Instant::now() + Duration::from_millis(16));
                return;
            }
            let surface_texture = match state.surface.get_current_texture() {
                Ok(tex) => tex,
                Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                    drop(encoder);
                    state
                        .surface
                        .configure(&state.gpu.device, &state.surface_config);
                    if let Some(host) = state.native_webview.as_ref() {
                        host.commit();
                    }
                    self.swapchain_dirty = true;
                    self.static_present_count = 0;
                    self.maybe_reveal_initial_window_ex(state, true);
                    self.next_redraw_at = Some(Instant::now() + Duration::from_millis(16));
                    return;
                }
                Err(wgpu::SurfaceError::Timeout) => {
                    drop(encoder);
                    self.maybe_reveal_initial_window_ex(state, true);
                    self.next_redraw_at = Some(Instant::now() + Duration::from_millis(16));
                    return;
                }
                Err(e) => {
                    drop(encoder);
                    tracing::error!("Surface acquire error: {e}");
                    self.maybe_reveal_initial_window_ex(state, true);
                    self.next_redraw_at = Some(Instant::now() + Duration::from_millis(16));
                    return;
                }
            };
            let swapchain_view = surface_texture
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            comp.present_to_surface_view(
                &state.gpu.device,
                &state.gpu.queue,
                &mut encoder,
                &swapchain_view,
                state.surface_config.format,
                [state.surface_config.width, state.surface_config.height],
                wgpu::Color::BLACK,
                &self.config.render,
            );
            submit_frame_tracked(
                &state.gpu.queue,
                encoder.finish(),
                &state.pending_gpu_frames,
            );
            surface_texture.present();
            self.initial_dark_frame_presented = true;
            self.maybe_reveal_initial_window(state);
            state.gpu.device.poll(wgpu::Maintain::Poll);
            self.swapchain_dirty = false;
            self.last_rendered_at = Some(frame_start);
            if cache_hit {
                self.static_present_count = self.static_present_count.saturating_add(1);
            } else {
                self.static_present_count = 0;
            }
            if let Some(next_due) = scheduled_next_deadline {
                self.next_redraw_at = Some(next_due);
            } else if let Some(interval) = target_frame_interval {
                self.next_redraw_at = Some(frame_start + interval);
            } else if !effective_vsync {
                self.next_redraw_at = Some(Instant::now());
                state.window.request_redraw();
            } else {
                self.next_redraw_at = Some(Instant::now());
            }
            return;
        }

        let egui_state = state.egui.get_or_insert_with(|| {
            EguiFallbackState::new(
                &state.window,
                &state.gpu,
                state.surface_config.format,
                dark,
                self.config.ui_scale,
            )
        });
        if egui_state.ctx.style().visuals.dark_mode != dark {
            apply_theme(&egui_state.ctx, dark);
        }
        egui_state
            .ctx
            .set_zoom_factor(self.config.ui_scale.clamp(0.85, 1.60));

        let surface_texture = match state.surface.get_current_texture() {
            Ok(tex) => tex,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                state
                    .surface
                    .configure(&state.gpu.device, &state.surface_config);
                if let Some(host) = state.native_webview.as_ref() {
                    host.commit();
                }
                self.maybe_reveal_initial_window_ex(state, true);
                self.next_redraw_at = Some(Instant::now() + Duration::from_millis(16));
                return;
            }
            Err(wgpu::SurfaceError::Timeout) => {
                self.maybe_reveal_initial_window_ex(state, true);
                self.next_redraw_at = Some(Instant::now() + Duration::from_millis(16));
                return;
            }
            Err(e) => {
                tracing::error!("Surface acquire error: {e}");
                self.maybe_reveal_initial_window_ex(state, true);
                self.next_redraw_at = Some(Instant::now() + Duration::from_millis(16));
                return;
            }
        };
        let swapchain_view = surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder =
            state
                .gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("dmrun_frame_encoder"),
                });

        // 1. Render offscreen GPU scene into zero-copy egui TextureId (Launcher / Settings / legacy fallback).
        let map_tex_id = if matches!(self.screen, AppScreen::Workspace) {
            let comp = state.compositor.get_or_insert_with(|| {
                WgpuCompositor::new_for_gpu(
                    &state.gpu,
                    state.surface_config.width.max(480),
                    state.surface_config.height.max(480),
                )
            });
            self.flush_pending_animations(comp, sim_dt as f64, now_s);

            let logical = self.camera.logical_view_size();
            let scale = DpiScale::new(dpi_scale.get() * self.config.render.resolution_scale);
            let phys = logical.to_physical(scale);
            let linear_present = self.config.render.anti_aliasing;
            let tex_id = comp.ensure_viewport_texture(
                &state.gpu.device,
                &mut egui_state.renderer,
                phys,
                linear_present,
            );
            comp.notify_view_revision(self.view_rev);
            comp.render_scene_with_extras(
                &state.gpu.device,
                &state.gpu.queue,
                &mut encoder,
                self.current_view.as_ref(),
                &self.camera,
                &self.assets,
                &self.config.render,
                dpi_scale,
                now_ms,
                time_ds,
                Some(&live_extras),
            );
            Some(tex_id)
        } else {
            None
        };

        let telemetry = state
            .compositor
            .as_ref()
            .map(|c| c.telemetry.clone())
            .unwrap_or_default();

        // 2. Run egui frame.
        let raw_input = egui_state.winit.take_egui_input(&state.window);
        let mut launcher_actions = Vec::new();
        let mut workspace_actions = Vec::new();
        let mut settings_changed = false;
        let prev_preset = self.config.render.preset;

        let locale = UiLocale::from_code(&self.config.locale);
        self.workspace.locale = locale;
        self.workspace.developer_mode = self.config.developer_mode;

        let full_output = egui_state.ctx.run(raw_input, |ctx| {
            match self.screen {
                AppScreen::Launcher => {
                    let (acts, _) = self.launcher.show(
                        ctx,
                        self.rt.handle(),
                        &mut self.config,
                        &gpu_info,
                        dt,
                        now_s,
                    );
                    launcher_actions = acts;
                }
                AppScreen::Workspace => {
                    let (acts, _) = self.workspace.show(
                        ctx,
                        dt,
                        self.settings_drawer.last_fps,
                        &gpu_info,
                        &telemetry,
                        map_tex_id,
                        self.current_view.as_ref(),
                        &self.camera,
                        &self.assets,
                        &mut self.webview,
                        self.config.side_pane_width,
                        now_ms,
                        time_ds,
                    );
                    workspace_actions = acts;
                }
            }

            let mut locale = UiLocale::from_code(&self.config.locale);
            self.workspace.locale = locale;
            let outcome = self.settings_drawer.show(
                ctx,
                dt,
                &mut locale,
                &mut self.config.render,
                &mut self.config.audio,
                &mut self.config.prefer_binary_view,
                &mut self.config.movement_prediction,
                &mut self.config.developer_mode,
                &mut self.config.theme_mode,
                &mut self.config.ui_scale,
                &gpu_info,
                &telemetry,
                audio_backend,
                webview_backend,
            );
            if locale.as_code() != self.config.locale {
                self.config.locale = locale.as_code().to_string();
                self.workspace.locale = locale;
                workspace_actions.push(WorkspaceAction::SendPacket(ClientPacket::Locale {
                    locale: self.config.locale.clone(),
                }));
            }
            settings_changed = outcome.changed;
            if outcome.register_protocol {
                launcher_actions.push(LauncherAction::RegisterOsProtocol);
            }
            self.toasts.render_overlay(ctx);
        });

        egui_state
            .winit
            .handle_platform_output(&state.window, full_output.platform_output);

        let tris = egui_state
            .ctx
            .tessellate(full_output.shapes, full_output.pixels_per_point);

        for (id, image_delta) in &full_output.textures_delta.set {
            egui_state.renderer.update_texture(
                &state.gpu.device,
                &state.gpu.queue,
                *id,
                image_delta,
            );
        }

        let screen_desc = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [state.surface_config.width, state.surface_config.height],
            pixels_per_point: full_output.pixels_per_point,
        };

        egui_state.renderer.update_buffers(
            &state.gpu.device,
            &state.gpu.queue,
            &mut encoder,
            &tris,
            &screen_desc,
        );

        {
            let rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dmrun_egui_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &swapchain_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.063,
                            g: 0.071,
                            b: 0.098,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            let mut rpass = rpass.forget_lifetime();
            egui_state.renderer.render(&mut rpass, &tris, &screen_desc);
        }

        for id in &full_output.textures_delta.free {
            egui_state.renderer.free_texture(id);
        }

        submit_frame_tracked(
            &state.gpu.queue,
            encoder.finish(),
            &state.pending_gpu_frames,
        );
        surface_texture.present();
        self.initial_dark_frame_presented = true;
        self.maybe_reveal_initial_window(state);
        self.last_rendered_at = Some(frame_start);
        state.gpu.device.poll(wgpu::Maintain::Poll);
        if let Some(next_due) = scheduled_next_deadline {
            self.next_redraw_at = Some(next_due);
        } else if let Some(interval) = target_frame_interval {
            self.next_redraw_at = Some(frame_start + interval);
        } else if !effective_vsync && !is_low_vram {
            self.next_redraw_at = Some(Instant::now());
            state.window.request_redraw();
        } else {
            self.next_redraw_at = Some(Instant::now());
        }

        // 3. Dispatch UI actions after rendering.
        if settings_changed {
            if prev_preset != self.config.render.preset {
                self.config.render.radiance_cascades =
                    matches!(self.config.render.preset, GraphicsPreset::Ultra);
                self.config.render.reduce_plane_filters =
                    matches!(self.config.render.preset, GraphicsPreset::Performance);
            }
            self.camera.smooth_camera = self.config.render.smooth_camera;
            self.workspace.prediction.enabled = self.config.movement_prediction;
            self.workspace.developer_mode = self.config.developer_mode;
            self.audio.update_mixer(&self.config.audio);
            let desired_mode = select_present_mode(
                &state.present_modes,
                effective_swapchain_vsync(self.config.render.vsync, self.config.render.max_fps),
            );
            if state.surface_config.present_mode != desired_mode {
                state.surface_config.present_mode = desired_mode;
                state
                    .surface
                    .configure(&state.gpu.device, &state.surface_config);
                if let Some(host) = state.native_webview.as_ref() {
                    host.commit();
                }
                tracing::info!("Updated swapchain present mode to {:?}", desired_mode);
            }
            let render_copy = self.config.render.clone();
            let audio_copy = self.config.audio.clone();
            let prefer_bin = self.config.prefer_binary_view;
            let move_pred = self.config.movement_prediction;
            let dev_mode = self.config.developer_mode;
            let theme_mode = self.config.theme_mode;
            let ui_scale = self.config.ui_scale;
            let locale_copy = self.config.locale.clone();
            let _ = self.mutate_config_persisted(|cfg| {
                cfg.render = render_copy;
                cfg.audio = audio_copy;
                cfg.prefer_binary_view = prefer_bin;
                cfg.movement_prediction = move_pred;
                cfg.developer_mode = dev_mode;
                cfg.theme_mode = theme_mode;
                cfg.ui_scale = ui_scale;
                cfg.locale = locale_copy;
            });
            self.push_settings_state();
        }
        for act in launcher_actions {
            match act {
                LauncherAction::Connect {
                    endpoint,
                    player_name,
                    session_token,
                    title,
                } => {
                    self.connect(endpoint, player_name, session_token, title);
                }
                LauncherAction::ByondUnsupported { raw, host, port } => {
                    self.toasts.push(
                        format!(
                            "byond://{host}:{port} detected ({raw}). Start `dmrun bridge {raw}` to join via DMRun."
                        ),
                        ToastSeverity::Warning,
                        6.0,
                    );
                }
                LauncherAction::SaveConfig => {
                    if !self.is_automated_run() {
                        let _ = self.config.save_default();
                    }
                }
                LauncherAction::RegisterOsProtocol => {
                    if !self.is_automated_run() {
                        let locale = UiLocale::from_code(&self.config.locale);
                        match std::env::current_exe()
                            .map_err(|e| format!("Failed to locate executable: {e}"))
                            .and_then(|exe| crate::protocol::register_os_protocol_handler(&exe))
                        {
                            Ok(detail) => {
                                self.toasts.push(
                                    format!(
                                        "{} {detail}",
                                        locale.tr(
                                            "已注册 dmrun:// 与 dmruns:// 协议：",
                                            "Registered dmrun:// & dmruns:// handlers:",
                                        )
                                    ),
                                    ToastSeverity::Success,
                                    5.0,
                                );
                            }
                            Err(err) => {
                                self.toasts.push(
                                    format!(
                                        "{} {err}",
                                        locale
                                            .tr("协议注册失败：", "Protocol registration failed:",)
                                    ),
                                    ToastSeverity::Error,
                                    6.0,
                                );
                            }
                        }
                    }
                }
                LauncherAction::ToggleSettingsDrawer => {
                    self.settings_drawer.toggle();
                }
                LauncherAction::OpenStudio {
                    persona,
                    workspace,
                    remote_url,
                    remote_token,
                    in_webview,
                } => {
                    self.handle_open_studio(persona, workspace, remote_url, remote_token, in_webview);
                }
                LauncherAction::Toast(msg, sev) => {
                    self.toasts.push(msg, sev, 4.0);
                }
            }
        }
        for act in workspace_actions {
            match act {
                WorkspaceAction::SendPacket(pkt) => {
                    if let Some(ws) = &self.ws {
                        ws.send(pkt);
                    }
                }
                WorkspaceAction::Disconnect => {
                    self.disconnect();
                }
                WorkspaceAction::ToggleSettingsDrawer => {
                    self.settings_drawer.toggle();
                }
            }
        }
        // Forward any legacy TGUI / browse() WebView IPC actions (`byond://`, `window.Byond.topic`, etc.).
        for wv_act in self.webview.drain_actions() {
            match wv_act {
                WebViewAction::Topic(href) => {
                    if let Some(ws) = &self.ws {
                        ws.send(ClientPacket::Topic { href });
                    }
                }
                WebViewAction::Command(text) => {
                    if let Some(ws) = &self.ws {
                        ws.send(ClientPacket::Command { text });
                    }
                }
                WebViewAction::Winset { control, params } => {
                    self.workspace.handle_winset(&control, &params);
                }
                WebViewAction::Winget { .. } | WebViewAction::Closed(_) => {}
            }
        }

        // Keep DirectComposition WebView permanently visible if present.
        if let Some(host) = state.native_webview.as_mut() {
            if !host.is_visible() {
                let _ = host.set_visible(true);
                host.commit();
            }
        }
    }

    fn render_benchmark_frame(
        &mut self,
        event_loop: &ActiveEventLoop,
        dt: f32,
        now_ms: f64,
        time_ds: f64,
    ) {
        let assets_ready = self.live_view_assets_ready();
        let has_view = self.current_view.is_some();

        // Wait for live WebSocket view + DMI downloads before starting timed frames.
        if let Some(bench) = self.bench.as_mut() {
            if bench.finished {
                event_loop.exit();
                return;
            }
            if !self.launch_opts.synthetic_scene {
                if !has_view {
                    if bench.started_at.elapsed().as_secs() > 25 {
                        self.bench_error = Some(
                            "Timed out waiting for initial live server view frame".to_string(),
                        );
                        bench.finished = true;
                        event_loop.exit();
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(15));
                    if let Some(st) = self.gpu_state.as_ref() {
                        st.window.request_redraw();
                    }
                    return;
                }
                if !assets_ready && bench.started_at.elapsed().as_secs() < 10 {
                    std::thread::sleep(std::time::Duration::from_millis(15));
                    if let Some(st) = self.gpu_state.as_ref() {
                        st.window.request_redraw();
                    }
                    return;
                }
            }
            if bench.ready_since.is_none() {
                bench.ready_since = Some(Instant::now());
            }
        } else {
            return;
        }

        let Some(state) = self.gpu_state.as_mut() else {
            return;
        };

        let target_dims = self.launch_opts.viewport_size.unwrap_or_else(|| {
            if self.launch_opts.synthetic_scene {
                [1280, 800]
            } else {
                let logical = self.camera.logical_view_size();
                let scale = (900.0 / logical.y.get().max(1.0)).clamp(1.0, 3.0).round();
                [
                    ((logical.x.get() * scale) as u32).clamp(480, 1920),
                    ((logical.y.get() * scale) as u32).clamp(480, 1200),
                ]
            }
        });
        state
            .compositor
            .get_or_insert_with(|| {
                WgpuCompositor::new_for_gpu(
                    &state.gpu,
                    state.surface_config.width.max(480),
                    state.surface_config.height.max(480),
                )
            })
            .resize_output(&state.gpu.device, target_dims[0], target_dims[1]);

        let live_default_extras = SceneExtras {
            dt: dt.clamp(0.004, 0.033),
            ..SceneExtras::default()
        };
        let dpi_scale = DpiScale::new(1.0);

        // Execute ONE genuine end-to-end GPU frame and wait for hardware completion!
        // Note: We avoid presenting an unrendered blank swapchain surface on every offscreen
        // benchmark frame so Windows DWM / 60Hz Virtual Display Driver VBlank synchronization
        // does not pollute GPU-completed frame latency measurements.
        let frame_t0 = Instant::now();
        {
            let extras_ref: &SceneExtras = self
                .bench
                .as_ref()
                .and_then(|b| b.synthetic_extras.as_ref())
                .unwrap_or(&live_default_extras);
            let mut encoder =
                state
                    .gpu
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("dmrun_bench_frame_encoder"),
                    });
            let comp = state.compositor.get_or_insert_with(|| {
                WgpuCompositor::new_for_gpu(
                    &state.gpu,
                    state.surface_config.width.max(480),
                    state.surface_config.height.max(480),
                )
            });
            comp.notify_view_revision(self.view_rev);
            comp.render_scene_with_extras(
                &state.gpu.device,
                &state.gpu.queue,
                &mut encoder,
                self.current_view.as_ref(),
                &self.camera,
                &self.assets,
                &self.config.render,
                dpi_scale,
                now_ms,
                time_ds,
                Some(extras_ref),
            );
            state.gpu.queue.submit(Some(encoder.finish()));
            state.gpu.device.poll(wgpu::Maintain::Wait);
        }
        let elapsed_ms = frame_t0.elapsed().as_secs_f64() * 1000.0;

        let mut complete = false;
        let mut present_once = false;
        if let Some(bench) = self.bench.as_mut() {
            if bench.warmup_done < BENCHMARK_WARMUP_FRAMES {
                bench.warmup_done += 1;
                if bench.warmup_done == BENCHMARK_WARMUP_FRAMES {
                    present_once = true;
                }
            } else {
                bench.measured_ms.push(elapsed_ms);
                if bench.measured_ms.len() as u32 >= bench.target_frames {
                    complete = true;
                    present_once = true;
                }
            }
        }
        if present_once {
            if let Ok(surface_texture) = state.surface.get_current_texture() {
                surface_texture.present();
            }
        }

        if !complete {
            state.window.request_redraw();
            return;
        }

        // Finalize benchmark: measure isolated Radiance Cascades GPU pass ms (if enabled),
        // capture GPU framebuffer PNG screenshot (if requested), write JSON report, and exit 0.
        let rc_summary = if self.config.render.radiance_cascades {
            let extras_ref: &SceneExtras = self
                .bench
                .as_ref()
                .and_then(|b| b.synthetic_extras.as_ref())
                .unwrap_or(&live_default_extras);
            let comp = state.compositor.get_or_insert_with(|| {
                WgpuCompositor::new_for_gpu(
                    &state.gpu,
                    state.surface_config.width.max(480),
                    state.surface_config.height.max(480),
                )
            });
            let samples = comp.benchmark_radiance_cascades_ms(
                &state.gpu.device,
                &state.gpu.queue,
                self.current_view.as_ref(),
                &self.camera,
                &self.config.render,
                now_ms,
                Some(extras_ref),
                24,
            );
            // Re-render one clean scene frame so `output_target` holds the final composite for screenshot!
            let mut enc =
                state
                    .gpu
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("dmrun_bench_final_frame"),
                    });
            comp.notify_view_revision(self.view_rev);
            comp.render_scene_with_extras(
                &state.gpu.device,
                &state.gpu.queue,
                &mut enc,
                self.current_view.as_ref(),
                &self.camera,
                &self.assets,
                &self.config.render,
                dpi_scale,
                now_ms,
                time_ds,
                Some(extras_ref),
            );
            state.gpu.queue.submit(Some(enc.finish()));
            state.gpu.device.poll(wgpu::Maintain::Wait);
            Some(summarize_latencies(&samples))
        } else {
            None
        };

        let mut screenshot_size = None;
        if let Some(shot_path) = &self.launch_opts.screenshot_path {
            let comp = state.compositor.get_or_insert_with(|| {
                WgpuCompositor::new_for_gpu(
                    &state.gpu,
                    state.surface_config.width.max(480),
                    state.surface_config.height.max(480),
                )
            });
            match comp.capture_output_png(
                &state.gpu.device,
                &state.gpu.queue,
                shot_path,
            ) {
                Ok((w, h)) => {
                    screenshot_size = Some([w, h]);
                    tracing::info!("Saved GPU screenshot to {} ({w}x{h})", shot_path.display());
                }
                Err(e) => {
                    self.bench_error = Some(e);
                }
            }
        }

        let bench = self.bench.as_mut().unwrap();
        let telemetry = &state
            .compositor
            .get_or_insert_with(|| {
                WgpuCompositor::new_for_gpu(
                    &state.gpu,
                    state.surface_config.width.max(480),
                    state.surface_config.height.max(480),
                )
            })
            .telemetry;
        let frame_summary = summarize_latencies(&bench.measured_ms);
        let fps = FpsSummary {
            mean: if frame_summary.mean > 1e-6 {
                1000.0 / frame_summary.mean
            } else {
                0.0
            },
            p95_low: if frame_summary.p95 > 1e-6 {
                1000.0 / frame_summary.p95
            } else {
                0.0
            },
        };

        let report = BenchmarkReport {
            adapter_name: state.gpu.info.adapter_name.clone(),
            backend: state.gpu.info.backend.clone(),
            device_type: state.gpu.info.device_type.clone(),
            driver: state.gpu.info.driver.clone(),
            is_software_adapter: state.gpu.info.is_software(),
            headless_gpu: false,
            zero_os_windows_created: false,
            mode: if self.launch_opts.synthetic_scene || self.launch_opts.initial_address.is_none()
            {
                "synthetic".to_string()
            } else {
                "live".to_string()
            },
            url: self.launch_opts.initial_address.clone(),
            radiance_cascades_enabled: self.config.render.radiance_cascades,
            warmup_frames: bench.warmup_done,
            measured_frames: bench.measured_ms.len() as u32,
            viewport_physical: [telemetry.physical_size.0, telemetry.physical_size.1],
            sprite_instances: telemetry.sprite_instances,
            sprite_draw_calls_per_frame: telemetry.sprite_draw_calls,
            total_draw_calls_per_frame: telemetry.draw_calls,
            gpu_particles_active: telemetry.gpu_particles_active,
            mega_atlas: telemetry.mega_atlas.clone(),
            render_graph: telemetry.render_graph.clone(),
            frame_time_ms: frame_summary,
            fps,
            radiance_cascades_pass_ms: rc_summary,
            screenshot_path: self
                .launch_opts
                .screenshot_path
                .as_ref()
                .map(|p| p.display().to_string()),
            screenshot_size,
        };

        if let Ok(json_str) = serde_json::to_string_pretty(&report) {
            if let Some(report_path) = &self.launch_opts.report_json {
                if let Some(parent) = report_path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    let _ = std::fs::create_dir_all(parent);
                }
                if let Err(e) = std::fs::write(report_path, &json_str) {
                    self.bench_error = Some(format!(
                        "Failed to write benchmark JSON {}: {e}",
                        report_path.display()
                    ));
                }
            }
            println!("{json_str}");
        }

        bench.finished = true;
        if let Some(ws) = self.ws.take() {
            ws.disconnect();
        }
        event_loop.exit();
    }
}

impl ApplicationHandler for DmrunApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu_state.is_some() {
            return;
        }
        let win_w = self
            .launch_opts
            .viewport_size
            .map_or(f64::from(self.config.window_size[0]), |s| f64::from(s[0]));
        let win_h = self
            .launch_opts
            .viewport_size
            .map_or(f64::from(self.config.window_size[1]), |s| f64::from(s[1]));

        // On Windows interactive desktop (`feature = "webview"`), create a frameless Win11 window
        // and attach DirectComposition + WebView2 BEFORE creating the wgpu surface so wgpu binds
        // directly to the bottom `IDCompositionVisual` via DX12 `SurfaceTargetUnsafe::CompositionVisual`.
        let use_win_dcomp = !self.is_automated_run()
            && !self.launch_opts.legacy_winit
            && crate::native_webview::capabilities().backend
                == NativeWebViewBackend::WindowsDirectComposition;

        let window_title = if self.launch_opts.is_game_window_mode() {
            let t = self.workspace.server_title.trim();
            if t.is_empty() {
                "DMRun — Game Window".to_string()
            } else {
                format!("{t} — DMRun")
            }
        } else {
            let brand = self.config.preset_brand.name.trim();
            if brand.is_empty() || brand.eq_ignore_ascii_case("DMRun") {
                "DMRun Launcher".to_string()
            } else {
                format!("{brand} — DMRun")
            }
        };

        let mut attrs = WindowAttributes::default()
            .with_title(window_title)
            .with_inner_size(LogicalSize::new(win_w, win_h))
            .with_min_inner_size(LogicalSize::new(640.0, 480.0));
        if use_win_dcomp {
            attrs = attrs.with_decorations(false).with_visible(false);
        }
        if let Some(icon) = load_window_icon() {
            attrs = attrs.with_window_icon(Some(icon));
        }

        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                tracing::error!("Failed to create OS window: {e}");
                self.bench_error = Some(format!("Failed to create OS window: {e}"));
                event_loop.exit();
                return;
            }
        };

        if use_win_dcomp {
            apply_frameless_chrome(&window);
            self.frameless_active = true;
            self.pending_initial_reveal = Some(Instant::now());
            self.initial_dark_frame_presented = false;
            self.initial_webview_nav_completed = false;
        } else {
            self.frameless_active = false;
            self.pending_initial_reveal = None;
        }
        self.window_maximized = window.is_maximized();
        self.window_fullscreen = window.fullscreen().is_some();
        self.window_focused = window.has_focus();
        self.audio
            .set_window_focused(self.window_focused, &self.config.audio);

        let inner = window.inner_size();
        #[cfg(all(target_os = "windows", feature = "webview"))]
        let (init_w, init_h) =
            crate::native_webview::windows_dcomp::client_rect_physical_size_for_window(&window)
                .unwrap_or((inner.width, inner.height));
        #[cfg(not(all(target_os = "windows", feature = "webview")))]
        let (init_w, init_h) = (inner.width, inner.height);
        let size = winit::dpi::PhysicalSize::new(init_w.max(1), init_h.max(1));
        let scale_factor = window.scale_factor();

        let native_webview = if use_win_dcomp {
            let initial_mode = if self.launch_opts.is_game_window_mode() {
                NativeMode::InGame
            } else {
                NativeMode::Launcher
            };
            match self.start_ui_bridge_if_needed() {
                Ok(bridge) => {
                    let bridge_url = bridge.url_for_mode(initial_mode);
                    let profile_subdir = if self.launch_opts.is_game_window_mode() {
                        "game"
                    } else {
                        "launcher"
                    };
                    let user_data_dir = default_user_data_dir("webview2").join(profile_subdir);
                    match NativeWebViewHost::attach_to_winit_window(
                        &window,
                        NativeWebViewConfig {
                            initial_url: Some(bridge_url),
                            initial_visible: true,
                            width: size.width.max(1),
                            height: size.height.max(1),
                            scale_factor,
                            user_data_dir: Some(user_data_dir),
                            ..Default::default()
                        },
                    ) {
                        Ok(host) => Some(host),
                        Err(err) => {
                            tracing::error!(
                                "Failed to attach DirectComposition WebView2 host (falling back to egui): {err}"
                            );
                            None
                        }
                    }
                }
                Err(err) => {
                    tracing::error!("Failed to start UiBridgeServer: {err}");
                    None
                }
            }
        } else {
            None
        };

        let gpu_pref = sanitize_gpu_preference(&self.config.render.gpu_preference).to_string();

        #[cfg(all(target_os = "windows", feature = "webview"))]
        let (gpu, surface) = if let Some(visual_ptr) = native_webview
            .as_ref()
            .and_then(|h| h.map_composition_visual_ptr())
        {
            let instance = GpuContext::create_instance_for_backends(wgpu::Backends::DX12);
            let surface = match unsafe {
                instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CompositionVisual(
                    visual_ptr,
                ))
            } {
                Ok(s) => s,
                Err(e) => {
                    tracing::error!("Failed to create DirectComposition wgpu surface: {e}");
                    self.bench_error =
                        Some(format!("Failed to create DirectComposition wgpu surface: {e}"));
                    event_loop.exit();
                    return;
                }
            };
            let gpu = match GpuContext::initialize_from_instance_with_preference(
                instance,
                Some(&surface),
                &gpu_pref,
            ) {
                Ok(g) => g,
                Err(e) => {
                    tracing::error!("GPU initialization failed: {e}");
                    self.bench_error = Some(format!("GPU initialization failed: {e}"));
                    event_loop.exit();
                    return;
                }
            };
            (gpu, surface)
        } else {
            match GpuContext::initialize_for_window_with_preference(Arc::clone(&window), &gpu_pref)
            {
                Ok(pair) => pair,
                Err(e) => {
                    tracing::error!("GPU initialization failed: {e}");
                    self.bench_error = Some(format!("GPU initialization failed: {e}"));
                    event_loop.exit();
                    return;
                }
            }
        };

        #[cfg(not(all(target_os = "windows", feature = "webview")))]
        let (gpu, surface) =
            match GpuContext::initialize_for_window_with_preference(Arc::clone(&window), &gpu_pref)
            {
                Ok(pair) => pair,
                Err(e) => {
                    tracing::error!("GPU initialization failed: {e}");
                    self.bench_error = Some(format!("GPU initialization failed: {e}"));
                    event_loop.exit();
                    return;
                }
            };
        if self.launch_opts.require_discrete_gpu {
            if let Err(err) = gpu.require_discrete_gpu() {
                eprintln!("WARNING/ERROR: {err}");
                self.bench_error = Some(err);
                event_loop.exit();
                return;
            }
        }

        // Configure RAM asset cache budget and one-time low-VRAM preset auto-tuning.
        let memory_tier = gpu.info.memory_tier();
        let is_low_vram = gpu.info.is_low_vram();
        self.assets.set_ram_budget_bytes(if is_low_vram {
            LOW_VRAM_ASSET_RAM_BYTES
        } else {
            DEFAULT_ASSET_RAM_BYTES
        });
        if !self.is_automated_run() && self.config.auto_tune_for_low_vram_v5(memory_tier) {
            self.camera.smooth_camera = self.config.render.smooth_camera;
            let _ = self.config.save_default();
            tracing::info!(
                "Auto-tuned render settings for Low-VRAM GPU ({}, vram_mb={:?})",
                gpu.info.adapter_name,
                gpu.info.dedicated_vram_mb,
            );
        }

        let caps = surface.get_capabilities(&gpu.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);

        let present_mode = if self.launch_opts.benchmark_frames.is_some() {
            if caps.present_modes.contains(&wgpu::PresentMode::Immediate) {
                wgpu::PresentMode::Immediate
            } else if caps.present_modes.contains(&wgpu::PresentMode::Mailbox) {
                wgpu::PresentMode::Mailbox
            } else {
                wgpu::PresentMode::AutoNoVsync
            }
        } else {
            select_present_mode(
                &caps.present_modes,
                effective_swapchain_vsync(self.config.render.vsync, self.config.render.max_fps),
            )
        };
        let present_modes = caps.present_modes;

        let is_launcher_only = native_webview.is_some()
            && !self.launch_opts.is_game_window_mode()
            && matches!(self.screen, AppScreen::Launcher);
        let defer_compositor =
            native_webview.is_some() && self.launch_opts.benchmark_frames.is_none();
        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: if is_launcher_only {
                1
            } else {
                desired_frame_latency_for_gpu(gpu.info.is_software())
            },
        };
        surface.configure(&gpu.device, &surface_config);
        if let Some(host) = &native_webview {
            host.commit();
        }

        let initial_os_theme = window.theme();
        self.last_os_theme = initial_os_theme;
        // Skip eager egui_ctx / egui_winit / egui_wgpu::Renderer initialization whenever Native
        // WebView owns the UI (~100–150 MB RAM saved); instantiated lazily only if fallback runs.
        let egui = if native_webview.is_some() {
            let _ = scale_factor;
            None
        } else {
            let dark = self
                .launch_opts
                .theme
                .unwrap_or(self.config.theme_mode)
                .is_dark(initial_os_theme != Some(winit::window::Theme::Light));
            Some(EguiFallbackState::new(
                &window,
                &gpu,
                format,
                dark,
                self.config.ui_scale,
            ))
        };
        // In WebView Launcher mode, skip eager compilation of all 3A game WGSL pipelines so the
        // Launcher opens immediately; the compositor initializes lazily if this process ever enters InGame.
        let compositor = if defer_compositor {
            None
        } else {
            Some(WgpuCompositor::new_for_gpu(
                &gpu,
                size.width.max(480),
                size.height.max(480),
            ))
        };

        self.cached_gpu_info = gpu.info.clone();
        self.cached_webview_backend = native_webview
            .as_ref()
            .map_or("egui-fallback", |h| h.backend().as_str())
            .to_string();
        if native_webview.is_some() && matches!(self.screen, AppScreen::Launcher) {
            self.init_web_launcher_if_needed();
        }

        tracing::info!(
            "Initialized native 3A GPU compositor: {} ({}, {}, tier={}, vram_mb={:?}), webview={}, frameless={}",
            gpu.info.adapter_name,
            gpu.info.backend,
            gpu.info.device_type,
            memory_tier.as_str(),
            gpu.info.dedicated_vram_mb,
            self.cached_webview_backend,
            self.frameless_active,
        );

        window.request_redraw();
        self.gpu_state = Some(GpuSurfaceState {
            window,
            surface,
            surface_config,
            present_modes,
            gpu,
            egui,
            compositor,
            native_webview,
            pending_gpu_frames: Arc::new(AtomicU32::new(0)),
        });
        self.push_window_state();
        self.push_settings_state();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // Track physical pointer coordinates and Win32 modifier/button mask for WebView2 forwarding.
        match &event {
            WindowEvent::ModifiersChanged(mods) => {
                let s = mods.state();
                self.pointer_mods.shift = s.shift_key();
                self.pointer_mods.ctrl = s.control_key();
                self.key_mods_alt = s.alt_key();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.last_pointer_phys = [position.x as f32, position.y as f32];
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = *state == ElementState::Pressed;
                match button {
                    MouseButton::Left => self.pointer_mods.left_button = pressed,
                    MouseButton::Right => self.pointer_mods.right_button = pressed,
                    MouseButton::Middle => self.pointer_mods.middle_button = pressed,
                    // Never forward browser Back/Forward side buttons into the embedded WebView shell.
                    _ => {}
                }
            }
            _ => {}
        }

        let webview_visible = self
            .gpu_state
            .as_ref()
            .and_then(|s| s.native_webview.as_ref())
            .is_some_and(|h| h.is_visible());

        if let Some(state) = self.gpu_state.as_mut() {
            let skip_egui = webview_visible
                && matches!(
                    event,
                    WindowEvent::CursorMoved { .. }
                        | WindowEvent::MouseInput { .. }
                        | WindowEvent::MouseWheel { .. }
                        | WindowEvent::CursorLeft { .. }
                        | WindowEvent::KeyboardInput { .. }
                        | WindowEvent::Ime(_)
                );
            if !skip_egui {
                if let Some(egui) = state.egui.as_mut() {
                    let response = egui.winit.on_window_event(&state.window, &event);
                    if response.repaint {
                        state.window.request_redraw();
                    }
                }
            }
        }

        match event {
            WindowEvent::CloseRequested => {
                if self.should_confirm_window_exit() {
                    self.exit_confirm_pending = true;
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_json(&serde_json::json!({ "t": "confirm_exit" }));
                    }
                    if let Some(state) = self.gpu_state.as_ref() {
                        state.window.request_redraw();
                    }
                } else {
                    self.begin_fast_quit(event_loop, None);
                }
            }
            WindowEvent::CursorMoved { position, .. } if webview_visible => {
                if self.frameless_active {
                    if let Some(state) = self.gpu_state.as_ref() {
                        let maximized = state.window.is_maximized();
                        let fullscreen = state.window.fullscreen().is_some();
                        let size = state.window.inner_size();
                        let edge = if !maximized && !fullscreen {
                            hit_test_resize_edge(
                                position.x as f32,
                                position.y as f32,
                                size.width,
                                size.height,
                                state.window.scale_factor() as f32,
                            )
                        } else {
                            None
                        };
                        if edge != self.active_resize_edge {
                            self.active_resize_edge = edge;
                            if let Some(e) = edge {
                                state.window.set_cursor(e.to_winit_cursor());
                            } else {
                                state.window.set_cursor(winit::window::CursorIcon::Default);
                            }
                        }
                    }
                }
                if let Some(host) = self
                    .gpu_state
                    .as_mut()
                    .and_then(|s| s.native_webview.as_mut())
                {
                    let _ = host.forward_mouse_input(
                        WebViewMouseEventKind::Move,
                        position.x as f32,
                        position.y as f32,
                        self.pointer_mods,
                    );
                }
            }
            WindowEvent::MouseInput {
                state: btn_state,
                button,
                ..
            } if webview_visible => {
                if self.frameless_active
                    && btn_state == ElementState::Pressed
                    && button == MouseButton::Left
                {
                    if let Some(edge) = self.active_resize_edge {
                        let started_resize = if let Some(state) = self.gpu_state.as_ref() {
                            if !state.window.is_maximized() && state.window.fullscreen().is_none() {
                                self.pointer_mods.left_button = false;
                                let _ = state.window.drag_resize_window(edge.to_winit());
                                true
                            } else {
                                false
                            }
                        } else {
                            false
                        };
                        if started_resize {
                            return;
                        }
                    }
                }
                let mapped = match button {
                    MouseButton::Left => Some(WebViewMouseButton::Left),
                    MouseButton::Right => Some(WebViewMouseButton::Right),
                    MouseButton::Middle => Some(WebViewMouseButton::Middle),
                    // Never forward MouseButton::Back / MouseButton::Forward to WebView2 (prevents accidental history navigation).
                    _ => None,
                };
                if let (Some(btn), Some(host)) = (
                    mapped,
                    self.gpu_state
                        .as_mut()
                        .and_then(|s| s.native_webview.as_mut()),
                ) {
                    let kind = if btn_state == ElementState::Pressed {
                        WebViewMouseEventKind::Down(btn)
                    } else {
                        WebViewMouseEventKind::Up(btn)
                    };
                    let _ = host.forward_mouse_input(
                        kind,
                        self.last_pointer_phys[0],
                        self.last_pointer_phys[1],
                        self.pointer_mods,
                    );
                }
            }
            WindowEvent::MouseWheel { delta, .. } if webview_visible => {
                if let Some(host) = self
                    .gpu_state
                    .as_mut()
                    .and_then(|s| s.native_webview.as_mut())
                {
                    let (dx, dy) = scroll_delta_to_wheel_units(delta);
                    let _ = host.forward_wheel(
                        dx,
                        dy,
                        self.last_pointer_phys[0],
                        self.last_pointer_phys[1],
                        self.pointer_mods,
                    );
                }
            }
            WindowEvent::CursorLeft { .. } if webview_visible => {
                if let Some(host) = self
                    .gpu_state
                    .as_mut()
                    .and_then(|s| s.native_webview.as_mut())
                {
                    let _ = host.forward_mouse_input(
                        WebViewMouseEventKind::Leave,
                        self.last_pointer_phys[0],
                        self.last_pointer_phys[1],
                        self.pointer_mods,
                    );
                }
            }
            WindowEvent::Moved(_) => {
                if let Some(host) = self
                    .gpu_state
                    .as_ref()
                    .and_then(|s| s.native_webview.as_ref())
                {
                    host.notify_window_moved();
                }
            }
            WindowEvent::Focused(focused) => {
                let os_fg = self
                    .gpu_state
                    .as_ref()
                    .and_then(|s| s.native_webview.as_ref())
                    .and_then(|h| h.is_parent_window_foreground());
                let effective_focused = resolve_effective_window_focus(focused, os_fg);
                let focus_changed = effective_focused != self.window_focused;
                self.window_focused = effective_focused;
                self.audio
                    .set_window_focused(effective_focused, &self.config.audio);
                if effective_focused && focus_changed {
                    self.swapchain_dirty = true;
                    self.static_present_count = 0;
                    self.next_redraw_at = None;
                    self.last_rendered_at = None;
                }
                if focused {
                    if let Some(host) = self
                        .gpu_state
                        .as_mut()
                        .and_then(|s| s.native_webview.as_mut())
                    {
                        if host.is_visible() {
                            let _ = host.forward_focus(true);
                        }
                    }
                }
                self.push_window_state();
                if !effective_focused {
                    let mut acts = Vec::new();
                    self.workspace.release_all_keys(&mut acts);
                    for act in acts {
                        if let WorkspaceAction::SendPacket(pkt) = act {
                            if let Some(ws) = self.ws.as_ref() {
                                ws.send(pkt);
                            }
                        }
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. }
                if !webview_visible && event.state == ElementState::Pressed && !event.repeat =>
            {
                let key_name = match event.logical_key {
                    Key::Named(NamedKey::F11) => Some("F11"),
                    Key::Named(NamedKey::F8) => Some("F8"),
                    _ => None,
                };
                if let Some(k) = key_name {
                    match should_intercept_app_hotkey(
                        k,
                        self.pointer_mods.ctrl,
                        self.key_mods_alt,
                        self.pointer_mods.shift,
                        self.workspace.has_explicit_macro("F11", false, false, false),
                    ) {
                        Some("fullscreen") => {
                            if let Some(state) = &self.gpu_state {
                                state.window.set_fullscreen(
                                    state
                                        .window
                                        .fullscreen()
                                        .is_none()
                                        .then_some(winit::window::Fullscreen::Borderless(None)),
                                );
                            }
                        }
                        Some("toggle_gi") => {
                            let next_gi = !self.config.render.radiance_cascades;
                            let _ = self.mutate_config_persisted(|cfg| {
                                cfg.render.radiance_cascades = next_gi;
                            });
                            let label = if self.config.render.radiance_cascades {
                                "2D Radiance Cascades GI: ON"
                            } else {
                                "2D Radiance Cascades GI: OFF (Classic)"
                            };
                            self.toasts.push(label, ToastSeverity::Info, 2.8);
                            self.push_settings_state();
                        }
                        _ => {}
                    }
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.swapchain_dirty = true;
                self.static_present_count = 0;
                self.next_redraw_at = None;
                if let Some(state) = self.gpu_state.as_mut() {
                    let inner = state.window.inner_size();
                    #[cfg(all(target_os = "windows", feature = "webview"))]
                    let (w, h) =
                        crate::native_webview::windows_dcomp::client_rect_physical_size_for_window(
                            &state.window,
                        )
                        .unwrap_or((inner.width, inner.height));
                    #[cfg(not(all(target_os = "windows", feature = "webview")))]
                    let (w, h) = (inner.width, inner.height);
                    if w > 0 && h > 0 {
                        state.surface_config.width = w;
                        state.surface_config.height = h;
                        state
                            .surface
                            .configure(&state.gpu.device, &state.surface_config);
                        if let Some(host) = state.native_webview.as_mut() {
                            let _ = host.resize(w, h, scale_factor);
                            host.commit();
                        }
                    }
                    if let Some(egui) = state.egui.as_ref() {
                        egui.ctx.set_zoom_factor(self.config.ui_scale);
                    }
                    state.window.request_redraw();
                }
            }
            WindowEvent::ThemeChanged(theme) => {
                self.last_os_theme = Some(theme);
                self.swapchain_dirty = true;
                self.static_present_count = 0;
                self.next_redraw_at = None;
                let effective_mode = self.launch_opts.theme.unwrap_or(self.config.theme_mode);
                let dark = effective_mode.is_dark(theme != winit::window::Theme::Light);
                if let Some(state) = &self.gpu_state {
                    if let Some(egui) = state.egui.as_ref() {
                        if egui.ctx.style().visuals.dark_mode != dark {
                            apply_theme(&egui.ctx, dark);
                        }
                    }
                    state.window.request_redraw();
                }
                if self.config.theme_mode == ThemeMode::System {
                    self.push_settings_state();
                }
            }
            WindowEvent::Resized(new_size) => {
                self.swapchain_dirty = true;
                self.static_present_count = 0;
                self.next_redraw_at = None;
                let mut resized_window_state = None;
                if let Some(state) = self.gpu_state.as_mut() {
                    #[cfg(all(target_os = "windows", feature = "webview"))]
                    let (w, h) =
                        crate::native_webview::windows_dcomp::client_rect_physical_size_for_window(
                            &state.window,
                        )
                        .unwrap_or((new_size.width, new_size.height));
                    #[cfg(not(all(target_os = "windows", feature = "webview")))]
                    let (w, h) = (new_size.width, new_size.height);
                    if w > 0 && h > 0 {
                        state.surface_config.width = w;
                        state.surface_config.height = h;
                        state
                            .surface
                            .configure(&state.gpu.device, &state.surface_config);
                        if let Some(host) = state.native_webview.as_mut() {
                            let _ = host.resize(w, h, state.window.scale_factor());
                            host.commit();
                        }
                        let sf = state.window.scale_factor() as f32;
                        self.config.window_size = [w as f32 / sf, h as f32 / sf];
                    }
                    resized_window_state = Some((
                        state.window.is_maximized(),
                        state.window.fullscreen().is_some(),
                    ));
                }
                if let Some((maximized, fullscreen)) = resized_window_state {
                    self.window_maximized = maximized;
                    self.window_fullscreen = fullscreen;
                    self.push_window_state();
                }
            }
            WindowEvent::Occluded(occluded) => {
                self.window_occluded = occluded;
                if !occluded {
                    self.swapchain_dirty = true;
                    self.static_present_count = 0;
                    self.next_redraw_at = None;
                }
            }
            WindowEvent::RedrawRequested => {
                self.render_frame(event_loop);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.quitting {
            return;
        }
        if self.launch_opts.benchmark_frames.is_some() {
            event_loop.set_control_flow(ControlFlow::Poll);
            if let Some(state) = self.gpu_state.as_ref() {
                state.window.request_redraw();
            }
            return;
        }
        // While the Win11 DComp window is still hidden awaiting its first dark wgpu present +
        // WebView2 ready/navigation completion, Win32 suppresses WM_PAINT/RedrawRequested. Drive
        // the frame loop directly from about_to_wait so the window reveals promptly (~100-300ms).
        if self.pending_initial_reveal.is_some() {
            self.render_frame(event_loop);
            if !self.quitting {
                event_loop.set_control_flow(ControlFlow::WaitUntil(
                    Instant::now() + Duration::from_millis(16),
                ));
            }
            return;
        }
        let now = Instant::now();
        let due = self.next_redraw_at.unwrap_or(now);
        if now >= due {
            if let Some(state) = self.gpu_state.as_ref() {
                state.window.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(now + Duration::from_millis(8)));
        } else {
            event_loop.set_control_flow(ControlFlow::WaitUntil(due));
        }
    }
}

pub fn summarize_latencies(samples: &[f64]) -> LatencySummary {
    if samples.is_empty() {
        return LatencySummary {
            mean: 0.0,
            p50: 0.0,
            p95: 0.0,
            p99: 0.0,
            max: 0.0,
        };
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mean = sorted.iter().sum::<f64>() / sorted.len() as f64;
    let pct = |q: f64| -> f64 {
        let idx = ((sorted.len() as f64 * q).ceil() as usize)
            .saturating_sub(1)
            .min(sorted.len() - 1);
        sorted[idx]
    };
    LatencySummary {
        mean,
        p50: pct(0.50),
        p95: pct(0.95),
        p99: pct(0.99),
        max: *sorted.last().unwrap_or(&0.0),
    }
}

/// Build a high-density synthetic SS13 station scene (`sprite_count` sprites across 16
/// procedural DMI sheets + `particle_count` GPU compute particles + multi-plane Render Graph
/// with dead `*`-targets & chained filters + colored lights & bulkhead walls for Radiance Cascades GI).
pub fn build_synthetic_station_scene(
    assets: &AssetManager,
    sprite_count: usize,
    particle_count: u32,
) -> (DecodedView, SceneExtras) {
    let rx: i32 = 12;
    let ry: i32 = 8;
    let cols = (2 * rx + 1) as usize; // 25
    let rows = (2 * ry + 1) as usize; // 17
    let cx = 50;
    let cy = 50;

    // 1. Register 16 procedural 128×128 DMI sprite sheets (each containing 4×4 32×32 tiles).
    let sheet_themes: [(&str, [u8; 3], [u8; 3], [u8; 3], bool); 16] = [
        (
            "synth/floor_steel.dmi",
            [44, 48, 60],
            [56, 62, 76],
            [28, 30, 38],
            false,
        ),
        (
            "synth/floor_dark.dmi",
            [30, 32, 44],
            [42, 46, 62],
            [20, 22, 30],
            false,
        ),
        (
            "synth/wall_titanium.dmi",
            [86, 94, 114],
            [122, 134, 158],
            [40, 44, 54],
            false,
        ),
        (
            "synth/console_cyan.dmi",
            [26, 78, 108],
            [64, 218, 255],
            [14, 24, 38],
            true,
        ),
        (
            "synth/plasma_coil.dmi",
            [145, 38, 128],
            [255, 118, 224],
            [52, 16, 64],
            true,
        ),
        (
            "synth/reactor_core.dmi",
            [185, 88, 24],
            [255, 208, 72],
            [72, 28, 12],
            true,
        ),
        (
            "synth/cargo_crate.dmi",
            [122, 92, 42],
            [186, 146, 64],
            [56, 42, 22],
            true,
        ),
        (
            "synth/crew_unit.dmi",
            [52, 118, 198],
            [218, 232, 248],
            [24, 36, 62],
            true,
        ),
        (
            "synth/medbay_pod.dmi",
            [32, 122, 92],
            [116, 242, 186],
            [18, 52, 40],
            true,
        ),
        (
            "synth/security_post.dmi",
            [156, 36, 44],
            [255, 102, 96],
            [58, 18, 22],
            true,
        ),
        (
            "synth/pipes_atmo.dmi",
            [54, 112, 142],
            [108, 182, 214],
            [24, 44, 58],
            true,
        ),
        (
            "synth/airlock_door.dmi",
            [96, 104, 122],
            [164, 178, 198],
            [46, 52, 66],
            true,
        ),
        (
            "synth/cable_coil.dmi",
            [164, 128, 36],
            [238, 194, 62],
            [68, 52, 18],
            true,
        ),
        (
            "synth/holopad.dmi",
            [64, 58, 148],
            [162, 146, 255],
            [28, 24, 64],
            true,
        ),
        (
            "synth/disposal.dmi",
            [104, 72, 54],
            [156, 116, 86],
            [48, 34, 24],
            true,
        ),
        (
            "synth/vending.dmi",
            [48, 96, 134],
            [142, 214, 255],
            [22, 40, 62],
            true,
        ),
    ];

    for (path, primary, accent, border, transparent_bg) in sheet_themes {
        assets.insert_sheet(make_procedural_dmi(
            path,
            primary,
            accent,
            border,
            transparent_bg,
        ));
    }

    // 2. Define station bulkhead walls (4 rooms + central corridor with doorways).
    let is_wall = |gx: usize, gy: usize| -> bool {
        if gx == 0 || gy == 0 || gx == cols - 1 || gy == rows - 1 {
            return true;
        }
        // Vertical room dividers with doorways
        if (gx == 8 || gx == 16) && gy != 4 && gy != 5 && gy != 8 && gy != 12 && gy != 13 {
            return true;
        }
        // Horizontal room dividers with doorways
        if (gy == 6 || gy == 10) && gx != 4 && gx != 12 && gx != 20 && gx != 11 && gx != 13 {
            return true;
        }
        false
    };

    let mut atoms: Vec<AtomRow> = Vec::with_capacity(sprite_count);
    let mut next_id = 1u64;
    let mut occluders: Vec<OccluderRect2D> = Vec::new();

    // Floor & wall base layer (25 × 17 = 425 sprites)
    for gy in 0..rows {
        for gx in 0..cols {
            let wall = is_wall(gx, gy);
            let wx = cx - rx + gx as i32;
            let wy = cy - ry + gy as i32;
            let (icon, name) = if wall {
                occluders.push(OccluderRect2D {
                    x0: gx as f32 / cols as f32,
                    y0: gy as f32 / rows as f32,
                    x1: (gx + 1) as f32 / cols as f32,
                    y1: (gy + 1) as f32 / rows as f32,
                });
                ("synth/wall_titanium.dmi", "reinforced wall")
            } else if (gx + gy) % 2 == 0 {
                ("synth/floor_steel.dmi", "steel deck")
            } else {
                ("synth/floor_dark.dmi", "dark grating")
            };
            atoms.push(AtomRow {
                id: next_id,
                x: wx,
                y: wy,
                rank: 0,
                name: name.to_string(),
                app: Arc::new(App {
                    i: Some(icon.to_string()),
                    s: Some(format!("tile_{}", (gx * 3 + gy * 5) % 16)),
                    d: Some(2),
                    l: Some(2.0),
                    p: Some(0),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            });
            next_id += 1;
        }
    }

    // Populate room machinery, consoles, crew, cables, pipes & decals up to exact `sprite_count`.
    let prop_icons = [
        "synth/console_cyan.dmi",
        "synth/plasma_coil.dmi",
        "synth/reactor_core.dmi",
        "synth/cargo_crate.dmi",
        "synth/crew_unit.dmi",
        "synth/medbay_pod.dmi",
        "synth/security_post.dmi",
        "synth/pipes_atmo.dmi",
        "synth/airlock_door.dmi",
        "synth/cable_coil.dmi",
        "synth/holopad.dmi",
        "synth/disposal.dmi",
        "synth/vending.dmi",
    ];
    let mut open_tiles: Vec<(usize, usize)> = Vec::new();
    for gy in 1..(rows - 1) {
        for gx in 1..(cols - 1) {
            if !is_wall(gx, gy) {
                open_tiles.push((gx, gy));
            }
        }
    }

    let remaining = sprite_count.saturating_sub(atoms.len());
    for i in 0..remaining {
        let (gx, gy) = open_tiles[i % open_tiles.len()];
        let wx = cx - rx + gx as i32;
        let wy = cy - ry + gy as i32;
        let layer_pass = i / open_tiles.len();
        let icon = prop_icons[(i + layer_pass * 3) % prop_icons.len()];
        let ox = ((i * 7) % 13) as f32 - 6.0;
        let oy = ((i * 11) % 13) as f32 - 6.0;
        atoms.push(AtomRow {
            id: next_id,
            x: wx,
            y: wy,
            rank: if layer_pass > 2 { 2 } else { 1 },
            name: format!("prop_{i}"),
            app: Arc::new(App {
                i: Some(icon.to_string()),
                s: Some(format!("tile_{}", i % 16)),
                d: Some(2),
                l: Some(3.0 + (layer_pass as f32) * 0.12),
                p: Some(0),
                x: Some(ox),
                y: Some(oy),
                a: Some(if layer_pass >= 4 { 180.0 } else { 255.0 }),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        });
        next_id += 1;
    }

    // 3. Eight glowing GPU Compute Particle emitters placed in distinct station rooms.
    let logical_w = cols as f32 * 32.0;
    let logical_h = rows as f32 * 32.0;
    let per_emitter = (particle_count / 8).max(1);
    let emitter_specs = [
        // Supermatter plasma core (center-left)
        (
            [0.18, 0.50],
            [0.98, 0.42, 0.92, 0.95],
            [0.65, 0.25, 1.0, 0.80],
            [0.22, 0.08, 0.55, 0.0],
        ),
        // Main amber reactor (center)
        (
            [0.50, 0.50],
            [1.0, 0.92, 0.48, 0.98],
            [1.0, 0.45, 0.14, 0.82],
            [0.55, 0.12, 0.05, 0.0],
        ),
        // Cyan bridge holotable (right-center)
        (
            [0.82, 0.50],
            [0.55, 0.96, 1.0, 0.95],
            [0.22, 0.65, 1.0, 0.78],
            [0.10, 0.20, 0.65, 0.0],
        ),
        // Medbay cryo emitter (top-left)
        (
            [0.18, 0.80],
            [0.42, 1.0, 0.72, 0.92],
            [0.18, 0.82, 0.68, 0.74],
            [0.08, 0.35, 0.45, 0.0],
        ),
        // Security red alert beacon (top-right)
        (
            [0.82, 0.80],
            [1.0, 0.42, 0.32, 0.95],
            [0.95, 0.15, 0.22, 0.76],
            [0.42, 0.05, 0.12, 0.0],
        ),
        // Engineering thruster sparks (bottom-left)
        (
            [0.18, 0.20],
            [1.0, 0.82, 0.36, 0.95],
            [0.95, 0.55, 0.18, 0.78],
            [0.40, 0.20, 0.08, 0.0],
        ),
        // Cargo telepad shimmer (bottom-center)
        (
            [0.50, 0.20],
            [0.72, 0.68, 1.0, 0.94],
            [0.45, 0.85, 1.0, 0.76],
            [0.18, 0.24, 0.62, 0.0],
        ),
        // Science anomaly containment (bottom-right)
        (
            [0.82, 0.20],
            [0.95, 1.0, 0.48, 0.95],
            [0.48, 0.95, 0.35, 0.78],
            [0.12, 0.42, 0.22, 0.0],
        ),
    ];

    let mut extra_emitters = Vec::new();
    let mut extra_lights = Vec::new();
    for (idx, (uv, c0, c1, c2)) in emitter_specs.into_iter().enumerate() {
        extra_emitters.push(ParticleEmitterDesc {
            world_pos: [uv[0] * logical_w, uv[1] * logical_h],
            spawn_radius: [18.0, 18.0],
            velocity: [0.0, 26.0],
            velocity_spread: [32.0, 28.0],
            acceleration: [0.0, 14.0],
            drag: 0.42,
            spin: 2.8,
            lifespan_s: 1.5,
            size_px: 7.5,
            grow_px_s: -1.8,
            spawn_rate: 120.0,
            max_count: per_emitter,
            owner_transform: [1.0, 0.0, 0.0, 1.0],
            color_start: c0,
            color_mid: c1,
            color_end: c2,
            seed: (idx as u32 + 1) * 7919,
        });
        extra_lights.push(PointLight2D {
            uv,
            radius_uv: 0.036,
            color: [c0[0], c0[1], c0[2]],
            intensity: 2.3,
        });
    }

    // 4. Multi-plane SS13 Render Graph topology (live planes + chained filters + dead `*`-targets
    //    so dead-pass culling and transient texture aliasing execute on every benchmark frame!).
    let extra_planes = vec![
        PlaneSpec {
            plane_id: -25,
            render_target: Some("*lighting_plane".to_string()),
            alpha: 1.0,
            blend_mode: 4,
            render_sources: vec![],
            filter_sources: vec![("blur".to_string(), None)],
            has_sprites: true,
        },
        PlaneSpec {
            plane_id: -20,
            render_target: Some("*game_color_plate".to_string()),
            alpha: 1.0,
            blend_mode: 0,
            render_sources: vec!["*lighting_plane".to_string()],
            filter_sources: vec![
                ("alpha".to_string(), Some("*lighting_plane".to_string())),
                ("rays".to_string(), None),
            ],
            has_sprites: true,
        },
        PlaneSpec {
            plane_id: 1,
            render_target: None,
            alpha: 1.0,
            blend_mode: 0,
            render_sources: vec!["*game_color_plate".to_string()],
            filter_sources: vec![],
            has_sprites: true,
        },
        // Unused `*`-targets and disabled upper Z-level plane (culled by Render Graph!)
        PlaneSpec {
            plane_id: -120,
            render_target: Some("*unused_upper_z_lighting".to_string()),
            alpha: 1.0,
            blend_mode: 4,
            render_sources: vec![],
            filter_sources: vec![],
            has_sprites: true,
        },
        PlaneSpec {
            plane_id: -110,
            render_target: Some("*unused_upper_z_plate".to_string()),
            alpha: 0.0,
            blend_mode: 0,
            render_sources: vec!["*unused_upper_z_lighting".to_string()],
            filter_sources: vec![],
            has_sprites: true,
        },
        PlaneSpec {
            plane_id: 99,
            render_target: Some("*unused_debug_overlay".to_string()),
            alpha: 1.0,
            blend_mode: 0,
            render_sources: vec![],
            filter_sources: vec![],
            has_sprites: true,
        },
    ];

    let view = DecodedView {
        is_delta: false,
        mob_id: Some(1),
        eye_id: Some(1),
        eye_step: None,
        eye_pixel: [0.0, 0.0],
        client_anim: None,
        eye_glide: None,
        eye_mount: None,
        sight_shade: None,
        sight_opaque: None,
        sight_turf_opaque: None,
        sight_flags: 0,
        cx,
        cy,
        cz: Some(1),
        rx,
        ry,
        wt: Some(100.0),
        tl: 0.5,
        pipeline: true,
        atoms,
        screen: Vec::new(),
    };

    let extras = SceneExtras {
        dt: 1.0 / 60.0,
        extra_planes,
        extra_emitters,
        extra_lights,
        extra_occluders: occluders,
        extra_overlay_ops: Vec::new(),
    };

    (view, extras)
}

fn make_procedural_dmi(
    path: &str,
    primary: [u8; 3],
    accent: [u8; 3],
    border: [u8; 3],
    transparent_bg: bool,
) -> DecodedSpriteSheet {
    let sheet_w = 128u32;
    let sheet_h = 128u32;
    let mut rgba = vec![0u8; (sheet_w * sheet_h * 4) as usize];
    let mut states = HashMap::new();

    for slot in 0..16usize {
        let col = (slot % 4) as u32;
        let row = (slot / 4) as u32;
        let ox = col * 32;
        let oy = row * 32;
        states.insert(
            format!("tile_{slot}"),
            DmiState {
                name: format!("tile_{slot}"),
                dirs: 1,
                frames: 1,
                delays: Vec::new(),
                rewind: false,
                movement: false,
                loop_count: 0,
                first_frame: slot,
            },
        );

        for y in 0..32u32 {
            for x in 0..32u32 {
                let idx = (((oy + y) * sheet_w + (ox + x)) * 4) as usize;
                let margin = if transparent_bg { 5 } else { 0 };
                if transparent_bg
                    && (x < margin || y < margin || x >= 32 - margin || y >= 32 - margin)
                {
                    rgba[idx..idx + 4].copy_from_slice(&[0, 0, 0, 0]);
                    continue;
                }
                let is_edge = x == margin
                    || y == margin
                    || x == 31 - margin
                    || y == 31 - margin
                    || (!transparent_bg && (x == 1 || y == 1));
                let is_accent =
                    ((x + y + slot as u32 * 3) % 11 == 0 && x > 6 && x < 26 && y > 6 && y < 26)
                        || (transparent_bg && x >= 11 && x <= 20 && y >= 11 && y <= 20);
                let px = if is_edge {
                    [border[0], border[1], border[2], 255]
                } else if is_accent {
                    [accent[0], accent[1], accent[2], 255]
                } else {
                    let shade = ((x ^ y) & 3) as u8 * 4;
                    [
                        primary[0].saturating_add(shade),
                        primary[1].saturating_add(shade),
                        primary[2].saturating_add(shade),
                        255,
                    ]
                };
                rgba[idx..idx + 4].copy_from_slice(&px);
            }
        }
    }

    DecodedSpriteSheet {
        path: path.to_string(),
        width: sheet_w,
        height: sheet_h,
        rgba,
        meta: DmiMetadata {
            version: "4.0".to_string(),
            width: 32,
            height: 32,
            states,
            total_frames: 16,
        },
    }
}

fn extract_observe_topic(html: &str) -> Option<String> {
    let mut rest = html;
    while let Some(pos) = rest.find("byond://?") {
        let after = &rest[pos + 9..];
        let end = after
            .find(|c: char| matches!(c, '"' | '\'' | '<' | '>' | ' ' | '\t' | '\r' | '\n'))
            .unwrap_or(after.len());
        let href = &after[..end];
        if href.to_ascii_lowercase().contains("observe=1") {
            return Some(href.to_string());
        }
        rest = &after[end..];
    }
    None
}

fn load_window_icon() -> Option<winit::window::Icon> {
    let mut candidates = vec![
        PathBuf::from("assets/app-icon.png"),
        PathBuf::from("native-client/assets/app-icon.png"),
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/app-icon.png")),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("assets/app-icon.png"));
        }
    }
    for path in candidates {
        if let Ok(bytes) = std::fs::read(&path) {
            if let Ok(img) = image::load_from_memory(&bytes) {
                let resized = img
                    .resize_exact(64, 64, image::imageops::FilterType::Lanczos3)
                    .to_rgba8();
                let (w, h) = resized.dimensions();
                if let Ok(icon) = winit::window::Icon::from_rgba(resized.into_raw(), w, h) {
                    return Some(icon);
                }
            }
        }
    }
    None
}

/// Real headless GPU runtime driving `DmrunApp` + `WgpuCompositor` + `egui_wgpu::Renderer`
/// into a `Bgra8UnormSrgb` swapchain-equivalent target for `--agent-api <port>`.
struct HeadlessAgentRuntime {
    gpu: GpuContext,
    app: DmrunApp,
    width: u32,
    height: u32,
    present_tex: wgpu::Texture,
    present_view: wgpu::TextureView,
    egui_ctx: egui::Context,
    egui_renderer: egui_wgpu::Renderer,
    compositor: WgpuCompositor,
    sim_time_s: f64,
    /// Actual GPU + egui render pass wall duration (ms) for the most recent `step_frame`.
    last_gpu_frame_ms: f32,
}

impl HeadlessAgentRuntime {
    fn new(gpu: GpuContext, app: DmrunApp, width: u32, height: u32) -> Self {
        let present_format = wgpu::TextureFormat::Bgra8UnormSrgb;
        let present_tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dmrun_agent_api_present_bgra8_srgb"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: present_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let present_view = present_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let egui_ctx = egui::Context::default();
        install_fonts(&egui_ctx);
        let dark = app
            .launch_opts
            .theme
            .unwrap_or(app.config.theme_mode)
            .is_dark(true);
        apply_theme(&egui_ctx, dark);
        egui_ctx.set_zoom_factor(app.config.ui_scale.clamp(0.85, 1.60));

        let egui_renderer =
            egui_wgpu::Renderer::new(&gpu.device, present_format, None, 1, false);
        let compositor = WgpuCompositor::new_for_gpu(&gpu, width, height);

        Self {
            gpu,
            app,
            width,
            height,
            present_tex,
            present_view,
            egui_ctx,
            egui_renderer,
            compositor,
            sim_time_s: 0.0,
            last_gpu_frame_ms: 0.0,
        }
    }

    fn effective_dark(&self) -> bool {
        self.app
            .launch_opts
            .theme
            .unwrap_or(self.app.config.theme_mode)
            .is_dark(true)
    }

    fn screen_label(&self) -> &'static str {
        match self.app.screen {
            AppScreen::Launcher => "launcher",
            AppScreen::Workspace => "workspace",
        }
    }

    fn map_rect_array(&self) -> [f32; 4] {
        if matches!(self.app.screen, AppScreen::Workspace) {
            self.app
                .workspace
                .last_map_rect()
                .map(|r| [r.min.x, r.min.y, r.width(), r.height()])
                .unwrap_or([0.0, 0.0, 0.0, 0.0])
        } else {
            [0.0, 0.0, 0.0, 0.0]
        }
    }

    fn dispatch_workspace_actions(
        &mut self,
        actions: Vec<WorkspaceAction>,
        sent_packets: &mut Vec<serde_json::Value>,
    ) {
        for act in actions {
            match act {
                WorkspaceAction::SendPacket(pkt) => {
                    if let Ok(val) = serde_json::to_value(&pkt) {
                        sent_packets.push(val);
                    }
                    if let Some(ws) = &self.app.ws {
                        ws.send(pkt);
                    }
                }
                WorkspaceAction::Disconnect => {
                    self.app.disconnect();
                }
                WorkspaceAction::ToggleSettingsDrawer => {
                    self.app.settings_drawer.toggle();
                }
            }
        }
    }

    fn dispatch_webview_actions(&mut self, sent_packets: &mut Vec<serde_json::Value>) {
        for wv_act in self.app.webview.drain_actions() {
            match wv_act {
                WebViewAction::Topic(href) => {
                    let pkt = ClientPacket::Topic { href };
                    if let Ok(val) = serde_json::to_value(&pkt) {
                        sent_packets.push(val);
                    }
                    if let Some(ws) = &self.app.ws {
                        ws.send(pkt);
                    }
                }
                WebViewAction::Command(text) => {
                    let pkt = ClientPacket::Command { text };
                    if let Ok(val) = serde_json::to_value(&pkt) {
                        sent_packets.push(val);
                    }
                    if let Some(ws) = &self.app.ws {
                        ws.send(pkt);
                    }
                }
                WebViewAction::Winset { control, params } => {
                    self.app.workspace.handle_winset(&control, &params);
                }
                WebViewAction::Winget { .. } | WebViewAction::Closed(_) => {}
            }
        }
    }

    /// Execute one real end-to-end GPU + egui frame onto the `Bgra8UnormSrgb` offscreen target.
    fn step_frame(
        &mut self,
        events: Vec<egui::Event>,
        modifiers: egui::Modifiers,
        dt_override: Option<f32>,
        sent_packets: &mut Vec<serde_json::Value>,
    ) {
        let now = Instant::now();
        let real_dt = (now - self.app.last_frame).as_secs_f32().clamp(0.0005, 0.1);
        self.app.last_frame = now;
        let dt = dt_override.unwrap_or(real_dt).clamp(0.0005, 0.1);
        let wall_s = (now - self.app.start_instant).as_secs_f64();
        self.sim_time_s = (self.sim_time_s + f64::from(dt)).max(wall_s);
        let now_s = self.sim_time_s;
        let now_ms = now_s * 1000.0;
        let time_ds = self.app.server_wt + now_s * 10.0;

        self.app.drain_network_events(now_ms);
        self.app.audio.poll_playback(&self.app.config.audio);
        self.app.toasts.step(dt);
        self.app.sync_recent_toasts();

        let dark = self.effective_dark();
        if self.egui_ctx.style().visuals.dark_mode != dark {
            apply_theme(&self.egui_ctx, dark);
        }
        let ui_scale = self.app.config.ui_scale.clamp(0.85, 1.60);
        self.egui_ctx.set_zoom_factor(ui_scale);
        let dpi_scale = DpiScale::new(ui_scale);
        let gpu_info = self.gpu.info.clone();
        let audio_backend = self.app.audio.backend_name();
        let webview_backend = self.app.webview.backend_name();

        let logical_w = ((self.width as f32) / ui_scale).max(320.0);
        let logical_h = ((self.height as f32) / ui_scale).max(240.0);
        if let Some(ws) = self.app.ws.as_ref() {
            ws.update_viewport(ViewportMetrics {
                map_width: self.app.workspace.last_viewport_logical.x.max(64.0) as u32,
                map_height: self.app.workspace.last_viewport_logical.y.max(64.0) as u32,
                window_width: logical_w as u32,
                window_height: logical_h as u32,
            });
            self.app.webview.set_viewport(WebViewViewport {
                x: 0,
                y: 0,
                width: logical_w as u32,
                height: logical_h as u32,
            });
        }

        let render_t0 = Instant::now();
        let mut encoder =
            self.gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("dmrun_agent_api_frame_enc"),
                });

        let live_extras = self
            .app
            .bench
            .as_ref()
            .and_then(|b| b.synthetic_extras.clone())
            .map(|mut ex| {
                ex.dt = dt;
                ex
            })
            .unwrap_or(SceneExtras {
                dt,
                ..SceneExtras::default()
            });

        let map_tex_id = if matches!(self.app.screen, AppScreen::Workspace) {
            self.app
                .flush_pending_animations(&mut self.compositor, f64::from(dt), now_s);
            let logical = self.app.camera.logical_view_size();
            let scale = DpiScale::new(dpi_scale.get() * self.app.config.render.resolution_scale);
            let phys = logical.to_physical(scale);
            let linear_present = self.app.config.render.anti_aliasing;
            let tex_id = self.compositor.ensure_viewport_texture(
                &self.gpu.device,
                &mut self.egui_renderer,
                phys,
                linear_present,
            );
            self.compositor.notify_view_revision(self.app.view_rev);
            self.compositor.render_scene_with_extras(
                &self.gpu.device,
                &self.gpu.queue,
                &mut encoder,
                self.app.current_view.as_ref(),
                &self.app.camera,
                &self.app.assets,
                &self.app.config.render,
                dpi_scale,
                now_ms,
                time_ds,
                Some(&live_extras),
            );
            Some(tex_id)
        } else {
            None
        };

        let telemetry = self.compositor.telemetry.clone();

        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(self.width as f32, self.height as f32) / ui_scale,
            )),
            time: Some(now_s),
            predicted_dt: dt,
            focused: true,
            modifiers,
            events,
            ..Default::default()
        };

        let mut launcher_actions = Vec::new();
        let mut workspace_actions = Vec::new();
        let mut settings_changed = false;
        let prev_preset = self.app.config.render.preset;

        let locale = UiLocale::from_code(&self.app.config.locale);
        self.app.workspace.locale = locale;

        let full_output = self.egui_ctx.run(raw_input, |ctx| {
            match self.app.screen {
                AppScreen::Launcher => {
                    let (acts, _) = self.app.launcher.show(
                        ctx,
                        self.app.rt.handle(),
                        &mut self.app.config,
                        &gpu_info,
                        dt,
                        now_s,
                    );
                    launcher_actions = acts;
                }
                AppScreen::Workspace => {
                    let (acts, _) = self.app.workspace.show(
                        ctx,
                        dt,
                        self.app.settings_drawer.last_fps,
                        &gpu_info,
                        &telemetry,
                        map_tex_id,
                        self.app.current_view.as_ref(),
                        &self.app.camera,
                        &self.app.assets,
                        &mut self.app.webview,
                        self.app.config.side_pane_width,
                        now_ms,
                        time_ds,
                    );
                    workspace_actions = acts;
                }
            }

            let mut locale = UiLocale::from_code(&self.app.config.locale);
            self.app.workspace.locale = locale;
            let outcome = self.app.settings_drawer.show(
                ctx,
                dt,
                &mut locale,
                &mut self.app.config.render,
                &mut self.app.config.audio,
                &mut self.app.config.prefer_binary_view,
                &mut self.app.config.movement_prediction,
                &mut self.app.config.developer_mode,
                &mut self.app.config.theme_mode,
                &mut self.app.config.ui_scale,
                &gpu_info,
                &telemetry,
                audio_backend,
                webview_backend,
            );
            if locale.as_code() != self.app.config.locale {
                self.app.config.locale = locale.as_code().to_string();
                self.app.workspace.locale = locale;
                workspace_actions.push(WorkspaceAction::SendPacket(ClientPacket::Locale {
                    locale: self.app.config.locale.clone(),
                }));
            }
            settings_changed = outcome.changed;
            if outcome.register_protocol {
                launcher_actions.push(LauncherAction::RegisterOsProtocol);
            }
            self.app.toasts.render_overlay(ctx);
        });

        let tris = self
            .egui_ctx
            .tessellate(full_output.shapes, full_output.pixels_per_point);
        for (id, delta) in &full_output.textures_delta.set {
            self.egui_renderer
                .update_texture(&self.gpu.device, &self.gpu.queue, *id, delta);
        }
        let screen_desc = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.width, self.height],
            pixels_per_point: full_output.pixels_per_point,
        };
        self.egui_renderer.update_buffers(
            &self.gpu.device,
            &self.gpu.queue,
            &mut encoder,
            &tris,
            &screen_desc,
        );
        {
            let rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dmrun_agent_api_egui_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.present_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: if dark { 0.01 } else { 0.85 },
                            g: if dark { 0.01 } else { 0.82 },
                            b: if dark { 0.02 } else { 0.76 },
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            let mut rpass = rpass.forget_lifetime();
            self.egui_renderer.render(&mut rpass, &tris, &screen_desc);
        }
        for id in &full_output.textures_delta.free {
            self.egui_renderer.free_texture(id);
        }

        self.gpu.queue.submit(Some(encoder.finish()));
        self.gpu.device.poll(wgpu::Maintain::Wait);
        let gpu_frame_ms = render_t0.elapsed().as_secs_f32() * 1000.0;
        self.last_gpu_frame_ms = gpu_frame_ms;
        self.app.settings_drawer.record_frame_time(gpu_frame_ms);

        // Dispatch UI actions identically to desktop `render_frame`.
        if settings_changed {
            if prev_preset != self.app.config.render.preset {
                self.app.config.render.radiance_cascades =
                    matches!(self.app.config.render.preset, GraphicsPreset::Ultra);
            }
            self.app.camera.smooth_camera = self.app.config.render.smooth_camera;
            self.app.audio.update_mixer(&self.app.config.audio);
        }
        for act in launcher_actions {
            match act {
                LauncherAction::Connect {
                    endpoint,
                    player_name,
                    session_token,
                    title,
                } => {
                    self.app
                        .connect(endpoint, player_name, session_token, title);
                }
                LauncherAction::ByondUnsupported { raw, host, port } => {
                    self.app.toasts.push(
                        format!("byond://{host}:{port} detected ({raw})."),
                        ToastSeverity::Warning,
                        6.0,
                    );
                }
                LauncherAction::ToggleSettingsDrawer => {
                    self.app.settings_drawer.toggle();
                }
                LauncherAction::OpenStudio {
                    persona,
                    workspace,
                    remote_url,
                    remote_token,
                    in_webview,
                } => {
                    self.app.handle_open_studio(
                        persona,
                        workspace,
                        remote_url,
                        remote_token,
                        in_webview,
                    );
                }
                LauncherAction::Toast(msg, sev) => {
                    self.app.toasts.push(msg, sev, 4.0);
                }
                LauncherAction::SaveConfig | LauncherAction::RegisterOsProtocol => {}
            }
        }
        self.dispatch_workspace_actions(workspace_actions, sent_packets);
        self.dispatch_webview_actions(sent_packets);
        self.app.sync_recent_toasts();
    }

    /// Read back the current `Bgra8UnormSrgb` offscreen render target as RGBA8 bytes.
    fn readback_rgba(&self) -> Result<Vec<u8>, String> {
        let w = self.width;
        let h = self.height;
        let unpadded_bpr = w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bpr = unpadded_bpr.div_ceil(align) * align;
        let staging = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("dmrun_agent_api_readback"),
            size: u64::from(padded_bpr) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder =
            self.gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("dmrun_agent_api_copy"),
                });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.present_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bpr),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.gpu.queue.submit(Some(encoder.finish()));

        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.gpu.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| format!("GPU readback channel error: {e}"))?
            .map_err(|e| format!("GPU readback map error: {e}"))?;

        let mapped = slice.get_mapped_range();
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for row in 0..h {
            let start = (row * padded_bpr) as usize;
            for px in mapped[start..start + unpadded_bpr as usize].chunks_exact(4) {
                // Swap Bgra8UnormSrgb -> RGBA8 for exact sRGB PNG fidelity.
                rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            }
        }
        drop(mapped);
        staging.unmap();
        Ok(rgba)
    }

    fn save_screenshot_png(&self, path: &std::path::Path) -> Result<(), String> {
        let rgba = self.readback_rgba()?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating screenshot dir {}: {e}", parent.display()))?;
        }
        image::save_buffer(
            path,
            &rgba,
            self.width,
            self.height,
            image::ColorType::Rgba8,
        )
        .map_err(|e| format!("Failed writing PNG {}: {e}", path.display()))
    }

    fn encode_screenshot_png(&self) -> Result<Vec<u8>, String> {
        let rgba = self.readback_rgba()?;
        let img = image::RgbaImage::from_raw(self.width, self.height, rgba)
            .ok_or_else(|| "Failed assembling RGBA image buffer".to_string())?;
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .map_err(|e| format!("Failed encoding PNG bytes: {e}"))?;
        Ok(bytes)
    }

    fn execute_mouse(
        &mut self,
        payload: &crate::agent_api::MousePayload,
    ) -> Result<serde_json::Value, crate::agent_api::HttpResponse> {
        use crate::agent_api::{HttpResponse, parse_pointer_button};
        use std::time::Duration;

        let action = payload.action.trim().to_ascii_lowercase();
        let modifiers = egui::Modifiers {
            alt: payload.alt,
            ctrl: payload.ctrl,
            shift: payload.shift,
            mac_cmd: false,
            command: payload.ctrl,
        };
        let pos = egui::pos2(payload.x, payload.y);
        let button = if action == "right_click" {
            egui::PointerButton::Secondary
        } else {
            parse_pointer_button(payload.button.as_deref())
        };
        let mut packets = Vec::new();

        match action.as_str() {
            "move" => {
                self.step_frame(vec![egui::Event::PointerMoved(pos)], modifiers, None, &mut packets);
                Ok(serde_json::json!({
                    "ok": true,
                    "action": "move",
                    "x": payload.x,
                    "y": payload.y,
                    "packets_sent": packets,
                }))
            }
            "click" | "right_click" => {
                self.step_frame(vec![egui::Event::PointerMoved(pos)], modifiers, Some(0.016), &mut packets);
                self.step_frame(
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button,
                            pressed: true,
                            modifiers,
                        },
                    ],
                    modifiers,
                    Some(0.016),
                    &mut packets,
                );
                self.step_frame(
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button,
                            pressed: false,
                            modifiers,
                        },
                    ],
                    modifiers,
                    Some(0.016),
                    &mut packets,
                );
                self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut packets);
                Ok(serde_json::json!({
                    "ok": true,
                    "action": action,
                    "x": payload.x,
                    "y": payload.y,
                    "packets_sent": packets,
                }))
            }
            "double_click" => {
                self.step_frame(vec![egui::Event::PointerMoved(pos)], modifiers, Some(0.016), &mut packets);
                for _ in 0..2 {
                    self.step_frame(
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button,
                                pressed: true,
                                modifiers,
                            },
                        ],
                        modifiers,
                        Some(0.02),
                        &mut packets,
                    );
                    self.step_frame(
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button,
                                pressed: false,
                                modifiers,
                            },
                        ],
                        modifiers,
                        Some(0.02),
                        &mut packets,
                    );
                }
                self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut packets);
                Ok(serde_json::json!({
                    "ok": true,
                    "action": "double_click",
                    "x": payload.x,
                    "y": payload.y,
                    "packets_sent": packets,
                }))
            }
            "drag" => {
                let (Some(to_x), Some(to_y)) = (payload.to_x, payload.to_y) else {
                    return Err(HttpResponse::error(
                        400,
                        "drag action requires numeric to_x and to_y",
                    ));
                };
                let end = egui::pos2(to_x, to_y);

                // Prime hover + press at start coordinate
                self.step_frame(vec![egui::Event::PointerMoved(pos)], modifiers, Some(0.016), &mut packets);
                self.step_frame(
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button,
                            pressed: true,
                            modifiers,
                        },
                    ],
                    modifiers,
                    Some(0.016),
                    &mut packets,
                );

                let mut was_dragging = false;
                let mut ghost_atom_id: Option<u64> = None;
                let mut mid_saved: Option<String> = None;

                // 5 interpolated move frames from start -> end so drag ghost renders & MouseDrag fires!
                for step in 1..=5 {
                    let t = (step as f32) / 5.0;
                    let cur = egui::pos2(pos.x + (end.x - pos.x) * t, pos.y + (end.y - pos.y) * t);
                    std::thread::sleep(Duration::from_millis(16));
                    self.step_frame(vec![egui::Event::PointerMoved(cur)], modifiers, Some(0.02), &mut packets);
                    if self.app.workspace.is_dragging() {
                        was_dragging = true;
                        if let Some(gid) = self.app.workspace.active_drag_atom_id() {
                            ghost_atom_id = Some(gid);
                        }
                    }
                    if let Some(mid_path) = payload.mid_screenshot.as_deref().filter(|s| !s.is_empty()) {
                        if mid_saved.is_none() && ((step >= 3 && self.app.workspace.is_dragging()) || step == 5) {
                            if let Err(err) = self.save_screenshot_png(std::path::Path::new(mid_path)) {
                                return Err(HttpResponse::error(500, err));
                            }
                            mid_saved = Some(mid_path.to_string());
                        }
                    }
                }

                // Release at destination coordinate -> emits MouseDrop + MouseUp!
                self.step_frame(
                    vec![
                        egui::Event::PointerMoved(end),
                        egui::Event::PointerButton {
                            pos: end,
                            button,
                            pressed: false,
                            modifiers,
                        },
                    ],
                    modifiers,
                    Some(0.016),
                    &mut packets,
                );
                self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut packets);

                Ok(serde_json::json!({
                    "ok": true,
                    "action": "drag",
                    "was_dragging": was_dragging,
                    "ghost_atom_id": ghost_atom_id,
                    "mid_screenshot": mid_saved,
                    "packets_sent": packets,
                }))
            }
            "wheel" => {
                let delta = egui::vec2(payload.dx.unwrap_or(0.0), payload.dy.unwrap_or(-1.0));
                self.step_frame(vec![egui::Event::PointerMoved(pos)], modifiers, Some(0.016), &mut packets);
                self.step_frame(
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Line,
                            delta,
                            modifiers,
                        },
                    ],
                    modifiers,
                    Some(0.016),
                    &mut packets,
                );
                Ok(serde_json::json!({
                    "ok": true,
                    "action": "wheel",
                    "x": payload.x,
                    "y": payload.y,
                    "dx": delta.x,
                    "dy": delta.y,
                    "packets_sent": packets,
                }))
            }
            other => Err(HttpResponse::error(
                400,
                format!("Unsupported mouse action '{other}' (expected click|double_click|right_click|drag|move|wheel)"),
            )),
        }
    }

    fn handle_command(
        &mut self,
        command: crate::agent_api::AgentCommand,
        should_shutdown: &mut bool,
    ) -> crate::agent_api::HttpResponse {
        use crate::agent_api::{
            AgentCommand, HttpResponse, MousePayload, build_player_info, build_state_snapshot,
            find_clickable_target_screen_pos, normalize_agent_key, side_tab_label,
        };
        use crate::ui::workspace::SideTab;
        use std::time::Duration;

        match command {
            AgentCommand::Health => {
                HttpResponse::json(200, &serde_json::json!({ "ok": true, "ready": true }))
            }
            AgentCommand::GetState => {
                let now_ms = self.sim_time_s * 1000.0;
                self.app.drain_network_events(now_ms);
                self.app.audio.poll_playback(&self.app.config.audio);
                self.app.sync_recent_toasts();
                let snapshot = build_state_snapshot(
                    matches!(self.app.screen, AppScreen::Workspace),
                    &self.app.workspace,
                    self.app.settings_drawer.last_fps,
                    self.last_gpu_frame_ms,
                    self.effective_dark(),
                    self.app.config.ui_scale,
                    &self.gpu.info,
                    &self.compositor.telemetry,
                    self.app.current_view.as_ref(),
                    &self.app.camera,
                    &self.app.webview,
                    &self.app.known_webview_ids,
                    &self.app.audio,
                    self.app.settings_drawer.is_open(),
                    self.app.view_rev,
                    self.app.server_wt,
                    self.app.server_tl,
                    now_ms,
                    &self.app.recent_toast_log,
                );
                HttpResponse::json(200, &snapshot)
            }
            AgentCommand::Screenshot { out } => {
                let mut ignored = Vec::new();
                self.step_frame(Vec::new(), egui::Modifiers::NONE, None, &mut ignored);
                if let Some(path) = out {
                    match self.save_screenshot_png(&path) {
                        Ok(()) => HttpResponse::json(
                            200,
                            &serde_json::json!({
                                "ok": true,
                                "path": path.display().to_string(),
                                "width": self.width,
                                "height": self.height,
                                "adapter": self.gpu.info.adapter_name,
                            }),
                        ),
                        Err(err) => HttpResponse::error(500, err),
                    }
                } else {
                    match self.encode_screenshot_png() {
                        Ok(bytes) => HttpResponse::png(bytes),
                        Err(err) => HttpResponse::error(500, err),
                    }
                }
            }
            AgentCommand::Connect(payload) => {
                let ep = match parse_address(&payload.url) {
                    Ok(ParsedAddress::Dmrun(ep)) => ep,
                    Ok(ParsedAddress::Byond { raw, .. }) => {
                        return HttpResponse::error(
                            400,
                            format!("BYOND target {raw} requires dmrun bridge"),
                        );
                    }
                    Err(e) => return HttpResponse::error(400, e),
                };
                if let Some(k) = payload.key.as_deref().filter(|s| !s.trim().is_empty()) {
                    self.app.config.player_name = k.trim().to_string();
                }
                let key = self.app.config.player_name.clone();
                let session = self.app.config.session_tokens.get(&ep.http_base).cloned();
                let title = payload
                    .title
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| ep.display_host.clone());
                self.app.connect(ep, key, session, title);

                let wait_ms = payload.wait_ms.unwrap_or(1500).min(15_000);
                let deadline = Instant::now() + Duration::from_millis(wait_ms);
                let mut packets = Vec::new();
                let mut frames = 0u32;
                loop {
                    self.step_frame(Vec::new(), egui::Modifiers::NONE, None, &mut packets);
                    frames += 1;
                    if frames >= 2
                        && (wait_ms == 0
                            || (self.app.workspace.connected && self.app.current_view.is_some())
                            || Instant::now() >= deadline)
                    {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }

                let player = build_player_info(
                    self.app.current_view.as_ref(),
                    &self.app.camera,
                    self.app.view_rev,
                    self.app.server_wt,
                    self.app.server_tl,
                );
                HttpResponse::json(
                    200,
                    &serde_json::json!({
                        "ok": true,
                        "screen": self.screen_label(),
                        "connected": self.app.workspace.connected,
                        "connection_status": self.app.workspace.connection_status,
                        "view_rev": self.app.view_rev,
                        "player": player,
                    }),
                )
            }
            AgentCommand::Step(payload) => {
                let target_frames = payload.frames.unwrap_or(1).clamp(1, 600);
                let wait_ms = payload.wait_ms.unwrap_or(0).min(30_000);
                let t0 = Instant::now();
                let deadline = t0 + Duration::from_millis(wait_ms);
                let mut rendered = 0u32;
                let mut ignored = Vec::new();
                loop {
                    self.step_frame(Vec::new(), egui::Modifiers::NONE, None, &mut ignored);
                    rendered += 1;
                    let now = Instant::now();
                    if rendered >= target_frames && now >= deadline {
                        break;
                    }
                    if now < deadline {
                        let rem = deadline.saturating_duration_since(now);
                        let sleep_dur = if rendered < target_frames {
                            let rem_frames = (target_frames - rendered).max(1);
                            (rem / rem_frames).min(Duration::from_millis(33))
                        } else {
                            rem.min(Duration::from_millis(20))
                        };
                        if !sleep_dur.is_zero() {
                            std::thread::sleep(sleep_dur);
                        }
                    }
                }
                let player = build_player_info(
                    self.app.current_view.as_ref(),
                    &self.app.camera,
                    self.app.view_rev,
                    self.app.server_wt,
                    self.app.server_tl,
                );
                HttpResponse::json(
                    200,
                    &serde_json::json!({
                        "ok": true,
                        "frames_rendered": rendered,
                        "elapsed_ms": t0.elapsed().as_secs_f64() * 1000.0,
                        "view_rev": self.app.view_rev,
                        "connected": self.app.workspace.connected,
                        "screen": self.screen_label(),
                        "player": player,
                    }),
                )
            }
            AgentCommand::Key(payload) => {
                let action = payload.action.trim().to_ascii_lowercase();
                if !matches!(action.as_str(), "down" | "up" | "tap" | "hold") {
                    return HttpResponse::error(
                        400,
                        format!("Unsupported key action '{action}' (expected down|up|tap|hold)"),
                    );
                }
                let (byond_key, egui_key) = normalize_agent_key(&payload.key);
                let modifiers = egui::Modifiers {
                    alt: payload.alt,
                    ctrl: payload.ctrl,
                    shift: payload.shift,
                    mac_cmd: false,
                    command: payload.ctrl,
                };
                let mut packets = Vec::new();

                if byond_key == "F3" && matches!(action.as_str(), "down" | "tap") {
                    self.app.workspace.toggle_f3();
                    self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut packets);
                } else if byond_key == "F8"
                    && payload.ctrl
                    && payload.alt
                    && !payload.shift
                    && matches!(action.as_str(), "down" | "tap")
                {
                    self.app.config.render.radiance_cascades =
                        !self.app.config.render.radiance_cascades;
                    self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut packets);
                } else if !matches!(self.app.screen, AppScreen::Workspace)
                    || self.app.workspace.pending_prompt.is_some()
                {
                    if let Some(k) = egui_key {
                        let ev = |pressed| egui::Event::Key {
                            key: k,
                            physical_key: Some(k),
                            pressed,
                            repeat: false,
                            modifiers,
                        };
                        match action.as_str() {
                            "down" => self.step_frame(vec![ev(true)], modifiers, Some(0.016), &mut packets),
                            "up" => self.step_frame(vec![ev(false)], modifiers, Some(0.016), &mut packets),
                            "tap" | "hold" => {
                                self.step_frame(vec![ev(true)], modifiers, Some(0.016), &mut packets);
                                let wait = payload.hold_ms.unwrap_or(if action == "hold" { 250 } else { 30 }).min(15_000);
                                std::thread::sleep(Duration::from_millis(wait));
                                self.step_frame(vec![ev(false)], modifiers, Some(0.016), &mut packets);
                            }
                            _ => {}
                        }
                    } else {
                        self.step_frame(Vec::new(), modifiers, Some(0.016), &mut packets);
                    }
                } else {
                    // Release any stray TextEdit keyboard focus so gameplay keys drive the map.
                    if action != "up" {
                        self.egui_ctx.memory_mut(|m| {
                            if let Some(id) = m.focused() {
                                m.surrender_focus(id);
                            }
                        });
                    }
                    let now_ms = self.sim_time_s * 1000.0;
                    match action.as_str() {
                        "down" => {
                            let mut acts = Vec::new();
                            self.app.workspace.handle_key_down(
                                &byond_key,
                                payload.alt,
                                payload.ctrl,
                                payload.shift,
                                now_ms,
                                &mut acts,
                            );
                            self.dispatch_workspace_actions(acts, &mut packets);
                            self.step_frame(Vec::new(), modifiers, Some(0.016), &mut packets);
                        }
                        "up" => {
                            let mut acts = Vec::new();
                            self.app.workspace.handle_key_up(&byond_key, &mut acts);
                            self.dispatch_workspace_actions(acts, &mut packets);
                            self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut packets);
                        }
                        "tap" => {
                            let mut acts = Vec::new();
                            self.app.workspace.handle_key_down(
                                &byond_key,
                                payload.alt,
                                payload.ctrl,
                                payload.shift,
                                now_ms,
                                &mut acts,
                            );
                            self.dispatch_workspace_actions(acts, &mut packets);
                            self.step_frame(Vec::new(), modifiers, Some(0.016), &mut packets);
                            std::thread::sleep(Duration::from_millis(
                                payload.hold_ms.unwrap_or(35).min(15_000),
                            ));
                            let mut up_acts = Vec::new();
                            self.app.workspace.handle_key_up(&byond_key, &mut up_acts);
                            self.dispatch_workspace_actions(up_acts, &mut packets);
                            self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut packets);
                        }
                        "hold" => {
                            let hold_ms = payload.hold_ms.unwrap_or(500).min(15_000);
                            let mut acts = Vec::new();
                            self.app.workspace.handle_key_down(
                                &byond_key,
                                payload.alt,
                                payload.ctrl,
                                payload.shift,
                                now_ms,
                                &mut acts,
                            );
                            self.dispatch_workspace_actions(acts, &mut packets);

                            let deadline = Instant::now() + Duration::from_millis(hold_ms);
                            while Instant::now() < deadline {
                                let tick_now_ms = self.sim_time_s * 1000.0;
                                self.app.drain_network_events(tick_now_ms);
                                let mut move_acts = Vec::new();
                                self.app
                                    .workspace
                                    .tick_held_movement(tick_now_ms, &mut move_acts);
                                self.dispatch_workspace_actions(move_acts, &mut packets);
                                self.step_frame(Vec::new(), modifiers, None, &mut packets);
                                let rem = deadline.saturating_duration_since(Instant::now());
                                if !rem.is_zero() {
                                    std::thread::sleep(rem.min(Duration::from_millis(20)));
                                }
                            }

                            let mut up_acts = Vec::new();
                            self.app.workspace.handle_key_up(&byond_key, &mut up_acts);
                            self.dispatch_workspace_actions(up_acts, &mut packets);
                            self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut packets);
                        }
                        _ => {}
                    }
                }

                let player = build_player_info(
                    self.app.current_view.as_ref(),
                    &self.app.camera,
                    self.app.view_rev,
                    self.app.server_wt,
                    self.app.server_tl,
                );
                HttpResponse::json(
                    200,
                    &serde_json::json!({
                        "ok": true,
                        "action": action,
                        "key": byond_key,
                        "packets_sent": packets,
                        "player": player,
                    }),
                )
            }
            AgentCommand::Mouse(payload) => match self.execute_mouse(&payload) {
                Ok(val) => HttpResponse::json(200, &val),
                Err(resp) => resp,
            },
            AgentCommand::ClickAtom(payload) => {
                let Some(view) = self.app.current_view.clone() else {
                    return HttpResponse::error(400, "No active world view");
                };
                let map_rect = self.map_rect_array();
                if map_rect[2] <= 1.0 || map_rect[3] <= 1.0 {
                    return HttpResponse::error(400, "Map canvas is not currently visible");
                }
                let now_ms = self.sim_time_s * 1000.0;
                let time_ds = self.app.server_wt + self.sim_time_s * 10.0;
                let Some([cx, cy]) = find_clickable_target_screen_pos(
                    payload.id,
                    map_rect,
                    &view,
                    &self.app.camera,
                    &self.app.assets,
                    now_ms,
                    time_ds,
                ) else {
                    return HttpResponse::error(
                        404,
                        format!("Atom or HUD object id={} not found in current view", payload.id),
                    );
                };

                let mouse_req = MousePayload {
                    action: if payload.double {
                        "double_click".to_string()
                    } else {
                        "click".to_string()
                    },
                    x: cx,
                    y: cy,
                    to_x: None,
                    to_y: None,
                    dx: None,
                    dy: None,
                    shift: payload.shift,
                    ctrl: payload.ctrl,
                    alt: payload.alt,
                    button: payload.button,
                    mid_screenshot: None,
                };
                match self.execute_mouse(&mouse_req) {
                    Ok(res) => HttpResponse::json(
                        200,
                        &serde_json::json!({
                            "ok": true,
                            "id": payload.id,
                            "clicked_x": cx,
                            "clicked_y": cy,
                            "packets_sent": res.get("packets_sent").cloned().unwrap_or(serde_json::json!([])),
                        }),
                    ),
                    Err(resp) => resp,
                }
            }
            AgentCommand::DragAtom(payload) => {
                let Some(view) = self.app.current_view.clone() else {
                    return HttpResponse::error(400, "No active world view");
                };
                let map_rect = self.map_rect_array();
                if map_rect[2] <= 1.0 || map_rect[3] <= 1.0 {
                    return HttpResponse::error(400, "Map canvas is not currently visible");
                }
                let now_ms = self.sim_time_s * 1000.0;
                let time_ds = self.app.server_wt + self.sim_time_s * 10.0;
                let Some([fx, fy]) = find_clickable_target_screen_pos(
                    payload.from_id,
                    map_rect,
                    &view,
                    &self.app.camera,
                    &self.app.assets,
                    now_ms,
                    time_ds,
                ) else {
                    return HttpResponse::error(
                        404,
                        format!("Source atom/HUD id={} not found in current view", payload.from_id),
                    );
                };
                let Some([tx, ty]) = find_clickable_target_screen_pos(
                    payload.to_id,
                    map_rect,
                    &view,
                    &self.app.camera,
                    &self.app.assets,
                    now_ms,
                    time_ds,
                ) else {
                    return HttpResponse::error(
                        404,
                        format!("Target atom/HUD id={} not found in current view", payload.to_id),
                    );
                };

                let mouse_req = MousePayload {
                    action: "drag".to_string(),
                    x: fx,
                    y: fy,
                    to_x: Some(tx),
                    to_y: Some(ty),
                    dx: None,
                    dy: None,
                    shift: payload.shift,
                    ctrl: payload.ctrl,
                    alt: payload.alt,
                    button: payload.button,
                    mid_screenshot: payload.mid_screenshot,
                };
                match self.execute_mouse(&mouse_req) {
                    Ok(res) => HttpResponse::json(
                        200,
                        &serde_json::json!({
                            "ok": true,
                            "from_id": payload.from_id,
                            "to_id": payload.to_id,
                            "from_pos": [fx, fy],
                            "to_pos": [tx, ty],
                            "was_dragging": res.get("was_dragging").and_then(serde_json::Value::as_bool).unwrap_or(false),
                            "ghost_atom_id": res.get("ghost_atom_id").cloned().unwrap_or(serde_json::Value::Null),
                            "mid_screenshot": res.get("mid_screenshot").cloned().unwrap_or(serde_json::Value::Null),
                            "packets_sent": res.get("packets_sent").cloned().unwrap_or(serde_json::json!([])),
                        }),
                    ),
                    Err(resp) => resp,
                }
            }
            AgentCommand::Command(payload) => {
                let Some(ws) = &self.app.ws else {
                    return HttpResponse::error(400, "Not connected to any server");
                };
                ws.send(ClientPacket::Command {
                    text: payload.text.clone(),
                });
                let mut ignored = Vec::new();
                self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut ignored);
                HttpResponse::json(
                    200,
                    &serde_json::json!({ "ok": true, "sent": payload.text }),
                )
            }
            AgentCommand::Topic(payload) => {
                let Some(ws) = &self.app.ws else {
                    return HttpResponse::error(400, "Not connected to any server");
                };
                let trimmed = payload.href.trim();
                let normalized = if trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("byond://") {
                    &trimmed[8..]
                } else {
                    trimmed
                };
                ws.send(ClientPacket::Topic {
                    href: normalized.to_string(),
                });
                let mut ignored = Vec::new();
                self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut ignored);
                HttpResponse::json(
                    200,
                    &serde_json::json!({ "ok": true, "href": normalized }),
                )
            }
            AgentCommand::TguiAct(payload) => {
                let Some(ws) = &self.app.ws else {
                    return HttpResponse::error(400, "Not connected to any server");
                };
                let href = match crate::agent_api::build_tgui_act_topic(
                    &payload.window_id,
                    &payload.action,
                    payload.params.as_ref(),
                ) {
                    Ok(h) => h,
                    Err(err) => return HttpResponse::error(400, err),
                };
                ws.send(ClientPacket::Topic { href: href.clone() });
                let mut ignored = Vec::new();
                self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut ignored);
                HttpResponse::json(
                    200,
                    &serde_json::json!({
                        "ok": true,
                        "window_id": payload.window_id,
                        "action": payload.action,
                        "href": href,
                    }),
                )
            }
            AgentCommand::PromptReply(payload) => {
                let Some(ws) = &self.app.ws else {
                    return HttpResponse::error(400, "Not connected to any server");
                };
                let Some(prompt_id) = payload
                    .id
                    .or_else(|| self.app.workspace.pending_prompt.as_ref().map(|p| p.id))
                else {
                    return HttpResponse::error(400, "No pending server prompt");
                };
                ws.send(ClientPacket::PromptReply {
                    id: prompt_id,
                    value: payload.value.clone(),
                });
                self.app.workspace.pending_prompt = None;
                self.app.workspace.prompt_text_input.clear();
                let mut ignored = Vec::new();
                self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut ignored);
                HttpResponse::json(
                    200,
                    &serde_json::json!({
                        "ok": true,
                        "prompt_id": prompt_id,
                        "value": payload.value,
                    }),
                )
            }
            AgentCommand::Ui(payload) => {
                let action = payload.action.trim().to_ascii_lowercase();
                let mut packets = Vec::new();
                match action.as_str() {
                    "switch_nav" => {
                        let nav_str = payload
                            .value
                            .as_ref()
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("discover");
                        let nav = match nav_str.trim().to_ascii_lowercase().as_str() {
                            "discover" | "play" => NavSection::Discover,
                            "direct" | "direct_connect" => NavSection::DirectConnect,
                            "favorites" | "directory" => NavSection::Favorites,
                            "worlds" | "local" | "local_worlds" => NavSection::LocalWorlds,
                            "atelier" | "studio" => NavSection::Atelier,
                            "operator" | "tgs" | "host" => NavSection::Operator,
                            "settings" => NavSection::Settings,
                            other => {
                                return HttpResponse::error(
                                    400,
                                    format!("Unknown nav '{other}' (expected discover|direct|favorites|worlds|atelier|operator|settings)"),
                                );
                            }
                        };
                        self.app.launcher.active_nav = nav;
                        for _ in 0..6 {
                            self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.033), &mut packets);
                        }
                    }
                    "switch_tab" => {
                        let tab_str = payload
                            .value
                            .as_ref()
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("chat");
                        let tab = match tab_str.trim().to_ascii_lowercase().as_str() {
                            "chat" => SideTab::Chat,
                            "status" => SideTab::Status,
                            "verbs" => SideTab::Verbs,
                            other => {
                                return HttpResponse::error(
                                    400,
                                    format!("Unknown tab '{other}' (expected chat|status|verbs)"),
                                );
                            }
                        };
                        self.app.workspace.switch_tab(tab);
                        for _ in 0..8 {
                            self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.033), &mut packets);
                        }
                    }
                    "toggle_theme" => {
                        let next_mode = match payload.value.as_ref().and_then(serde_json::Value::as_str) {
                            Some(v) if v.eq_ignore_ascii_case("dark") => ThemeMode::Dark,
                            Some(v) if v.eq_ignore_ascii_case("light") => ThemeMode::Light,
                            Some(v) if v.eq_ignore_ascii_case("system") => ThemeMode::System,
                            _ => {
                                if self.effective_dark() {
                                    ThemeMode::Light
                                } else {
                                    ThemeMode::Dark
                                }
                            }
                        };
                        self.app.launch_opts.theme = None;
                        self.app.config.theme_mode = next_mode;
                        for _ in 0..2 {
                            self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut packets);
                        }
                    }
                    "toggle_f3" => {
                        if let Some(b) = payload.value.as_ref().and_then(serde_json::Value::as_bool) {
                            self.app.workspace.show_perf_hud = b;
                        } else {
                            self.app.workspace.toggle_f3();
                        }
                        self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut packets);
                    }
                    "toggle_settings" => {
                        if let Some(b) = payload.value.as_ref().and_then(serde_json::Value::as_bool) {
                            self.app.settings_drawer.drawer.set_open(b);
                        } else {
                            self.app.settings_drawer.toggle();
                        }
                        for _ in 0..16 {
                            self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.033), &mut packets);
                        }
                    }
                    "set_scale" => {
                        let Some(scale) = payload
                            .value
                            .as_ref()
                            .and_then(serde_json::Value::as_f64)
                            .map(|v| (v as f32).clamp(0.85, 1.60))
                        else {
                            return HttpResponse::error(
                                400,
                                "set_scale requires a numeric value (0.85..=1.60)",
                            );
                        };
                        self.app.config.ui_scale = scale;
                        for _ in 0..2 {
                            self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut packets);
                        }
                    }
                    "click_top_button" => {
                        let Some(name) = payload
                            .value
                            .as_ref()
                            .and_then(serde_json::Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        else {
                            return HttpResponse::error(
                                400,
                                "click_top_button requires a string button label or id",
                            );
                        };
                        let mut acts = Vec::new();
                        let clicked = self.app.workspace.click_top_button(
                            name,
                            &mut self.app.webview,
                            &mut acts,
                        );
                        if clicked.is_none() {
                            let avail: Vec<String> = self
                                .app
                                .workspace
                                .top_buttons_summary()
                                .into_iter()
                                .map(|(_, label, _)| label)
                                .collect();
                            return HttpResponse::error(
                                404,
                                format!("Top button '{name}' not found (available: {avail:?})"),
                            );
                        }
                        self.dispatch_workspace_actions(acts, &mut packets);
                        self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut packets);
                    }
                    "close_webview" => {
                        let Some(win_id) = payload
                            .value
                            .as_ref()
                            .and_then(serde_json::Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        else {
                            return HttpResponse::error(
                                400,
                                "close_webview requires a string window id",
                            );
                        };
                        let _ = self.app.webview.close_window(win_id);
                        self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut packets);
                    }
                    "disconnect" => {
                        self.app.disconnect();
                        for _ in 0..2 {
                            self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut packets);
                        }
                    }
                    "toggle_dock" => {
                        if let Some(b) = payload.value.as_ref().and_then(serde_json::Value::as_bool) {
                            self.app.workspace.dock_collapse.set_open(b);
                        } else {
                            self.app.workspace.dock_collapse.toggle();
                        }
                        for _ in 0..16 {
                            self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.033), &mut packets);
                        }
                    }
                    "toggle_radiance_cascades" => {
                        if let Some(b) = payload.value.as_ref().and_then(serde_json::Value::as_bool) {
                            self.app.config.render.radiance_cascades = b;
                        } else {
                            self.app.config.render.radiance_cascades =
                                !self.app.config.render.radiance_cascades;
                        }
                        self.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut packets);
                    }
                    other => {
                        return HttpResponse::error(
                            400,
                            format!(
                                "Unsupported ui action '{other}' (expected switch_tab|toggle_theme|toggle_f3|toggle_settings|set_scale|click_top_button|close_webview|disconnect|toggle_dock|toggle_radiance_cascades)"
                            ),
                        );
                    }
                }
                HttpResponse::json(
                    200,
                    &serde_json::json!({
                        "ok": true,
                        "action": action,
                        "screen": self.screen_label(),
                        "theme_dark": self.effective_dark(),
                        "ui_scale": self.app.config.ui_scale,
                        "active_tab": side_tab_label(self.app.workspace.active_tab),
                        "perf_hud_open": self.app.workspace.show_perf_hud,
                        "settings_open": self.app.settings_drawer.is_open(),
                        "packets_sent": packets,
                    }),
                )
            }
            AgentCommand::Shutdown => {
                *should_shutdown = true;
                HttpResponse::json(
                    200,
                    &serde_json::json!({ "ok": true, "shutting_down": true }),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_launcher_phase_requires_a_reachable_closed_probe_and_known_status() {
        let snapshot = |online, status| {
            let probe = WebServerProbe {
                online,
                rtt_ms: None,
                error: None,
                status: Some(serde_json::from_value(status).unwrap()),
                auth_config: None,
                byond: None,
            };
            let mut obj = serde_json::json!({});
            probe.append_status(&mut obj);
            obj
        };
        for phase in ["booting", "verifying", "shutting_down"] {
            let status = serde_json::json!({"admission_open":false,"admission_phase":phase});
            assert_eq!(snapshot(true, status.clone())["admissionPhase"], phase);
            assert!(snapshot(false, status).get("admissionPhase").is_none());
        }
        for open in [
            serde_json::json!(true),
            serde_json::json!("false"),
            serde_json::Value::Null,
        ] {
            let status = serde_json::json!({"admission_open":open,"admission_phase":"booting"});
            assert!(snapshot(true, status).get("admissionPhase").is_none());
        }
        for phase in
            serde_json::json!(["unknown", "Booting", 0, null, [], {}, {"booting": null}, false])
                .as_array()
                .unwrap()
        {
            let obj = snapshot(
                true,
                serde_json::json!({"admission_open":false,"admission_phase":phase}),
            );
            assert_eq!(obj["admissionOpen"], false);
            assert!(obj.get("admissionPhase").is_none());
        }
    }

    #[test]
    fn web_launcher_admission_is_optional_and_latest_probe_wins_per_address() {
        let mut state = WebLauncherState::new();
        let probe = |admission_open| WebServerProbe {
            online: true,
            rtt_ms: None,
            error: None,
            status: Some(ServerStatus {
                admission_open,
                ..Default::default()
            }),
            auth_config: None,
            byond: None,
        };
        let snapshot = |probe: &WebServerProbe| {
            let mut obj = serde_json::json!({});
            probe.append_status(&mut obj);
            obj
        };
        let a = "https://alpha.test";
        let b = "https://beta.test";
        let alias = "https://alpha.test/";
        let old = state.begin_probe(alias);
        let latest = state.begin_probe(a);
        let other = state.begin_probe(b);
        state.finish_probe(a.into(), latest, probe(Some(false)));
        state.finish_probe(alias.into(), old, probe(None));
        assert!(!state.probes.contains_key(alias));
        state.finish_probe(b.into(), other, probe(Some(true)));
        assert_eq!(snapshot(&state.probes[a])["admissionOpen"], false);
        assert_eq!(snapshot(&state.probes[b])["admissionOpen"], true);
        let next = state.begin_probe(alias);
        state.finish_probe(alias.into(), next, probe(None));
        assert!(
            snapshot(&state.probes[alias])
                .get("admissionOpen")
                .is_none()
        );
        assert!(!state.probes.contains_key(a));
    }

    #[test]
    fn web_launcher_mirror_choice_is_temporary_and_last_request_wins() {
        let mut state = WebLauncherState::new();
        let first = "https://a.test/servers.json".to_string();
        let second = "https://b.test/api/v1/servers".to_string();
        let mirrors = vec![first.clone(), second.clone()];
        let (old, _) = state.begin_directory_refresh(&mirrors, None);
        let (current, order) = state.begin_directory_refresh(&mirrors, Some("https://b.test"));
        assert_eq!(order, [second.clone(), first.clone()]);
        state.finish_directory_refresh(old, Err("slow".into()));
        assert!(state.directory_loading);
        assert!(state.directory_error.is_none());
        let mut response = DirectoryResponse::default();
        response.mirrors.push(DirectoryMirrorEntry {
            url: "https://c.test/servers.json".into(),
            operator: String::new(),
            region: String::new(),
            last_verified_ms: 0,
        });
        state.finish_directory_refresh(current, Ok((second.clone(), response)));
        assert!(!state.directory_loading);
        assert_eq!(state.directory_active_mirror, Some(second));
        let (next, order) = state.begin_directory_refresh(&mirrors, Some("https://c.test/servers.json"));
        assert_eq!(order[0], "https://c.test/servers.json");
        state.finish_directory_refresh(next, Err("unavailable".into()));
        state.finish_directory_refresh(current, Ok((first, DirectoryResponse::default())));
        assert_eq!(state.directory_error.as_deref(), Some("unavailable"));
        assert_eq!(state.discovered_mirrors.len(), 1);
        let selected = "https://c.test/servers.json";
        let (retry, _) = state.begin_directory_refresh(&mirrors, Some(selected));
        let response: DirectoryResponse = serde_json::from_value(serde_json::json!({
            "mirrors": [],
            "servers": [
                {"address":"byond://game.test:1337","web_url":"https://bridge.test/"},
                {"address":"byond://classic.test:1337"}
            ]
        })).unwrap();
        state.finish_directory_refresh(retry, Ok((selected.into(), response)));
        assert!(state.discovered_mirrors.is_empty());
        let rows = state.directory_servers_json();
        assert_eq!(rows[0]["address"], "byond://game.test:1337");
        assert_eq!(rows[0]["webUrl"], "https://bridge.test/");
        assert!(rows[1]["webUrl"].is_null());
        let (_, order) = state.begin_directory_refresh(&mirrors, Some(selected));
        assert_eq!(order[0], selected);
        assert_eq!(&order[1..], mirrors.as_slice());
        let (_, order) = state.begin_directory_refresh(&mirrors, Some("https://unknown.test"));
        assert_eq!(order, mirrors);
    }

    #[test]
    fn legacy_webview_host_is_disabled_unless_explicitly_opted_in() {
        // Unified shell compiled -> NEVER spawn legacy companion
        assert!(!should_enable_legacy_webview_host(false, true, false));
        assert!(!should_enable_legacy_webview_host(false, true, true));
        // Automated/headless -> NEVER spawn legacy companion
        assert!(!should_enable_legacy_webview_host(true, false, true));
        // No unified shell and no opt-in -> NEVER spawn legacy companion
        assert!(!should_enable_legacy_webview_host(false, false, false));
        // Explicit legacy opt-in without unified shell -> allowed
        assert!(should_enable_legacy_webview_host(false, false, true));
    }

    #[test]
    fn launcher_reexec_args_strips_connect_and_preserves_ui_flags() {
        let opts = LaunchOptions {
            theme: Some(ThemeMode::Light),
            initial_address: Some("http://127.0.0.1:8380/".to_string()),
            initial_player: Some("Alice".to_string()),
            radiance_cascades: true,
            require_discrete_gpu: false,
            viewport_size: Some([1440, 900]),
            ..Default::default()
        };
        let args = launcher_reexec_args(&opts);
        assert_eq!(
            args,
            vec![
                "--theme",
                "light",
                "--radiance-cascades",
                "--viewport",
                "1440x900",
                "--key",
                "Alice",
            ]
        );
    }

    #[test]
    fn parse_game_window_and_session_stdin_flags() {
        let cmd = LaunchOptions::parse_args([
            "--game-window",
            "--connect",
            "https://station.example.org",
            "--title",
            "Orbit Alpha",
            "--session-stdin",
            "--key",
            "Pilot",
        ])
        .expect("parse args");
        let CliCommand::Run(opts) = cmd else {
            panic!("expected Run");
        };
        assert!(opts.game_window);
        assert!(opts.is_game_window_mode());
        assert_eq!(
            opts.initial_address.as_deref(),
            Some("https://station.example.org")
        );
        assert_eq!(opts.initial_title.as_deref(), Some("Orbit Alpha"));
        assert!(opts.session_stdin);
        assert_eq!(opts.initial_player.as_deref(), Some("Pilot"));

        let bare = LaunchOptions::default();
        assert!(!bare.is_game_window_mode());
    }

    #[test]
    fn parse_studio_deep_link_routes_to_launcher_studio_instead_of_game_server() {
        assert_eq!(parse_studio_deep_link("dmrun://studio").as_deref(), Some("atelier"));
        for link in ["dmrun://studio?tool=world", "dmruns://studio/atelier-world", "dmrun://studio?persona=world"] {
            assert_eq!(parse_studio_deep_link(link).as_deref(), Some("atelier-world"));
        }
        assert_eq!(
            parse_studio_deep_link("dmrun://studio?tool=dmi").as_deref(),
            Some("atelier-dmi")
        );
        assert_eq!(
            parse_studio_deep_link("dmrun://studio/gags").as_deref(),
            Some("atelier-gags")
        );
        assert_eq!(
            parse_studio_deep_link("dmruns://studio?tool=dmm").as_deref(),
            Some("atelier-dmm")
        );
        assert_eq!(
            parse_studio_deep_link("dmrun://studio?tool=dev").as_deref(),
            Some("developer")
        );
        assert_eq!(
            parse_studio_deep_link("dmrun://studio?tool=developer").as_deref(),
            Some("developer")
        );
        assert_eq!(
            parse_studio_deep_link("DMRUN://STUDIO/operator").as_deref(),
            Some("operator")
        );

        // Normal servers (including host `studio` with explicit port or subdomain) stay game URLs.
        assert!(parse_studio_deep_link("dmrun://studio:8380").is_none());
        assert!(parse_studio_deep_link("dmrun://studio.example.com").is_none());
        assert!(parse_studio_deep_link("dmrun://station.example.org/play/").is_none());
        assert!(parse_studio_deep_link("https://studio/dmi").is_none());

        // CLI invocation with `dmrun://studio?tool=dmi` boots Launcher Studio tab, NOT game window.
        let CliCommand::Run(opts) =
            LaunchOptions::parse_args(["dmrun://studio?tool=dmi"]).expect("parse studio uri")
        else {
            panic!("expected Run");
        };
        assert!(!opts.is_game_window_mode());
        assert!(opts.initial_address.is_none());
        assert_eq!(opts.initial_studio_persona.as_deref(), Some("atelier-dmi"));

        let CliCommand::Run(opts_connect) =
            LaunchOptions::parse_args(["--connect", "dmruns://studio/gags"])
                .expect("parse --connect studio uri")
        else {
            panic!("expected Run");
        };
        assert!(!opts_connect.is_game_window_mode());
        assert!(opts_connect.initial_address.is_none());
        assert_eq!(
            opts_connect.initial_studio_persona.as_deref(),
            Some("atelier-gags")
        );
    }

    #[test]
    fn apply_settings_patch_updates_render_audio_vsync_and_sso() {
        let opts = LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        };
        let mut app = DmrunApp::new(opts).expect("init app");
        app.config = AppConfig::default();
        assert!(app.config.prefer_binary_view);
        assert!(app.config.movement_prediction);
        assert!(app.workspace.prediction.enabled);
        assert!(app.config.render.smooth_camera);
        assert!(!app.config.developer_mode);
        app.config.render.vsync = false;
        let mut ws_actions = Vec::new();
        app.apply_settings_patch(
            &serde_json::json!({
                "themeMode": "light",
                "uiScale": 1.25,
                "locale": "en",
                "playerName": "Captain",
                "preferBinaryView": false,
                "movementPrediction": false,
                "developerMode": true,
                "render": {
                    "preset": "ultra",
                    "resolutionScale": 1.5,
                    "smoothCamera": false,
                    "giIntensity": 1.4,
                    "vsync": true,
                },
                "audio": {
                    "muted": true,
                    "master": 0.4,
                    "music": 0.2,
                    "sfx": 0.6,
                    "ambience": 0.3,
                    "spatialAcoustics": false,
                    "occlusionStrength": 0.5,
                    "reverbAmount": 0.25,
                },
                "directoryMirrors": ["https://hub.example.org"],
                "ssoProviders": [{
                    "id": "custom",
                    "label": "Custom Portal",
                    "kind": "oauth2_pkce",
                    "entryUrl": "https://auth.example.org/login?cb={callback_url}",
                }]
            }),
            &mut ws_actions,
        );

        assert_eq!(app.config.theme_mode, ThemeMode::Light);
        assert!((app.config.ui_scale - 1.25).abs() < 1e-4);
        assert_eq!(app.config.locale, "en");
        assert_eq!(app.config.player_name, "Captain");
        assert!(!app.config.prefer_binary_view);
        assert!(!app.config.movement_prediction);
        assert!(!app.workspace.prediction.enabled);
        assert!(app.config.developer_mode);
        assert_eq!(app.config.render.preset, GraphicsPreset::Ultra);
        assert!(app.config.render.radiance_cascades);
        assert!(app.config.render.anti_aliasing);
        assert!(app.config.render.vsync);
        assert!(app.pending_vsync_reconfigure);
        assert!(!app.camera.smooth_camera);
        assert!(app.config.audio.muted);
        assert!((app.config.audio.master - 0.4).abs() < 1e-4);
        assert!(!app.config.audio.spatial_acoustics);
        assert_eq!(
            app.config.directory_mirrors,
            vec!["https://hub.example.org/api/v1/servers"]
        );
        assert_eq!(app.config.sso_providers.len(), 1);
        assert_eq!(app.config.sso_providers[0].id, "custom");
        assert!(matches!(
            ws_actions.first(),
            Some(WorkspaceAction::SendPacket(ClientPacket::Locale { locale })) if locale == "en"
        ));

        // Disabling developerMode also closes the F3 performance HUD.
        app.workspace.show_perf_hud = true;
        app.apply_settings_patch(&serde_json::json!({ "developerMode": false }), &mut ws_actions);
        assert!(!app.config.developer_mode);
        assert!(!app.workspace.show_perf_hud);

        // Mirror-update toast has a finite auto-dismiss TTL (~4s).
        app.emit_toast("已更新站点目录镜像源。", ToastSeverity::Success, 4.0);
        let last_toast = app.toasts.items().last().expect("toast pushed");
        assert_eq!(last_toast.message, "已更新站点目录镜像源。");
        assert!((last_toast.remaining_s - 4.0).abs() < 0.01);
    }

    #[test]
    fn ensure_embed_query_param_preserves_hash_and_avoids_duplicates() {
        assert_eq!(
            ensure_embed_query_param("http://127.0.0.1:8400/#atelier"),
            "http://127.0.0.1:8400/?embed=1#atelier"
        );
        assert_eq!(
            ensure_embed_query_param("http://127.0.0.1:8400/?token=abc#developer"),
            "http://127.0.0.1:8400/?token=abc&embed=1#developer"
        );
        assert_eq!(
            ensure_embed_query_param("http://127.0.0.1:8400/?embed=1&token=abc#atelier"),
            "http://127.0.0.1:8400/?embed=1&token=abc#atelier"
        );
    }

    #[test]
    fn compute_hidpi_output_dims_scales_to_stage_present_rect_and_clamps() {
        let cfg = ViewportConfig::default();
        // 15x15 logical viewport (480x480) presented on a 1920x1080 stage -> letterboxed 1080x1080.
        let (w, h) = compute_hidpi_output_dims(Some([0, 0, 1920, 1080]), [480.0, 480.0], &cfg, 1.0);
        assert_eq!((w, h), (1080, 1080));

        // Tiny stage still keeps at least logical dimensions.
        let (w_small, h_small) =
            compute_hidpi_output_dims(Some([0, 0, 200, 200]), [480.0, 480.0], &cfg, 1.0);
        assert_eq!((w_small, h_small), (480, 480));

        // High resolution_scale clamps safely at 4096.
        let (w_hi, h_hi) =
            compute_hidpi_output_dims(Some([0, 0, 3840, 2160]), [480.0, 480.0], &cfg, 3.0);
        assert_eq!((w_hi, h_hi), (4096, 4096));

        // Integrated GPU cap clamps 4K/HiDPI stages at IGPU_MAX_OUTPUT_DIM (1920), saving 2-4x VRAM.
        let (w_igpu, h_igpu) = compute_hidpi_output_dims_capped(
            Some([0, 0, 3840, 2160]),
            [480.0, 480.0],
            &cfg,
            1.0,
            IGPU_MAX_OUTPUT_DIM,
        );
        assert_eq!((w_igpu, h_igpu), (1920, 1920));
        // 1080p displays are untouched by the 1920 iGPU cap.
        let (w_1080, h_1080) = compute_hidpi_output_dims_capped(
            Some([0, 0, 1920, 1080]),
            [480.0, 480.0],
            &cfg,
            1.0,
            IGPU_MAX_OUTPUT_DIM,
        );
        assert_eq!((w_1080, h_1080), (1080, 1080));
    }

    #[test]
    fn igpu_frame_latency_and_default_vsync_present_mode_prevent_spin() {
        assert_eq!(desired_frame_latency_for_gpu(true), 1);
        assert_eq!(desired_frame_latency_for_gpu(false), 2);
        assert_eq!(max_in_flight_frames_for_gpu(true), 1);
        assert_eq!(max_in_flight_frames_for_gpu(false), 2);
        assert!(resolve_effective_window_focus(false, Some(true)));
        assert!(!resolve_effective_window_focus(true, Some(false)));
        assert!(!resolve_effective_window_focus(false, None));
        assert!(resolve_effective_window_focus(true, None));
        let modes = [
            wgpu::PresentMode::Fifo,
            wgpu::PresentMode::Mailbox,
            wgpu::PresentMode::Immediate,
        ];
        assert_eq!(
            select_present_mode(&modes, crate::render::RenderSettings::default().vsync),
            wgpu::PresentMode::AutoVsync
        );
        assert_eq!(select_present_mode(&modes, false), wgpu::PresentMode::Mailbox);
    }

    #[test]
    fn fps_limiter_and_optimal_output_dims_cap_gpu_load_and_vram() {
        // Default 60 FPS focused with VSync trims 0.6 ms so 60 Hz VBlank never drops to 30 Hz.
        let i60_vsync = compute_target_frame_interval(60, true, false, true).unwrap();
        assert!(i60_vsync >= Duration::from_millis(15) && i60_vsync < Duration::from_millis(17));

        // 60 FPS without VSync uses exact 16.67 ms interval.
        let i60_novsync = compute_target_frame_interval(60, false, false, true).unwrap();
        assert!(i60_novsync >= Duration::from_micros(16_600) && i60_novsync <= Duration::from_micros(16_700));

        // Unlimited (0) focused discrete GPU has no software cap.
        assert!(compute_target_frame_interval(0, true, false, true).is_none());
        assert!(compute_target_frame_interval(0, false, false, true).is_none());
        // Unlimited unfocused caps background window gently at 30 FPS (~32.7 ms with 0.6 ms VSync trim so 60 Hz VSync doesn't double-pace to 20 FPS).
        let bg = compute_target_frame_interval(0, true, false, false).unwrap();
        assert!(bg >= Duration::from_millis(32) && bg <= Duration::from_millis(34));
        // Focused 144 FPS caps unfocused down to 30 FPS; focused 20 FPS keeps 20 FPS when unfocused.
        let bg144 = compute_target_frame_interval(144, false, false, false).unwrap();
        assert!(bg144 >= Duration::from_millis(33));
        let bg20 = compute_target_frame_interval(20, false, false, false).unwrap();
        assert!(bg20 >= Duration::from_millis(49));

        // Native 1x logical compositing on Performance / CrispPixel / Low-VRAM,
        // <=1.5x on Balanced (<=960px on 19x15), <=2.0x on Ultra.
        let cfg = ViewportConfig::default();
        let (w_perf, h_perf) = compute_optimal_output_dims(
            Some([0, 0, 2100, 1560]),
            [608.0, 480.0],
            &cfg,
            1.0,
            GraphicsPreset::Performance,
            GpuMemoryTier::High,
        );
        assert_eq!((w_perf, h_perf), (608, 480));
        let (w_crisp, h_crisp) = compute_optimal_output_dims(
            Some([0, 0, 2100, 1560]),
            [608.0, 480.0],
            &cfg,
            1.0,
            GraphicsPreset::CrispPixel,
            GpuMemoryTier::High,
        );
        assert_eq!((w_crisp, h_crisp), (608, 480));
        let (w_low_vram, h_low_vram) = compute_optimal_output_dims(
            Some([0, 0, 2100, 1560]),
            [608.0, 480.0],
            &cfg,
            1.0,
            GraphicsPreset::Ultra,
            GpuMemoryTier::Low,
        );
        assert_eq!((w_low_vram, h_low_vram), (608, 480));
        let (w_bal, h_bal) = compute_optimal_output_dims(
            Some([0, 0, 2100, 1560]),
            [608.0, 480.0],
            &cfg,
            1.0,
            GraphicsPreset::Balanced,
            GpuMemoryTier::High,
        );
        assert_eq!((w_bal, h_bal), (912, 720));
        assert!(w_bal <= 960 && h_bal <= 960);
        let (w_ultra, h_ultra) = compute_optimal_output_dims(
            Some([0, 0, 2100, 1560]),
            [608.0, 480.0],
            &cfg,
            1.0,
            GraphicsPreset::Ultra,
            GpuMemoryTier::High,
        );
        assert_eq!((w_ultra, h_ultra), (1216, 960));
        // Explicit resolution_scale > 1.0 unlocks higher resolution cleanly.
        let (w_hi, h_hi) = compute_optimal_output_dims(
            Some([0, 0, 2100, 1560]),
            [608.0, 480.0],
            &cfg,
            1.5,
            GraphicsPreset::Balanced,
            GpuMemoryTier::High,
        );
        assert!(w_hi > w_bal && h_hi > h_bal);
    }

    #[test]
    fn right_click_routes_to_server_in_combat_mode_and_opens_menu_with_shift() {
        let mut ws = WorkspaceState::new();
        ws.handle_winset("map_screen.map", "right-click=true");
        assert!(ws.map_right_click_enabled());
        // Plain right-click -> goes directly to server (`MouseDown`/`Click`, NOT context menu).
        assert!(!should_open_right_click_context_menu(
            2,
            true,
            false,
            ws.map_right_click_enabled()
        ));
        // Shift + right-click -> opens context menu.
        assert!(should_open_right_click_context_menu(
            2,
            true,
            true,
            ws.map_right_click_enabled()
        ));
        // Observer / classic mode (`right-click=false`) -> plain right-click opens context menu.
        ws.handle_winset("map_screen.map", "right-click=false");
        assert!(should_open_right_click_context_menu(
            2,
            true,
            false,
            ws.map_right_click_enabled()
        ));
        // Buildmode (`popup_menus_enabled=false`) -> never opens context menu.
        assert!(!should_open_right_click_context_menu(
            2,
            false,
            true,
            ws.map_right_click_enabled()
        ));
    }

    #[test]
    fn launcher_logout_sso_clears_single_station_variants_and_logout_all() {
        let opts = LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        };
        let mut app = DmrunApp::new(opts).expect("init app");
        app.config.session_tokens.clear();
        app.config
            .session_tokens
            .insert("https://station-a.example/play/".into(), "tok-a".into());
        app.config
            .session_tokens
            .insert("https://station-a.example/play".into(), "tok-a-trim".into());
        app.config
            .session_tokens
            .insert("https://station-b.example/".into(), "tok-b".into());

        // Single-station sign-out without trailing slash removes both slash variants.
        assert!(app.handle_launcher_native_action(
            "launcher_logout_sso",
            &serde_json::json!({ "address": "https://station-a.example/play" }),
        ));
        assert!(!app
            .config
            .session_tokens
            .contains_key("https://station-a.example/play/"));
        assert!(!app
            .config
            .session_tokens
            .contains_key("https://station-a.example/play"));
        assert!(app
            .config
            .session_tokens
            .contains_key("https://station-b.example/"));

        // Empty address / sign-out-all clears remaining sessions.
        assert!(app.handle_launcher_native_action(
            "launcher_logout_sso",
            &serde_json::json!({ "all": true }),
        ));
        assert!(app.config.session_tokens.is_empty());
    }

    #[test]
    fn apply_settings_patch_preserves_all_seven_locales() {
        let opts = LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        };
        let mut app = DmrunApp::new(opts).expect("init app");
        app.config = AppConfig::default();

        for (raw, expected_code, expected_locale) in [
            ("zh-Hant", "zh-Hant", UiLocale::ZhHant),
            ("en", "en", UiLocale::En),
            ("ja", "ja", UiLocale::Ja),
            ("ko", "ko", UiLocale::Ko),
            ("ru", "ru", UiLocale::Ru),
            ("es", "es", UiLocale::Es),
            ("zh-Hans", "zh-Hans", UiLocale::ZhHans),
        ] {
            let mut ws_actions = Vec::new();
            app.apply_settings_patch(&serde_json::json!({ "locale": raw }), &mut ws_actions);
            assert_eq!(app.config.locale, expected_code);
            assert_eq!(app.workspace.locale, expected_locale);
            assert!(matches!(
                ws_actions.first(),
                Some(WorkspaceAction::SendPacket(ClientPacket::Locale { locale }))
                    if locale == expected_code
            ));
        }
    }

    #[test]
    fn hub_passport_done_cancel_and_logout_manage_state_cleanly() {
        let opts = LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        };
        let mut app = DmrunApp::new(opts).expect("init app");
        app.config = AppConfig::default();

        // Simulate an active pending BYOND one-click session.
        let cancel_flag = Arc::new(AtomicBool::new(false));
        app.web_launcher.hub_byond_pending = Some(HubByondPendingState {
            hub_origin: "https://dmrun.org".into(),
            session_id: "sess-1".into(),
            mode: "login".into(),
            byond_url: "byond://verify.dmrun.org:12345".into(),
            target_address: String::new(),
            cancel: Arc::clone(&cancel_flag),
        });

        // Cancelling flips the atomic cancel flag and clears pending state.
        assert!(app.handle_launcher_native_action(
            "launcher_auth_submit",
            &serde_json::json!({ "kind": "hub_byond_cancel" }),
        ));
        assert!(cancel_flag.load(Ordering::SeqCst));
        assert!(app.web_launcher.hub_byond_pending.is_none());

        // Delivering HubPassportDone stores hub_passport and updates default "Spaceman" name.
        let cancel_flag2 = Arc::new(AtomicBool::new(false));
        app.web_launcher.hub_byond_pending = Some(HubByondPendingState {
            hub_origin: "https://dmrun.org".into(),
            session_id: "sess-2".into(),
            mode: "login".into(),
            byond_url: "byond://verify.dmrun.org:12345".into(),
            target_address: String::new(),
            cancel: Arc::clone(&cancel_flag2),
        });
        let passport = "dmrp1.eyJzdWIiOiJ1MSIsImtleSI6Ik5vdmFQcm94eSIsImNrZXkiOiJub3ZhcHJveHkiLCJleHAiOjQxMDI0NDQ4MDB9.sig";
        app.web_launcher
            .bg_tx
            .send(WebLauncherBgMsg::HubPassportDone {
                action: "hub_byond_login".into(),
                target_address: String::new(),
                session_id: Some("sess-2".into()),
                result: Ok(HubPassportResult {
                    passport: passport.into(),
                    key: "NovaProxy".into(),
                    ckey: "novaproxy".into(),
                    byond_ckey: Some("novaproxy".into()),
                    byond_verified: true,
                    has_dmrun_account: false,
                    email: None,
                }),
            })
            .expect("enqueue HubPassportDone");
        app.poll_web_launcher_bg();

        assert!(app.web_launcher.hub_byond_pending.is_none());
        assert_eq!(app.config.hub_passport.as_deref(), Some(passport));
        assert_eq!(app.config.player_name, "NovaProxy");

        // Logout clears hub_passport and cancels any pending BYOND poll.
        let cancel_flag3 = Arc::new(AtomicBool::new(false));
        app.web_launcher.hub_byond_pending = Some(HubByondPendingState {
            hub_origin: "https://dmrun.org".into(),
            session_id: "sess-3".into(),
            mode: "link".into(),
            byond_url: "byond://verify.dmrun.org:12345".into(),
            target_address: String::new(),
            cancel: Arc::clone(&cancel_flag3),
        });
        assert!(app.handle_launcher_native_action(
            "launcher_auth_submit",
            &serde_json::json!({ "kind": "hub_logout" }),
        ));
        assert!(cancel_flag3.load(Ordering::SeqCst));
        assert!(app.web_launcher.hub_byond_pending.is_none());
        assert!(app.config.hub_passport.is_none());
    }

    #[test]
    fn disconnect_inner_false_omits_launcher_mode_and_bounded_rt_never_hangs() {
        use futures_util::{SinkExt, StreamExt};

        let mut opts = LaunchOptions::default();
        opts.game_window = true;
        opts.initial_address = Some("http://127.0.0.1:8390".into());
        let mut app = DmrunApp::new(opts).expect("create game-window DmrunApp");
        let ws_url = app
            .start_ui_bridge_if_needed()
            .expect("start loopback UiBridge")
            .ws_url();

        // Connect a mock WebView shell client to the loopback UiBridge to record every outbound message.
        let (msg_tx, msg_rx) = std::sync::mpsc::channel::<String>();
        let observer_rt = tokio::runtime::Runtime::new().unwrap();
        let ws_task = observer_rt.spawn(async move {
            let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url)
                .await
                .expect("connect mock shell ws");
            let _ = ws
                .send(tokio_tungstenite::tungstenite::Message::Text(
                    r#"{"t":"shell_ready"}"#.into(),
                ))
                .await;
            while let Some(Ok(msg)) = ws.next().await {
                if let tokio_tungstenite::tungstenite::Message::Text(txt) = msg {
                    let _ = msg_tx.send(txt.to_string());
                }
            }
        });

        // Wait until the loopback bridge registers the connected shell WebSocket.
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline
            && !app
                .ui_bridge
                .as_ref()
                .is_some_and(|b| b.is_shell_ready())
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            app.ui_bridge.as_ref().is_some_and(|b| b.is_shell_ready()),
            "mock shell should connect to UiBridge"
        );
        while msg_rx.try_recv().is_ok() {}

        // 1. Fast-quit disconnect (`send_launcher_mode = false`) MUST NOT emit NativeMode::Launcher
        //    and MUST NOT switch app.screen to Launcher or initialize web_launcher!
        app.screen = AppScreen::Workspace;
        app.disconnect_inner(false);
        std::thread::sleep(Duration::from_millis(60));
        let mut quit_msgs = Vec::new();
        while let Ok(m) = msg_rx.try_recv() {
            quit_msgs.push(m);
        }
        assert!(
            !quit_msgs.iter().any(|m| m.contains(r#""t":"native_mode""#) && m.contains(r#""launcher""#)),
            "disconnect_inner(false) must NOT send NativeMode::Launcher, got: {quit_msgs:?}"
        );
        assert!(matches!(app.screen, AppScreen::Workspace));
        assert!(!app.web_launcher.initialized);

        // 2. Intentional return-to-launcher (`disconnect_inner(true)`) DOES emit NativeMode::Launcher
        //    and initializes/pushes launcher_state so a buttonless launcher backdrop never appears.
        app.disconnect_inner(true);
        let mut launcher_msgs = Vec::new();
        let d2 = Instant::now() + Duration::from_secs(1);
        while Instant::now() < d2 {
            while let Ok(m) = msg_rx.try_recv() {
                launcher_msgs.push(m);
            }
            if launcher_msgs
                .iter()
                .any(|m| m.contains(r#""t":"native_mode""#) && m.contains(r#""launcher""#))
                && launcher_msgs.iter().any(|m| m.contains(r#""t":"launcher_state""#))
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(
            launcher_msgs
                .iter()
                .any(|m| m.contains(r#""t":"native_mode""#) && m.contains(r#""launcher""#)),
            "disconnect_inner(true) should emit NativeMode::Launcher"
        );
        assert!(app.web_launcher.initialized);
        assert!(
            launcher_msgs
                .iter()
                .any(|m| m.contains(r#""t":"launcher_state""#)),
            "disconnect_inner(true) must populate launcher_state so buttons are always present"
        );

        // 3. Bounded runtime shutdown must return promptly even when a spawn_blocking thread stalls.
        let _stalled = app.rt.spawn_blocking(|| {
            std::thread::sleep(Duration::from_secs(30));
        });
        std::thread::sleep(Duration::from_millis(20));
        let t0 = Instant::now();
        app.rt.shutdown_bounded();
        let elapsed = t0.elapsed();
        assert!(
            elapsed < Duration::from_secs(2),
            "shutdown_bounded hung for {elapsed:?} waiting on spawn_blocking"
        );

        ws_task.abort();
        observer_rt.shutdown_background();
    }

    #[test]
    fn initial_window_reveal_never_deadlocks_on_hidden_surface_errors() {
        // Normal DComp startup: stays hidden until dark frame + WebView2 ready.
        assert!(!DmrunApp::should_reveal_initial_window(
            Duration::from_millis(50),
            false,
            false,
            false,
            false,
        ));
        assert!(!DmrunApp::should_reveal_initial_window(
            Duration::from_millis(50),
            true,
            false,
            false,
            false,
        ));
        assert!(DmrunApp::should_reveal_initial_window(
            Duration::from_millis(50),
            true,
            true,
            false,
            false,
        ));
        // Egui fallback (no WebView2): reveals immediately on surface acquire failure or dark frame.
        assert!(DmrunApp::should_reveal_initial_window(
            Duration::from_millis(10),
            false,
            false,
            true,
            true,
        ));
        // DComp swapchain error while hidden: reveals as soon as WebView2 is ready or >= 200ms.
        assert!(!DmrunApp::should_reveal_initial_window(
            Duration::from_millis(50),
            false,
            false,
            false,
            true,
        ));
        assert!(DmrunApp::should_reveal_initial_window(
            Duration::from_millis(50),
            false,
            true,
            false,
            true,
        ));
        assert!(DmrunApp::should_reveal_initial_window(
            Duration::from_millis(200),
            false,
            false,
            false,
            true,
        ));
        // Hard safety deadline guarantees window always reveals even if WebView2 stalls.
        assert!(DmrunApp::should_reveal_initial_window(
            Duration::from_millis(1200),
            false,
            false,
            false,
            false,
        ));
    }

    #[test]
    fn phase_locked_90fps_pacer_tolerates_early_wake_and_ignores_mouse_spam() {
        let t0 = Instant::now();
        let interval = compute_target_frame_interval(90, false, false, true).unwrap();
        let mut deadline = None;

        // First frame establishes exact grid at t0 + 11.111ms
        let due1 = check_and_advance_frame_deadline(t0, interval, &mut deadline).unwrap();
        assert_eq!(due1, t0 + interval);

        // Frequent mouse/WS wakeups at 2ms, 5ms, 8ms are skipped without shifting grid
        for ms in [2u64, 5, 8] {
            let err = check_and_advance_frame_deadline(
                t0 + Duration::from_millis(ms),
                interval,
                &mut deadline,
            )
            .unwrap_err();
            assert_eq!(err, due1);
        }

        // Slightly early 1ms OS timer wake (10.5ms vs 11.111ms, within 900us tolerance) renders
        // immediately and locks next deadline to t0 + 2*interval (no double-sleep stutter!).
        let due2 = check_and_advance_frame_deadline(
            t0 + Duration::from_micros(10_500),
            interval,
            &mut deadline,
        )
        .unwrap();
        assert_eq!(due2, t0 + interval * 2);

        // If a GC/drag stall skips multiple frames, pacer resyncs cleanly to now + interval.
        let late = t0 + Duration::from_millis(100);
        let due3 = check_and_advance_frame_deadline(late, interval, &mut deadline).unwrap();
        assert_eq!(due3, late + interval);
    }

    #[test]
    fn current_time_ds_advances_at_exact_1x_without_double_counting_server_wt() {
        let mut app = DmrunApp::new(LaunchOptions::default()).expect("app");
        app.server_wt = 5000.0;
        app.server_wt_anchor = Some((5000.0, 12_000.0));
        // 150 ms later -> +1.5 deciseconds (NOT +121.5 deciseconds!).
        let t1 = app.current_time_ds(12_150.0, 12.15);
        assert!((t1 - 5001.5).abs() < 1e-6, "expected 5001.5, got {t1}");
    }

    #[test]
    fn coalesce_ui_bridge_events_collapses_consecutive_moves_preserving_order() {
        let mk_ptr = |kind: &str, x: f64| UiBridgeEvent::MapPointer {
            kind: kind.to_string(),
            x,
            y: x,
            button: 0,
            buttons: 0,
            delta_x: 0.0,
            delta_y: 0.0,
            shift: false,
            ctrl: false,
            alt: false,
        };
        let batch = vec![
            mk_ptr("move", 1.0),
            mk_ptr("move", 2.0),
            mk_ptr("move", 3.0),
            mk_ptr("down", 3.0),
            mk_ptr("move", 4.0),
            mk_ptr("move", 5.0),
            mk_ptr("up", 5.0),
            mk_ptr("wheel", 5.0),
            mk_ptr("move", 6.0),
            mk_ptr("move", 7.0),
        ];
        let out = coalesce_ui_bridge_events(batch);
        let summary: Vec<(&str, i32)> = out
            .iter()
            .map(|ev| match ev {
                UiBridgeEvent::MapPointer { kind, x, .. } => (kind.as_str(), *x as i32),
                _ => ("other", 0),
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                ("move", 3),
                ("down", 3),
                ("move", 5),
                ("up", 5),
                ("wheel", 5),
                ("move", 7),
            ]
        );
    }

    #[test]
    fn effective_swapchain_vsync_never_double_paces_vsync_and_max_fps() {
        assert!(effective_swapchain_vsync(true, 0));
        assert!(!effective_swapchain_vsync(true, 60));
        assert!(!effective_swapchain_vsync(true, 120));
        assert!(!effective_swapchain_vsync(false, 0));
        assert!(!effective_swapchain_vsync(false, 60));
    }

    #[test]
    fn f8_and_ctrl_f8_reach_workspace_while_ctrl_alt_f8_toggles_gi() {
        // Bare F8 (Admin Invisimin) and Ctrl+F8 (Admin Stealth) MUST reach workspace.handle_key_down!
        assert_eq!(should_intercept_app_hotkey("F8", false, false, false, false), None);
        assert_eq!(should_intercept_app_hotkey("F8", true, false, false, false), None);
        assert_eq!(should_intercept_app_hotkey("F8", false, true, false, false), None);
        assert_eq!(should_intercept_app_hotkey("F8", false, false, true, false), None);
        assert_eq!(
            should_intercept_app_hotkey("F8", true, true, false, false),
            Some("toggle_gi")
        );

        // Bare F11 toggles fullscreen ONLY when no explicit F11 game macro exists.
        assert_eq!(
            should_intercept_app_hotkey("F11", false, false, false, false),
            Some("fullscreen")
        );
        assert_eq!(should_intercept_app_hotkey("F11", false, false, false, true), None);
        assert_eq!(should_intercept_app_hotkey("F11", true, false, false, false), None);

        // End-to-end check with a TG-style `.dmf` skin `Any` macro: F8 and Ctrl+F8 emit KeyDown.
        let mut ws = WorkspaceState::new();
        ws.handle_skin_packet(&serde_json::json!({
            "windows": {
                "mainwindow": {
                    "elems": [{ "id": "mainwindow", "type": "MAIN", "macro": "macro" }]
                }
            },
            "macros": {
                "macro": {
                    "elems": [
                        { "id": "any", "name": "Any", "command": "KeyDown \"[[*]]\"" },
                        { "id": "any_up", "name": "Any+UP", "command": "KeyUp \"[[*]]\"" }
                    ]
                }
            }
        }));
        let mut actions = Vec::new();
        assert!(should_intercept_app_hotkey("F8", false, false, false, false).is_none());
        assert!(ws.handle_key_down("F8", false, false, false, 100.0, &mut actions));
        ws.handle_key_up("F8", &mut actions);
        assert!(should_intercept_app_hotkey("F8", true, false, false, false).is_none());
        assert!(ws.handle_key_down("F8", false, true, false, 200.0, &mut actions));
        assert!(
            actions.iter().any(|a| matches!(
                a,
                WorkspaceAction::SendPacket(ClientPacket::Command { text }) if text == "KeyDown \"F8\""
            )),
            "expected F8 macro packet to reach server, got {actions:?}"
        );
    }

    #[test]
    fn apply_settings_patch_wires_performance_preset_reduce_filters_and_gpu_preference() {
        let opts = LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        };
        let mut app = DmrunApp::new(opts).expect("init app");
        let mut ws_actions = Vec::new();

        app.apply_settings_patch(
            &serde_json::json!({
                "render": {
                    "preset": "performance",
                    "gpuPreference": "low_power",
                }
            }),
            &mut ws_actions,
        );
        assert_eq!(app.config.render.preset, GraphicsPreset::Performance);
        assert!(app.config.render.reduce_plane_filters);
        assert!(!app.config.render.radiance_cascades);
        assert!(!app.config.render.anti_aliasing);
        assert!(!app.config.render.fog_of_war);
        assert_eq!(app.config.render.gpu_preference, "low_power");
        assert_eq!(
            DmrunApp::graphics_preset_str(app.config.render.preset),
            "performance"
        );

        // Switching to Ultra then Balanced must turn radiance_cascades back OFF cleanly.
        app.apply_settings_patch(
            &serde_json::json!({ "render": { "preset": "ultra" } }),
            &mut ws_actions,
        );
        assert!(app.config.render.radiance_cascades);
        app.apply_settings_patch(
            &serde_json::json!({ "render": { "preset": "balanced" } }),
            &mut ws_actions,
        );
        assert_eq!(app.config.render.preset, GraphicsPreset::Balanced);
        assert!(!app.config.render.radiance_cascades);
        assert!(!app.config.render.reduce_plane_filters);
    }

    #[test]
    fn linux_gtk_early_ticks_do_not_defeat_non_divisor_caps() {
        let origin = Instant::now();
        for (refresh, cap) in [(100, 90), (144, 60), (144, 120), (165, 144), (240, 144)] {
            let interval = Duration::from_secs_f64(1.0 / cap as f64);
            let mut deadline = None;
            let mut last = origin;
            let mut count = 0_i32;
            for i in 0..refresh * 10 {
                let now = origin + Duration::from_secs_f64(i as f64 / refresh as f64);
                if should_render_linux_gtk_frame(
                    now, true, false, Some(interval), last, &mut deadline,
                ) {
                    last = now;
                    count += 1;
                }
            }
            assert!((count - cap * 10).abs() <= 1, "{refresh} Hz, cap {cap}: {count}");
        }
    }

    #[test]
    fn linux_gtk_frame_pacing_hits_every_60hz_vsync_without_beat_judder() {
        let t0 = Instant::now();
        let target = Some(Duration::from_secs_f64(1.0 / 60.0)); // 16.667 ms
        let mut next = None;
        let mut last = t0;
        let mut rendered = 0usize;

        // Simulate 60 slightly-early VSync ticks (16.4 ms each, typical Wayland jitter).
        // Old 8 ms timer vs 16.67 ms cap dropped to 24 ms (41.6 FPS); VSync snap must hit 60/60.
        for i in 0..60u64 {
            let now = t0 + Duration::from_micros(i * 16_400);
            if should_render_linux_gtk_frame(now, true, false, target, last, &mut next) {
                rendered += 1;
                last = now;
            }
        }
        assert_eq!(
            rendered, 60,
            "60 Hz VSync with max_fps=60 must render all 60 frames without beat skips"
        );

        // On a 144 Hz display (6.944 ms VSync) with max_fps=60, ~60 frames/sec must fire cleanly.
        let mut next144 = None;
        let mut last144 = t0;
        let mut rendered144 = 0usize;
        for i in 0..144u64 {
            let now = t0 + Duration::from_micros(i * 6_944);
            if should_render_linux_gtk_frame(now, true, false, target, last144, &mut next144) {
                rendered144 += 1;
                last144 = now;
            }
        }
        assert!(
            (55..=65).contains(&rendered144),
            "144 Hz VSync with max_fps=60 must pace near 60 FPS; got {rendered144}"
        );

        // Pure effective_vsync (vsync=true, max_fps=0): renders on every VSync tick, skips mid-VSync 4ms timer.
        let mut next_v = None;
        assert!(should_render_linux_gtk_frame(
            t0 + Duration::from_millis(4),
            true,
            true,
            None,
            t0,
            &mut next_v
        ));
        assert!(!should_render_linux_gtk_frame(
            t0 + Duration::from_millis(4),
            false,
            true,
            None,
            t0,
            &mut next_v
        ));
    }

    #[test]
    fn settings_patch_updates_background_audio_map_scaling_and_vsync_exclusivity() {
        let opts = LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        };
        let mut app = DmrunApp::new(opts).expect("init app");
        app.config = AppConfig::default();
        assert!(app.config.render.vsync);
        assert_eq!(app.config.render.max_fps, 0);
        assert_eq!(app.config.render.map_scaling, MapScalingMode::Fit);
        assert_eq!(app.config.audio.background_audio, BackgroundAudio::Duck);

        let mut ws_actions = Vec::new();
        // Picking an explicit FPS cap disables VSync cleanly; mapScaling & backgroundAudio apply immediately.
        app.apply_settings_patch(
            &serde_json::json!({
                "render": {
                    "maxFps": 120,
                    "mapScaling": "integer",
                    "giIntensity": 1.65,
                },
                "audio": {
                    "backgroundAudio": "mute",
                },
            }),
            &mut ws_actions,
        );
        assert!(!app.config.render.vsync);
        assert_eq!(app.config.render.max_fps, 120);
        assert_eq!(app.config.render.map_scaling, MapScalingMode::Integer);
        assert!((app.config.render.gi_intensity - 1.65).abs() < 1e-4);
        assert_eq!(app.config.audio.background_audio, BackgroundAudio::Mute);
        assert!(
            app.effective_viewport_config().integer_crisp,
            "Integer map scaling must enable integer_crisp in ViewportConfig"
        );

        // Switching to Pixel scaling sets zoom=1.0; re-enabling VSync clears max_fps back to 0.
        app.apply_settings_patch(
            &serde_json::json!({
                "render": {
                    "vsync": true,
                    "mapScaling": "pixel",
                },
                "audio": {
                    "backgroundAudio": "off",
                },
            }),
            &mut ws_actions,
        );
        assert!(app.config.render.vsync);
        assert_eq!(app.config.render.max_fps, 0);
        assert_eq!(app.config.render.map_scaling, MapScalingMode::Pixel);
        assert_eq!(app.effective_viewport_config().zoom, 1.0);
        assert_eq!(app.config.audio.background_audio, BackgroundAudio::Off);
    }

    #[test]
    fn launcher_close_protects_a_dirty_studio_draft_only_with_an_active_shell() {
        let mut app = DmrunApp::new(LaunchOptions::default()).expect("init app");
        app.screen = AppScreen::Launcher;
        assert!(!app.exit_needs_confirmation(true));
        app.studio_draft_dirty = true;
        assert!(app.exit_needs_confirmation(true));
        assert!(!app.exit_needs_confirmation(false));
        app.exit_confirm_pending = true;
        assert!(app.exit_needs_confirmation(true));
        app.studio_draft_dirty = false;
        assert!(!app.exit_needs_confirmation(true));
        app.screen = AppScreen::Workspace;
        app.workspace.connected = true;
        assert!(!app.exit_needs_confirmation(true));
        app.exit_confirm_pending = false;
        assert!(app.exit_needs_confirmation(true));
    }

    #[test]
    fn server_ending_a_session_clears_status_before_the_transport_closes() {
        let mut app = DmrunApp::new(LaunchOptions::default()).expect("init app");
        app.screen = AppScreen::Workspace;
        app.workspace.connected = true;
        app.exit_confirm_pending = true;
        app.mark_server_session_ended();
        assert!(!app.workspace.connected);
        assert!(app.last_disconnect_suppressed);
        assert!(!app.exit_confirm_pending);
        assert!(!app.exit_needs_confirmation(true));
        assert!(!app.last_disconnect_intentional);
    }

    #[test]
    fn confirm_exit_triggers_only_when_connected_in_game_and_allows_instant_second_close() {
        let mut app = DmrunApp::new(LaunchOptions::default()).expect("init app");
        // Launcher / disconnected -> immediate exit (no confirmation).
        assert!(!app.should_confirm_window_exit());

        // Start bridge and simulate connected workspace state.
        let _ = app.start_ui_bridge_if_needed().expect("start bridge");
        app.screen = AppScreen::Workspace;
        app.workspace.connected = true;
        // Without a connected shell client yet, never block close!
        assert!(!app.should_confirm_window_exit());

        // Pending confirmation flag allows an instant second close.
        app.exit_confirm_pending = true;
        assert!(
            !app.should_confirm_window_exit(),
            "second close while confirmation is pending must exit immediately"
        );
    }

    #[test]
    fn stage_pointer_mouse_move_dedups_and_paces_hud_vs_world() {
        let mut ptr = StagePointerState::default();
        // First world hover emits immediately.
        assert!(ptr.should_send_mouse_move(10, 8, 12, false, 100.0));
        // Identical (id, ix, iy) is deduplicated even well past the 100 ms interval.
        assert!(!ptr.should_send_mouse_move(10, 8, 12, false, 500.0));
        // Different pixel on world atom is throttled below 100 ms (10 Hz).
        assert!(!ptr.should_send_mouse_move(10, 9, 12, false, 199.0));
        assert!(ptr.should_send_mouse_move(10, 9, 12, false, 200.0));

        // HUD screen objects pace at 50 ms (20 Hz).
        assert!(!ptr.should_send_mouse_move(99, 4, 4, true, 249.0));
        assert!(ptr.should_send_mouse_move(99, 4, 4, true, 250.0));
        // Identical HUD pixel is still deduplicated.
        assert!(!ptr.should_send_mouse_move(99, 4, 4, true, 400.0));
        // Zero ID never sends MouseMove.
        assert!(!ptr.should_send_mouse_move(0, 16, 16, false, 1000.0));
    }

    #[test]
    fn stage_pointer_rapid_clicks_always_emit_click_and_pair_dblclick() {
        let mut ptr = StagePointerState::default();
        let mut actions = Vec::new();
        let emit = |ptr: &mut StagePointerState, actions: &mut Vec<WorkspaceAction>, t: f64| {
            actions.clear();
            ptr.push_click_packets(42, 16, 16, 0, "left", false, false, false, "8:16,8:16", t, actions);
            actions
                .iter()
                .map(|a| match a {
                    WorkspaceAction::SendPacket(ClientPacket::Click { double, .. }) => *double,
                    other => panic!("unexpected action: {other:?}"),
                })
                .collect::<Vec<_>>()
        };

        // Click 1 (0 ms): normal Click only.
        assert_eq!(emit(&mut ptr, &mut actions, 0.0), vec![false]);
        // Click 2 (150 ms, within 400 ms): normal Click FIRST, then DblClick (resets pair).
        assert_eq!(emit(&mut ptr, &mut actions, 150.0), vec![false, true]);
        // Click 3 (300 ms, rapid spam!): normal Click only (never swallowed as endless DblClick!).
        assert_eq!(emit(&mut ptr, &mut actions, 300.0), vec![false]);
        // Click 4 (450 ms): normal Click FIRST, then DblClick.
        assert_eq!(emit(&mut ptr, &mut actions, 450.0), vec![false, true]);
        // Click 5 (1000 ms, slow click): normal Click only.
        assert_eq!(emit(&mut ptr, &mut actions, 1000.0), vec![false]);
    }

    #[test]
    fn stage_pointer_finish_up_orders_mouseup_before_click_and_guards_drag_and_cancel() {
        let mut ptr = StagePointerState::default();
        let mut actions = Vec::new();
        let press_left = |ptr: &mut StagePointerState, dragging: bool| {
            ptr.active_button = Some(ActiveStageButton {
                button_num: 0,
                button_name: "left",
                start_x: 100.0,
                start_y: 100.0,
                start_logical: [50.0, 50.0],
                dragging,
                last_drag_ms: f64::NEG_INFINITY,
                last_target: (42, 16, 16, "8:16,8:16".into()),
            });
        };

        // Non-drag release MUST emit MouseUp BEFORE Click (matches BYOND & Web for fullauto.dm).
        press_left(&mut ptr, false);
        // Mismatched button release (RMB up while LMB held) must be ignored without clearing LMB.
        ptr.finish_button_up(2, 42, 16, 16, false, false, false, "8:16,8:16".into(), 100.0, &mut actions);
        assert!(actions.is_empty());
        assert!(ptr.active_button.is_some());

        ptr.finish_button_up(0, 42, 16, 16, false, false, false, "8:16,8:16".into(), 100.0, &mut actions);
        assert!(matches!(
            actions.as_slice(),
            [
                WorkspaceAction::SendPacket(ClientPacket::MouseUp { id: 42, button: "left", .. }),
                WorkspaceAction::SendPacket(ClientPacket::Click { id: 42, double: false, .. }),
            ]
        ));

        // Rapid 2nd click within 400 ms emits MouseUp -> Click(false) -> Click(true).
        actions.clear();
        press_left(&mut ptr, false);
        ptr.finish_button_up(0, 42, 16, 16, false, false, false, "8:16,8:16".into(), 250.0, &mut actions);
        assert!(matches!(
            actions.as_slice(),
            [
                WorkspaceAction::SendPacket(ClientPacket::MouseUp { id: 42, button: "left", .. }),
                WorkspaceAction::SendPacket(ClientPacket::Click { id: 42, double: false, .. }),
                WorkspaceAction::SendPacket(ClientPacket::Click { id: 42, double: true, .. }),
            ]
        ));

        // Drag release emits MouseDrop -> MouseUp (so server mouse_down still holds src during drop).
        actions.clear();
        press_left(&mut ptr, true);
        ptr.finish_button_up(0, 99, 16, 16, false, false, false, "9:16,8:16".into(), 500.0, &mut actions);
        assert!(matches!(
            actions.as_slice(),
            [
                WorkspaceAction::SendPacket(ClientPacket::MouseDrop { id: 99, button: "left", .. }),
                WorkspaceAction::SendPacket(ClientPacket::MouseUp { id: 99, button: "left", .. }),
            ]
        ));

        // Cancel emits MouseUp(id=0) with NO Click and NO MouseDrop.
        actions.clear();
        press_left(&mut ptr, false);
        ptr.cancel_active_button(&mut actions);
        assert!(matches!(
            actions.as_slice(),
            [WorkspaceAction::SendPacket(ClientPacket::MouseUp { id: 0, button: "left", .. })]
        ));

        // High-DPI scale-aware drag threshold: 8 CSS px on a 2× stage is only 4 logical px (< 5),
        // so rapid-click jitter stays a click; 12 CSS px (6 logical px) crosses into a drag.
        let active = ActiveStageButton {
            button_num: 0,
            button_name: "left",
            start_x: 100.0,
            start_y: 100.0,
            start_logical: [50.0, 50.0],
            dragging: false,
            last_drag_ms: f64::NEG_INFINITY,
            last_target: (42, 16, 16, "8:16,8:16".into()),
        };
        assert!(!StagePointerState::exceeds_drag_threshold(&active, 108.0, 100.0, [54.0, 50.0]));
        assert!(StagePointerState::exceeds_drag_threshold(&active, 112.0, 100.0, [56.0, 50.0]));
    }

    #[test]
    fn pending_launch_auth_completion_reconnects_in_place_and_cancels_cleanly() {
        let opts = LaunchOptions {
            headless_gpu: true,
            game_window: true,
            ..Default::default()
        };
        let mut app = DmrunApp::new(opts).expect("init app");
        app.config = AppConfig::default();
        app.screen = AppScreen::Launcher;

        // 1. Setting PendingLaunch with in_place=true and completing AuthDone connects IN-PLACE.
        app.pending_launch = Some(PendingLaunch {
            address: "http://127.0.0.1:19876/".into(),
            http_base: "http://127.0.0.1:19876".into(),
            player_name: Some("Tester".into()),
            title: Some("Local Test Station".into()),
            in_place: true,
        });
        app.web_launcher
            .bg_tx
            .send(WebLauncherBgMsg::AuthDone {
                address: "http://127.0.0.1:19876".into(),
                result: Ok(("Alice".into(), "tok-123".into())),
            })
            .expect("send AuthDone");
        app.poll_web_launcher_bg();

        assert!(
            app.pending_launch.is_none(),
            "matching AuthDone must consume pending_launch"
        );
        assert_eq!(app.screen, AppScreen::Workspace, "in_place pending launch must enter Workspace directly");
        assert_eq!(
            app.active_endpoint.as_ref().map(|e| e.http_base.as_str()),
            Some("http://127.0.0.1:19876/")
        );
        assert_eq!(app.config.player_name, "Alice");
        assert_eq!(
            app.config
                .session_tokens
                .get("http://127.0.0.1:19876/")
                .map(String::as_str),
            Some("tok-123")
        );
        app.disconnect();

        // 2. HubPassportExchanged also resumes a matching in_place PendingLaunch.
        app.pending_launch = Some(PendingLaunch {
            address: "http://127.0.0.1:19877".into(),
            http_base: "http://127.0.0.1:19877/".into(),
            player_name: None,
            title: Some("Passport Station".into()),
            in_place: true,
        });
        app.web_launcher
            .bg_tx
            .send(WebLauncherBgMsg::HubPassportExchanged {
                address: "http://127.0.0.1:19877".into(),
                result: Ok(("Bob".into(), "passport-sess-456".into())),
            })
            .expect("send HubPassportExchanged");
        app.poll_web_launcher_bg();

        assert!(app.pending_launch.is_none());
        assert_eq!(app.screen, AppScreen::Workspace);
        assert_eq!(
            app.active_endpoint.as_ref().map(|e| e.http_base.as_str()),
            Some("http://127.0.0.1:19877/")
        );
        app.disconnect();

        // 3. Closing auth modal or cancelling SSO clears pending_launch.
        app.pending_launch = Some(PendingLaunch {
            address: "https://station.example.org".into(),
            http_base: "https://station.example.org".into(),
            player_name: None,
            title: None,
            in_place: false,
        });
        assert!(app.handle_launcher_native_action("launcher_close_auth_modal", &serde_json::json!({})));
        assert!(app.pending_launch.is_none());

        app.pending_launch = Some(PendingLaunch {
            address: "https://station.example.org".into(),
            http_base: "https://station.example.org".into(),
            player_name: None,
            title: None,
            in_place: false,
        });
        assert!(app.handle_launcher_native_action("launcher_cancel_sso", &serde_json::json!({})));
        assert!(app.pending_launch.is_none());
    }

    #[test]
    fn launch_preflight_caches_auth_config_and_prompts_login_with_pending_launch() {
        let opts = LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        };
        let mut app = DmrunApp::new(opts).expect("init app");
        app.config = AppConfig::default();

        // Simulate LaunchPreflight returning email auth config for an unprobed server.
        let mut auth_cfg = AuthConfig::default();
        auth_cfg.mode = "email".into();
        auth_cfg.allow_guest = false;
        app.web_launcher
            .bg_tx
            .send(WebLauncherBgMsg::LaunchPreflight {
                address: "https://auth.station.example".into(),
                http_base: "https://auth.station.example/".into(),
                player_name: None,
                title: Some("Auth Station".into()),
                auth_config: Some(auth_cfg),
                reachable: true,
            })
            .expect("send LaunchPreflight");
        app.poll_web_launcher_bg();

        assert!(
            app.lookup_server_probe("https://auth.station.example", "https://auth.station.example/")
                .and_then(|p| p.auth_config.as_ref())
                .is_some_and(|a| a.mode == "email"),
            "LaunchPreflight must cache auth_config in web_launcher.probes"
        );
        let pending = app
            .pending_launch
            .as_ref()
            .expect("auth-required server must set pending_launch instead of spawning duplicate window");
        assert_eq!(pending.http_base, "https://auth.station.example/");
        assert!(!pending.in_place);
    }

    #[test]
    fn resolve_studio_workspace_never_falls_back_to_home_dir() {
        let opts = LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        };
        let mut app = DmrunApp::new(opts).expect("init app");
        app.config = AppConfig::default();
        app.config.studio_workspace.clear();
        app.web_launcher.detected_workspaces.clear();

        let resolved = app.resolve_studio_workspace("");
        assert!(!resolved.is_empty());
        if let Some(home) = dirs::home_dir() {
            assert_ne!(
                PathBuf::from(&resolved),
                home,
                "Studio workspace fallback must never resolve to dirs::home_dir()"
            );
        }

        // Explicit PathPicked updates studio_workspace and records pickedPath seq.
        let tmp_ws = std::env::temp_dir().join(format!("dmrun-picked-ws-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp_ws);
        app.web_launcher
            .bg_tx
            .send(WebLauncherBgMsg::PathPicked {
                target: "studio_workspace".into(),
                port: None,
                lenient: true,
                result: Ok(Some(tmp_ws.clone())),
            })
            .expect("send PathPicked");
        app.poll_web_launcher_bg();

        assert_eq!(app.config.studio_workspace, tmp_ws.display().to_string());
        assert_eq!(
            app.web_launcher.last_picked_path.as_ref().map(|(t, p, _)| (t.as_str(), p.as_str())),
            Some(("studio_workspace", tmp_ws.to_str().unwrap()))
        );
        let _ = std::fs::remove_dir_all(&tmp_ws);
    }

    #[test]
    fn plan_b_sibling_station_auto_reuses_sso_domain_and_domain_logout_clears_stations() {
        let mut app = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            ..LaunchOptions::default()
        })
        .expect("DmrunApp::new");
        app.config = AppConfig::default();

        let s1 = "https://play.community.example/s1/";
        let s2 = "https://play.community.example/s2/";
        let shared_sso = crate::protocol::http::AuthSsoConfig {
            enabled: true,
            provider_id: Some("community-portal".into()),
            domain: Some("https://sso.community.example".into()),
            entry_url: "auth/sso/feedback".into(),
            login_url: "https://sso.community.example/login".into(),
            label: "社区通行证".into(),
            label_en: Some("Community Portal".into()),
        };
        let make_probe = |sso: crate::protocol::http::AuthSsoConfig| WebServerProbe {
            online: true,
            rtt_ms: Some(15.0),
            error: None,
            status: None,
            auth_config: Some(AuthConfig {
                mode: "email".into(),
                allow_guest: false,
                sso: Some(sso),
                ..AuthConfig::default()
            }),
            byond: None,
        };
        app.web_launcher.probes.insert(s1.into(), make_probe(shared_sso.clone()));
        app.web_launcher.probes.insert(s2.into(), make_probe(shared_sso));

        // Seed Plan B SSO domain session recorded after signing into s1.
        let (domain_key, _, _, _) = app
            .resolve_sso_domain_for_server(s1, s1, "")
            .expect("resolve s1 domain");
        app.config
            .session_tokens
            .insert(s1.into(), "tok-s1-valid".into());
        app.config.sso_domain_sessions.insert(
            domain_key.clone(),
            SsoDomainSession {
                domain_key: domain_key.clone(),
                provider_id: "community-portal".into(),
                label: "社区通行证".into(),
                label_en: Some("Community Portal".into()),
                key: "CaptPilot".into(),
                ckey: "captpilot".into(),
                last_verified_at: now_unix_secs(),
                stations: vec![normalize_http_base_key(s1)],
            },
        );

        // Clicking sibling station s2 (no cached session yet) must auto-reuse the SSO domain
        // and immediately launch DesktopSsoListener + set PendingLaunch!
        app.launch_game_with_hub_passport_inner(s2, None, None, Some("Station 2"), false);
        assert!(
            app.pending_launch
                .as_ref()
                .is_some_and(|p| p.http_base == s2),
            "Plan B auto-reuse must set PendingLaunch for sibling station s2"
        );
        assert!(
            app.web_launcher
                .sso
                .as_ref()
                .is_some_and(|(addr, _, _)| addr == s2),
            "Plan B auto-reuse must immediately start DesktopSsoListener for s2"
        );

        // Domain logout must clear both the domain entry and all station tokens in that domain.
        app.handle_launcher_native_action(
            "launcher_logout_sso",
            &serde_json::json!({ "domainKey": domain_key }),
        );
        assert!(app.config.sso_domain_sessions.is_empty());
        assert!(!app.config.session_tokens.contains_key(s1));
    }

    #[test]
    fn plan_a_silent_passport_reauth_recovers_or_falls_back_to_in_place_login() {
        let mut app = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            game_window: true,
            ..LaunchOptions::default()
        })
        .expect("DmrunApp::new");
        app.config = AppConfig::default();

        let ep = match parse_address("https://station.example.org/").unwrap() {
            ParsedAddress::Dmrun(ep) => ep,
            _ => unreachable!(),
        };
        // Failed silent reauth must fall back cleanly to PendingLaunch { in_place: true }.
        let _ = app.web_launcher.bg_tx.send(WebLauncherBgMsg::PassportSilentReauth {
            ep: ep.clone(),
            address: ep.http_base.clone(),
            player_name: Some("Pilot".into()),
            title: Some("Test Station".into()),
            friendly_err: "Session expired".into(),
            result: Err("invalid_passport".into()),
        });
        app.poll_web_launcher_bg();
        let pending = app
            .pending_launch
            .as_ref()
            .expect("failed silent reauth must set PendingLaunch");
        assert!(pending.in_place);
        assert_eq!(pending.http_base, ep.http_base);
    }

    #[test]
    fn loopback_live_mapping_http_connects_in_legacy_mode_without_sso_or_stale_tokens() {
        assert!(is_loopback_http_url("http://127.0.0.1:18380"));
        assert!(is_loopback_http_url("http://127.0.0.1:18380/"));
        assert!(is_loopback_http_url("http://localhost:18380"));
        assert!(is_loopback_http_url("http://[::1]:18380"));
        assert!(!is_loopback_http_url("https://127.0.0.1:18380"));
        assert!(!is_loopback_http_url("http://127.0.0.1.evil.example:18380"));
        assert!(!is_loopback_http_url("http://192.168.1.5:18380"));
        assert!(!is_loopback_http_url("http://user:pass@127.0.0.1:18380"));

        let ep = match parse_address("http://127.0.0.1:18380").unwrap() {
            ParsedAddress::Dmrun(ep) => ep,
            _ => unreachable!(),
        };
        let mut cfg = AppConfig::default();
        cfg.session_tokens
            .insert(ep.http_base.clone(), "stale-loopback-tok".into());

        // Spawned `--game-window` without `--session-stdin` for loopback HTTP must ignore stale
        // session tokens so legacy `--key Mapper` connects without `session_expired` bounce.
        let gw_legacy = LaunchOptions {
            game_window: true,
            session_stdin: false,
            ..LaunchOptions::default()
        };
        assert_eq!(
            resolve_initial_session_token(&gw_legacy, &ep, None, &cfg),
            None
        );
        // Explicit stdin token (auth-enabled local server) is always honored.
        assert_eq!(
            resolve_initial_session_token(&gw_legacy, &ep, Some("fresh-tok"), &cfg).as_deref(),
            Some("fresh-tok")
        );
        // Remote HTTPS endpoints still use cached session tokens.
        let remote_ep = match parse_address("https://station.example.org/").unwrap() {
            ParsedAddress::Dmrun(ep) => ep,
            _ => unreachable!(),
        };
        cfg.session_tokens
            .insert(remote_ep.http_base.clone(), "remote-tok".into());
        assert_eq!(
            resolve_initial_session_token(&gw_legacy, &remote_ep, None, &cfg).as_deref(),
            Some("remote-tok")
        );

        let args = build_game_window_args(
            "http://127.0.0.1:18380",
            "DMRun Live Mapping",
            "Mapper",
            &LaunchOptions::default(),
            false,
        );
        assert_eq!(
            args,
            vec![
                "--game-window",
                "--connect",
                "http://127.0.0.1:18380",
                "--title",
                "DMRun Live Mapping",
                "--key",
                "Mapper",
            ]
        );
        assert!(!args.iter().any(|a| a == "--session-stdin"));
    }
}
