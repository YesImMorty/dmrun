#[cfg(test)]
use crate::render::MapScalingMode;
use crate::audio::{AudioEngine, AudioHost, BackgroundAudio};
use crate::cache_paths::ResolvedServerCachePaths;
use crate::config::{
    AppConfig, FavoriteServer, SsoDomainSession, SsoProviderConfig, canonical_sso_domain_key,
    decode_hub_passport_summary, default_directory_mirrors, effective_max_fps,
};
use crate::native_webview::{
    NativeWebViewBackend, NativeWebViewConfig, NativeWebViewEvent, NativeWebViewHost,
    OsPointerState, PopoutWindowCommand, WebViewModifierKeys, WebViewMouseButton,
    WebViewMouseEventKind, WindowResizeEdge, apply_frameless_chrome_themed,
    apply_fullscreen_chrome, default_user_data_dir, hit_test_resize_edge,
    prepare_window_for_fullscreen, reconcile_pointer_mods_with_os, scroll_delta_to_wheel_units,
    start_native_window_drag, start_native_window_resize, system_cursor_id_to_winit,
};
use crate::protocol::desktop_sso::DesktopSsoListener;
use crate::protocol::http::{
    HubAuthConfig, HubByondPollResult, HubByondStartResult, HubExternalPollResult,
    HubEmailOtpResult, HubExternalProvider, HubExternalStartResult, HubPassportResult,
    derive_hub_api_origins,
};
use crate::protocol::{
    App, AtomRow, AuthConfig, ByondAccountPublicStatus, ByondAccountStdin, ByondStatusProbe,
    ClientPacket, DecodedView, DirectoryMirrorEntry, DirectoryResponse, DirectoryServerEntry,
    FlickMsg, HttpClient, LocalIdentity, ParsedAddress, ServerEndpoint, ServerStatus, SessionEvent,
    StoredByondAccount, ViewportMetrics, WsConnectOptions, WsHandle,
    default_byond_ad_cooldown_path, delete_default_byond_account, fetch_directory_with_fallback,
    load_default_byond_account, normalize_directory_mirror_url,
    now_unix_ms, parse_address, probe_byond_status, register_loopback_bridge_token,
    save_default_byond_account, spawn_session_with_binary_opt_in,
    unregister_loopback_bridge_token,
};
use crate::render::settings::{AntiAliasingExt, MapScalingExt, gpu_name, sanitize_gpu_preference};
use crate::render::pipeline::GpuMemoryTier;
use crate::render::{
    DISCRETE_GPU_MAX_OUTPUT_DIM, GpuBackendInfo, GpuContext, GpuRecoveryAction, GpuRecoveryState,
    GraphicsPreset, IGPU_MAX_OUTPUT_DIM, MegaAtlasStats, OccluderRect2D, ParticleEmitterDesc,
    PlaneSpec, PointLight2D, RenderGraphStats, RenderTelemetry, SceneExtras, ScenePace,
    ScenePaceAction, WgpuCompositor,
};
use crate::scene::assets::{DEFAULT_ASSET_RAM_BYTES, LOW_VRAM_ASSET_RAM_BYTES};
use crate::scene::camera::HitTestCache;
use crate::scene::{
    AssetManager, CameraFollow, DecodedSpriteSheet, DmiMetadata, DmiState, DpiScale, LogicalVec2,
    TILE_LOGICAL, ViewportConfig, compute_stage_present_rect,
};
use crate::studio_bridge::{
    DetectedWorkspace, StudioAvailability, StudioBridge, StudioInstanceSummary,
    WorkspaceAssetCounts, build_studio_view_url, default_studio_workspace_dir,
    detect_local_workspaces, discover_dmrun_binary, discover_starter_workspace,
    discover_vscode_extension_path, normalize_studio_url_and_token, pick_native_path,
    probe_studio_availability, probe_studio_instances, scan_workspace_assets, studio_window_title,
};
use crate::ui::launcher::NavSection;
use crate::ui::{
    CacheSettingsView, LauncherAction, LauncherState, Palette, SettingsDrawerState, ToastSeverity,
    ToastStack, UiLocale, WorkspaceAction, WorkspaceState, localize_auth_error,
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
use std::path::{Path, PathBuf};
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

static PROCESS_START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// Record the process start instant as early as possible (in `main()`) so startup
/// milestone logs measure true end-to-end wall-clock startup latency.
pub fn mark_process_start() {
    let _ = PROCESS_START.set(Instant::now());
}

/// Lightweight cross-thread wakeup signal sent via `EventLoopProxy<AppWakeup>` when
/// interactive UI bridge events (`MapKey`, `MapPointer`, `StageFocus`), actionable
/// server `SessionEvent`s (`View`, etc.), or Launcher background tasks (`WebLauncherBgMsg`)
/// arrive, eliminating the 8–500 ms idle polling delay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppWakeup {
    UiBridge,
    SessionView,
    LauncherBg,
    CompositorReady,
}

/// Returns `true` for unresolved IME/dead key labels (`""`, `"Process"`, `"Unidentified"`, `"Dead"`)
/// that must never be forwarded into game macros or movement state.
#[inline]
pub(crate) fn is_unresolved_map_key(byond_key: &str) -> bool {
    let trimmed = byond_key.trim();
    trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("Process")
        || trimmed.eq_ignore_ascii_case("Unidentified")
        || trimmed.eq_ignore_ascii_case("Dead")
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct SessionStdinPayload {
    #[serde(default)]
    session_token: Option<String>,
    #[serde(default)]
    player_name: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    byond_account: Option<ByondAccountStdin>,
}

impl std::fmt::Debug for SessionStdinPayload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionStdinPayload")
            .field(
                "session_token",
                &self.session_token.as_ref().map(|_| "<redacted>"),
            )
            .field("player_name", &self.player_name)
            .field("title", &self.title)
            .field("byond_account", &self.byond_account)
            .finish()
    }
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
            let banners = st.resolved_banner_urls();
            obj["name"] = serde_json::json!(st.name);
            obj["players"] = serde_json::json!(st.players);
            obj["tagline"] = serde_json::json!(st.tagline);
            obj["bannerUrl"] = serde_json::json!(banners.first().or(st.banner_url.as_ref()));
            if banners.len() > 1 {
                obj["bannerUrls"] = serde_json::json!(banners);
            }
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

pub(crate) fn build_replay_window_args(
    path: &str,
    asset_base_url: Option<&str>,
    launch_opts: &LaunchOptions,
) -> Vec<String> {
    let mut args = vec![
        "--game-window".to_string(),
        "--replay".to_string(),
        path.to_string(),
    ];
    if let Some(base) = asset_base_url.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--replay-assets".to_string());
        args.push(base.to_string());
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
    if launch_opts.legacy_winit {
        args.push("--legacy-winit".to_string());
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
    ByondHubDirectory {
        request: u64,
        result: Result<crate::protocol::directory::ByondHubDirectoryFetch, String>,
    },
    PresetsRefreshed(Box<crate::config::LauncherPresets>),
    ByondAccountLoginDone {
        result: Result<StoredByondAccount, String>,
    },
    ByondAccountMemberRefreshed {
        ckey: String,
        result: Result<bool, String>,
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
        defines: Vec<String>,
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
    HubEmailOtpDone {
        target_address: String,
        result: Result<HubEmailOtpResult, String>,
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
    StudioEnvProbed {
        availability: StudioAvailability,
        vscode_ext_path: Option<String>,
    },
    LocalDirScanned {
        seq: u64,
        dir: PathBuf,
        result: Result<Vec<(String, String, bool)>, String>,
    },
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
    CacheSizeComputed {
        seq: u64,
        bytes: u64,
    },
}

#[derive(Default)]
struct ProbeSlot {
    request: u64,
    last_address: Option<String>,
    in_flight: bool,
}

#[derive(Debug, Clone)]
struct HubSetupPendingState {
    setup_token: String,
    email: String,
    has_password: bool,
    hub_origin: String,
    target_address: String,
}

#[derive(Clone)]
struct LauncherBgSender {
    tx: std::sync::mpsc::Sender<WebLauncherBgMsg>,
    wake_cb: Arc<parking_lot::RwLock<Option<Arc<dyn Fn() + Send + Sync>>>>,
}

impl LauncherBgSender {
    fn new(tx: std::sync::mpsc::Sender<WebLauncherBgMsg>) -> Self {
        Self {
            tx,
            wake_cb: Arc::new(parking_lot::RwLock::new(None)),
        }
    }

    fn set_wake_callback(&self, cb: Option<Arc<dyn Fn() + Send + Sync>>) {
        *self.wake_cb.write() = cb;
    }

    fn wake(&self) {
        if let Some(cb) = self.wake_cb.read().as_ref() {
            cb();
        }
    }

    fn send(
        &self,
        msg: WebLauncherBgMsg,
    ) -> Result<(), std::sync::mpsc::SendError<WebLauncherBgMsg>> {
        let res = self.tx.send(msg);
        if res.is_ok() {
            self.wake();
        }
        res
    }
}

struct WebLauncherState {
    directory_request: u64,
    directory_servers: Vec<DirectoryServerEntry>,
    directory_active_mirror: Option<String>,
    discovered_mirrors: Vec<DirectoryMirrorEntry>,
    directory_loading: bool,
    directory_error: Option<String>,
    directory_adult_filtered: bool,
    presets_refresh_started: bool,
    byond_hub_request: u64,
    byond_hub_servers: Vec<DirectoryServerEntry>,
    byond_hub_loading: bool,
    byond_hub_error: Option<String>,
    byond_hub_adult_filtered: bool,
    byond_account: Option<StoredByondAccount>,
    probe_slots: HashMap<String, ProbeSlot>,
    probes: HashMap<String, WebServerProbe>,
    sso: Option<(String, String, DesktopSsoListener)>,
    hub_setup_pending: Option<HubSetupPendingState>,
    hub_byond_pending: Option<HubByondPendingState>,
    hub_byond_starting_cancel: Option<Arc<AtomicBool>>,
    hub_external_providers: Vec<HubExternalProvider>,
    hub_external_pending: Option<HubExternalPendingState>,
    hub_external_starting_cancel: Option<Arc<AtomicBool>>,
    local_identity: Option<Arc<LocalIdentity>>,
    local_dir: PathBuf,
    local_dir_scan_seq: u64,
    local_entries: Vec<(String, String, bool)>,
    local_error: Option<String>,
    running_dme: Option<RunningLocalDme>,
    detected_workspaces: Vec<DetectedWorkspace>,
    workspace_assets: WorkspaceAssetCounts,
    studio_availability: Option<StudioAvailability>,
    vscode_ext_path: Option<Option<String>>,
    studio_env_probe_in_flight: bool,
    studio_remote_mode: bool,
    studio_fleet_loading: bool,
    studio_fleet_error: Option<String>,
    studio_instances: Vec<StudioInstanceSummary>,
    last_picked_path: Option<(String, String, u64)>,
    picked_path_seq: u64,
    bg_tx: LauncherBgSender,
    bg_rx: std::sync::mpsc::Receiver<WebLauncherBgMsg>,
    last_state_push_at: Option<Instant>,
    pending_probe_flush_at: Option<Instant>,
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
        slot.in_flight = true;
        slot.request
    }

    fn finish_probe(&mut self, address: String, request: u64, probe: WebServerProbe) {
        let Some(slot) = self.probe_slots.get_mut(&Self::probe_key(&address)) else {
            return;
        };
        if slot.request != request {
            return;
        }
        slot.in_flight = false;
        if let Some(previous) = slot.last_address.replace(address.clone()) {
            self.probes.remove(&previous);
        }
        self.probes.insert(address, probe);
        self.dirty = true;
    }

    fn has_in_flight_probes(&self) -> bool {
        self.probe_slots.values().any(|s| s.in_flight)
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
                self.directory_adult_filtered = resp.adult_filtered;
                self.directory_error = None;
            }
            Err(error) => self.directory_error = Some(error),
        }
    }

    fn directory_servers_json(&self, hide_adult: bool) -> Vec<serde_json::Value> {
        self.directory_servers
            .iter()
            .chain(self.byond_hub_servers.iter())
            .filter(|s| !hide_adult || !crate::protocol::directory::is_adult_directory_entry(s))
            .map(|s| {
                let banners = s.resolved_banner_urls();
                let mut obj = serde_json::json!({
                    "id": s.id,
                    "name": s.name,
                    "address": s.address,
                    "webUrl": s.web_url,
                    "tagline": s.tagline,
                    "bannerUrl": banners.first().or(s.banner_url.as_ref()),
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
                });
                if banners.len() > 1 {
                    obj["bannerUrls"] = serde_json::json!(banners);
                }
                if let Some(src) = s.source.as_deref() {
                    obj["source"] = serde_json::json!(src);
                }
                if let Some(desc) = s.description.as_deref() {
                    obj["description"] = serde_json::json!(desc);
                }
                if let Some(st) = s.status_text.as_deref() {
                    obj["statusText"] = serde_json::json!(st);
                }
                if let Some(g) = s.guests {
                    obj["guests"] = serde_json::json!(g);
                }
                if let Some(wid) = s.world_id.as_deref() {
                    obj["worldId"] = serde_json::json!(wid);
                }
                if let Some(hp) = s.hub_path.as_deref() {
                    obj["hubPath"] = serde_json::json!(hp);
                }
                obj
            })
            .collect()
    }

    fn new() -> Self {
        let (raw_bg_tx, bg_rx) = std::sync::mpsc::channel();
        let bg_tx = LauncherBgSender::new(raw_bg_tx);
        let local_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        Self {
            directory_request: 0,
            directory_servers: Vec::new(),
            directory_active_mirror: None,
            discovered_mirrors: Vec::new(),
            directory_loading: false,
            directory_error: None,
            directory_adult_filtered: false,
            presets_refresh_started: false,
            byond_hub_request: 0,
            byond_hub_servers: Vec::new(),
            byond_hub_loading: false,
            byond_hub_error: None,
            byond_hub_adult_filtered: false,
            byond_account: None,
            probe_slots: HashMap::new(),
            probes: HashMap::new(),
            sso: None,
            hub_setup_pending: None,
            hub_byond_pending: None,
            hub_byond_starting_cancel: None,
            hub_external_providers: Vec::new(),
            hub_external_pending: None,
            hub_external_starting_cancel: None,
            local_identity: None,
            local_dir,
            local_dir_scan_seq: 0,
            local_entries: Vec::new(),
            local_error: None,
            running_dme: None,
            detected_workspaces: Vec::new(),
            workspace_assets: WorkspaceAssetCounts::default(),
            studio_availability: None,
            vscode_ext_path: None,
            studio_env_probe_in_flight: false,
            studio_remote_mode: false,
            studio_fleet_loading: false,
            studio_fleet_error: None,
            studio_instances: Vec::new(),
            last_picked_path: None,
            picked_path_seq: 0,
            bg_tx,
            bg_rx,
            last_state_push_at: None,
            pending_probe_flush_at: None,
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
        self.local_dir_scan_seq = self.local_dir_scan_seq.wrapping_add(1);
        self.local_dir = dir.clone();
        match scan_dir_entries(&dir) {
            Ok(rows) => {
                self.local_entries = rows;
                self.local_error = None;
            }
            Err(e) => {
                self.local_entries.clear();
                self.local_error = Some(e);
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

/// Directory listing helper shared by synchronous `WebLauncherState::scan_dir` and
/// non-blocking `DmrunApp::scan_local_dir_async`.
pub(super) fn scan_dir_entries(dir: &Path) -> Result<Vec<(String, String, bool)>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| e.to_string())?;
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
    rows.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
    });
    Ok(rows)
}

/// Coalesce bursty `ServerProbe` UI pushes while probes stream in (~100 ms), while flushing
/// immediately on user-initiated actions or as soon as all in-flight probes finish.
pub(super) const LAUNCHER_PROBE_PUSH_DEBOUNCE: Duration = Duration::from_millis(100);

/// Minimum interval between `about_to_wait` WebView2 `SendMouseInput(Move)` flushes (250 Hz),
/// preventing 1 kHz gaming mice from flooding synchronous COM IPC while clicks/wheel/leave
/// still flush immediately.
const WEBVIEW_MOVE_FLUSH_INTERVAL: Duration = Duration::from_millis(4);

static CACHE_DELETE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn stage_dir_for_async_delete(dir: &Path) -> Option<PathBuf> {
    if !dir.exists() {
        return None;
    }
    let parent = dir.parent()?;
    let name = dir.file_name()?.to_string_lossy();
    let seq = CACHE_DELETE_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let staged = parent.join(format!("{name}.deleting.{pid}.{seq}"));
    if std::fs::rename(dir, &staged).is_ok() {
        Some(staged)
    } else {
        None
    }
}

fn app_contains_vis_id(app: &App, hit_id: u64, depth: u8) -> bool {
    if app.vi == Some(hit_id) {
        return true;
    }
    if depth >= 8 {
        return false;
    }
    app.o
        .as_deref()
        .is_some_and(|list| list.iter().any(|c| app_contains_vis_id(c, hit_id, depth + 1)))
        || app
            .u
            .as_deref()
            .is_some_and(|list| list.iter().any(|c| app_contains_vis_id(c, hit_id, depth + 1)))
}

#[allow(clippy::too_many_arguments)]
fn build_drag_ghost_ops_for_hit(
    view: &DecodedView,
    map_format: Option<i32>,
    camera: &CameraFollow,
    anim: &crate::scene::AnimationState,
    anim_wt: f64,
    now_s: f64,
    now_ms: f64,
    hit_id: u64,
    hit_screen: bool,
) -> Vec<crate::scene::DrawOp> {
    use crate::scene::flatten::{
        FlattenAnimCtx, PLANE_MASTER, PlaneHitMode, compute_plane_hit_modes,
        flatten_atom_animated, flatten_atom_with_side_map_glide, is_secondary_map_screen_loc,
        parse_screen_positions,
    };
    use crate::scene::layer::{SIDE_MAP, infer_side_map, order_grouped_ops};

    let anim_ctx = FlattenAnimCtx {
        world_time: anim_wt,
        now_sec: now_s,
        anim,
    };
    let mut ops = Vec::with_capacity(16);
    let mut maptext = Vec::new();
    let mut seq: u64 = 1;

    if hit_screen {
        let cols = 2 * view.rx.max(1) + 1;
        let rows = 2 * view.ry.max(1) + 1;
        for scr in &view.screen {
            if is_secondary_map_screen_loc(&scr.screen_loc) {
                continue;
            }
            if (scr.app.f.unwrap_or(0) & PLANE_MASTER) != 0 {
                continue;
            }
            if scr.id != hit_id && !app_contains_vis_id(&scr.app, hit_id, 0) {
                continue;
            }
            let positions = parse_screen_positions(&scr.screen_loc, cols, rows);
            for abs in positions {
                let fake_atom = AtomRow {
                    id: scr.id,
                    x: 0,
                    y: 0,
                    rank: 2,
                    name: scr.name.clone(),
                    app: Arc::clone(&scr.app),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                    pose: None,
                };
                flatten_atom_animated(
                    &fake_atom,
                    &mut ops,
                    &mut maptext,
                    &mut seq,
                    Some(abs),
                    Some(anim_ctx),
                );
            }
        }
    } else {
        let side_map = map_format.map_or_else(|| infer_side_map(view), |mf| mf == SIDE_MAP);
        let has_glides = side_map && camera.has_active_glides(now_ms);
        for atom in &view.atoms {
            if atom.id != hit_id
                && atom.loc != Some(hit_id)
                && !app_contains_vis_id(&atom.app, hit_id, 0)
            {
                continue;
            }
            let glide_y = if has_glides {
                camera.atom_offset(atom.id, now_ms)[1]
            } else {
                0.0
            };
            flatten_atom_with_side_map_glide(
                atom,
                &mut ops,
                &mut maptext,
                &mut seq,
                None,
                Some(anim_ctx),
                side_map,
                glide_y,
            );
        }
    }

    if ops.is_empty() {
        return ops;
    }
    let plane_modes = compute_plane_hit_modes(view, Some(anim_ctx));
    if !plane_modes.is_empty() {
        for op in &mut ops {
            if let Some(&mode) = plane_modes.get(&op.plane) {
                match mode {
                    PlaneHitMode::Transparent => op.mouse_opacity = 0,
                    PlaneHitMode::OpaqueBoxOnly => {
                        if op.mouse_opacity == 1 {
                            op.mouse_opacity = 0;
                        }
                    }
                    PlaneHitMode::Clickable => {}
                }
            }
        }
    }
    order_grouped_ops(ops)
}

mod cli;
pub use cli::{
    CliCommand, DEFAULT_HEADLESS_FPS, LaunchOptions, advance_headless_frame_deadline,
    compute_headless_frame_interval, parse_studio_deep_link, resolve_headless_fps,
};
mod launcher_actions;
mod replays;
mod launcher_service;
mod launcher_session;
mod settings_bridge;
mod inspector;
#[cfg(all(target_os="linux",feature="webview"))]
mod linux_gtk;
#[cfg(all(target_os="linux",feature="webview"))]
mod linux_wayland_render;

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

mod stage_input;
pub use stage_input::{
    HoverCursorSample, HoverOutcome, HoverPick, MAP_HOVER_COALESCE_INTERVAL, MAP_HOVER_COALESCE_MS,
    MapHover,
};
use stage_input::{ActiveStageButton, StagePointerState, StageRectInfo};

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
///   `GraphicsPreset::Performance` and `GpuMemoryTier::Low` when `resolution_scale <= 1.0`,
///   letting `fs_present_stage` upscale ONCE to the physical swapchain.
/// - Renders `GraphicsPreset::Original` and `GraphicsPreset::Ultra` at `<= 2.0×` logical on
///   Standard/High GPUs (matching the Web client's `Original` `motionDensity` so fractional
///   sprite transforms such as character `body_size` keep uniform pixel steps under nearest
///   sampling), and caps `Balanced`/`High` at `<= 1.5×` logical (`<= 960px` on 19×15), never
///   supersampling above the stage presentation size.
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
        (GraphicsPreset::Performance, _) | (_, GpuMemoryTier::Low) => 1.0,
        (GraphicsPreset::High | GraphicsPreset::Custom, _) => 1.5_f32.min(stage_mult),
        (GraphicsPreset::Original | GraphicsPreset::Ultra, _) => 2.0_f32.min(stage_mult),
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

/// Skip GPU rendering on Linux GTK when the compositor's frame clock has previously ticked
/// (`saw_vsync`) and has now paused (`!from_vsync`) while the window is unfocused (e.g. on an
/// inactive Wayland workspace, occluded, or minimized). Network, chat, audio, and replay capture
/// still run on the fallback timer with 0% GPU usage until the compositor resumes frame callbacks.
#[cfg_attr(not(all(target_os = "linux", feature = "webview")), allow(dead_code))]
pub(crate) fn should_skip_occluded_linux_gtk_render(
    saw_vsync: bool,
    from_vsync: bool,
    window_focused: bool,
) -> bool {
    saw_vsync && !from_vsync && !window_focused
}

/// Choose the GPU->CPU readback resolution for Linux GTK Cairo presentation.
///
/// When pixel-art AA, CAS sharpening, and blur zoom are all off, `fs_present_stage` is a pure
/// nearest-neighbor copy; reading back at the logical/offscreen `target_dims` (e.g. `480x480`)
/// and letting Cairo scale with `Filter::Nearest` produces identical pixels with ~10x less GPU
/// fillrate, PCIe/RAM readback, and CPU memcpy bandwidth on high-DPI / 165 Hz displays.
#[cfg_attr(not(all(target_os = "linux", feature = "webview")), allow(dead_code))]
pub(crate) fn compute_linux_gtk_present_size(
    stage_phys: Option<[u32; 2]>,
    target_dims: [u32; 2],
    settings: &crate::render::RenderSettings,
    zoom_mode: crate::scene::ZoomMode,
) -> [u32; 2] {
    let needs_display_res = settings.anti_aliasing.enabled()
        || settings.sharpening > 0.0
        || zoom_mode == crate::scene::ZoomMode::Blur;
    if needs_display_res {
        stage_phys.unwrap_or(target_dims)
    } else {
        target_dims
    }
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

/// Settle window before committing a heavy GPU swapchain reallocation (`surface.configure`)
/// during continuous window resizing (Wayland WM resize animations / Win32 drag-resize).
///
/// While resizing, hardware compositor scaling (`wp_viewport` on Wayland, `IDCompositionScaleTransform`
/// on Windows DirectComposition) stretches the existing swapchain seamlessly at full FPS with
/// ZERO `VkSwapchainKHR` / `IDXGISwapChain3::ResizeBuffers` `wait_for_idle` stalls, then executes
/// a single crisp native-resolution `surface.configure` once the resize settles.
pub(crate) const SWAPCHAIN_RESIZE_SETTLE: Duration = Duration::from_millis(100);

#[derive(Debug, Default, Clone)]
pub(crate) struct SwapchainResizeDebouncer {
    pending: Option<(u32, u32)>,
    last_change: Option<Instant>,
}

impl SwapchainResizeDebouncer {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn request(&mut self, current: (u32, u32), target: (u32, u32), now: Instant) {
        let tgt = (target.0.max(1), target.1.max(1));
        if tgt == current {
            self.clear();
            return;
        }
        if self.pending != Some(tgt) {
            self.pending = Some(tgt);
            self.last_change = Some(now);
        }
    }

    pub(crate) fn take_ready(&mut self, current: (u32, u32), now: Instant) -> Option<(u32, u32)> {
        let target = self.pending?;
        if target == current {
            self.clear();
            return None;
        }
        if self
            .last_change
            .is_none_or(|t| now.saturating_duration_since(t) >= SWAPCHAIN_RESIZE_SETTLE)
        {
            self.clear();
            Some(target)
        } else {
            None
        }
    }

    #[inline]
    pub(crate) fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    #[inline]
    pub(crate) fn remaining(&self, now: Instant) -> Option<Duration> {
        let _ = self.pending?;
        let since = self
            .last_change
            .map_or(SWAPCHAIN_RESIZE_SETTLE, |t| now.saturating_duration_since(t));
        Some(SWAPCHAIN_RESIZE_SETTLE.saturating_sub(since))
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.pending = None;
        self.last_change = None;
    }
}

/// Map a live window-physical `#stage` rectangle `[x, y, w, h]` into swapchain buffer coordinates
/// while the compositor is hardware-scaling an older swapchain `(surf_w, surf_h)` onto the live
/// client window `(win_w, win_h)`. Identity when `surf == win`.
#[inline]
pub(crate) fn scale_stage_rect_for_swapchain(
    stage_win_phys: [u32; 4],
    win_phys: (u32, u32),
    surf_phys: (u32, u32),
) -> [u32; 4] {
    let sw = surf_phys.0.max(1);
    let sh = surf_phys.1.max(1);
    let ww = win_phys.0.max(1);
    let wh = win_phys.1.max(1);
    if sw == ww && sh == wh {
        let x = stage_win_phys[0].min(sw.saturating_sub(1));
        let y = stage_win_phys[1].min(sh.saturating_sub(1));
        let w = stage_win_phys[2].max(1).min(sw.saturating_sub(x).max(1));
        let h = stage_win_phys[3].max(1).min(sh.saturating_sub(y).max(1));
        return [x, y, w, h];
    }
    let sx = (sw as f64) / (ww as f64);
    let sy = (sh as f64) / (wh as f64);
    let x0 = ((stage_win_phys[0] as f64) * sx)
        .floor()
        .clamp(0.0, (sw - 1) as f64) as u32;
    let y0 = ((stage_win_phys[1] as f64) * sy)
        .floor()
        .clamp(0.0, (sh - 1) as f64) as u32;
    let x1 = (((stage_win_phys[0].saturating_add(stage_win_phys[2])) as f64) * sx)
        .ceil()
        .clamp((x0 + 1) as f64, sw as f64) as u32;
    let y1 = (((stage_win_phys[1].saturating_add(stage_win_phys[3])) as f64) * sy)
        .ceil()
        .clamp((y0 + 1) as f64, sh as f64) as u32;
    [x0, y0, x1.saturating_sub(x0).max(1), y1.saturating_sub(y0).max(1)]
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

/// Compute the minimum interval between rendered GPU frames for the active GPU & window state,
/// automatically applying the software/CPU adapter 30 FPS default when `max_fps == 0` while
/// strictly honoring explicit user `max_fps > 0` overrides.
#[inline]
pub fn compute_target_frame_interval_for_gpu(
    max_fps: u32,
    vsync: bool,
    is_constrained_gpu: bool,
    is_software_gpu: bool,
    window_focused: bool,
) -> Option<Duration> {
    let eff_fps = effective_max_fps(sanitize_max_fps(max_fps), is_software_gpu);
    let eff_vsync = effective_swapchain_vsync(vsync, eff_fps);
    compute_target_frame_interval(eff_fps, eff_vsync, is_constrained_gpu, window_focused)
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

/// Input cleanup policy on `WindowEvent::Focused`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusLossInputAction {
    /// Main window still owns foreground focus (e.g. WebView2 child HWND took keyboard focus);
    /// keep any in-flight pointer press and held keys intact.
    None,
    /// Focus moved from the main window to an owned standalone TGUI popout window: keep app
    /// foreground FPS pacing and audio active, but clear cached pointer modifiers and cancel any
    /// active stage pointer press so releases over the popout can never wedge main-window clicks.
    ClearPointerState,
    /// Focus left the entire application: release all held keys, cached pointer modifiers, and
    /// any active stage pointer press.
    ReleaseAllInputs,
}

/// Decide what input state to release when `WindowEvent::Focused(winit_focused)` arrives,
/// distinguishing child WebView2 focus inside the main window from focus moving to an owned
/// standalone popout window or an external application.
pub fn resolve_focus_loss_input_action(
    winit_focused: bool,
    os_parent_foreground: Option<bool>,
    os_app_foreground: Option<bool>,
) -> FocusLossInputAction {
    let effective_focused = resolve_effective_window_focus(winit_focused, os_app_foreground);
    if !effective_focused {
        return FocusLossInputAction::ReleaseAllInputs;
    }
    let parent_focused = resolve_effective_window_focus(winit_focused, os_parent_foreground);
    if !parent_focused {
        FocusLossInputAction::ClearPointerState
    } else {
        FocusLossInputAction::None
    }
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

/// Tracks real rendering frame-time samples while filtering out intentional static-skip,
/// occlusion, and focus-transition power-saving sleep intervals.
///
/// Without this filter, on-demand static frame skipping (`can_skip_present()`) causes uncapped
/// or high-FPS modes to record alternating `1.8 ms ↔ 16 ms / 50 ms` sleep intervals whenever
/// 20 Hz server ticks or 10 Hz animated DMIs settle, producing wild `500 ↔ 100 ↔ 60 FPS` swings
/// and fake `33–50 ms` p99 spikes even while the GPU is completely idle.
#[derive(Debug, Clone)]
pub(crate) struct FrameTimeTracker {
    last_sample_at: Option<Instant>,
    last_vsync_at: Option<Instant>,
    observed_vsync_ms: f32,
    last_steady_sample_ms: Option<f32>,
    skipped_since_last_present: bool,
    last_pacing_key: Option<(bool, Option<u64>, bool)>,
}

impl Default for FrameTimeTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameTimeTracker {
    pub(crate) fn new() -> Self {
        Self {
            last_sample_at: None,
            last_vsync_at: None,
            observed_vsync_ms: 16.666_7,
            last_steady_sample_ms: None,
            skipped_since_last_present: false,
            last_pacing_key: None,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.last_sample_at = None;
        self.last_vsync_at = None;
        self.last_steady_sample_ms = None;
        self.skipped_since_last_present = false;
        self.last_pacing_key = None;
    }

    /// Detect VSync / `max_fps` / window-focus transitions so the first frame under a new pacing
    /// regime never records the elapsed transition gap as a frame-time spike.
    pub(crate) fn sync_pacing_state(
        &mut self,
        now: Instant,
        effective_vsync: bool,
        target_interval: Option<Duration>,
        window_focused: bool,
    ) {
        let key = (
            effective_vsync,
            target_interval.map(|d| d.as_micros() as u64),
            window_focused,
        );
        if self.last_pacing_key != Some(key) {
            if self.last_pacing_key.is_some() {
                self.skipped_since_last_present = true;
                self.last_sample_at = Some(now);
                self.last_steady_sample_ms = None;
                self.last_vsync_at = None;
            }
            self.last_pacing_key = Some(key);
        }
    }

    /// Mark an occlusion, unmapped, Launcher-idle, or surface-recovery sleep gap.
    pub(crate) fn on_idle_or_occlusion(&mut self, now: Instant) {
        self.skipped_since_last_present = true;
        self.last_sample_at = Some(now);
        self.last_vsync_at = None;
    }

    /// Handle a `can_skip_present()` hit (zero GPU work because the rendered frame is unchanged).
    ///
    /// - Under steady VSync (`effective_vsync && from_vsync && target_interval.is_none()`), the
    ///   compositor is still refreshing at true monitor cadence (60 / 120 / 144 / 165 Hz), so
    ///   continuous VBlank ticks emit that steady refresh cadence.
    /// - Otherwise (uncapped, explicit `max_fps` sleeping 16–50 ms, or non-VSync 50 ms static
    ///   sleep), no synthetic sleep sample is recorded and the next active frame uses its real
    ///   render work time instead of the idle sleep gap.
    pub(crate) fn on_static_skip(
        &mut self,
        now: Instant,
        from_vsync: bool,
        effective_vsync: bool,
        target_interval: Option<Duration>,
    ) -> Option<f32> {
        if effective_vsync && from_vsync && target_interval.is_none() {
            if let Some(prev_v) = self.last_vsync_at {
                let v_ms = now.saturating_duration_since(prev_v).as_secs_f32() * 1000.0;
                if (2.0..=40.0).contains(&v_ms) {
                    self.observed_vsync_ms = self.observed_vsync_ms * 0.8 + v_ms * 0.2;
                }
            }
            self.last_vsync_at = Some(now);

            if !self.skipped_since_last_present {
                if let Some(prev) = self.last_sample_at {
                    let dt_ms = now.saturating_duration_since(prev).as_secs_f32() * 1000.0;
                    self.last_sample_at = Some(now);
                    if dt_ms > 0.25 && dt_ms <= 45.0 {
                        let clamped = dt_ms.clamp(0.5, 250.0);
                        self.last_steady_sample_ms = Some(clamped);
                        return Some(clamped);
                    }
                    return None;
                }
            }
            self.last_sample_at = Some(now);
            self.skipped_since_last_present = false;
            return None;
        }

        self.skipped_since_last_present = true;
        self.last_sample_at = Some(now);
        None
    }

    /// Record a genuinely rendered & presented frame.
    ///
    /// - Consecutive active frames measure true inter-frame cadence (`now - last_sample_at`),
    ///   capturing both GPU work and real VSync/compositor stalls.
    /// - The first frame waking from a static-skip / occlusion sleep reports its actual render
    ///   work duration (`work_ms`, floored by the active pacing interval / display refresh when
    ///   capped or VSynced) so intentional idle sleeps never appear as lag spikes while real
    ///   heavy frames (e.g. 35 ms under 70-player load) are reported immediately.
    pub(crate) fn on_frame_presented(
        &mut self,
        now: Instant,
        work_ms: f32,
        from_vsync: bool,
        effective_vsync: bool,
        target_interval: Option<Duration>,
    ) -> Option<f32> {
        if from_vsync {
            if let Some(prev_v) = self.last_vsync_at {
                let v_ms = now.saturating_duration_since(prev_v).as_secs_f32() * 1000.0;
                if (2.0..=40.0).contains(&v_ms) {
                    self.observed_vsync_ms = self.observed_vsync_ms * 0.8 + v_ms * 0.2;
                }
            }
            self.last_vsync_at = Some(now);
        }

        if !self.skipped_since_last_present {
            if let Some(prev) = self.last_sample_at {
                let dt_ms = now.saturating_duration_since(prev).as_secs_f32() * 1000.0;
                self.last_sample_at = Some(now);
                if dt_ms > 0.25 {
                    let clamped = dt_ms.clamp(0.5, 250.0);
                    self.last_steady_sample_ms = Some(clamped);
                    return Some(clamped);
                }
                return None;
            }
        }

        self.skipped_since_last_present = false;
        self.last_sample_at = Some(now);
        let work = if work_ms.is_finite() && work_ms > 0.0 {
            work_ms
        } else {
            0.5
        };
        let sample = if let Some(interval) = target_interval {
            work.max(interval.as_secs_f32() * 1000.0)
        } else if effective_vsync {
            work.max(self.observed_vsync_ms)
        } else if let Some(prev_steady) = self.last_steady_sample_ms {
            // Avoid an artificial 1-frame spike to 1500+ FPS when async swapchain submit
            // finishes before the GPU executes on a woken frame, while still letting both
            // genuine slow frames (`work > prev_steady`) and fast recovery after lag win.
            work.max(prev_steady.min(work * 2.5).min(4.0))
        } else {
            work
        };
        Some(sample.clamp(0.5, 250.0))
    }
}

/// Bounded phase/period display presentation clock (mirroring `client/src/game-feel.ts::FrameClock`).
///
/// Smooths swapchain VBlank wake jitter (e.g. DX12/Vulkan `AutoVsync` on 165 Hz displays) so
/// consecutive frames advance glides evenly on the monitor's refresh cadence while immediately
/// resynchronizing on real stalls (>40 ms), missed refreshes, or monitor refresh changes.
#[derive(Debug, Clone, Copy, Default)]
pub struct FrameClock {
    previous: Option<f64>,
    sample: f64,
    intervals: u32,
    period: f64,
}

impl FrameClock {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn at(&mut self, stamp: f64) -> f64 {
        if !stamp.is_finite() {
            return self.sample;
        }
        let Some(prev) = self.previous else {
            self.previous = Some(stamp);
            self.intervals = 1;
            self.period = 0.0;
            self.sample = stamp;
            return self.sample;
        };
        let elapsed = stamp - prev;
        if elapsed == 0.0 {
            return self.sample;
        }
        self.previous = Some(stamp);
        if elapsed < 0.0 {
            self.period = 0.0;
            self.intervals = 1;
            self.sample = stamp;
            return self.sample;
        }
        let error = stamp - (self.sample + self.period);
        if elapsed > 40.0
            || self.period <= 0.0
            || error.abs() > 5.0_f64.min(self.period * 0.65)
        {
            self.period = if self.period <= 0.0 && elapsed <= 40.0 {
                elapsed
            } else {
                0.0
            };
            self.intervals = 1;
            self.sample = stamp.max(self.sample);
            return self.sample;
        }
        self.intervals = (self.intervals + 1).min(24);
        self.period += (elapsed - self.period) / f64::from(self.intervals);
        self.sample += self.period;
        self.sample += (stamp - self.sample) * 0.16;
        self.sample
    }
}

/// Retry wakeup delay when in-flight GPU frames hit `max_in_flight`.
///
/// Focused windows retry promptly so neither VSync-OFF unlimited rendering nor high-refresh
/// explicit FPS caps (`max_fps > 0`) stall behind a 4–6 ms artificial sleep, while unfocused
/// windows retain relaxed 4–16 ms backpressure throttling.
pub fn compute_backpressure_retry_delay(
    pacing: Option<Duration>,
    effective_vsync: bool,
    focused: bool,
    _active_glide: bool,
) -> Duration {
    if focused {
        if let Some(interval) = pacing {
            (interval / 4).clamp(Duration::from_micros(400), Duration::from_millis(2))
        } else if effective_vsync {
            Duration::from_millis(1)
        } else {
            Duration::from_micros(300)
        }
    } else {
        (pacing.unwrap_or(Duration::from_millis(12)) / 2)
            .clamp(Duration::from_millis(4), Duration::from_millis(16))
    }
}

#[cfg(target_os = "windows")]
#[link(name = "winmm")]
unsafe extern "system" {
    fn timeBeginPeriod(uPeriod: u32) -> u32;
    fn timeEndPeriod(uPeriod: u32) -> u32;
}

/// On Windows 11 (21H2 / 24H2 / Build 26300+), processes without a visible foreground window
/// (including `--headless-gpu` and `--agent-api`) have `timeBeginPeriod(1)` ignored unless
/// `PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION` is explicitly cleared via
/// `SetProcessInformation(ProcessPowerThrottling)`.
#[cfg(target_os = "windows")]
fn set_win11_timer_resolution_throttling(allow_os_throttling: bool) {
    use windows::Win32::System::Threading::{
        GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, PROCESS_POWER_THROTTLING_STATE,
        ProcessPowerThrottling, SetProcessInformation,
    };
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: if allow_os_throttling {
            0
        } else {
            PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION
        },
        StateMask: 0,
    };
    // SAFETY: `state` is a valid `PROCESS_POWER_THROTTLING_STATE` matching `size_of` bytes.
    // Older Windows versions that do not recognize this flag return an error which we ignore.
    let _ = unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            (&raw const state).cast(),
            std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    };
}

/// Decide whether the 1 ms high-resolution multimedia timer should be active.
///
/// Active ONLY while the Game Window is actively rendering in the foreground or during
/// headless/paced benchmark loops; released when minimized, unfocused-idle, occluded, or
/// in Launcher mode so laptop battery is never drained unnecessarily.
#[inline]
pub(crate) fn should_activate_high_res_timer(
    is_workspace: bool,
    window_focused: bool,
    window_minimized: bool,
    window_occluded: bool,
    is_headless_or_bench: bool,
) -> bool {
    is_headless_or_bench
        || (is_workspace && window_focused && !window_minimized && !window_occluded)
}

/// Zero-dependency RAII guard managing Windows 1 ms multimedia timer resolution
/// (`timeBeginPeriod(1)` / `timeEndPeriod(1)` + Win11 timer-throttling opt-out) so
/// `ControlFlow::WaitUntil`, `std::thread::sleep`, and `recv_timeout` wake accurately
/// for 60 / 90 / 120 / 144 / 165 / 240 FPS caps instead of quantizing to 15.625 ms.
///
/// `set_active(bool)` is strictly idempotent and `Drop` ALWAYS balances any active
/// `timeBeginPeriod(1)` with `timeEndPeriod(1)`.
pub(crate) struct HighResTimerGuard {
    active: bool,
}

impl HighResTimerGuard {
    pub(crate) fn new(initial_active: bool) -> Self {
        let mut guard = Self { active: false };
        guard.set_active(initial_active);
        guard
    }

    #[cfg_attr(not(test), allow(dead_code))]
    #[inline]
    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    pub(crate) fn set_active(&mut self, active: bool) {
        if active == self.active {
            return;
        }
        #[cfg(target_os = "windows")]
        {
            if active {
                set_win11_timer_resolution_throttling(false);
                // SAFETY: `timeBeginPeriod(1)` is a thread-safe WinMM API balanced 1:1 by
                // `timeEndPeriod(1)` in `set_active(false)` and `Drop`.
                let ok = unsafe { timeBeginPeriod(1) } == 0;
                if ok {
                    self.active = true;
                } else {
                    set_win11_timer_resolution_throttling(true);
                }
            } else {
                // SAFETY: Only reached when a matching `timeBeginPeriod(1)` previously succeeded.
                unsafe {
                    let _ = timeEndPeriod(1);
                }
                set_win11_timer_resolution_throttling(true);
                self.active = false;
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            self.active = active;
        }
    }
}

impl Drop for HighResTimerGuard {
    fn drop(&mut self) {
        self.set_active(false);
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

/// Handle to an off-thread `WgpuCompositor` pipeline compilation task (`dmrun-compositor-init`).
/// Automatically signals cancellation on drop (fast-quit or GPU device-lost teardown) so a stale
/// compositor built on an old `wgpu::Device` can never race or stall shutdown.
struct PendingCompositorInit {
    rx: std::sync::mpsc::Receiver<(WgpuCompositor, Duration)>,
    cancel: Arc<AtomicBool>,
}

impl Drop for PendingCompositorInit {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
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
    pending_compositor: Option<PendingCompositorInit>,
    bg_compositor_failed: bool,
    native_webview: Option<NativeWebViewHost>,
    pending_gpu_frames: Arc<AtomicU32>,
}

/// Startup health-check action for an attached Windows DirectComposition / WebView2 host.
/// Prevents Win11 game/launcher windows from staying stuck on a frameless solid-black screen
/// if WebView2 initialization stalls on a shared profile, fails asynchronously, or fails to load
/// the local loopback shell (`http://127.0.0.1:<port>/native-shell.html`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WebViewStartupAction {
    Healthy,
    Wait,
    RetryIsolatedProfile,
    RetryNavigate,
    FallbackToEgui,
}

/// Top-level window & WebView host kept alive while a lost GPU device & swapchain are torn down
/// and awaiting rate-limited recreation after a Windows GPU TDR or DirectComposition fault.
struct DetachedWindowHost {
    window: Arc<Window>,
    native_webview: Option<NativeWebViewHost>,
    last_surface_size: (u32, u32),
}

/// Create a `GpuContext` + `wgpu::Surface<'static>` bound either to Windows DirectComposition's
/// bottom `map_visual` (when `native_webview` provides a composition visual pointer) or to a
/// standard `winit` window surface.
fn create_gpu_and_surface_for_window(
    window: &Arc<Window>,
    native_webview: Option<&NativeWebViewHost>,
    gpu_pref: &str,
) -> Result<(GpuContext, wgpu::Surface<'static>), String> {
    #[cfg(all(target_os = "windows", feature = "webview"))]
    if let Some(visual_ptr) = native_webview.and_then(|h| h.map_composition_visual_ptr()) {
        let instance = GpuContext::create_instance_for_backends(wgpu::Backends::DX12);
        // SAFETY: `visual_ptr` is owned by `native_webview`, which outlives the returned Surface
        // (surface is always detached/dropped before `native_webview` is dropped).
        let surface = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CompositionVisual(visual_ptr))
        }
        .map_err(|e| format!("DX12 CompositionVisual surface creation failed: {e}"))?;
        let gpu = GpuContext::initialize_from_instance_with_preference(
            instance,
            Some(&surface),
            gpu_pref,
        )?;
        return Ok((gpu, surface));
    }
    #[cfg(not(all(target_os = "windows", feature = "webview")))]
    let _ = native_webview;

    GpuContext::initialize_for_window_with_preference(Arc::clone(window), gpu_pref)
}

/// Compute idle event-loop sleep duration for Launcher-only Native WebView mode so an idle
/// Launcher sitting behind a game window stops spinning at 60 Hz (`16 ms`) while staying
/// instantaneously responsive to `EventLoopProxy<AppWakeup>` UI/IPC/network wakeups.
pub(crate) fn compute_launcher_idle_interval(
    window_focused: bool,
    window_occluded: bool,
    has_active_bg_task: bool,
) -> Duration {
    if has_active_bg_task {
        Duration::from_millis(60)
    } else if window_focused && !window_occluded {
        Duration::from_millis(250)
    } else {
        Duration::from_millis(500)
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingImeAction {
    SwitchAlphanumeric,
    RestoreSaved,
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
    byond_bridge: Option<(String, dmrun_bridge::loopback::LoopbackBridge)>,
    byond_connect_target: Option<(String, String, Option<ByondAccountStdin>)>,
    /// BYOND target URL for which this open game window already satisfied the
    /// initial BYOND ad splash gate (entered live gameplay/lobby). Same-session
    /// in-game Reconnect / round-reboot reconnects to this exact target skip
    /// replaying the ad, matching official DreamSeeker behavior.
    byond_ad_satisfied_for: Option<String>,
    ad_frame_active: Arc<AtomicBool>,
    pending_ad_frame_active: Option<Arc<AtomicBool>>,
    ws: Option<WsHandle>,
    current_view: Option<Arc<DecodedView>>,
    view_rev: u64,
    camera: CameraFollow,
    server_cache: ResolvedServerCachePaths,
    cache_size_bytes: Option<u64>,
    cache_size_scanning: bool,
    cache_size_seq: u64,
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
    frame_clock: FrameClock,
    server_wt: f64,
    server_wt_anchor: Option<(f64, f64)>,
    server_tl: f64,
    pending_clock_sync: Option<(f64, f64, f64)>,
    pending_flicks: Vec<FlickMsg>,
    pending_animates: Vec<serde_json::Value>,
    high_res_timer: HighResTimerGuard,
    egui_needs_repaint: bool,

    // Automated benchmark state
    bench: Option<BenchmarkDriver>,
    bench_error: Option<String>,
    auto_observe_topic_sent: bool,

    // Headless Agent API perception helpers
    known_webview_ids: Vec<String>,
    recent_toast_log: Vec<crate::agent_api::AgentToastInfo>,

    // Unified Single-WebView Shell + Loopback Bridge state
    ui_bridge: Option<UiBridgeHandle>,
    ui_wake_cb: Option<Arc<dyn Fn() + Send + Sync>>,
    session_wake_cb: Option<Arc<dyn Fn() + Send + Sync>>,
    compositor_wake_cb: Option<Arc<dyn Fn() + Send + Sync>>,
    ui_wake_queued: Arc<AtomicBool>,
    session_wake_queued: Arc<AtomicBool>,
    bg_wake_queued: Arc<AtomicBool>,
    stage_rect: Option<StageRectInfo>,
    stage_pointer: StagePointerState,
    has_custom_map_cursor: bool,
    hit_test_cache: HitTestCache,
    last_status_push: Instant,
    last_view_meta: Option<(u32, u32)>,
    last_skin_packet: Option<serde_json::Value>,
    last_docked_browse: HashMap<String, (String, String)>,
    shell_ready_count: u64,
    shell_rehydrate_needed: bool,
    submaps_dirty: bool,
    had_submaps: bool,
    cache_scope: Option<String>,
    map_format: Option<i32>,
    pending_font_tx: std::sync::mpsc::Sender<(String, Vec<u8>)>,
    pending_font_rx: std::sync::mpsc::Receiver<(String, Vec<u8>)>,
    pending_compositor_invalidate_assets: bool,
    pending_invalidate_paths: Vec<String>,
    pending_skin_maptext_style: Option<String>,
    pending_viewport_config: Option<ViewportConfig>,
    last_pointer_phys: [f32; 2],
    pointer_mods: WebViewModifierKeys,
    key_mods_alt: bool,
    pending_webview_move: Option<(f32, f32, WebViewModifierKeys)>,
    last_webview_move_flushed_at: Option<Instant>,
    pending_webview_focus: bool,
    pending_ime_action: Option<PendingImeAction>,
    pending_surface_resize: Option<(u32, u32)>,
    live_window_phys_size: Option<(u32, u32)>,
    swapchain_resize_debouncer: SwapchainResizeDebouncer,
    last_resize_logical_grid: Option<[u32; 2]>,
    cached_scale_factor: f64,
    last_ws_viewport: Option<(u32, u32, u32, u32)>,
    last_webview_viewport: Option<WebViewViewport>,
    last_connect_params: Option<(ServerEndpoint, String, Option<String>, String)>,
    pending_fullscreen_toggle: bool,
    pending_window_drag: bool,
    pending_window_resize: Option<WindowResizeEdge>,
    pending_popout_commands: VecDeque<PopoutWindowCommand>,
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
    revealed_frame_presented: bool,
    startup_revealed_logged: bool,
    initial_webview_nav_completed: bool,
    webview_attached_at: Option<Instant>,
    webview_isolated_retry_at: Option<Instant>,
    webview_nav_retry_count: u8,
    webview_nav_retry_at: Option<Instant>,
    pending_webview_egui_fallback: Option<String>,
    replay: crate::replay::Runtime,
    pending_reconnect: bool,
    warm_rejoin: Option<crate::protocol::ws::RebootNotice>,
    pending_round_reset: bool,
    retry_at: Option<Instant>,
    retry_count: u32,
    pending_open_launcher: bool,
    swapchain_dirty: bool,
    static_present_count: u8,
    next_redraw_at: Option<Instant>,
    frame_deadline: Option<Instant>,
    last_rendered_at: Option<Instant>,
    frame_time_tracker: FrameTimeTracker,
    scene_pace: ScenePace,
    last_seen_assets_rev: u64,
    window_maximized: bool,
    window_fullscreen: bool,
    was_maximized_before_fullscreen: bool,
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
    passport_exchange_in_flight: Option<(String, Instant)>,
    passport_reauth_attempted_for: Option<String>,
    cached_gpu_info: GpuBackendInfo,
    cached_webview_backend: String,
    last_os_theme: Option<winit::window::Theme>,
    last_synced_dark_theme: Option<bool>,
    last_synced_standalone_windows: Option<bool>,

    // Window & GPU runtime (created on `resumed`)
    gpu_recovery: GpuRecoveryState,
    gpu_recovery_detached: Option<DetachedWindowHost>,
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

fn parse_session_stdin_reader<R: std::io::BufRead>(reader: R) -> SessionStdinPayload {
    use std::io::BufRead;
    let mut capped = reader.take(16 * 1024);
    let mut line = String::new();
    // Read only the first non-empty line (up to 16 KiB) rather than draining to EOF so
    // an unclosed pipe or inherited handle can never block `--game-window` startup.
    while capped.limit() > 0 {
        line.clear();
        match capped.read_line(&mut line) {
            Ok(0) | Err(_) => return SessionStdinPayload::default(),
            Ok(_) => {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    return serde_json::from_str(trimmed).unwrap_or_default();
                }
            }
        }
    }
    SessionStdinPayload::default()
}

fn read_session_stdin_override() -> SessionStdinPayload {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Storage::FileSystem::{FILE_TYPE_CHAR, FILE_TYPE_UNKNOWN, GetFileType};
        use windows::Win32::System::Console::{GetStdHandle, STD_INPUT_HANDLE};
        let h = match unsafe { GetStdHandle(STD_INPUT_HANDLE) } {
            Ok(h) if !h.is_invalid() => h,
            _ => return SessionStdinPayload::default(),
        };
        let file_type = unsafe { GetFileType(h) };
        if file_type == FILE_TYPE_CHAR || file_type == FILE_TYPE_UNKNOWN {
            tracing::warn!(
                "Skipping --session-stdin read because stdin is a console/invalid handle (file_type={file_type:?})"
            );
            return SessionStdinPayload::default();
        }
    }
    let stdin = std::io::stdin();
    parse_session_stdin_reader(stdin.lock())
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
        workspace.developer_mode = config.developer_mode;
        workspace.set_drag_ghost_enabled(config.render.drag_ghost);
        let (pending_font_tx, pending_font_rx) = std::sync::mpsc::channel();
        let initial_screen = if launch_opts.is_game_window_mode() {
            AppScreen::Workspace
        } else {
            AppScreen::Launcher
        };
        let server_cache = ResolvedServerCachePaths::resolve(&config.cache_dir);
        let assets = AssetManager::with_disk_cache_dir(
            384,
            server_cache.assets_disk_dir(),
            crate::scene::assets::MAX_ASSET_DISK_CACHE_BYTES,
        );
        let audio = AudioHost::with_disk_cache_dir(
            server_cache.audio_disk_dir(),
            crate::audio::MAX_AUDIO_DISK_CACHE_BYTES,
        );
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
            byond_bridge: None,
            byond_connect_target: None,
            byond_ad_satisfied_for: None,
            ad_frame_active: Arc::new(AtomicBool::new(false)),
            pending_ad_frame_active: None,
            ws: None,
            current_view: None,
            view_rev: 0,
            camera: CameraFollow::new(smooth_camera),
            server_cache,
            cache_size_bytes: None,
            cache_size_scanning: false,
            cache_size_seq: 0,
            assets,
            audio,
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
            frame_clock: FrameClock::new(),
            server_wt: 0.0,
            server_wt_anchor: None,
            server_tl: 0.5,
            pending_clock_sync: None,
            pending_flicks: Vec::new(),
            pending_animates: Vec::new(),
            high_res_timer: HighResTimerGuard::new(should_activate_high_res_timer(
                matches!(initial_screen, AppScreen::Workspace),
                true,
                false,
                false,
                launch_opts.headless_gpu
                    || launch_opts.benchmark_frames.is_some()
                    || launch_opts.agent_api_port.is_some(),
            )),
            egui_needs_repaint: true,
            bench: None,
            bench_error: None,
            auto_observe_topic_sent: false,
            known_webview_ids: Vec::new(),
            recent_toast_log: Vec::new(),
            ui_bridge: None,
            ui_wake_cb: None,
            session_wake_cb: None,
            compositor_wake_cb: None,
            ui_wake_queued: Arc::new(AtomicBool::new(false)),
            session_wake_queued: Arc::new(AtomicBool::new(false)),
            bg_wake_queued: Arc::new(AtomicBool::new(false)),
            stage_rect: None,
            stage_pointer: StagePointerState::default(),
            has_custom_map_cursor: false,
            hit_test_cache: HitTestCache::new(),
            last_status_push: Instant::now(),
            last_view_meta: None,
            last_skin_packet: None,
            last_docked_browse: HashMap::new(),
            shell_ready_count: 0,
            shell_rehydrate_needed: false,
            submaps_dirty: false,
            had_submaps: false,
            cache_scope: None,
            map_format: None,
            pending_font_tx,
            pending_font_rx,
            pending_compositor_invalidate_assets: false,
            pending_invalidate_paths: Vec::new(),
            pending_skin_maptext_style: None,
            pending_viewport_config: None,
            last_pointer_phys: [0.0, 0.0],
            pointer_mods: WebViewModifierKeys::default(),
            key_mods_alt: false,
            pending_webview_move: None,
            last_webview_move_flushed_at: None,
            pending_webview_focus: false,
            pending_ime_action: None,
            pending_surface_resize: None,
            live_window_phys_size: None,
            swapchain_resize_debouncer: SwapchainResizeDebouncer::new(),
            last_resize_logical_grid: None,
            cached_scale_factor: 1.0,
            last_ws_viewport: None,
            last_webview_viewport: None,
            last_connect_params: None,
            pending_fullscreen_toggle: false,
            pending_window_drag: false,
            pending_window_resize: None,
            pending_popout_commands: VecDeque::new(),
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
            revealed_frame_presented: false,
            startup_revealed_logged: false,
            initial_webview_nav_completed: false,
            webview_attached_at: None,
            webview_isolated_retry_at: None,
            webview_nav_retry_count: 0,
            webview_nav_retry_at: None,
            pending_webview_egui_fallback: None,
            replay: Default::default(),
            pending_reconnect: false,
            warm_rejoin: None,
            pending_round_reset: false,
            retry_at: None,
            retry_count: 0,
            pending_open_launcher: false,
            swapchain_dirty: true,
            static_present_count: 0,
            next_redraw_at: None,
            frame_deadline: None,
            last_rendered_at: None,
            frame_time_tracker: FrameTimeTracker::new(),
            scene_pace: ScenePace::new(),
            last_seen_assets_rev: 0,
            window_maximized: false,
            window_fullscreen: false,
            was_maximized_before_fullscreen: false,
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
            passport_exchange_in_flight: None,
            passport_reauth_attempted_for: None,
            cached_gpu_info: GpuBackendInfo::default(),
            cached_webview_backend: webview_caps.backend.as_str().to_string(),
            last_os_theme: None,
            last_synced_dark_theme: None,
            last_synced_standalone_windows: None,
            gpu_recovery: GpuRecoveryState::new(),
            gpu_recovery_detached: None,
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
            app.current_view = Some(Arc::new(view));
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
                Ok(ParsedAddress::Byond { raw, host, port }) => {
                    let title = stdin_override
                        .title
                        .or_else(|| launch_opts.initial_title.clone())
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| {
                            ParsedAddress::Byond {
                                host,
                                port,
                                raw: raw.clone(),
                            }
                            .display_label()
                        });
                    let account = stdin_override.byond_account.or_else(|| {
                        (!automated)
                            .then(load_default_byond_account)
                            .flatten()
                            .map(|a| a.to_stdin_payload())
                    });
                    app.connect_byond(&raw, title, account);
                }
                Err(e) => {
                    app.toasts.push(e, ToastSeverity::Error, 5.0);
                }
            }
            if let Some(frames) = launch_opts.benchmark_frames {
                app.bench = Some(BenchmarkDriver::new(frames, None));
            }
        } else if let Some(replay_path) = launch_opts.initial_replay.clone() {
            app.workspace.server_title = "Replay".to_string();
            let assets = launch_opts.initial_replay_assets.clone().unwrap_or_default();
            app.replay_action(
                "open_replay_file",
                &serde_json::json!({
                    "path": replay_path,
                    "asset_base_url": assets,
                }),
            );
        } else if let Some(frames) = launch_opts.benchmark_frames.or(
            (launch_opts.headless_gpu && launch_opts.agent_api_port.is_none()).then_some(60),
        ) {
            // `--benchmark-frames` / `--headless-gpu` without URL defaults to the high-density synthetic scene.
            let sprite_count = launch_opts.synthetic_sprites.unwrap_or(2000);
            let particle_count = launch_opts.synthetic_particles.unwrap_or(2048);
            let (view, extras) =
                build_synthetic_station_scene(&app.assets, sprite_count, particle_count);
            app.camera.on_view(&view, 0.0);
            app.current_view = Some(Arc::new(view));
            app.view_rev = app.view_rev.wrapping_add(1);
            app.screen = AppScreen::Workspace;
            app.bench = Some(BenchmarkDriver::new(frames, Some(extras)));
        }

        Ok(app)
    }

    pub fn run(launch_opts: LaunchOptions) -> Result<(), String> {
        // Prepare discrete Vulkan ICD visibility on Linux hybrid-GPU hosts BEFORE spawning
        // any background threads or loading libvulkan.
        #[cfg(target_os = "linux")]
        {
            let initial_gpu_pref = AppConfig::load_default().render.gpu_preference;
            GpuContext::ensure_linux_discrete_vulkan_icd(gpu_name(initial_gpu_pref));
        }
        #[cfg(all(target_os = "linux", feature = "webview"))]
        {
            let interactive_linux_game_window = launch_opts.is_game_window_mode()
                && !launch_opts.headless_gpu
                && !launch_opts.legacy_winit
                && launch_opts.benchmark_frames.is_none()
                && launch_opts.screenshot_path.is_none()
                && launch_opts.launcher_screenshot.is_none()
                && launch_opts.workspace_screenshot.is_none()
                && launch_opts.agent_api_port.is_none();
            crate::native_webview::linux_gtk::configure_linux_game_window_webkit_env(
                interactive_linux_game_window,
            );
        }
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
        let event_loop = EventLoop::<AppWakeup>::with_user_event()
            .build()
            .map_err(|e| format!("Failed to create event loop: {e}"))?;
        if launch_opts.benchmark_frames.is_some() {
            event_loop.set_control_flow(ControlFlow::Poll);
        } else {
            event_loop
                .set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(16)));
        }
        let wake_proxy = event_loop.create_proxy();
        let mut app = Self::new(launch_opts)?;
        let ui_proxy = wake_proxy.clone();
        let ui_queued = Arc::clone(&app.ui_wake_queued);
        let ui_wake_cb: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            if !ui_queued.swap(true, Ordering::AcqRel) {
                let _ = ui_proxy.send_event(AppWakeup::UiBridge);
            }
        });
        let bg_proxy = wake_proxy.clone();
        let bg_queued = Arc::clone(&app.bg_wake_queued);
        let bg_wake_cb: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            if !bg_queued.swap(true, Ordering::AcqRel) {
                let _ = bg_proxy.send_event(AppWakeup::LauncherBg);
            }
        });
        let comp_proxy = wake_proxy.clone();
        let comp_wake_cb: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = comp_proxy.send_event(AppWakeup::CompositorReady);
        });
        let session_queued = Arc::clone(&app.session_wake_queued);
        let session_wake_cb: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            if !session_queued.swap(true, Ordering::AcqRel) {
                let _ = wake_proxy.send_event(AppWakeup::SessionView);
            }
        });
        app.set_wake_callbacks(Some(ui_wake_cb), Some(session_wake_cb));
        app.set_launcher_bg_wake_callback(Some(bg_wake_cb));
        app.set_compositor_wake_callback(Some(comp_wake_cb));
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
        let explicit_benchmark = launch_opts.benchmark_frames.is_some();
        let headless_fps = resolve_headless_fps(launch_opts.headless_fps, explicit_benchmark);
        let frame_budget =
            compute_headless_frame_interval(launch_opts.headless_fps, explicit_benchmark);
        let target_frames = launch_opts.benchmark_frames.unwrap_or(60).max(1);
        launch_opts.benchmark_frames = Some(target_frames);

        // 1. Initialize headless GPU strictly preferring hardware DiscreteGpu (ZERO OS windows!).
        let gpu = GpuContext::initialize_headless()?;
        tracing::info!(
            "Initialized HEADLESS 3A GPU compositor (zero OS windows, fps_cap={}): {} (backend={}, device_type={}, driver={}, software={})",
            if headless_fps == 0 {
                "uncapped".to_string()
            } else {
                headless_fps.to_string()
            },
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
        if gpu.info.is_software()
            && app
                .config
                .auto_tune_for_software_adapter(launch_opts.radiance_cascades)
        {
            tracing::info!(
                "Auto-tuned headless render settings for software adapter '{}' (radiance_cascades={})",
                gpu.info.adapter_name,
                app.config.render.radiance_cascades,
            );
        }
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
                let now_s = app.start_instant.elapsed().as_secs_f64();
                let now_ms = now_s * 1000.0;
                let time_ds = app.server_wt + now_s * 10.0;
                app.drain_network_events(now_ms);
                app.flush_compositor_updates(&mut compositor, now_s, time_ds);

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
        let _headless_timer_guard = HighResTimerGuard::new(true);
        let mut measured_ms = Vec::with_capacity(target_frames as usize);
        let total_iters = BENCHMARK_WARMUP_FRAMES + target_frames;
        let mut next_frame_due = frame_budget.map(|b| Instant::now() + b);
        for frame_idx in 0..total_iters {
            let now_s = app.start_instant.elapsed().as_secs_f64();
            let now_ms = now_s * 1000.0;
            let time_ds = app.server_wt + now_s * 10.0;
            if is_live {
                app.drain_network_events(now_ms);
            }
            app.flush_compositor_updates(&mut compositor, now_s, time_ds);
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
                    app.current_view.as_deref(),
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
            if let Some(budget) = frame_budget {
                if frame_idx + 1 < total_iters {
                    let now_after = Instant::now();
                    let prev_due = next_frame_due.unwrap_or(frame_t0);
                    let next_due =
                        advance_headless_frame_deadline(prev_due, frame_t0, now_after, budget);
                    next_frame_due = Some(next_due);
                    let remaining = next_due.saturating_duration_since(now_after);
                    if !remaining.is_zero() {
                        std::thread::sleep(remaining);
                    }
                }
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
                app.current_view.as_deref(),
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
                app.current_view.as_deref(),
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
        if !self.replay.status.is_null() {
            return self.server_wt
                + if self.replay.status["playing"] == true {
                    self.server_wt_anchor.map_or(0., |(_, ms)| {
                        (now_ms - ms).max(0.) / 100.
                            * self.replay.status["speed"].as_f64().unwrap_or(1.)
                    })
                } else {
                    0.
                };
        }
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
        if std::mem::take(&mut self.pending_round_reset) {
            compositor.reset_round();
        }
        if !self.replay.status.is_null() {
            self.pending_clock_sync = None;
            compositor
                .anim_mut()
                .sync_clock(self.current_time_ds(now_s * 1000., now_s), self.server_tl);
        }
        if let Some((wt, tl, anchored_ms)) = self.pending_clock_sync.take() {
            compositor.sync_clock_at(wt, tl, anchored_ms);
        }
        for flick in self.pending_flicks.drain(..) {
            compositor.apply_flick_with_assets(
                &flick,
                self.current_view.as_deref(),
                &self.assets,
                now_s,
            );
        }
        for anim_pkt in self.pending_animates.drain(..) {
            compositor.anim_mut().apply_animate_packet(&anim_pkt);
        }
        if self.replay.status.is_null() && !compositor.anim().is_wall_clock_anchored() {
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
        app.current_view = Some(Arc::new(view));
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
            app.flush_compositor_updates(
                &mut compositor,
                frame_idx as f64 * 0.016,
                frame_idx as f64 * 0.2,
            );
            compositor.notify_view_revision(app.view_rev);
            compositor.render_scene_with_extras(
                &gpu.device,
                &gpu.queue,
                &mut encoder,
                app.current_view.as_deref(),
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
                    app.current_view.as_deref(),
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

        let is_benchmark = launch_opts.benchmark_frames.is_some();
        let headless_fps = resolve_headless_fps(launch_opts.headless_fps, is_benchmark);
        let frame_budget = compute_headless_frame_interval(launch_opts.headless_fps, is_benchmark);

        let gpu = GpuContext::initialize_headless()?;
        tracing::info!(
            "Initialized HEADLESS AGENT-API GPU compositor (zero OS windows, fps_cap={}): {} (backend={}, device_type={}, driver={}, software={})",
            if headless_fps == 0 {
                "uncapped".to_string()
            } else {
                headless_fps.to_string()
            },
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

        let mut app = Self::new(launch_opts.clone())?;
        if gpu.info.is_software()
            && app
                .config
                .auto_tune_for_software_adapter(launch_opts.radiance_cascades)
        {
            tracing::info!(
                "Auto-tuned headless agent-api render settings for software adapter '{}' (radiance_cascades={})",
                gpu.info.adapter_name,
                app.config.render.radiance_cascades,
            );
        }
        let mut runtime = HeadlessAgentRuntime::new(gpu, app, w, h, headless_fps, frame_budget);

        // Warm up fonts, initial egui layout, and map_rect before accepting agent HTTP commands.
        let mut warmup_pkts = Vec::new();
        for _ in 0..3 {
            runtime.step_frame(Vec::new(), egui::Modifiers::NONE, Some(0.016), &mut warmup_pkts);
        }
        // Reset wall-clock cadence stats after warmup so `GET /state` immediately reports paced FPS.
        runtime.reset_frame_timing();

        let (server, cmd_rx) = crate::agent_api::AgentApiServer::bind(port)?;
        let bound_port = server.port();

        let ready_json = serde_json::json!({
            "ready": true,
            "port": bound_port,
            "adapter": runtime.gpu.info.adapter_name,
            "backend": runtime.gpu.info.backend,
            "device_type": runtime.gpu.info.device_type,
            "viewport": [w, h],
            "headless_fps": headless_fps,
            "pid": std::process::id(),
        });
        println!("{ready_json}");
        let _ = std::io::stdout().flush();

        const EVENT_POLL_INTERVAL: Duration = Duration::from_millis(10);
        let mut event_waiters: Vec<PendingEventWaiter> = Vec::new();
        let mut next_render_at = frame_budget.map_or_else(Instant::now, |b| Instant::now() + b);
        let mut next_event_poll_at: Option<Instant> = None;

        loop {
            // 1. Drain any already-queued HTTP requests first so HTTP latency stays < 5 ms even in
            //    uncapped (`--headless-fps 0`) mode.
            let mut should_shutdown = false;
            let frames_before_cmds = runtime.frames_rendered;
            let mut handled_any_cmd = false;
            while let Ok(req) = cmd_rx.try_recv() {
                handled_any_cmd = true;
                runtime.handle_request(req, &mut event_waiters, &mut should_shutdown);
                if should_shutdown {
                    break;
                }
            }
            if should_shutdown {
                runtime.flush_event_waiters(&mut event_waiters, true);
                std::thread::sleep(Duration::from_millis(35));
                break;
            }
            if handled_any_cmd {
                if !event_waiters.is_empty() {
                    runtime.flush_event_waiters(&mut event_waiters, false);
                }
                if let Some(budget) = frame_budget {
                    if runtime.frames_rendered > frames_before_cmds {
                        // A command just rendered at least one fresh GPU frame; pace the next
                        // idle render a full frame budget out so bursts don't double-render.
                        next_render_at = Instant::now() + budget;
                    }
                }
            }

            // 2. Render one GPU frame when the phase-locked deadline arrives (or uncapped).
            let now = Instant::now();
            let render_due = match frame_budget {
                None => true,
                Some(budget) => {
                    let early_tol = (budget / 8).min(Duration::from_micros(500));
                    now + early_tol >= next_render_at
                }
            };
            if render_due {
                let frame_start = now;
                let mut idle_pkts = Vec::new();
                let mods = runtime.held_modifiers;
                runtime.step_frame(Vec::new(), mods, None, &mut idle_pkts);
                if !event_waiters.is_empty() {
                    runtime.flush_event_waiters(&mut event_waiters, false);
                }
                if let Some(budget) = frame_budget {
                    next_render_at = advance_headless_frame_deadline(
                        next_render_at,
                        frame_start,
                        Instant::now(),
                        budget,
                    );
                }
                continue;
            }

            // 3. Lightweight network / held-movement / event-waiter polling (ZERO GPU work!).
            let needs_fast_poll =
                !event_waiters.is_empty() || runtime.app.workspace.has_held_keys();
            if needs_fast_poll {
                if next_event_poll_at.is_none_or(|t| now >= t) {
                    runtime.poll_background_events(&mut event_waiters);
                    next_event_poll_at = Some(Instant::now() + EVENT_POLL_INTERVAL);
                }
            } else {
                next_event_poll_at = None;
            }

            // 4. Compute exact remaining frame budget until next render, event poll, or waiter deadline.
            let now = Instant::now();
            let mut wake_at = next_render_at;
            if let Some(poll_at) = next_event_poll_at {
                if poll_at < wake_at {
                    wake_at = poll_at;
                }
            }
            for w in &event_waiters {
                if w.deadline < wake_at {
                    wake_at = w.deadline;
                }
            }
            let wait = wake_at.saturating_duration_since(now);

            // 5. Interruptible wait on `cmd_rx`: sleeps for remaining frame budget with ~0% CPU/GPU
            //    while waking in < 0.1 ms the instant any HTTP request arrives!
            match cmd_rx.recv_timeout(wait) {
                Ok(req) => {
                    let frames_before = runtime.frames_rendered;
                    runtime.handle_request(req, &mut event_waiters, &mut should_shutdown);
                    if should_shutdown {
                        runtime.flush_event_waiters(&mut event_waiters, true);
                        std::thread::sleep(Duration::from_millis(35));
                        break;
                    }
                    while let Ok(more) = cmd_rx.try_recv() {
                        runtime.handle_request(more, &mut event_waiters, &mut should_shutdown);
                        if should_shutdown {
                            break;
                        }
                    }
                    if should_shutdown {
                        runtime.flush_event_waiters(&mut event_waiters, true);
                        std::thread::sleep(Duration::from_millis(35));
                        break;
                    }
                    if !event_waiters.is_empty() {
                        runtime.flush_event_waiters(&mut event_waiters, false);
                    }
                    if let Some(budget) = frame_budget {
                        if runtime.frames_rendered > frames_before {
                            next_render_at = Instant::now() + budget;
                        }
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }

        runtime.flush_event_waiters(&mut event_waiters, true);
        runtime.app.disconnect();
        server.stop();
        Ok(())
    }

    pub(crate) fn set_wake_callbacks(
        &mut self,
        ui_wake: Option<Arc<dyn Fn() + Send + Sync>>,
        session_wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) {
        self.ui_wake_cb = ui_wake;
        self.session_wake_cb = session_wake;
        self.web_launcher
            .bg_tx
            .set_wake_callback(self.ui_wake_cb.clone());
        if let Some(bridge) = self.ui_bridge.as_ref() {
            bridge.set_wake_callback(self.ui_wake_cb.clone());
        }
        self.assets.set_wake_callback(self.session_wake_cb.clone());
        if let Some(ws) = self.ws.as_ref() {
            ws.set_wake_callback(self.session_wake_cb.clone());
        }
    }

    pub(crate) fn set_launcher_bg_wake_callback(
        &mut self,
        bg_wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) {
        self.web_launcher.bg_tx.set_wake_callback(bg_wake);
    }

    pub(crate) fn set_compositor_wake_callback(
        &mut self,
        comp_wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) {
        self.compositor_wake_cb = comp_wake;
    }

    /// Spawn background shader/pipeline compilation (`dmrun-compositor-init`, 8 MiB stack for Naga)
    /// so `WgpuCompositor` never blocks the Win32 `winit` UI message pump (eliminates Windows
    /// `(Not Responding)` ghost windows on DX12/WARP/slow GPUs).
    fn start_background_compositor_init(&self, state: &mut GpuSurfaceState) {
        if state.compositor.is_some()
            || state.pending_compositor.is_some()
            || state.bg_compositor_failed
            || state.gpu.is_device_lost()
        {
            return;
        }
        let device = state.gpu.device.clone();
        let queue = state.gpu.queue.clone();
        let supports_view_formats = state.gpu.supports_view_formats;
        let memory_tier = state.gpu.info.memory_tier();
        let dedicated_vram_mb = state.gpu.info.dedicated_vram_mb;
        let device_lost = Arc::clone(&state.gpu.device_lost);
        let init_width = state.surface_config.width.max(480);
        let init_height = state.surface_config.height.max(480);
        let surface_format = state.surface_config.format;
        let prewarm_fog = self.config.render.fog_of_war;
        let wake_cb = self.compositor_wake_cb.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let (tx, rx) = std::sync::mpsc::channel();
        let tx_bg = tx.clone();

        let spawn_res = std::thread::Builder::new()
            .name("dmrun-compositor-init".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let build_start = Instant::now();
                let Some(comp) = WgpuCompositor::new_for_background_init(
                    &device,
                    &queue,
                    init_width,
                    init_height,
                    supports_view_formats,
                    memory_tier,
                    dedicated_vram_mb,
                    surface_format,
                    prewarm_fog,
                    &cancel_bg,
                    &device_lost,
                ) else {
                    return;
                };
                if cancel_bg.load(Ordering::Acquire) || device_lost.load(Ordering::Acquire) {
                    return;
                }
                let build_dur = build_start.elapsed();
                if tx_bg.send((comp, build_dur)).is_ok() {
                    if let Some(cb) = wake_cb {
                        cb();
                    }
                }
            });

        match spawn_res {
            Ok(_join) => {
                state.pending_compositor = Some(PendingCompositorInit { rx, cancel });
            }
            Err(err) => {
                tracing::warn!(
                    "Failed to spawn dmrun-compositor-init background thread ({err}); falling back to synchronous init"
                );
                let build_start = Instant::now();
                let mut comp = WgpuCompositor::new_for_gpu(&state.gpu, init_width, init_height);
                comp.prewarm_interactive_pipelines(&state.gpu.device, surface_format);
                let _ = tx.send((comp, build_start.elapsed()));
                state.pending_compositor = Some(PendingCompositorInit { rx, cancel });
            }
        }
    }

    /// Non-blockingly poll the background `dmrun-compositor-init` channel and install the ready
    /// `WgpuCompositor` onto `state`, flushing queued updates and logging `compositor_ready`.
    fn poll_background_compositor_init(
        &mut self,
        state: &mut GpuSurfaceState,
        now_s: f64,
        time_ds: f64,
    ) -> bool {
        let recv_res = match state.pending_compositor.as_ref() {
            Some(pending) => pending.rx.try_recv(),
            None => return false,
        };
        match recv_res {
            Ok((mut comp, build_dur)) => {
                state.pending_compositor = None;
                if let Some(sr) = self.stage_rect {
                    comp.set_stage_viewport(
                        sr.phys_x.max(0) as u32,
                        sr.phys_y.max(0) as u32,
                        sr.phys_w,
                        sr.phys_h,
                    );
                }
                self.log_compositor_ready_milestone(build_dur);
                self.flush_compositor_updates(&mut comp, now_s, time_ds);
                state.compositor = Some(comp);
                self.swapchain_dirty = true;
                self.static_present_count = 0;
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                state.pending_compositor = None;
                if !state.gpu.is_device_lost() {
                    tracing::error!(
                        "dmrun-compositor-init thread exited without delivering compositor; falling back to synchronous init"
                    );
                    state.bg_compositor_failed = true;
                }
                false
            }
        }
    }

    fn start_ui_bridge_if_needed(&mut self) -> Result<&UiBridgeHandle, String> {
        if self.ui_bridge.is_none() {
            let remote = self.active_endpoint.as_ref().map(|e| e.http_base.clone());
            let bridge = UiBridgeServer::start(
                self.rt.handle(),
                UiBridgeConfig {
                    cache_dir: Some(self.server_cache.ui_dir.clone()),
                    remote_server_url: remote.clone(),
                    ..Default::default()
                },
            )
            .map_err(|e| format!("Failed starting loopback UiBridgeServer: {e}"))?;
            bridge.set_wake_callback(self.ui_wake_cb.clone());
            bridge.set_acoustic_hud(self.config.audio.acoustic_hud);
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
        let mut dcomp_failed = false;
        if let Some(state) = self.gpu_state.as_mut() {
            if let Some(host) = state.native_webview.as_mut() {
                if !host.is_visible() {
                    let _ = host.set_visible(true);
                    if let Err(err) = host.commit() {
                        tracing::error!("DirectComposition Commit failed: {err}");
                        dcomp_failed = true;
                    }
                }
            }
        }
        if dcomp_failed {
            self.gpu_recovery.request_recovery(true);
        }
        self.sync_launcher_webview_suspension();
    }

    /// Suspend a minimized Launcher window's WebView2 renderer (via `ICoreWebView2_3::TrySuspend`)
    /// and resume it promptly when restored, focused, or leaving Launcher mode.
    fn sync_launcher_webview_suspension(&mut self) {
        let is_launcher = matches!(self.screen, AppScreen::Launcher)
            && !self.launch_opts.is_game_window_mode();
        let Some(state) = self.gpu_state.as_mut() else {
            return;
        };
        let minimized = state.window.is_minimized() == Some(true);
        let Some(host) = state.native_webview.as_mut() else {
            return;
        };
        if is_launcher && minimized && self.pending_initial_reveal.is_none() {
            host.try_suspend();
        } else {
            host.resume();
        }
    }

    /// Safely call `surface.configure(...)` ONLY when the GPU device is healthy.
    /// Returns `false` and schedules safe GPU recovery if the device is lost or becomes lost.
    fn safe_configure_surface(&mut self, state: &mut GpuSurfaceState) -> bool {
        if self.gpu_recovery.is_recovery_pending() || state.gpu.is_device_lost() {
            self.gpu_recovery.request_recovery(false);
            return false;
        }
        state
            .surface
            .configure(&state.gpu.device, &state.surface_config);
        if state.gpu.is_device_lost() {
            self.gpu_recovery.request_recovery(false);
            return false;
        }
        true
    }

    /// Commit DirectComposition visual tree changes and flag DComp+GPU recovery on `HRESULT` error.
    fn safe_dcomp_commit(&mut self, host: &NativeWebViewHost) -> bool {
        match host.commit() {
            Ok(()) => true,
            Err(err) => {
                tracing::error!("DirectComposition Commit failed (scheduling recovery): {err}");
                self.gpu_recovery.request_recovery(true);
                false
            }
        }
    }

    /// Whether the Launcher-only Native WebView screen has finished presenting its static backdrop
    /// and can park at low idle frequency with zero DX12 polling until an event arrives.
    fn is_launcher_gpu_idle(&self, state: &GpuSurfaceState) -> bool {
        matches!(self.screen, AppScreen::Launcher)
            && !self.swapchain_dirty
            && self.static_present_count >= 2
            && self.pending_initial_reveal.is_none()
            && state
                .native_webview
                .as_ref()
                .is_some_and(|h| h.is_visible())
    }

    fn launcher_idle_interval(&self) -> Duration {
        let has_active_bg_task = self.launch_preflight_in_flight.is_some()
            || self.passport_exchange_in_flight.is_some()
            || self.updater_quit_at.is_some()
            || self.pending_launch.is_some();
        compute_launcher_idle_interval(self.window_focused, self.window_occluded, has_active_bg_task)
    }

    /// Tear down a lost `GpuContext` + `wgpu::Surface` + `WgpuCompositor` while keeping the top-level
    /// `winit::Window` and `NativeWebViewHost` alive for safe rate-limited recreation.
    fn detach_gpu_state_for_recovery(&mut self, old_state: GpuSurfaceState) {
        let GpuSurfaceState {
            window,
            surface,
            surface_config,
            gpu,
            egui,
            compositor,
            pending_compositor,
            native_webview,
            ..
        } = old_state;
        if let Some(host) = native_webview.as_ref() {
            let _ = host.detach_map_visual_content();
        }
        drop(pending_compositor);
        drop(compositor);
        drop(egui);
        drop(surface);
        drop(gpu);
        self.swapchain_resize_debouncer.clear();
        self.gpu_recovery_detached = Some(DetachedWindowHost {
            window,
            native_webview,
            last_surface_size: (surface_config.width.max(1), surface_config.height.max(1)),
        });
    }

    /// Recreate `GpuContext` + `wgpu::Surface` (and optionally rebuild the DirectComposition tree)
    /// from a detached window host. Leaves `compositor = None` so `WgpuCompositor` rebuilds lazily
    /// on the next frame with zero server disconnect.
    fn recover_gpu_device(
        &mut self,
        mut detached: DetachedWindowHost,
        rebuild_dcomp: bool,
    ) -> Result<GpuSurfaceState, (DetachedWindowHost, String)> {
        if rebuild_dcomp {
            if let Some(host) = detached.native_webview.as_mut() {
                if let Err(err) = host.rebuild_dcomp_tree() {
                    return Err((
                        detached,
                        format!("DirectComposition visual tree rebuild failed: {err}"),
                    ));
                }
            }
        }

        let gpu_pref = gpu_name(self.config.render.gpu_preference).to_string();
        let (gpu, surface) = match create_gpu_and_surface_for_window(
            &detached.window,
            detached.native_webview.as_ref(),
            &gpu_pref,
        ) {
            Ok(pair) => pair,
            Err(err) => return Err((detached, err)),
        };

        let inner = detached.window.inner_size();
        #[cfg(all(target_os = "windows", feature = "webview"))]
        let (raw_w, raw_h) =
            crate::native_webview::windows_dcomp::client_rect_physical_size_for_window(
                &detached.window,
            )
            .unwrap_or((inner.width, inner.height));
        #[cfg(not(all(target_os = "windows", feature = "webview")))]
        let (raw_w, raw_h) = (inner.width, inner.height);
        let width = if raw_w > 0 {
            raw_w
        } else {
            detached.last_surface_size.0.max(1)
        };
        let height = if raw_h > 0 {
            raw_h
        } else {
            detached.last_surface_size.1.max(1)
        };

        let caps = surface.get_capabilities(&gpu.adapter);
        if caps.formats.is_empty() || caps.alpha_modes.is_empty() {
            drop(surface);
            drop(gpu);
            return Err((
                detached,
                "Recreated GPU surface reported no compatible formats/alpha modes".to_string(),
            ));
        }
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let is_software_gpu = gpu.info.is_software();
        if is_software_gpu
            && self
                .config
                .auto_tune_for_software_adapter(self.launch_opts.radiance_cascades)
        {
            tracing::info!(
                "Auto-tuned render settings after GPU recovery onto software adapter '{}' (radiance_cascades={})",
                gpu.info.adapter_name,
                self.config.render.radiance_cascades,
            );
        }
        let eff_max_fps = effective_max_fps(self.config.render.max_fps, is_software_gpu);
        let present_mode = select_present_mode(
            &caps.present_modes,
            effective_swapchain_vsync(self.config.render.vsync, eff_max_fps),
        );
        let present_modes = caps.present_modes;
        let is_launcher_only = detached.native_webview.is_some()
            && !self.launch_opts.is_game_window_mode()
            && matches!(self.screen, AppScreen::Launcher);
        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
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
        if gpu.is_device_lost() {
            drop(surface);
            drop(gpu);
            return Err((
                detached,
                "Recreated GPU device reported device-lost immediately after configure".to_string(),
            ));
        }
        if let Some(host) = detached.native_webview.as_mut() {
            host.set_map_scale(1.0, 1.0);
            let _ = host.resize(width, height, self.cached_scale_factor);
            if let Err(err) = host.commit() {
                drop(surface);
                drop(gpu);
                return Err((detached, format!("DirectComposition Commit after recovery failed: {err}")));
            }
        }

        self.cached_gpu_info = gpu.info.clone();
        self.live_window_phys_size = Some((width, height));
        self.swapchain_resize_debouncer.clear();
        self.swapchain_dirty = true;
        self.static_present_count = 0;
        self.last_rendered_at = None;
        self.frame_time_tracker.reset();
        self.frame_clock.reset();
        self.pending_viewport_config = Some(self.effective_viewport_config());
        if let Some(css) = self.workspace.map_text_style() {
            self.pending_skin_maptext_style = Some(css);
        }

        tracing::warn!(
            "Recovered GPU device cleanly: {} ({}, {}x{}, rebuild_dcomp={rebuild_dcomp})",
            gpu.info.adapter_name,
            gpu.info.backend,
            width,
            height,
        );

        Ok(GpuSurfaceState {
            window: detached.window,
            surface,
            surface_config,
            present_modes,
            gpu,
            egui: None,
            compositor: None,
            pending_compositor: None,
            bg_compositor_failed: false,
            native_webview: detached.native_webview,
            pending_gpu_frames: Arc::new(AtomicU32::new(0)),
        })
    }

    /// Drive non-blocking rate-limited GPU recovery while keeping UI bridge & OS events responsive.
    fn drive_detached_gpu_recovery(
        &mut self,
        event_loop: &ActiveEventLoop,
        now_s: f64,
        now_ms: f64,
        time_ds: f64,
    ) {
        if self.pending_initial_reveal.is_some() {
            if let Some(detached) = self.gpu_recovery_detached.as_ref() {
                self.pending_initial_reveal = None;
                detached.window.set_visible(true);
                detached.window.focus_window();
                self.log_window_revealed_once();
            }
        }
        if let Some(detached) = self.gpu_recovery_detached.as_mut() {
            if let Some(host) = detached.native_webview.as_mut() {
                for ev in host.poll_events() {
                    if let NativeWebViewEvent::ProcessFailed { kind, recreated } = ev {
                        tracing::error!(
                            "WebView ProcessFailed during GPU recovery (kind={kind}, recreated={recreated})"
                        );
                        self.shell_rehydrate_needed = true;
                    }
                }
                if host.take_dcomp_commit_failed() {
                    self.gpu_recovery.request_recovery(true);
                }
                let _ = host.take_gpu_health_check_needed();
            }
        }
        self.drain_ui_bridge_events(None, now_ms, now_s, time_ds);
        if self.pending_quit {
            self.begin_fast_quit(event_loop, None);
            return;
        }

        let now = Instant::now();
        match self.gpu_recovery.next_action(now) {
            GpuRecoveryAction::Idle => {
                self.gpu_recovery.request_recovery(false);
                self.next_redraw_at = Some(now + Duration::from_millis(50));
            }
            GpuRecoveryAction::CooldownWait(rem) => {
                self.next_redraw_at =
                    Some(now + rem.clamp(Duration::from_millis(50), Duration::from_millis(500)));
            }
            GpuRecoveryAction::AttemptNow { rebuild_dcomp } => {
                let Some(detached) = self.gpu_recovery_detached.take() else {
                    return;
                };
                self.gpu_recovery.mark_attempt_started(now);
                let attempt_num = self.gpu_recovery.attempts();
                tracing::warn!(
                    "Attempting GPU device recovery (attempt {attempt_num}/{}, rebuild_dcomp={rebuild_dcomp})",
                    GpuRecoveryState::MAX_ATTEMPTS
                );
                match self.recover_gpu_device(detached, rebuild_dcomp) {
                    Ok(new_state) => {
                        self.gpu_recovery.mark_recovery_succeeded();
                        self.scene_pace.reset();
                        new_state.window.request_redraw();
                        self.gpu_state = Some(new_state);
                        self.next_redraw_at = Some(Instant::now());
                        self.toasts.push(
                            UiLocale::from_code(&self.config.locale)
                                .tr("显卡驱动已重置，画面已自动恢复", "GPU driver reset detected; renderer recovered"),
                            ToastSeverity::Warning,
                            4.0,
                        );
                    }
                    Err((detached, err)) => {
                        tracing::error!(
                            "GPU device recovery attempt {attempt_num} failed (will retry after cooldown): {err}"
                        );
                        self.gpu_recovery_detached = Some(detached);
                        self.gpu_recovery.mark_recovery_failed();
                        self.next_redraw_at = Some(Instant::now() + Duration::from_millis(500));
                    }
                }
            }
            GpuRecoveryAction::Exhausted => {
                if self.pending_initial_reveal.is_some() {
                    if let Some(detached) = self.gpu_recovery_detached.as_ref() {
                        self.pending_initial_reveal = None;
                        detached.window.set_visible(true);
                        detached.window.focus_window();
                        self.log_window_revealed_once();
                    }
                }
                if self.gpu_recovery.take_exhausted_log_once() {
                    tracing::error!(
                        "GPU device recovery exhausted after {} attempts; keeping UI event loop responsive",
                        GpuRecoveryState::MAX_ATTEMPTS
                    );
                    self.toasts.push(
                        UiLocale::from_code(&self.config.locale).tr(
                            "显卡设备恢复失败，请重启客户端",
                            "GPU device recovery failed; please restart client",
                        ),
                        ToastSeverity::Error,
                        8.0,
                    );
                }
                self.next_redraw_at = Some(now + Duration::from_millis(500));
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

    pub(super) fn current_ad_frame_active(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.ad_frame_active)
    }

    #[cfg_attr(not(all(target_os = "linux", feature = "webview")), allow(dead_code))]
    pub(super) fn take_pending_ad_frame_active(&mut self) -> Option<Arc<AtomicBool>> {
        self.pending_ad_frame_active.take()
    }

    fn connect(
        &mut self,
        endpoint: ServerEndpoint,
        player_name: String,
        session_token: Option<String>,
        title: String,
    ) {
        self.disconnect_inner(false);
        self.byond_connect_target = None;
        self.byond_ad_satisfied_for = None;
        self.start_session(endpoint, player_name, session_token, title);
    }

    pub(super) fn connect_byond(
        &mut self,
        upstream_byond_url: &str,
        title: String,
        account: Option<ByondAccountStdin>,
    ) {
        self.byond_ad_satisfied_for = None;
        self.connect_byond_inner(upstream_byond_url, title, account, false);
    }

    fn connect_byond_reconnect(
        &mut self,
        upstream_byond_url: &str,
        title: String,
        account: Option<ByondAccountStdin>,
    ) {
        let same_session = self.byond_ad_satisfied_for.as_deref() == Some(upstream_byond_url);
        self.connect_byond_inner(upstream_byond_url, title, account, same_session);
    }

    fn mark_byond_session_live(&mut self) {
        if !self.ad_frame_active.load(Ordering::Acquire) {
            if let Some((ref byond_url, _, _)) = self.byond_connect_target {
                self.byond_ad_satisfied_for = Some(byond_url.clone());
            }
        }
    }

    fn connect_byond_inner(
        &mut self,
        upstream_byond_url: &str,
        title: String,
        account: Option<ByondAccountStdin>,
        same_session_reconnect: bool,
    ) {
        let locale = UiLocale::from_code(&self.config.locale);
        self.disconnect_inner(false);

        let auth = account
            .as_ref()
            .map(ByondAccountStdin::to_loopback_auth)
            .unwrap_or(dmrun_bridge::loopback::LoopbackAuth::Guest);
        let player_name = account
            .as_ref()
            .map(|a| a.key.clone())
            .filter(|k| !k.trim().is_empty())
            .unwrap_or_else(|| "Guest".to_string());

        let mut cfg = dmrun_bridge::loopback::LoopbackConfig::new(upstream_byond_url, auth);
        cfg.ad_policy = dmrun_bridge::ad_gate::AdPolicy::compiled();
        cfg.cooldown = Some(dmrun_bridge::ad_gate::AdCooldownTracker::with_file(
            default_byond_ad_cooldown_path(),
        ));
        cfg.static_cache_dir = self.server_cache.bridge_root_override();
        cfg.same_session_reconnect = same_session_reconnect;

        match dmrun_bridge::loopback::LoopbackBridge::start(cfg) {
            Ok(bridge) => {
                let endpoint = ServerEndpoint::loopback_bridge(bridge.port(), title.clone());
                register_loopback_bridge_token(&endpoint.http_base, bridge.auth_token());
                let ad_flag = bridge.ad_active();
                self.ad_frame_active = Arc::clone(&ad_flag);
                self.pending_ad_frame_active = Some(Arc::clone(&ad_flag));
                if let Some(wv) = self
                    .gpu_state
                    .as_mut()
                    .and_then(|s| s.native_webview.as_mut())
                {
                    wv.set_ad_frame_active(ad_flag);
                }
                self.byond_bridge = Some((endpoint.http_base.clone(), bridge));
                self.byond_connect_target =
                    Some((upstream_byond_url.to_string(), title.clone(), account));
                self.start_session(endpoint, player_name, None, title);
            }
            Err(err) => {
                tracing::error!("Failed to start embedded BYOND LoopbackBridge: {err}");
                self.emit_toast(
                    format!(
                        "{} {err}",
                        locale.tr(
                            "无法启动内置 BYOND 桥接服务：",
                            "Failed to start embedded BYOND bridge:",
                        )
                    ),
                    ToastSeverity::Error,
                    6.0,
                );
            }
        }
    }

    fn start_session(
        &mut self,
        endpoint: ServerEndpoint,
        player_name: String,
        session_token: Option<String>,
        title: String,
    ) {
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
        let is_loopback_bridge = endpoint.bridge_token().is_some();
        let token_key = AppConfig::token_key(&endpoint.http_base, &player_name);
        let saved_name_token = if is_loopback_bridge {
            String::new()
        } else {
            self.config
                .name_tokens
                .get(&token_key)
                .cloned()
                .unwrap_or_default()
        };

        let opts = WsConnectOptions {
            key: player_name.clone(),
            token: saved_name_token,
            session: if is_loopback_bridge {
                None
            } else {
                session_token
            },
            rejoin_from: self.warm_rejoin.and_then(|n| n.previous_boot),
            locale: self.config.locale.clone(),
            sight_shade: self.config.render.fog_of_war,
            compress_deflate: !is_loopback_bridge,
            delegate_winget_to_ui: self.ui_bridge.is_some(),
            ..WsConnectOptions::default()
        };

        self.has_custom_map_cursor = false;
        self.workspace.reset_for_connection(title.clone());
        self.workspace
            .set_http_origin(Some(endpoint.http_base.clone()));
        self.webview
            .set_http_origin(Some(endpoint.http_base.clone()));
        if self.warm_rejoin.is_none() {
            self.assets
                .attach_endpoint(self.rt.handle(), endpoint.clone());
        } else if let Some(bridge) = self.ui_bridge.as_ref() {
            bridge.send_session_reset();
        }
        self.audio
            .attach_endpoint(self.rt.handle(), endpoint.clone());
        let prefer_bin = if is_loopback_bridge {
            false
        } else {
            match std::env::var("DMRUN_VIEW_BIN") {
                Ok(v) if v == "0" || v.eq_ignore_ascii_case("false") => false,
                Ok(v) if v == "1" || v.eq_ignore_ascii_case("true") => true,
                _ => self.config.prefer_binary_view,
            }
        };
        // Reset per-session bridge state & push `native_init` / `native_mode` BEFORE spawning
        // the WebSocket task so early server frames (`world_cache_scope`, `browse_rsc`, `skin`,
        // `browse(browseroutput)`, `winget`) can never race ahead of `set_remote_server()` and
        // get wiped or answered with stale state.
        self.last_skin_packet = None;
        self.last_docked_browse.clear();
        if let Some(bridge) = self.ui_bridge.as_ref() {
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
        let handle =
            spawn_session_with_binary_opt_in(self.rt.handle(), endpoint.clone(), opts, prefer_bin);
        handle.set_wake_callback(self.session_wake_cb.clone());
        self.spawn_rsc_manifest_sync(endpoint.clone(), false);
        self.active_endpoint = Some(endpoint);
        self.ws = Some(handle);
        self.last_ws_viewport = None;
        if self.config.auto_save_replay_on_exit
            && self.replay.playback.is_none()
            && !self.is_automated_run()
        {
            self.replay.record_with_mode(true, true);
            self.replay_reply(serde_json::json!({}));
        }
        self.screen = AppScreen::Workspace;
        self.swapchain_dirty = true;
        self.static_present_count = 0;
        self.egui_needs_repaint = true;
        self.next_redraw_at = None;
        self.sync_native_webview_visibility();
        self.sync_high_res_timer();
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
                normalize_studio_url_and_token(&remote_url, &remote_token).map_err(|err| {
                    if is_zh {
                        format!("远程 Studio 地址无效：{err}")
                    } else {
                        err
                    }
                })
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
                let emit_stage = |tx_prog: &LauncherBgSender,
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
        if !frame_ms.is_finite() || frame_ms <= 0.0 {
            return;
        }
        let clamped = frame_ms.clamp(0.5, 250.0);
        self.settings_drawer.record_frame_time(clamped);
        if self.frame_history_ms.len() >= MAX_FRAME_HISTORY_SAMPLES {
            self.frame_history_ms.pop_front();
        }
        self.frame_history_ms.push_back(clamped);
    }

    fn reset_frame_telemetry(&mut self) {
        self.frame_history_ms.clear();
        self.frame_time_tracker.reset();
        let seed_fps = if self.config.render.max_fps > 0 {
            self.config.render.max_fps as f32
        } else {
            60.0
        };
        self.settings_drawer.reset_frame_times(seed_fps);
    }

    /// Single source of truth for `(fps, avg_ms, p99_ms)` shared by the window title bar
    /// (`push_status_telemetry`) and the Settings/F3 telemetry drawer (`push_telemetry_if_enabled`).
    fn frame_telemetry_summary(&self) -> (f32, f32, f32) {
        if self.frame_history_ms.is_empty() {
            let fps = self.settings_drawer.last_fps;
            let avg_ms = if fps > 0.01 { 1000.0 / fps } else { 0.0 };
            return (fps, avg_ms, avg_ms);
        }
        let sum: f32 = self.frame_history_ms.iter().sum();
        let avg_ms = sum / self.frame_history_ms.len() as f32;
        let mut sorted: Vec<f32> = self.frame_history_ms.iter().copied().collect();
        sorted.sort_by(f32::total_cmp);
        let idx = ((sorted.len() as f32 * 0.99).ceil() as usize)
            .saturating_sub(1)
            .min(sorted.len() - 1);
        let p99_ms = sorted[idx];
        let fps = if avg_ms > 1e-4 {
            1000.0 / avg_ms
        } else {
            self.settings_drawer.last_fps
        };
        (fps, avg_ms, p99_ms)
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

    fn push_telemetry_if_enabled(
        &mut self,
        gpu_info: &GpuBackendInfo,
        render_tel: Option<&RenderTelemetry>,
    ) {
        if !self.telemetry_stream_enabled && !self.workspace.show_perf_hud {
            return;
        }
        let min_interval = if !self.window_focused {
            Duration::from_millis(2000)
        } else if cfg!(target_os = "linux") {
            // Match `push_status_telemetry` (500 ms) so Linux GTK3 WebKitGTK doesn't perform
            // 4 full-window BufferSHM redraws/sec whenever F3 HUD or Settings telemetry is open.
            Duration::from_millis(500)
        } else {
            Duration::from_millis(250)
        };
        if self.last_telemetry_push.elapsed() < min_interval {
            return;
        }
        self.last_telemetry_push = Instant::now();
        let Some(bridge) = self.ui_bridge.as_ref() else {
            return;
        };

        let samples: Vec<f32> = self.frame_history_ms.iter().copied().collect();
        let (fps, avg_ms, p99_ms) = self.frame_telemetry_summary();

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

    fn effective_viewport_config(&self) -> ViewportConfig {
        self.config
            .render
            .scaling_mode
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

    fn apply_map_cursor_state(&mut self, active: bool) {
        self.has_custom_map_cursor = active;
        self.workspace.set_has_custom_map_cursor(active);
        if active && self.stage_pointer.drag_ghost.take().is_some() {
            self.swapchain_dirty = true;
        }
    }

    fn reset_round_state(&mut self) {
        self.auto_save_session_replay_if_enabled();
        if self.replay.recording() {
            let full = self.config.auto_save_replay_on_exit || self.replay.is_full_session();
            self.replay.record(false);
            self.replay.record_with_mode(true, full);
        }
        self.pending_round_reset = true;
        self.pending_reconnect = false;
        self.pointer_mods = Default::default();
        self.key_mods_alt = false;
        self.camera = CameraFollow::new(self.config.render.smooth_camera);
        self.server_wt = 0.;
        self.server_tl = 0.5;
        self.auto_observe_topic_sent = false;
        self.pending_skin_maptext_style = None;
        self.webview.set_cache_scope(None);
        self.current_view = None;
        self.hit_test_cache.clear();
        self.view_rev = self.view_rev.wrapping_add(1);
        self.audio.detach();
        self.webview.clear();
        self.known_webview_ids.clear();
        self.pending_clock_sync = None;
        self.server_wt_anchor = None;
        self.pending_flicks.clear();
        self.pending_animates.clear();
        self.stage_pointer = StagePointerState::default();
        self.workspace.hovered_name = None;
        self.scene_pace.bump_inputs();
        self.has_custom_map_cursor = false;
        self.workspace.set_has_custom_map_cursor(false);
        self.last_view_meta = None;
        self.last_skin_packet = None;
        self.last_docked_browse.clear();
        self.submaps_dirty = false;
        self.had_submaps = false;
        self.cache_scope = None;
        self.map_format = None;
        self.hit_test_cache.set_map_format(None);
    }

    fn schedule_warm_rejoin(&mut self, notice: crate::protocol::ws::RebootNotice) {
        if let Some(ws) = self.ws.take() {
            ws.disconnect();
        }
        self.last_ws_viewport = None;
        self.reset_round_state();
        self.workspace
            .reset_for_connection(self.workspace.server_title.clone());
        self.pending_release_gpu_caches = false;
        self.warm_rejoin = Some(notice);
        let seed = self.start_instant.elapsed().subsec_nanos() as u64;
        self.retry_at = Some(Instant::now() + notice.delay(seed));
        self.next_redraw_at = self.retry_at;
    }

    fn disconnect_inner(&mut self, send_launcher_mode: bool) {
        self.auto_save_session_replay_if_enabled();
        self.replay.playback = None;
        self.replay.status = serde_json::Value::Null;
        self.retry_at = None;
        self.last_disconnect_intentional = true;
        self.exit_confirm_pending = false;
        if let Some(ws) = self.ws.take() {
            ws.disconnect();
        }
        if let Some((bridge_base, mut bridge)) = self.byond_bridge.take() {
            unregister_loopback_bridge_token(&bridge_base);
            bridge.shutdown();
        }
        self.ad_frame_active.store(false, Ordering::Release);
        self.last_ws_viewport = None;
        self.active_endpoint = None;
        self.warm_rejoin = None;
        self.assets.detach();
        self.pending_popout_commands
            .push_back(PopoutWindowCommand::CloseAll);
        self.reset_round_state();
        self.workspace.set_http_origin(None);
        self.workspace.set_cache_scope(None);
        if let Some(bridge) = self.ui_bridge.as_ref() {
            bridge.set_remote_server(None);
            bridge.send_session_reset();
            if send_launcher_mode {
                bridge.send_mode(NativeMode::Launcher);
            }
        }
        if send_launcher_mode {
            self.byond_ad_satisfied_for = None;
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
        self.egui_needs_repaint = true;
        self.next_redraw_at = None;
        self.scene_pace.reset();
        if let Some(state) = self.gpu_state.as_mut() {
            if let Some(comp) = state.compositor.as_mut() {
                comp.release_transient_caches(&state.gpu.device);
                self.pending_release_gpu_caches = false;
            }
        }
        if send_launcher_mode {
            self.sync_native_webview_visibility();
        }
        self.sync_high_res_timer();
    }

    /// Synchronize the Windows 1 ms high-resolution timer guard with live window/screen state
    /// so active Game Window rendering & headless/benchmark loops get accurate 1 ms wakeups
    /// while Launcher, minimized, occluded, and unfocused-idle windows release the timer.
    fn sync_high_res_timer(&mut self) {
        let is_minimized = self
            .gpu_state
            .as_ref()
            .and_then(|s| s.window.is_minimized())
            .unwrap_or(false);
        let is_headless_or_bench = self.launch_opts.headless_gpu
            || self.launch_opts.benchmark_frames.is_some()
            || self.launch_opts.agent_api_port.is_some()
            || self.bench.is_some();
        let active = should_activate_high_res_timer(
            matches!(self.screen, AppScreen::Workspace),
            self.window_focused,
            is_minimized,
            self.window_occluded,
            is_headless_or_bench,
        );
        self.high_res_timer.set_active(active);
    }

    /// Synchronize both the wgpu swapchain and the WebView2 composition bounds to the live
    /// physical client rectangle (`GetClientRect(hwnd)` on Windows) so zero black right/bottom
    /// margin can appear during startup, reveal, resize, or DPI scale changes.
    fn sync_window_and_webview_bounds(&mut self, state: &mut GpuSurfaceState) {
        self.pending_surface_resize = None;
        self.swapchain_resize_debouncer.clear();
        let win_size = state.window.inner_size();
        #[cfg(all(target_os = "windows", feature = "webview"))]
        let (w, h) =
            crate::native_webview::windows_dcomp::client_rect_physical_size_for_window(&state.window)
                .unwrap_or((win_size.width, win_size.height));
        #[cfg(not(all(target_os = "windows", feature = "webview")))]
        let (w, h) = (win_size.width, win_size.height);

        if w > 0 && h > 0 {
            self.live_window_phys_size = Some((w, h));
            let size_changed = state.surface_config.width != w || state.surface_config.height != h;
            if size_changed {
                state.surface_config.width = w;
                state.surface_config.height = h;
                if self.safe_configure_surface(state) {
                    self.swapchain_dirty = true;
                    self.static_present_count = 0;
                }
            }
            if let Some(host) = state.native_webview.as_mut() {
                if let Err(err) = host.resize_with_map_scale(
                    w,
                    h,
                    self.cached_scale_factor,
                    1.0,
                    1.0,
                    size_changed,
                ) {
                    if host.take_dcomp_commit_failed() {
                        tracing::error!(
                            "DirectComposition Commit failed during bounds sync (scheduling recovery): {err}"
                        );
                        self.gpu_recovery.request_recovery(true);
                    }
                }
            }
        }
    }

    fn flush_pending_webview_move(&mut self) {
        if let Some((x, y, mods)) = self.pending_webview_move.take() {
            self.last_webview_move_flushed_at = Some(Instant::now());
            if let Some(host) = self
                .gpu_state
                .as_mut()
                .and_then(|s| s.native_webview.as_mut())
            {
                if host.is_visible() {
                    let _ = host.forward_mouse_input(WebViewMouseEventKind::Move, x, y, mods);
                }
            }
        }
    }

    /// Rate-limit WebView2 `Move` forwarding to 250 Hz (4 ms) so 1 kHz gaming mice and
    /// uncapped 300–700 FPS render loops do not saturate synchronous cross-process COM IPC;
    /// returns `Some(next_due)` when deferred so `about_to_wait` schedules the trailing edge.
    #[inline]
    fn webview_move_flush_due(&self, now: Instant) -> Option<Instant> {
        let last = self.last_webview_move_flushed_at?;
        let next_due = last + WEBVIEW_MOVE_FLUSH_INTERVAL;
        (now < next_due).then_some(next_due)
    }

    fn flush_pending_webview_move_throttled(&mut self, now: Instant) -> Option<Instant> {
        self.pending_webview_move?;
        if let Some(next_due) = self.webview_move_flush_due(now) {
            return Some(next_due);
        }
        self.flush_pending_webview_move();
        None
    }

    fn flush_pending_webview_move_throttled_with_state(
        &mut self,
        state: &mut GpuSurfaceState,
        now: Instant,
    ) -> Option<Instant> {
        self.pending_webview_move?;
        if let Some(next_due) = self.webview_move_flush_due(now) {
            return Some(next_due);
        }
        if let Some((x, y, mods)) = self.pending_webview_move.take() {
            self.last_webview_move_flushed_at = Some(now);
            if let Some(host) = state.native_webview.as_mut() {
                if host.is_visible() {
                    let _ = host.forward_mouse_input(WebViewMouseEventKind::Move, x, y, mods);
                }
            }
        }
        None
    }

    /// Flush deferred WebView2 `MoveFocus` cleanly outside synchronous `WM_SETFOCUS` WndProc.
    fn flush_pending_webview_focus_with_state(&mut self, state: &mut GpuSurfaceState) {
        if !self.pending_webview_focus {
            return;
        }
        let Some(host) = state.native_webview.as_mut() else {
            self.pending_webview_focus = false;
            return;
        };
        if !host.is_visible() {
            self.pending_webview_focus = false;
            return;
        }
        if !host.is_ready() {
            return;
        }
        self.pending_webview_focus = false;
        if host.is_parent_window_foreground().unwrap_or(true) {
            let _ = host.forward_focus(true);
        }
    }

    fn flush_pending_webview_focus(&mut self) {
        if !self.pending_webview_focus {
            return;
        }
        if let Some(mut state) = self.gpu_state.take() {
            self.flush_pending_webview_focus_with_state(&mut state);
            self.gpu_state = Some(state);
        }
    }

    fn startup_elapsed_ms(&self) -> f64 {
        let origin = PROCESS_START.get().copied().unwrap_or(self.start_instant);
        origin.elapsed().as_secs_f64() * 1000.0
    }

    fn log_startup_milestone(&self, milestone: &str) {
        let elapsed_ms = self.startup_elapsed_ms();
        tracing::info!(
            target: "dmrun_client::startup",
            milestone,
            elapsed_ms = format_args!("{elapsed_ms:.1}"),
            game_window = self.launch_opts.is_game_window_mode(),
            "startup milestone: {milestone} ({elapsed_ms:.1} ms)",
        );
    }

    fn log_compositor_ready_milestone(&self, build_dur: Duration) {
        let elapsed_ms = self.startup_elapsed_ms();
        let build_ms = build_dur.as_secs_f64() * 1000.0;
        tracing::info!(
            target: "dmrun_client::startup",
            milestone = "compositor_ready",
            elapsed_ms = format_args!("{elapsed_ms:.1}"),
            build_ms = format_args!("{build_ms:.1}"),
            game_window = self.launch_opts.is_game_window_mode(),
            "startup milestone: compositor_ready ({elapsed_ms:.1} ms, build={build_ms:.1} ms)",
        );
    }

    fn log_window_revealed_once(&mut self) {
        if !self.startup_revealed_logged {
            self.startup_revealed_logged = true;
            self.log_startup_milestone("window_revealed");
        }
    }

    fn mark_dark_frame_presented(&mut self, window_visible_before_present: bool) {
        if !self.initial_dark_frame_presented {
            self.initial_dark_frame_presented = true;
            self.log_startup_milestone("first_dark_present");
        }
        if window_visible_before_present {
            self.revealed_frame_presented = true;
        }
    }

    /// Pure startup watchdog decision helper for an attached native WebView host.
    ///
    /// Guarantees a Win11 window can NEVER remain stuck on a frameless solid-black screen:
    /// - If WebView2 controller init stalls on the shared `user_data_dir` for >=6s, retries once
    ///   with an isolated per-process profile; if still unready after another 6s (or 12s total),
    ///   falls back to a standard decorated `egui` window.
    /// - If WebView2 controller is ready but the loopback shell (`native-shell.html`) has not
    ///   connected (`shell_ready == false`), retries navigation (up to 3 attempts) before falling
    ///   back cleanly to `egui` at 14s.
    pub(crate) fn evaluate_webview_startup_watchdog(
        attached_elapsed: Duration,
        isolated_retry_elapsed: Option<Duration>,
        host_ready: bool,
        shell_ready: bool,
        nav_retries: u8,
        nav_retry_due: bool,
    ) -> WebViewStartupAction {
        if shell_ready {
            return WebViewStartupAction::Healthy;
        }
        if !host_ready {
            if isolated_retry_elapsed.is_none() && attached_elapsed >= Duration::from_secs(6) {
                return WebViewStartupAction::RetryIsolatedProfile;
            }
            if isolated_retry_elapsed.is_some_and(|e| e >= Duration::from_secs(6))
                || attached_elapsed >= Duration::from_secs(12)
            {
                return WebViewStartupAction::FallbackToEgui;
            }
            return WebViewStartupAction::Wait;
        }
        if nav_retries >= 3 {
            return WebViewStartupAction::FallbackToEgui;
        }
        if nav_retry_due {
            return WebViewStartupAction::RetryNavigate;
        }
        if attached_elapsed >= Duration::from_secs(14) {
            return WebViewStartupAction::FallbackToEgui;
        }
        if (nav_retries == 0 && attached_elapsed >= Duration::from_secs(5))
            || (nav_retries == 1 && attached_elapsed >= Duration::from_secs(9))
        {
            return WebViewStartupAction::RetryNavigate;
        }
        WebViewStartupAction::Wait
    }

    /// Tear down a failed or wedged DirectComposition/WebView2 overlay host and switch the window
    /// cleanly to a standard decorated HWND surface + `egui` UI so the user is NEVER stranded on
    /// an unresponsive frameless black window.
    fn fallback_native_webview_to_egui(&mut self, old_state: GpuSurfaceState, reason: &str) {
        tracing::error!(
            "Native WebView unavailable ({reason}); falling back to decorated egui window"
        );
        self.webview_attached_at = None;
        self.webview_isolated_retry_at = None;
        self.webview_nav_retry_count = 0;
        self.webview_nav_retry_at = None;
        self.initial_webview_nav_completed = false;

        let GpuSurfaceState {
            window,
            surface,
            surface_config,
            gpu,
            egui,
            compositor,
            pending_compositor,
            native_webview,
            ..
        } = old_state;

        if let Some(host) = native_webview.as_ref() {
            let _ = host.detach_map_visual_content();
        }
        // Drop GPU resources bound to `map_visual` BEFORE dropping `native_webview` (DComp target).
        drop(pending_compositor);
        drop(compositor);
        drop(egui);
        drop(surface);
        drop(gpu);
        drop(native_webview);

        if let Some(bridge) = self.ui_bridge.take() {
            bridge.shutdown();
        }

        // `WindowsDCompHost::drop` hides the HWND to avoid a close flash; restore decorations and
        // explicitly reveal the fallback window so it is immediately interactive.
        self.frameless_active = false;
        self.pending_initial_reveal = None;
        window.set_decorations(true);
        crate::native_webview::reset_frameless_chrome(&window);
        window.set_visible(true);
        window.focus_window();
        self.log_window_revealed_once();

        self.cached_webview_backend = "egui-fallback".to_string();
        self.swapchain_resize_debouncer.clear();

        let detached = DetachedWindowHost {
            window,
            native_webview: None,
            last_surface_size: (surface_config.width.max(1), surface_config.height.max(1)),
        };
        match self.recover_gpu_device(detached, false) {
            Ok(mut recovered) => {
                self.gpu_recovery.mark_recovery_succeeded();
                if matches!(self.screen, AppScreen::Workspace)
                    && self.launch_opts.benchmark_frames.is_none()
                    && self.bench.is_none()
                {
                    self.start_background_compositor_init(&mut recovered);
                }
                recovered.window.request_redraw();
                self.gpu_state = Some(recovered);
            }
            Err((detached, err)) => {
                tracing::error!(
                    "Immediate standard-surface creation after WebView fallback failed ({err}); scheduling GPU recovery"
                );
                self.gpu_recovery_detached = Some(detached);
                self.gpu_recovery.request_recovery(false);
            }
        }
    }

    /// Pure decision helper determining whether `WgpuCompositor::new_for_gpu()` MUST be deferred
    /// so we NEVER compile 3A WGSL shaders while the window is still hidden or before at least
    /// one dark/loading frame has been presented to the visible window (even if the first server
    /// `View` packet already arrived over WebSocket!).
    pub(crate) fn should_defer_workspace_compositor(
        is_workspace: bool,
        has_compositor: bool,
        has_current_view: bool,
        is_benchmark: bool,
        pending_initial_reveal: bool,
        revealed_frame_presented: bool,
    ) -> bool {
        is_workspace
            && !has_compositor
            && !is_benchmark
            && (pending_initial_reveal || !revealed_frame_presented || !has_current_view)
    }

    /// Pure decision helper for revealing an initially-hidden Win11 DComp window.
    ///
    /// Prevents both startup white-flash (waits for the first dark wgpu frame + up to 200 ms for
    /// WebView2 readiness when healthy) AND hidden-window deadlocks (when WebView2 warms up slowly,
    /// when a hidden HWND swapchain returns `Lost`/`Outdated`/`Timeout` before `ShowWindow(SW_SHOW)`,
    /// or when DComp falls back to egui, where `GCLP_HBRBACKGROUND` is already painted dark `#0d1017`).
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
        if initial_dark_frame_presented
            && (webview_ready || no_webview || elapsed >= Duration::from_millis(200))
        {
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
    /// presented AND the WebView2 shell is ready (capped at 200 ms after dark present, or on
    /// swapchain error / 1.2s hard safety deadline). Returns `true` when the window just revealed.
    fn maybe_reveal_initial_window(&mut self, state: &mut GpuSurfaceState) -> bool {
        self.maybe_reveal_initial_window_ex(state, false)
    }

    fn maybe_reveal_initial_window_ex(
        &mut self,
        state: &mut GpuSurfaceState,
        surface_acquire_failed: bool,
    ) -> bool {
        let Some(started_at) = self.pending_initial_reveal else {
            return false;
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
            self.log_window_revealed_once();
            if let Some(fg) = state
                .native_webview
                .as_ref()
                .and_then(|h| h.is_app_window_foreground())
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
            return true;
        }
        false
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
        self.high_res_timer.set_active(false);

        if let Some(st) = active_state.as_deref_mut().or(self.gpu_state.as_mut()) {
            let _ = st.pending_compositor.take();
            #[cfg(all(target_os = "windows", feature = "webview"))]
            crate::native_webview::windows_dcomp::hide_window_before_close(&st.window);
            st.window.set_visible(false);
        } else if let Some(detached) = self.gpu_recovery_detached.as_ref() {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            crate::native_webview::windows_dcomp::hide_window_before_close(&detached.window);
            detached.window.set_visible(false);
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
        if let Some(mut detached) = self.gpu_recovery_detached.take() {
            let _ = detached.native_webview.take();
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
        self.retry_at = None;
        self.exit_confirm_pending = false;
    }

    fn poll_audio(&mut self) {
        self.audio.poll_playback(&self.config.audio);
        let bridge = self.ui_bridge.as_ref();
        self.audio
            .drain_acoustic_pulses(&self.config.audio, |pulse| {
                if let Some(bridge) = bridge {
                    bridge.send_acoustic_pulse(pulse);
                }
            });
    }

    fn app_contains_hover_id(app: &crate::protocol::App, target_id: u64) -> bool {
        if app.vi == Some(target_id) {
            return true;
        }
        if let Some(overlays) = app.o.as_ref() {
            if overlays
                .iter()
                .any(|child| Self::app_contains_hover_id(child, target_id))
            {
                return true;
            }
        }
        if let Some(underlays) = app.u.as_ref() {
            if underlays
                .iter()
                .any(|child| Self::app_contains_hover_id(child, target_id))
            {
                return true;
            }
        }
        false
    }

    fn view_contains_hover_id(view: &DecodedView, target_id: u64) -> bool {
        view.screen
            .iter()
            .any(|s| s.id == target_id || Self::app_contains_hover_id(&s.app, target_id))
            || view
                .atoms
                .iter()
                .any(|a| a.id == target_id || Self::app_contains_hover_id(&a.app, target_id))
    }

    fn drain_network_events(&mut self, now_ms: f64) {
        if self.retry_at.is_some_and(|t| Instant::now() >= t) {
            self.retry_at = None;
            if let Some((byond_url, title, account)) = self.byond_connect_target.clone() {
                self.connect_byond_reconnect(&byond_url, title, account);
            } else if let Some((ep, name, token, title)) = self.last_connect_params.clone() {
                if self.warm_rejoin.is_some() {
                    self.start_session(ep, name, token, title);
                } else {
                    self.connect(ep, name, token, title);
                }
            }
        }
        let mut events: Vec<(Option<Instant>, SessionEvent)> = self
            .poll_replay()
            .into_iter()
            .map(|ev| (None, ev))
            .collect();
        if let Some(ws) = self.ws.as_mut() {
            ws.capture_pov(self.replay.recording());
            let live = ws.poll_events_timed();
            for (_, e) in &live {
                self.replay.tap(now_ms as u64, e);
            }
            events.extend(live.into_iter().map(|(at, ev)| (Some(at), ev)));
        }
        if events.is_empty() {
            return;
        }
        self.egui_needs_repaint = true;
        self.scene_pace.bump_inputs();
        let last_view_idx = events
            .iter()
            .rposition(|(_, ev)| matches!(ev, SessionEvent::View(_)));
        let mut iter = events.into_iter().enumerate().peekable();
        while let Some((idx, (ev_at, ev))) = iter.next() {
            // Peek immediately following `ViewEdge` for `View` so `on_view_with_edge_forget`
            // receives this exact frame's `edgeForget` coordinates with zero frame lag.
            let next_edge_forget: Vec<(i32, i32)> = if matches!(ev, SessionEvent::View(_)) {
                match iter.peek() {
                    Some((_, (_, SessionEvent::ViewEdge { edge_forget, .. }))) => {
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
            let ev_now_ms = ev_at.map_or(now_ms, |at| {
                at.saturating_duration_since(self.start_instant).as_secs_f64() * 1000.0
            });
            match ev {
                SessionEvent::Connecting(url) => {
                    self.workspace.connection_status = format!("Connecting to {url}...");
                }
                SessionEvent::Connected { compressed, .. } => {
                    self.warm_rejoin = None;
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
                    if !self.last_disconnect_intentional
                        && !self.last_disconnect_suppressed
                        && (reason == "Ping timeout"
                            || reason.starts_with("Socket ")
                            || reason == "Write error on ping"
                            || reason == "Server closed connection"
                            || reason.starts_with("WebSocket connect")
                            || reason.starts_with("WebSocket handshake timed out")
                            || reason.starts_with("Binary view state desync")
                            || reason.starts_with("Deflated DMRB decode error")
                            || reason.starts_with("View state desync"))
                    {
                        let jitter = self.start_instant.elapsed().subsec_nanos() as u64 % 650;
                        self.retry_at = Some(
                            Instant::now()
                                + Duration::from_millis((500 << self.retry_count.min(5)) + jitter),
                        );
                        self.retry_count = self.retry_count.saturating_add(1);
                    }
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
                    self.retry_count = 0;
                    self.mark_byond_session_live();
                    if self
                        .stage_pointer
                        .drag_ghost
                        .as_ref()
                        .is_some_and(|g| g.should_cancel_for_view(&view))
                    {
                        self.stage_pointer.drag_ghost = None;
                    }
                    self.stage_pointer
                        .hover
                        .sync_external_hover_id(self.stage_pointer.hover_id);
                    if self.stage_pointer.hover.cursor().is_some() {
                        self.stage_pointer.hover.mark_scene_dirty();
                    }
                    if self.stage_pointer.hover.hovered_id() != 0
                        && self.stage_pointer.active_button.is_none()
                        && !Self::view_contains_hover_id(&view, self.stage_pointer.hover.hovered_id())
                    {
                        self.stage_pointer.last_move_sent = None;
                        self.stage_pointer.pending_move = None;
                        let outcome = self.stage_pointer.hover.on_target_vanished();
                        let mut hover_acts = Vec::new();
                        self.apply_hover_outcome(outcome, &mut hover_acts);
                        self.dispatch_workspace_packet_actions(hover_acts);
                    }
                    if let Some(wt) = view.wt {
                        self.server_wt = wt;
                        self.server_wt_anchor = Some((wt, ev_now_ms));
                        self.pending_clock_sync = Some((wt, view.tl, ev_now_ms));
                        self.camera.sync_clock(wt, ev_now_ms);
                    }
                    self.server_tl = view.tl;
                    self.camera.smooth_camera = self.config.render.smooth_camera;
                    let prev_atoms = self
                        .current_view
                        .as_ref()
                        .map_or(&[][..], |v| v.atoms.as_slice());
                    self.camera.on_view_with_edge_forget_and_prev(
                        prev_atoms,
                        &view,
                        ev_now_ms,
                        &next_edge_forget,
                    );
                    self.workspace.set_server_tl(view.tl);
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
                    let has_submap_colon =
                        view.screen.iter().any(|s| s.screen_loc.as_bytes().contains(&b':'));
                    self.audio.set_acoustic_view(Arc::clone(&view));
                    self.settings_drawer
                        .set_acoustic_telemetry(self.audio.acoustic_telemetry());
                    self.current_view = Some(view);
                    self.view_rev = self.view_rev.wrapping_add(1);
                    if self.had_submaps || has_submap_colon {
                        self.submaps_dirty = true;
                    }
                    self.next_redraw_at = None;
                }
                SessionEvent::ChatOutput { control, text } => {
                    self.mark_byond_session_live();
                    if !self.replay.status.is_null() {
                        if let Some(bridge) = &self.ui_bridge {
                            bridge.send_server_packet(&serde_json::json!({"t":"chat","text":text}));
                        }
                    }
                    if self.ui_bridge.is_none() || !self.replay.status.is_null() {
                        let dispatched_to_webview = control
                            .as_deref()
                            .is_some_and(|ctrl| self.webview.dispatch_window_js(ctrl, &text));
                        if !dispatched_to_webview {
                            self.workspace.handle_chat_output(control.as_deref(), &text);
                        }
                    }
                }
                SessionEvent::Browse { options, html } => {
                    self.mark_byond_session_live();
                    let parsed_opts = crate::webview::parse_browse_options(&options);
                    let is_display_zero = parsed_opts.get("display").map(String::as_str) == Some("0");
                    if is_display_zero {
                        if let Some(file) = parsed_opts.get("file").filter(|s| !s.is_empty()) {
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.register_browse_display_zero_text(file, &html);
                            }
                        }
                    } else if let Some(win_id) = parsed_opts.get("window") {
                        let leaf = win_id
                            .rsplit('.')
                            .next()
                            .unwrap_or(win_id)
                            .to_ascii_lowercase();
                        let slot_key = if dmrun_client_core::browse_rules::is_docked_chat_browser_leaf(&leaf) {
                            Some("browseroutput")
                        } else if leaf == "statbrowser" {
                            Some("statbrowser")
                        } else {
                            None
                        };
                        if let Some(slot) = slot_key {
                            if html.trim().is_empty() {
                                self.last_docked_browse.remove(slot);
                            } else {
                                self.last_docked_browse
                                    .insert(slot.to_string(), (options.clone(), html.clone()));
                            }
                        }
                    }
                    if let Some(win_id) = parsed_opts.get("window") {
                        self.record_webview_candidate(win_id);
                    } else if !is_display_zero {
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
                    if self.ui_bridge.is_none() {
                        self.webview.open_or_update(&options, &html);
                    }
                }
                SessionEvent::BrowseRsc { name, url, data } => {
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        if let Some(b64) = data.as_deref() {
                            let _ = bridge.register_browse_rsc_base64(&name, b64, None);
                        }
                    }
                    if self.ui_bridge.is_none() {
                        if let Some(v) = url.or(data) {
                            self.webview.register_resource(name, v);
                        }
                    }
                }
                SessionEvent::CacheScope { id, .. } => {
                    self.cache_scope = Some(id.clone());
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.set_cache_scope(id.clone());
                    }
                    if self.ui_bridge.is_none() {
                        self.webview.set_cache_scope(Some(id.clone()));
                    }
                    self.workspace.set_cache_scope(Some(id));
                }
                SessionEvent::FontResource { file, name } => {
                    self.spawn_font_resource_fetch(file.clone(), name.clone());
                    if self.ui_bridge.is_none() {
                        self.webview.register_font_resource(file, name);
                    }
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
                    if self.ui_bridge.is_none() {
                        self.webview.apply_winset(&control, &params);
                    }
                    self.workspace.handle_winset(&control, &params);
                    self.pending_viewport_config = Some(self.effective_viewport_config());
                    if let Some(css) = self.workspace.map_text_style() {
                        self.pending_skin_maptext_style = Some(css);
                    }
                }
                SessionEvent::Verbs(list) => {
                    if self.ui_bridge.is_none() {
                        self.workspace.verbs = list;
                    }
                }
                SessionEvent::StatPanels { active, panels } => {
                    if self.ui_bridge.is_none() {
                        if let Some(act) = active {
                            if let Some(idx) = panels.iter().position(|p| p.name == act) {
                                self.workspace.active_stat_panel = idx;
                            }
                        }
                        self.workspace.stat_panels = panels;
                    }
                }
                SessionEvent::Sound(cue) => {
                    self.audio.handle_cue(&cue, &self.config.audio);
                    self.settings_drawer
                        .set_acoustic_telemetry(self.audio.acoustic_telemetry());
                }
                SessionEvent::Preload { file, .. } => {
                    self.audio.preload_file(&file);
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
                    self.server_wt_anchor = Some((wt, ev_now_ms));
                    self.server_tl = tl;
                    self.pending_clock_sync = Some((wt, tl, ev_now_ms));
                    self.camera.sync_clock(wt, ev_now_ms);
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
                SessionEvent::Reboot(notice) => {
                    self.mark_server_session_ended();
                    if notice.warm && self.last_connect_params.is_some() {
                        self.schedule_warm_rejoin(notice);
                        // Discard stale views, inputs and socket closure events in this batch.
                        break;
                    }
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
                        self.last_skin_packet = Some(val.clone());
                        if self.ui_bridge.is_none() {
                            self.webview.apply_skin_defaults(&val);
                        }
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
                        if let Some(ep) = self.active_endpoint.as_ref() {
                            let staged: Vec<PathBuf> = self
                                .server_cache
                                .server_subdirs(&ep.http_base)
                                .into_iter()
                                .filter_map(|dir| stage_dir_for_async_delete(&dir))
                                .collect();
                            self.spawn_async_delete_dirs(staged);
                        }
                        self.assets.invalidate_all();
                        self.pending_compositor_invalidate_assets = true;
                        self.pending_invalidate_paths.clear();
                    } else {
                        self.pending_invalidate_paths.extend(paths.clone());
                    }
                    self.audio.invalidate_paths(&paths);
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.invalidate_cached_assets(&paths);
                    }
                    if let Some(ep) = self.active_endpoint.clone() {
                        self.spawn_rsc_manifest_sync(ep, true);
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
                SessionEvent::MapCursor(cursor) => {
                    self.apply_map_cursor_state(cursor.is_some());
                }
                SessionEvent::ContextMenu(_)
                | SessionEvent::Measure(_)
                | SessionEvent::RenderIcon(_)
                | SessionEvent::ReloadSkin { .. }
                | SessionEvent::Ftp { .. }
                | SessionEvent::Run { .. }
                | SessionEvent::Winget(_)
                | SessionEvent::PovKeyframe(_)
                | SessionEvent::ViewEdge { .. } => {}
            }
        }
    }

    pub(super) fn spawn_rsc_manifest_sync(&self, endpoint: ServerEndpoint, bypass_etag: bool) {
        let assets = self.assets.clone();
        let audio_manifest = self.audio.manifest_handle();
        let ui_manifest = self.ui_bridge.as_ref().map(|b| b.manifest_handle());
        let wake_cb = self.session_wake_cb.clone();
        self.rt.spawn_blocking(move || {
            if let Some(manifest) = assets.fetch_or_revalidate_manifest(&endpoint, bypass_etag) {
                let evicted =
                    assets.apply_rsc_manifest(&endpoint.http_base, Arc::clone(&manifest));
                audio_manifest.apply(&endpoint.http_base, Arc::clone(&manifest));
                if let Some(ui) = ui_manifest {
                    ui.apply(&endpoint.http_base, manifest);
                }
                if evicted > 0 {
                    if let Some(cb) = wake_cb {
                        cb();
                    }
                }
            }
        });
    }

    fn spawn_async_delete_dirs(&self, dirs: Vec<PathBuf>) {
        if dirs.is_empty() {
            return;
        }
        self.rt.spawn_blocking(move || {
            for dir in dirs {
                let _ = std::fs::remove_dir_all(&dir);
            }
        });
    }

    pub(super) fn clear_local_asset_caches(&mut self) {
        // O(1) rename cache roots aside on the main thread before clearing in-memory caches,
        // then delete the renamed `*.deleting.*` trees asynchronously off the UI thread.
        // ONLY touches the 4 dedicated `dmrun-*` subdirs (and `<bridge_dir>/v2`) — NEVER
        // the user's parent custom root or `<bridge_dir>/sessions`.
        let mut staged = Vec::new();
        for dir in self.server_cache.clearable_root_dirs() {
            if let Some(renamed) = stage_dir_for_async_delete(&dir) {
                let _ = std::fs::create_dir_all(&dir);
                staged.push(renamed);
            }
        }
        self.assets.clear_all_caches();
        self.audio.clear_all_caches();
        if let Some(bridge) = self.ui_bridge.as_ref() {
            bridge.clear_all_disk_cache();
        }
        self.spawn_async_delete_dirs(staged);
        self.pending_compositor_invalidate_assets = true;
        self.pending_invalidate_paths.clear();
        self.cache_size_bytes = Some(0);
        self.cache_size_scanning = false;
        self.push_settings_state();
        self.refresh_cache_size_async();
        if let Some(ep) = self.active_endpoint.clone() {
            self.spawn_rsc_manifest_sync(ep, true);
        }
    }

    pub(super) fn hot_swap_server_caches(&mut self, next: ResolvedServerCachePaths) {
        self.assets.set_disk_cache_dir(
            next.assets_disk_dir(),
            crate::scene::assets::MAX_ASSET_DISK_CACHE_BYTES,
        );
        self.audio.set_disk_cache_dir(
            next.audio_disk_dir(),
            crate::audio::MAX_AUDIO_DISK_CACHE_BYTES,
        );
        if let Some(bridge) = self.ui_bridge.as_ref() {
            bridge.set_cache_dir(next.ui_dir.clone());
        }
        self.server_cache = next;
        self.cache_size_bytes = None;
        self.refresh_cache_size_async();
    }

    pub(super) fn refresh_cache_size_async(&mut self) {
        if self.server_cache.disk_cache_disabled {
            self.cache_size_bytes = Some(0);
            self.cache_size_scanning = false;
            return;
        }
        self.cache_size_seq = self.cache_size_seq.wrapping_add(1).max(1);
        let seq = self.cache_size_seq;
        self.cache_size_scanning = true;
        let dirs = self.server_cache.measurable_dirs();
        let tx = self.web_launcher.bg_tx.clone();
        self.rt.spawn_blocking(move || {
            let bytes = crate::cache_paths::compute_cache_size_bytes(&dirs);
            let _ = tx.send(WebLauncherBgMsg::CacheSizeComputed { seq, bytes });
        });
    }

    pub(super) fn sync_cache_dir_from_config_if_changed(&mut self) {
        if self.config.cache_dir != self.server_cache.configured_dir {
            let next = ResolvedServerCachePaths::resolve(&self.config.cache_dir);
            self.hot_swap_server_caches(next);
        }
    }

    pub(super) fn apply_cache_dir_change(
        &mut self,
        raw_path: &str,
        emit_feedback: bool,
    ) -> Result<(), String> {
        let locale = UiLocale::from_code(&self.config.locale);
        match crate::cache_paths::validate_and_prepare_cache_dir(raw_path) {
            Ok(Some(clean_path)) => {
                let clean_str = clean_path.display().to_string();
                let save_str = clean_str.clone();
                let _ = self.mutate_config_persisted(|cfg| {
                    cfg.cache_dir = save_str;
                });
                let next = ResolvedServerCachePaths::resolve(&self.config.cache_dir);
                self.hot_swap_server_caches(next);
                self.push_settings_state();
                if emit_feedback {
                    if self.server_cache.env_override {
                        self.emit_toast(
                            locale.tr(
                                "缓存路径已保存，但当前由环境变量 DMRUN_CACHE_DIR 优先接管。",
                                "Saved cache directory, but DMRUN_CACHE_DIR currently overrides it.",
                            ),
                            ToastSeverity::Warning,
                            5.0,
                        );
                    } else {
                        self.emit_toast(
                            format!(
                                "{} {}",
                                locale.tr(
                                    "已更新服务器缓存目录：",
                                    "Updated server cache directory:",
                                ),
                                clean_str
                            ),
                            ToastSeverity::Success,
                            4.5,
                        );
                    }
                }
                Ok(())
            }
            Ok(None) => {
                let _ = self.mutate_config_persisted(|cfg| {
                    cfg.cache_dir.clear();
                });
                let next = ResolvedServerCachePaths::resolve(&self.config.cache_dir);
                self.hot_swap_server_caches(next);
                self.push_settings_state();
                if emit_feedback {
                    if self.server_cache.env_override {
                        self.emit_toast(
                            locale.tr(
                                "缓存路径已恢复默认配置，但当前由环境变量 DMRUN_CACHE_DIR 优先接管。",
                                "Saved cache directory, but DMRUN_CACHE_DIR currently overrides it.",
                            ),
                            ToastSeverity::Warning,
                            5.0,
                        );
                    } else {
                        self.emit_toast(
                            locale.tr(
                                "已恢复默认服务器缓存目录。",
                                "Reset server cache directory to default.",
                            ),
                            ToastSeverity::Success,
                            4.0,
                        );
                    }
                }
                Ok(())
            }
            Err(err) => {
                let msg = err.localized(locale);
                if emit_feedback {
                    self.emit_toast(msg.clone(), ToastSeverity::Error, 6.0);
                }
                self.push_settings_state();
                Err(msg)
            }
        }
    }

    pub(super) fn trigger_pick_cache_dir(&mut self, initial_dir: Option<PathBuf>) {
        if self.is_automated_run() {
            return;
        }
        let locale = UiLocale::from_code(&self.config.locale);
        let init = initial_dir.or_else(|| Some(self.server_cache.open_dir.clone()));
        let title = locale
            .tr("选择服务器缓存目录", "Select Server Cache Directory")
            .to_string();
        let tx = self.web_launcher.bg_tx.clone();
        self.rt.spawn_blocking(move || {
            let result = pick_native_path("folder", init.as_deref(), Some(&title));
            let _ = tx.send(WebLauncherBgMsg::PathPicked {
                target: "cache_dir".to_string(),
                port: None,
                lenient: false,
                defines: Vec::new(),
                result,
            });
        });
    }

    pub(super) fn trigger_open_cache_dir(&mut self) {
        let locale = UiLocale::from_code(&self.config.locale);
        let dir = self.server_cache.open_dir.clone();
        if self.is_automated_run() {
            return;
        }
        match crate::cache_paths::open_directory_in_os(&dir) {
            Ok(()) => {
                self.emit_toast(
                    format!(
                        "{} {}",
                        locale.tr("已打开缓存目录：", "Opened cache directory:"),
                        dir.display()
                    ),
                    ToastSeverity::Info,
                    3.5,
                );
            }
            Err(err) => {
                self.emit_toast(
                    format!(
                        "{} {err}",
                        locale.tr("无法打开缓存目录：", "Failed to open cache directory:")
                    ),
                    ToastSeverity::Error,
                    5.0,
                );
            }
        }
    }

    /// Execute a queued frameless titlebar drag only while the left mouse button is still held
    /// and the window is neither fullscreen nor maximized.
    fn execute_pending_window_drag(&mut self, state: &mut GpuSurfaceState) {
        if !self.pending_window_drag {
            return;
        }
        self.pending_window_drag = false;
        if !self.pointer_mods.left_button || self.window_fullscreen || self.window_maximized {
            return;
        }
        self.pointer_mods.left_button = false;
        if let Some(host) = state.native_webview.as_mut() {
            host.release_pointer_for_window_drag(
                self.last_pointer_phys[0],
                self.last_pointer_phys[1],
            );
        }
        let _ = start_native_window_drag(&state.window);
    }

    /// Execute any queued lifecycle, geometry, or drag/resize commands targeting managed
    /// standalone owned game windows (`PopoutWindowCommand`).
    fn flush_pending_popout_commands(&mut self, state: &mut GpuSurfaceState) {
        if self.pending_popout_commands.is_empty() {
            return;
        }
        if let Some(host) = state.native_webview.as_mut() {
            while let Some(cmd) = self.pending_popout_commands.pop_front() {
                host.execute_popout_command(cmd);
            }
        }
    }

    /// Synchronize native OS frameless DWM chrome, WebView theme colors, and standalone
    /// owned-window pre-warm state whenever `theme_mode`, `last_os_theme`, or
    /// `standalone_game_windows` changes.
    fn sync_native_host_preferences(&mut self, state: &mut GpuSurfaceState) {
        let os_dark = self
            .last_os_theme
            .or_else(|| state.window.theme())
            != Some(winit::window::Theme::Light);
        let dark = self
            .launch_opts
            .theme
            .unwrap_or(self.config.theme_mode)
            .is_dark(os_dark);
        if self.last_synced_dark_theme != Some(dark) {
            self.last_synced_dark_theme = Some(dark);
            if self.frameless_active {
                apply_frameless_chrome_themed(&state.window, dark);
            }
            if let Some(host) = state.native_webview.as_mut() {
                host.set_theme_dark(dark);
            }
        }
        let standalone = self.config.standalone_game_windows;
        if self.last_synced_standalone_windows != Some(standalone) {
            self.last_synced_standalone_windows = Some(standalone);
            if let Some(host) = state.native_webview.as_mut() {
                host.set_standalone_game_windows(standalone);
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
        if self.pending_compositor_invalidate_assets {
            self.pending_compositor_invalidate_assets = false;
            self.pending_invalidate_paths.clear();
            compositor.invalidate_assets();
        } else if !self.pending_invalidate_paths.is_empty() {
            let paths = std::mem::take(&mut self.pending_invalidate_paths);
            self.assets.invalidate_paths(&paths);
            compositor.invalidate_asset_paths(&paths);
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
        let interval_ms = if !self.window_focused {
            2000
        } else if cfg!(target_os = "linux") {
            // Each titlebar DOM mutation triggers a full-window GTK3 WebView SHM composite;
            // keep F3 HUD and open Settings telemetry synchronized at 500 ms while calming
            // background titlebar updates to 1000 ms.
            if self.workspace.show_perf_hud || self.telemetry_stream_enabled {
                500
            } else {
                1000
            }
        } else if self.workspace.show_perf_hud || self.config.developer_mode {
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
        let (fps, avg_frame_ms, _p99_ms) = self.frame_telemetry_summary();
        let status = NativeStatusPayload {
            connected: self.workspace.connected,
            fps,
            gpu: gpu_info.adapter_name.clone(),
            backend: gpu_info.backend.clone(),
            frame_ms: if avg_frame_ms > 0.05 {
                avg_frame_ms
            } else {
                dt * 1000.0
            },
            ping_ms: self.workspace.rtt_ms.unwrap_or(0.0),
            protocol: protocol.to_string(),
        };
        bridge.send_status(&status);
    }

    fn drain_ui_bridge_events(
        &mut self,
        compositor: Option<&mut WgpuCompositor>,
        now_ms: f64,
        now_s: f64,
        time_ds: f64,
    ) -> bool {
        self.drain_ui_bridge_events_inner(compositor, None, None, now_ms, now_s, time_ds)
    }

    #[cfg(all(target_os = "linux", feature = "webview"))]
    fn drain_ui_bridge_events_with_anim(
        &mut self,
        viewport_cfg: ViewportConfig,
        anim: &crate::scene::AnimationState,
        now_ms: f64,
        now_s: f64,
        time_ds: f64,
    ) -> bool {
        self.drain_ui_bridge_events_inner(
            None,
            Some(viewport_cfg),
            Some(anim),
            now_ms,
            now_s,
            time_ds,
        )
    }

    fn drain_ui_bridge_events_inner(
        &mut self,
        mut compositor: Option<&mut WgpuCompositor>,
        fallback_viewport_cfg: Option<ViewportConfig>,
        fallback_anim: Option<&crate::scene::AnimationState>,
        now_ms: f64,
        now_s: f64,
        time_ds: f64,
    ) -> bool {
        let events = match self.ui_bridge.as_mut() {
            Some(b) => coalesce_ui_bridge_events(b.poll_events()),
            None => return false,
        };
        let mut visual_dirty = false;
        let mut ws_actions: Vec<WorkspaceAction> = Vec::new();
        for ev in events {
            match ev {
                UiBridgeEvent::ShellReady => {
                    visual_dirty = true;
                    let is_reload = self.shell_ready_count > 0 || self.shell_rehydrate_needed;
                    self.shell_ready_count = self.shell_ready_count.saturating_add(1);
                    self.shell_rehydrate_needed = false;
                    self.submaps_dirty = true;
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        let mode = if matches!(self.screen, AppScreen::Workspace) {
                            NativeMode::InGame
                        } else {
                            NativeMode::Launcher
                        };
                        bridge.send_mode(mode);
                        // Re-hydrate live game session UI so a recovered WebView2 / WebKitGTK
                        // process immediately restores identity, skin, connection state, and
                        // viewport metadata instead of sitting blank after a mid-game crash.
                        if matches!(self.screen, AppScreen::Workspace)
                            && (self.ws.is_some() || self.active_endpoint.is_some())
                            && self.replay.status.is_null()
                        {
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
                            }
                            if let Some(scope) = self.cache_scope.as_ref() {
                                bridge.send_json(&serde_json::json!({
                                    "t": "cache_scope",
                                    "id": scope,
                                }));
                            }
                            if self.workspace.connected {
                                bridge.send_json(&serde_json::json!({
                                    "t": "native_session_connected",
                                }));
                            }
                            if let Some(skin) = self.last_skin_packet.as_ref() {
                                if is_reload || !bridge.has_delivered_skin_to_shell() {
                                    bridge.send_json(&serde_json::json!({
                                        "t": "skin",
                                        "skin": skin,
                                    }));
                                }
                            }
                            for leaf in ["browseroutput", "statbrowser"] {
                                if let Some((options, html)) = self.last_docked_browse.get(leaf) {
                                    if is_reload
                                        || !bridge.has_delivered_docked_browse_to_shell(leaf)
                                    {
                                        bridge.send_json(&serde_json::json!({
                                            "t": "browse",
                                            "options": options,
                                            "html": html,
                                        }));
                                    }
                                }
                            }
                        }
                        if let Some(vm) = self.last_view_meta {
                            bridge.send_json(&serde_json::json!({
                                "t": "view_meta",
                                "width": vm.0,
                                "height": vm.1,
                                "iconSize": TILE_LOGICAL.get().round() as u32,
                            }));
                        }
                    }
                    self.push_window_state();
                    self.refresh_cache_size_async();
                    self.push_settings_state();
                    self.push_updater_state();
                    if !self.replay.status.is_null() {
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_init(
                                "",
                                &self.workspace.server_title,
                                "Replay",
                                &self.config.locale,
                                env!("CARGO_PKG_VERSION"),
                            );
                        }
                        let status = self.replay.status.clone();
                        self.replay_reply(serde_json::json!({ "player": status }));
                    }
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
                    visual_dirty = true;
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
                    self.scene_pace.bump_inputs();
                    self.stage_pointer.hover.mark_scene_dirty();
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
                UiBridgeEvent::StageFocus {
                    focused,
                    restore_ime,
                } => {
                    let had_active_ghost = self
                        .stage_pointer
                        .drag_ghost
                        .as_ref()
                        .is_some_and(|g| g.is_active());
                    if focused {
                        self.pending_ime_action = Some(PendingImeAction::SwitchAlphanumeric);
                    } else {
                        if restore_ime {
                            self.pending_ime_action = Some(PendingImeAction::RestoreSaved);
                        } else if self.pending_ime_action
                            == Some(PendingImeAction::SwitchAlphanumeric)
                        {
                            self.pending_ime_action = None;
                        }
                        self.workspace.release_all_keys(&mut ws_actions);
                        self.stage_pointer.cancel_active_button(&mut ws_actions);
                    }
                    if had_active_ghost
                        && !self
                            .stage_pointer
                            .drag_ghost
                            .as_ref()
                            .is_some_and(|g| g.is_active())
                    {
                        visual_dirty = true;
                    }
                }
                UiBridgeEvent::MapPointer {
                    kind,
                    x,
                    y,
                    button,
                    buttons,
                    delta_x,
                    delta_y,
                    shift,
                    ctrl,
                    alt,
                } => {
                    let had_active_ghost = self
                        .stage_pointer
                        .drag_ghost
                        .as_ref()
                        .is_some_and(|g| g.is_active());
                    let prev_swapchain_dirty = self.swapchain_dirty;
                    if let Some(comp) = compositor.as_deref() {
                        self.handle_stage_pointer_with_anim(
                            comp.viewport_config(),
                            comp.anim(),
                            &kind,
                            x,
                            y,
                            button,
                            buttons,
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
                    } else if let (Some(cfg), Some(anim)) = (fallback_viewport_cfg, fallback_anim) {
                        self.handle_stage_pointer_with_anim(
                            cfg,
                            anim,
                            &kind,
                            x,
                            y,
                            button,
                            buttons,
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
                    let now_active_ghost = self
                        .stage_pointer
                        .drag_ghost
                        .as_ref()
                        .is_some_and(|g| g.is_active());
                    if had_active_ghost
                        || now_active_ghost
                        || (!prev_swapchain_dirty && self.swapchain_dirty)
                    {
                        visual_dirty = true;
                    }
                }
                UiBridgeEvent::SubmapMouse {
                    kind,
                    control,
                    id,
                    ix,
                    iy,
                    vx,
                    vy,
                    button,
                    shift,
                    ctrl,
                    alt,
                    sl,
                    double,
                    dx,
                    dy,
                    x,
                    y,
                } => {
                    let button_name: &'static str = match button.as_str() {
                        "right" => "right",
                        "middle" => "middle",
                        _ => "left",
                    };
                    let control = (!control.is_empty()).then_some(control);
                    match kind.as_str() {
                        "click" => {
                            ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::Click {
                                id,
                                ix,
                                iy,
                                button: button_name,
                                shift,
                                ctrl,
                                alt,
                                sl,
                                double,
                                control,
                            }));
                        }
                        "mouse_down" => {
                            ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseDown {
                                id,
                                ix,
                                iy,
                                button: button_name,
                                shift,
                                ctrl,
                                alt,
                                sl,
                                control,
                            }));
                        }
                        "mouse_up" => {
                            ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseUp {
                                id,
                                ix,
                                iy,
                                button: button_name,
                                shift,
                                ctrl,
                                alt,
                                sl,
                                control,
                            }));
                        }
                        "mouse_drag" => {
                            ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseDrag {
                                id,
                                ix,
                                iy,
                                button: button_name,
                                shift,
                                ctrl,
                                alt,
                                sl,
                                control,
                            }));
                        }
                        "mouse_drop" => {
                            ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseDrop {
                                id,
                                ix,
                                iy,
                                button: button_name,
                                shift,
                                ctrl,
                                alt,
                                sl,
                                control,
                            }));
                        }
                        "mouse_entered" => {
                            ws_actions.push(WorkspaceAction::SendPacket(
                                ClientPacket::MouseEntered {
                                    id,
                                    ix,
                                    iy,
                                    vx,
                                    vy,
                                    button: button_name,
                                    shift,
                                    ctrl,
                                    alt,
                                    sl,
                                    control,
                                },
                            ));
                        }
                        "mouse_exited" => {
                            ws_actions.push(WorkspaceAction::SendPacket(
                                ClientPacket::MouseExited {
                                    id,
                                    ix,
                                    iy,
                                    vx,
                                    vy,
                                    button: button_name,
                                    shift,
                                    ctrl,
                                    alt,
                                    sl,
                                    control,
                                },
                            ));
                        }
                        "mouse_move" => {
                            ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseMove {
                                id,
                                ix,
                                iy,
                                vx,
                                vy,
                                button: button_name,
                                shift,
                                ctrl,
                                alt,
                                sl,
                                control,
                            }));
                        }
                        "mouse_wheel" => {
                            ws_actions.push(WorkspaceAction::SendPacket(
                                ClientPacket::MouseWheel {
                                    id,
                                    dx,
                                    dy,
                                    ix,
                                    iy,
                                    shift,
                                    ctrl,
                                    alt,
                                    sl,
                                    control,
                                },
                            ));
                        }
                        "context_menu" => {
                            let req = self.stage_pointer.next_context_menu_req;
                            self.stage_pointer.next_context_menu_req =
                                self.stage_pointer.next_context_menu_req.wrapping_add(1);
                            ws_actions.push(WorkspaceAction::SendPacket(
                                ClientPacket::ContextMenuRequest {
                                    request: req,
                                    id,
                                    tile: None,
                                    x,
                                    y,
                                },
                            ));
                        }
                        _ => {}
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
                    if is_unresolved_map_key(&byond_key) {
                        continue;
                    }
                    if !self.replay.status.is_null() {
                        if kind == "down" {
                            self.replay_camera_key(&byond_key);
                            visual_dirty = true;
                        }
                        continue;
                    }
                    if kind == "down" {
                        if !repeat
                            && (byond_key.eq_ignore_ascii_case("Escape")
                                || byond_key.eq_ignore_ascii_case("Esc"))
                        {
                            let had_active_ghost = self
                                .stage_pointer
                                .drag_ghost
                                .as_ref()
                                .is_some_and(|g| g.is_active());
                            self.stage_pointer.cancel_active_button(&mut ws_actions);
                            if had_active_ghost {
                                visual_dirty = true;
                            }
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
                                    visual_dirty = true;
                                    continue;
                                }
                                Some("toggle_gi") => {
                                    let next_gi = !self.config.render.radiance_cascades;
                                    let _ = self.mutate_config_persisted(|cfg| {
                                        cfg.render.radiance_cascades = next_gi;
                                    });
                                    self.push_settings_state();
                                    visual_dirty = true;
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
                    visual_dirty = true;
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
                UiBridgeEvent::InspectorTelemetry => {
                    if self.config.developer_mode {
                        ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::Telemetry));
                    }
                }
                UiBridgeEvent::Inspect { id } => self.inspect_atom(id, &mut ws_actions),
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
                UiBridgeEvent::ByondAdDone => {
                    ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::ByondAdDone));
                }
                UiBridgeEvent::NativeAction { action, payload } => {
                    if !matches!(
                        action.as_str(),
                        "studio_draft_dirty"
                            | "popout_window_show"
                            | "popout_window_hide"
                            | "popout_window_bounds"
                            | "popout_window_title"
                            | "popout_window_focus"
                            | "popout_window_drag"
                            | "popout_window_resize"
                            | "popout_window_close"
                            | "popout_window_close_all"
                    ) {
                        visual_dirty = true;
                    }
                    match action.as_str() {
                    "list_local_replays"
                    | "open_replay_file"
                    | "open_replays_dir"
                    | "delete_local_replay"
                    | "fetch_server_replays"
                    | "replay_control"
                    | "replay_export_video"
                    | "replay_export_dmrec"
                    | "replay_export_cancel"
                    | "save_pov_clip"
                    | "toggle_pov_recorder" => self.replay_action(&action, &payload),
                    "studio_draft_dirty" => {
                        if let Some(dirty) = payload.get("dirty").and_then(serde_json::Value::as_bool) {
                            self.studio_draft_dirty = dirty;
                        }
                    }
                    "window_drag" => {
                        if !self.window_fullscreen && !self.window_maximized {
                            self.pending_window_drag = true;
                        }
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
                    "popout_window_show"
                    | "popout_window_hide"
                    | "popout_window_bounds"
                    | "popout_window_title"
                    | "popout_window_focus"
                    | "popout_window_drag"
                    | "popout_window_resize"
                    | "popout_window_close"
                    | "popout_window_close_all" => {
                        if let Some(cmd) =
                            PopoutWindowCommand::from_action_payload(&action, &payload)
                        {
                            self.pending_popout_commands.push_back(cmd);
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
                        // The native timer owns warm retries, including when the shell
                        // finishes its parallel status probe after the new socket opens.
                        if self.warm_rejoin.is_none() && payload.get("rejoin_from").is_none() {
                            self.pending_reconnect = true;
                        }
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
                            self.sync_cache_dir_from_config_if_changed();
                            self.workspace.locale = UiLocale::from_code(&self.config.locale);
                            self.camera.smooth_camera = self.config.render.smooth_camera;
                            self.workspace
                                .set_drag_ghost_enabled(self.config.render.drag_ghost);
                            if !self.config.render.drag_ghost
                                && self.stage_pointer.drag_ghost.take().is_some()
                            {
                                self.swapchain_dirty = true;
                            }
                            self.audio.update_mixer(&self.config.audio);
                        }
                        self.refresh_cache_size_async();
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
                }
                }
            }
        }

        // Advance continuous held movement (for servers without `.dmf` `Any` macros).
        self.workspace.tick_held_movement(now_ms, &mut ws_actions);

        // Flush any throttled trailing-edge MouseMove once its pacing window elapses.
        self.flush_due_hover_moves(now_ms, &mut ws_actions);

        // Forward any `.winset` and `.output` mutations emitted by local `.dmf` key macros.
        self.flush_workspace_macro_side_effects();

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
            visual_dirty = true;
            if let Some((byond_url, title, account)) = self.byond_connect_target.clone() {
                self.connect_byond_reconnect(&byond_url, title, account);
            } else if let Some((ep, player, token, title)) = self.last_connect_params.clone() {
                self.connect(ep, player, token, title);
            }
        }
        if visual_dirty {
            self.scene_pace.bump_inputs();
        }
        visual_dirty
    }

    fn resolve_hover_target_name(view: Option<&DecodedView>, id: u64) -> Option<String> {
        if id == 0 {
            return None;
        }
        let view = view?;
        if let Some(s) = view.screen.iter().find(|s| s.id == id) {
            if !s.name.trim().is_empty() {
                return Some(s.name.to_string());
            }
        }
        if let Some(a) = view.atoms.iter().find(|a| a.id == id) {
            if !a.name.trim().is_empty() {
                return Some(a.name.to_string());
            }
        }
        None
    }

    fn apply_hover_outcome(
        &mut self,
        outcome: HoverOutcome,
        actions: &mut Vec<WorkspaceAction>,
    ) {
        self.stage_pointer.hover_id = self.stage_pointer.hover.hovered_id();
        for pkt in outcome.packets {
            actions.push(WorkspaceAction::SendPacket(pkt));
        }
        if let Some(name_opt) = outcome.status_name_update {
            self.workspace.hovered_name = name_opt.clone();
            if let Some(bridge) = self.ui_bridge.as_ref() {
                bridge.send_json(&serde_json::json!({
                    "t": "hover_target",
                    "name": name_opt,
                }));
            } else {
                self.egui_needs_repaint = true;
            }
        }
    }

    fn dispatch_workspace_packet_actions(&mut self, actions: Vec<WorkspaceAction>) {
        for act in actions {
            if let WorkspaceAction::SendPacket(pkt) = act {
                if let Some(ws) = self.ws.as_ref() {
                    ws.send(pkt);
                }
            }
        }
    }

    fn flush_due_hover_moves(&mut self, now_ms: f64, actions: &mut Vec<WorkspaceAction>) {
        let allow_move = self.stage_pointer.active_button.is_none();
        let outcome = self
            .stage_pointer
            .hover
            .flush_pending_move(now_ms, allow_move);
        self.apply_hover_outcome(outcome, actions);
        self.stage_pointer
            .flush_pending_mouse_move(now_ms, actions);
    }

    #[allow(clippy::too_many_arguments)]
    fn build_hover_pick_at(
        &mut self,
        cfg: ViewportConfig,
        anim: &crate::scene::AnimationState,
        cursor: HoverCursorSample,
        now_ms: f64,
        now_s: f64,
        time_ds: f64,
    ) -> HoverPick {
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
        let [px, py, pw, ph] = compute_stage_present_rect(
            [0, 0, stage.phys_w.max(1), stage.phys_h.max(1)],
            [lw, lh],
            &cfg,
        );
        let phys_cursor_x = (cursor.x * stage.dpr) as f32;
        let phys_cursor_y = (cursor.y * stage.dpr) as f32;
        let rel_x = (phys_cursor_x - px as f32) / (pw.max(1) as f32);
        let rel_y = ((py + ph) as f32 - phys_cursor_y) / (ph.max(1) as f32);
        let inside = (0.0..=1.0).contains(&rel_x) && (0.0..=1.0).contains(&rel_y);
        let point = LogicalVec2::new(rel_x.clamp(0.0, 1.0) * lw, rel_y.clamp(0.0, 1.0) * lh);
        let sl = format_click_screen_loc(point.x.get(), point.y.get());
        let anim_wt = self.current_view.as_ref().map_or(time_ds, |v| {
            if v.wt.is_some() {
                anim.world_time()
            } else {
                time_ds
            }
        });
        let hit = if inside {
            self.current_view.as_deref().and_then(|view| {
                self.hit_test_cache.hit_test_with_sheet(
                    view,
                    self.view_rev,
                    anim,
                    anim_wt,
                    now_s,
                    &self.camera,
                    point,
                    now_ms,
                    time_ds,
                    |p| self.assets.get_hit_sheet_or_request(p),
                )
            })
        } else {
            None
        };
        let (id, ix, iy, vx, vy, is_hud) =
            hit.as_ref()
                .map_or((0, 16, 16, None, None, false), |h| {
                    (
                        h.id,
                        h.ix + 1,
                        h.iy + 1,
                        h.vx.map(|v| v + 1),
                        h.vy.map(|v| v + 1),
                        h.screen,
                    )
                });
        let name = Self::resolve_hover_target_name(self.current_view.as_deref(), id);
        HoverPick {
            id,
            name,
            ix,
            iy,
            vx,
            vy,
            is_hud,
            sl,
            shift: cursor.shift,
            ctrl: cursor.ctrl,
            alt: cursor.alt,
        }
    }

    /// Re-pick the hovered atom beneath a **stationary** cursor when a newly rendered frame
    /// arrives or atoms/camera glide underneath the pointer, emitting `MouseExited`/`MouseEntered`
    /// and status-bar `hover_target` updates without requiring mouse movement.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn repick_stationary_hover_with_anim(
        &mut self,
        cfg: ViewportConfig,
        anim: &crate::scene::AnimationState,
        frame_changed: bool,
        now_ms: f64,
        now_s: f64,
        time_ds: f64,
        actions: &mut Vec<WorkspaceAction>,
    ) -> bool {
        self.stage_pointer
            .hover
            .sync_external_hover_id(self.stage_pointer.hover_id);
        if self.stage_pointer.active_button.is_some() || self.current_view.is_none() {
            return false;
        }
        if !self
            .stage_pointer
            .hover
            .should_repick_on_frame(self.view_rev, frame_changed, now_ms)
        {
            return false;
        }
        let Some(cursor) = self.stage_pointer.hover.cursor() else {
            return false;
        };
        let pick = self.build_hover_pick_at(cfg, anim, cursor, now_ms, now_s, time_ds);
        let outcome = self
            .stage_pointer
            .hover
            .apply_stationary_repick(pick, self.view_rev, now_ms);
        self.apply_hover_outcome(outcome, actions);
        true
    }

    /// Forward any `.winset` and `.output` mutations emitted by local `.dmf` key macros
    /// to the Unified Native WebView Shell (`ui_bridge`) or legacy companion `WebViewHost`.
    pub(crate) fn flush_workspace_macro_side_effects(&mut self) {
        let macro_winsets = self.workspace.drain_macro_winsets();
        if !macro_winsets.is_empty() {
            for (control, params) in macro_winsets {
                if let Some(bridge) = self.ui_bridge.as_ref() {
                    bridge.send_server_packet(&serde_json::json!({
                        "t": "winset",
                        "control": control,
                        "params": params,
                    }));
                } else {
                    self.webview.apply_winset(&control, &params);
                }
            }
            self.pending_viewport_config = Some(self.effective_viewport_config());
        }

        let macro_outputs = self.workspace.drain_macro_outputs();
        if !macro_outputs.is_empty() {
            for (control, text) in macro_outputs {
                if let Some(bridge) = self.ui_bridge.as_ref() {
                    bridge.send_server_packet(&serde_json::json!({
                        "t": "output",
                        "control": control,
                        "text": text,
                        "single": true,
                    }));
                } else {
                    self.webview.dispatch_window_js_single(&control, &text);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_stage_pointer_with_anim(
        &mut self,
        cfg: ViewportConfig,
        anim: &crate::scene::AnimationState,
        kind: &str,
        x: f64,
        y: f64,
        button: i32,
        buttons: u32,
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
                anim.world_time()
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
            cache.hit_test_with_sheet(
                view,
                view_rev,
                anim,
                anim_wt,
                now_s,
                camera,
                point,
                now_ms,
                time_ds,
                |p| assets.get_hit_sheet_or_request(p),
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
                self.stage_pointer.pending_move = None;
                self.stage_pointer
                    .hover
                    .sync_external_hover_id(self.stage_pointer.hover_id);
                let outcome = self
                    .stage_pointer
                    .hover
                    .on_pointer_leave(shift, ctrl, alt, sl);
                self.apply_hover_outcome(outcome, actions);
            }
            "enter" | "move" => {
                self.stage_pointer
                    .hover
                    .sync_external_hover_id(self.stage_pointer.hover_id);
                if self.stage_pointer.is_active_button_stale(buttons) {
                    let had_ghost = self.stage_pointer.drag_ghost.is_some();
                    self.stage_pointer.cancel_active_button(actions);
                    if had_ghost {
                        self.swapchain_dirty = true;
                    }
                }
                let hit = cached_hit(
                    &mut self.hit_test_cache,
                    self.current_view.as_deref(),
                    self.view_rev,
                    &self.camera,
                    &self.assets,
                );
                let (id, ix, iy, vx, vy, is_hud) = hit.as_ref().map_or(
                    (0, 16, 16, None, None, false),
                    |h| {
                        (
                            h.id,
                            h.ix + 1,
                            h.iy + 1,
                            h.vx.map(|v| v + 1),
                            h.vy.map(|v| v + 1),
                            h.screen,
                        )
                    },
                );
                let mut is_dragging = false;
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
                    is_dragging = drag.dragging;
                    if self.has_custom_map_cursor || !self.config.render.drag_ghost {
                        if self.stage_pointer.drag_ghost.take().is_some() {
                            self.swapchain_dirty = true;
                        }
                    } else if drag.dragging {
                        if let Some(ghost) = self.stage_pointer.drag_ghost.as_mut() {
                            ghost.update_cursor([point.x.get(), point.y.get()]);
                            if !ghost.is_active() {
                                let dist_css = (x - drag.start_x).hypot(y - drag.start_y);
                                let dist_logical = f64::from(
                                    (point.x.get() - drag.start_logical[0])
                                        .hypot(point.y.get() - drag.start_logical[1]),
                                );
                                let elapsed_ms = (now_ms - drag.press_started_ms).max(0.0);
                                if ghost.can_activate(dist_css, dist_logical, elapsed_ms) {
                                    ghost.activate();
                                }
                            }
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
                            control: None,
                        }));
                    }
                    drag.last_target = (id, ix, iy, sl.clone());
                }
                if is_dragging {
                    self.stage_pointer.hover.clear_pending_move();
                } else {
                    let cursor = HoverCursorSample {
                        x,
                        y,
                        shift,
                        ctrl,
                        alt,
                    };
                    let pick = HoverPick {
                        id,
                        name: Self::resolve_hover_target_name(self.current_view.as_deref(), id),
                        ix,
                        iy,
                        vx,
                        vy,
                        is_hud,
                        sl,
                        shift,
                        ctrl,
                        alt,
                    };
                    let allow_move = self.stage_pointer.active_button.is_none();
                    let outcome = self.stage_pointer.hover.on_pointer_move(
                        cursor,
                        pick,
                        now_ms,
                        self.view_rev,
                        allow_move,
                    );
                    self.apply_hover_outcome(outcome, actions);
                }
            }
            "down" => {
                self.stage_pointer.pending_move = None;
                self.stage_pointer.hover.clear_pending_move();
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
                        .is_some_and(|active| {
                            active.button_num == 0
                                || StagePointerState::is_button_released(active, buttons)
                        })
                    {
                        self.stage_pointer.cancel_active_button(actions);
                    }
                } else if let Some(prev) = self.stage_pointer.active_button.as_ref() {
                    if prev.button_num != button
                        && !StagePointerState::is_button_released(prev, buttons)
                    {
                        return;
                    }
                    // Same button pressed again or DOM `buttons` bitmask proves the previous
                    // button was already released: cleanly close the stale press so clicks
                    // never wedge after a missed OS/webview pointerup.
                    self.stage_pointer.cancel_active_button(actions);
                }
                // Any fresh press (including right-click) cancels any prior drag ghost.
                self.stage_pointer.drag_ghost = None;
                self.stage_pointer.popup_press = wants_menu;
                let hit = cached_hit(
                    &mut self.hit_test_cache,
                    self.current_view.as_deref(),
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
                if button == 0 && self.config.render.drag_ghost && !self.has_custom_map_cursor {
                    if let (Some(h), Some(view)) = (hit.as_ref(), self.current_view.as_ref()) {
                        // Gate on `can_preview_drag` FIRST (O(1) exit on turfs / non-draggable
                        // hits) and flatten ONLY the matched atom/screen row instead of calling
                        // `hit_test_cache.get_ops(...)` across all 1,000-3,000+ viewport atoms!
                        if crate::scene::flatten::can_preview_drag(view, h.id, h.screen, 1) {
                            let ops = build_drag_ghost_ops_for_hit(
                                view,
                                self.map_format,
                                &self.camera,
                                anim,
                                anim_wt,
                                now_s,
                                now_ms,
                                h.id,
                                h.screen,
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
                                    &ops,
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
                }
                let down_hit_is_actor = hit.as_ref().is_some_and(|h| {
                    StagePointerState::is_world_actor_hit(h, self.current_view.as_deref())
                });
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
                    control: None,
                }));
                self.stage_pointer.active_button = Some(ActiveStageButton {
                    button_num: button,
                    button_name: bname,
                    track_buttons: (buttons & StagePointerState::button_bitmask(button)) != 0,
                    start_x: x,
                    start_y: y,
                    start_logical: [point.x.get(), point.y.get()],
                    press_started_ms: now_ms,
                    dragging: false,
                    last_drag_ms: f64::NEG_INFINITY,
                    last_target: (id, ix, iy, sl.clone()),
                    down_hit_is_actor,
                    down_target: (id, ix, iy, sl),
                });
            }
            "up" => {
                if self.stage_pointer.popup_press && button == 2 {
                    self.stage_pointer.popup_press = false;
                    return;
                }
                let hit = cached_hit(
                    &mut self.hit_test_cache,
                    self.current_view.as_deref(),
                    self.view_rev,
                    &self.camera,
                    &self.assets,
                );
                let click_override = self.stage_pointer.resolve_preserved_actor_click(
                    button,
                    x,
                    y,
                    hit.as_ref(),
                    self.current_view.as_deref(),
                );
                let (id, ix, iy) = hit.map_or((0, 16, 16), |h| (h.id, h.ix + 1, h.iy + 1));
                self.stage_pointer.finish_button_up_with_click_override(
                    button,
                    id,
                    ix,
                    iy,
                    shift,
                    ctrl,
                    alt,
                    sl,
                    click_override,
                    now_ms,
                    actions,
                );
                self.stage_pointer.hover.mark_scene_dirty();
            }
            "cancel" => {
                self.stage_pointer.popup_press = false;
                let had_ghost = self.stage_pointer.drag_ghost.is_some();
                self.stage_pointer.cancel_active_button(actions);
                if had_ghost {
                    self.swapchain_dirty = true;
                }
            }
            "wheel" => {
                let hit = cached_hit(
                    &mut self.hit_test_cache,
                    self.current_view.as_deref(),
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
                    control: None,
                }));
            }
            _ => {}
        }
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
        self.poll_audio();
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
        if self.gpu_recovery_detached.is_some() {
            self.drive_detached_gpu_recovery(event_loop, now_s, now_ms, time_ds);
            return;
        }
        let Some(mut state) = self.gpu_state.take() else {
            return;
        };
        self.render_frame_with_state(event_loop, &mut state, dt, now_s, now_ms, time_ds);
        if self.quitting {
            return;
        }
        if let Some(reason) = self.pending_webview_egui_fallback.take() {
            self.fallback_native_webview_to_egui(state, &reason);
            return;
        }
        if self.gpu_recovery.is_recovery_pending() || state.gpu.is_device_lost() {
            if state.gpu.is_device_lost() {
                self.gpu_recovery.request_recovery(false);
            }
            self.detach_gpu_state_for_recovery(state);
            self.drive_detached_gpu_recovery(event_loop, now_s, now_ms, time_ds);
        } else {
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
        // 0. Flush any coalesced WebView2 pointer-move event (throttled to 250 Hz so uncapped
        //    300-700 FPS frames never saturate synchronous Windows COM IPC) and poll host events.
        self.flush_pending_webview_move_throttled_with_state(state, Instant::now());
        let mut window_state_dirty = false;
        let mut need_bounds_sync = false;
        let mut need_gpu_health_probe = false;
        let mut dcomp_commit_failed = false;
        let mut webview_fallback_reason: Option<String> = None;
        let shell_ready_now = self
            .ui_bridge
            .as_ref()
            .is_some_and(|b| b.is_shell_ready());
        if shell_ready_now && self.webview_attached_at.is_some() {
            self.webview_attached_at = None;
            self.webview_isolated_retry_at = None;
            self.webview_nav_retry_count = 0;
            self.webview_nav_retry_at = None;
        }
        if let Some(host) = state.native_webview.as_mut() {
            for ev in host.poll_events() {
                match ev {
                    NativeWebViewEvent::Ready => {
                        need_bounds_sync = true;
                        if let Err(err) = host.commit() {
                            tracing::error!("DirectComposition Commit(ready) failed: {err}");
                            dcomp_commit_failed = true;
                        }
                    }
                    NativeWebViewEvent::NavigationCompleted { ok } => {
                        need_bounds_sync = true;
                        if ok {
                            self.initial_webview_nav_completed = true;
                            self.webview_nav_retry_at = None;
                        } else {
                            tracing::warn!("Native WebView shell navigation reported failure");
                            if !shell_ready_now {
                                if self.webview_nav_retry_count >= 3 {
                                    webview_fallback_reason = Some(
                                        "Native WebView shell navigation failed repeatedly"
                                            .to_string(),
                                    );
                                } else if self.webview_nav_retry_at.is_none() {
                                    let backoff_ms =
                                        400u64 * u64::from(self.webview_nav_retry_count + 1);
                                    self.webview_nav_retry_at =
                                        Some(Instant::now() + Duration::from_millis(backoff_ms));
                                }
                            }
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
                    NativeWebViewEvent::PopoutCloseRequested { slot_id } => {
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_popout_close_requested(&slot_id);
                        }
                    }
                    NativeWebViewEvent::ProcessFailed { kind, recreated } => {
                        tracing::error!(
                            "Native WebView process failed (kind={kind}, recreated={recreated}); releasing held keys and scheduling re-hydration"
                        );
                        if kind == "gpu_process_exited" {
                            need_gpu_health_probe = true;
                        }
                        let mut acts = Vec::new();
                        self.workspace.release_all_keys(&mut acts);
                        self.stage_pointer.cancel_active_button(&mut acts);
                        self.flush_workspace_macro_side_effects();
                        for act in acts {
                            if let WorkspaceAction::SendPacket(pkt) = act {
                                if let Some(ws) = self.ws.as_ref() {
                                    ws.send(pkt);
                                }
                            }
                        }
                        self.swapchain_dirty = true;
                        self.static_present_count = 0;
                        self.next_redraw_at = None;
                        self.pending_webview_focus = true;
                        self.shell_rehydrate_needed = true;
                        need_bounds_sync = true;
                    }
                    NativeWebViewEvent::Error(err) => {
                        tracing::error!("Native WebView error: {err}");
                        if !host.is_ready() || !shell_ready_now {
                            webview_fallback_reason = Some(err);
                        }
                    }
                }
            }
            if webview_fallback_reason.is_none() {
                if let Some(attached_at) = self.webview_attached_at {
                    let now = Instant::now();
                    let nav_retry_due = self
                        .webview_nav_retry_at
                        .is_some_and(|due| now >= due);
                    match Self::evaluate_webview_startup_watchdog(
                        attached_at.elapsed(),
                        self.webview_isolated_retry_at.map(|t| t.elapsed()),
                        host.is_ready(),
                        shell_ready_now,
                        self.webview_nav_retry_count,
                        nav_retry_due,
                    ) {
                        WebViewStartupAction::Healthy => {
                            self.webview_attached_at = None;
                            self.webview_isolated_retry_at = None;
                            self.webview_nav_retry_count = 0;
                            self.webview_nav_retry_at = None;
                        }
                        WebViewStartupAction::Wait => {}
                        WebViewStartupAction::RetryIsolatedProfile => {
                            match host.retry_with_isolated_profile() {
                                Ok(true) => {
                                    self.webview_isolated_retry_at = Some(now);
                                }
                                Ok(false) => {
                                    webview_fallback_reason = Some(
                                        "WebView2 startup stalled and isolated profile retry unavailable"
                                            .to_string(),
                                    );
                                }
                                Err(err) => {
                                    webview_fallback_reason = Some(format!(
                                        "WebView2 isolated profile retry failed: {err}"
                                    ));
                                }
                            }
                        }
                        WebViewStartupAction::RetryNavigate => {
                            self.webview_nav_retry_count =
                                self.webview_nav_retry_count.saturating_add(1);
                            self.webview_nav_retry_at = None;
                            let mode = if matches!(self.screen, AppScreen::Workspace)
                                || self.launch_opts.is_game_window_mode()
                            {
                                NativeMode::InGame
                            } else {
                                NativeMode::Launcher
                            };
                            if let Some(url) =
                                self.ui_bridge.as_ref().map(|b| b.url_for_mode(mode))
                            {
                                tracing::warn!(
                                    "Retrying Native WebView shell navigation (attempt {}/3): {url}",
                                    self.webview_nav_retry_count
                                );
                                if let Err(err) = host.navigate(&url) {
                                    webview_fallback_reason = Some(format!(
                                        "Native WebView navigation retry failed: {err}"
                                    ));
                                }
                            }
                        }
                        WebViewStartupAction::FallbackToEgui => {
                            webview_fallback_reason = Some(format!(
                                "Native WebView startup timed out (host_ready={}, shell_ready={shell_ready_now}, nav_retries={})",
                                host.is_ready(),
                                self.webview_nav_retry_count,
                            ));
                        }
                    }
                }
            }
            if host.take_dcomp_commit_failed() {
                dcomp_commit_failed = true;
            }
            if host.take_gpu_health_check_needed() {
                need_gpu_health_probe = true;
            }
        }
        if let Some(reason) = webview_fallback_reason {
            self.pending_webview_egui_fallback = Some(reason);
            return;
        }
        if dcomp_commit_failed {
            self.gpu_recovery.request_recovery(true);
        }
        if need_gpu_health_probe || state.gpu.is_device_lost() {
            if state.gpu.is_device_lost() {
                self.gpu_recovery.request_recovery(dcomp_commit_failed);
            }
        }
        if self.gpu_recovery.is_recovery_pending() {
            self.drain_ui_bridge_events(None, now_ms, now_s, time_ds);
            if self.pending_quit {
                self.begin_fast_quit(event_loop, Some(state));
            }
            return;
        }
        if need_bounds_sync {
            self.sync_window_and_webview_bounds(state);
        }
        self.flush_pending_webview_focus_with_state(state);
        if window_state_dirty {
            self.push_window_state();
        }

        // Drain UI bridge events, flush pending fonts/invalidation/submaps, and push ~4 Hz telemetry.
        self.drain_ui_bridge_events(state.compositor.as_mut(), now_ms, now_s, time_ds);
        self.sync_native_host_preferences(state);
        if let Some(action) = self.pending_ime_action.take() {
            if let Some(host) = state.native_webview.as_ref() {
                match action {
                    PendingImeAction::SwitchAlphanumeric => host.switch_ime_to_alphanumeric(),
                    PendingImeAction::RestoreSaved => host.restore_ime_state(),
                }
            }
        }
        if let Some(comp) = state.compositor.as_mut() {
            self.flush_compositor_updates(comp, now_s, time_ds);
        }
        self.push_status_telemetry(&state.gpu.info, dt);
        self.push_telemetry_if_enabled(
            &state.gpu.info,
            state.compositor.as_ref().map(|c| &c.telemetry),
        );

        self.execute_pending_window_drag(state);
        self.flush_pending_popout_commands(state);
        if let Some(edge) = self.pending_window_resize.take() {
            self.pointer_mods.left_button = false;
            if let Some(host) = state.native_webview.as_mut() {
                host.release_pointer_for_window_drag(
                    self.last_pointer_phys[0],
                    self.last_pointer_phys[1],
                );
            }
            let _ = start_native_window_resize(&state.window, edge);
        }
        if self.pending_window_minimize {
            self.pending_window_minimize = false;
            state.window.set_minimized(true);
        }
        let mut sync_win_fullscreen_bounds = false;
        if self.pending_window_toggle_maximize {
            self.pending_window_toggle_maximize = false;
            self.pending_window_drag = false;
            if state.window.fullscreen().is_some() {
                // Never set WS_MAXIMIZE on top of borderless fullscreen; exit fullscreen cleanly.
                self.was_maximized_before_fullscreen = false;
                state.window.set_fullscreen(None);
                apply_fullscreen_chrome(&state.window, false);
                self.window_fullscreen = false;
                self.window_maximized = state.window.is_maximized();
                sync_win_fullscreen_bounds = true;
                self.swapchain_dirty = true;
            } else {
                let next = !state.window.is_maximized();
                state.window.set_maximized(next);
                self.window_maximized = next;
            }
            self.push_window_state();
        }
        if self.pending_fullscreen_toggle {
            self.pending_fullscreen_toggle = false;
            self.pending_window_drag = false;
            let next_fs = state.window.fullscreen().is_none();
            if next_fs {
                self.was_maximized_before_fullscreen = state.window.is_maximized();
                if self.was_maximized_before_fullscreen {
                    state.window.set_maximized(false);
                }
                prepare_window_for_fullscreen(&state.window);
                state
                    .window
                    .set_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
                apply_fullscreen_chrome(&state.window, true);
                self.window_maximized = false;
                self.window_fullscreen = true;
            } else {
                state.window.set_fullscreen(None);
                apply_fullscreen_chrome(&state.window, false);
                self.window_fullscreen = false;
                if self.was_maximized_before_fullscreen {
                    self.was_maximized_before_fullscreen = false;
                    state.window.set_maximized(true);
                    self.window_maximized = true;
                } else {
                    self.window_maximized = state.window.is_maximized();
                }
            }
            sync_win_fullscreen_bounds = true;
            self.swapchain_dirty = true;
            self.push_window_state();
        }
        if sync_win_fullscreen_bounds {
            self.pending_surface_resize = None;
            self.swapchain_resize_debouncer.clear();
            // Synchronously resize swapchain & WebView2 to the real client rect (covers taskbar cleanly).
            #[cfg(all(target_os = "windows", feature = "webview"))]
            if let Some((w, h)) =
                crate::native_webview::windows_dcomp::client_rect_physical_size_for_window(
                    &state.window,
                )
            {
                if w > 0 && h > 0 {
                    self.live_window_phys_size = Some((w, h));
                    let size_changed =
                        state.surface_config.width != w || state.surface_config.height != h;
                    if size_changed {
                        state.surface_config.width = w;
                        state.surface_config.height = h;
                        if !self.safe_configure_surface(state) {
                            return;
                        }
                    }
                    if let Some(host) = state.native_webview.as_mut() {
                        if let Err(err) = host.resize_with_map_scale(
                            w,
                            h,
                            self.cached_scale_factor,
                            1.0,
                            1.0,
                            size_changed,
                        ) {
                            if host.take_dcomp_commit_failed() {
                                tracing::error!(
                                    "DirectComposition Commit failed (scheduling recovery): {err}"
                                );
                                self.gpu_recovery.request_recovery(true);
                                return;
                            }
                        }
                    }
                }
            }
            #[cfg(not(all(target_os = "windows", feature = "webview")))]
            let _ = sync_win_fullscreen_bounds;
        }
        let resize_now = Instant::now();
        if let Some((w, h)) = self.pending_surface_resize.take() {
            if w > 0 && h > 0 {
                self.live_window_phys_size = Some((w, h));
                let cur_surf = (state.surface_config.width, state.surface_config.height);
                let use_dcomp_debounce =
                    state.native_webview.is_some() && self.pending_initial_reveal.is_none();
                if use_dcomp_debounce {
                    self.swapchain_resize_debouncer
                        .request(cur_surf, (w, h), resize_now);
                    if let Some(host) = state.native_webview.as_mut() {
                        let sx = (w as f32) / (cur_surf.0.max(1) as f32);
                        let sy = (h as f32) / (cur_surf.1.max(1) as f32);
                        let _ = host.resize_with_map_scale(
                            w,
                            h,
                            self.cached_scale_factor,
                            sx,
                            sy,
                            false,
                        );
                    }
                    self.swapchain_dirty = true;
                    self.static_present_count = 0;
                } else {
                    self.swapchain_resize_debouncer.clear();
                    let size_changed = cur_surf != (w, h);
                    if size_changed {
                        state.surface_config.width = w;
                        state.surface_config.height = h;
                        if !self.safe_configure_surface(state) {
                            return;
                        }
                        self.swapchain_dirty = true;
                        self.static_present_count = 0;
                    }
                    if let Some(host) = state.native_webview.as_mut() {
                        if let Err(err) = host.resize_with_map_scale(
                            w,
                            h,
                            self.cached_scale_factor,
                            1.0,
                            1.0,
                            size_changed,
                        ) {
                            if host.take_dcomp_commit_failed() {
                                tracing::error!(
                                    "DirectComposition Commit failed (scheduling recovery): {err}"
                                );
                                self.gpu_recovery.request_recovery(true);
                                return;
                            }
                        }
                    }
                }
            }
        }
        if let Some((rw, rh)) = self.swapchain_resize_debouncer.take_ready(
            (state.surface_config.width, state.surface_config.height),
            resize_now,
        ) {
            state.surface_config.width = rw;
            state.surface_config.height = rh;
            if !self.safe_configure_surface(state) {
                return;
            }
            if let Some(host) = state.native_webview.as_ref() {
                host.set_map_scale_without_commit(1.0, 1.0);
                if !self.safe_dcomp_commit(host) {
                    return;
                }
            }
            self.swapchain_dirty = true;
            self.static_present_count = 0;
        }
        if self.pending_open_launcher {
            self.pending_open_launcher = false;
            self.spawn_launcher_window();
        }
        if self.pending_release_gpu_caches {
            self.pending_release_gpu_caches = false;
            if let Some(comp) = state.compositor.as_mut() {
                comp.release_transient_caches(&state.gpu.device);
            } else if !state.gpu.is_device_lost() {
                state.gpu.device.poll(wgpu::Maintain::Poll);
            }
            self.swapchain_dirty = true;
            self.static_present_count = 0;
        }
        if self.pending_vsync_reconfigure {
            self.pending_vsync_reconfigure = false;
            let eff_max_fps =
                effective_max_fps(self.config.render.max_fps, state.gpu.info.is_software());
            let desired_mode = select_present_mode(
                &state.present_modes,
                effective_swapchain_vsync(self.config.render.vsync, eff_max_fps),
            );
            if state.surface_config.present_mode != desired_mode {
                state.surface_config.present_mode = desired_mode;
                if !self.safe_configure_surface(state) {
                    return;
                }
                if let Some(host) = state.native_webview.as_ref() {
                    if !self.safe_dcomp_commit(host) {
                        return;
                    }
                }
                self.swapchain_dirty = true;
                self.static_present_count = 0;
                self.frame_clock.reset();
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
                if !self.safe_dcomp_commit(host) {
                    return;
                }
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
        let dpi_scale = DpiScale::new(self.cached_scale_factor as f32 * self.config.ui_scale);

        let audio_backend = self.audio.backend_name();
        let webview_backend = state
            .native_webview
            .as_ref()
            .map(|h| h.backend().as_str())
            .unwrap_or_else(|| self.webview.backend_name());

        if let Some(ws) = self.ws.as_ref() {
            let logical_w = ((state.surface_config.width as f32) / dpi_scale.get()).max(320.0);
            let logical_h = ((state.surface_config.height as f32) / dpi_scale.get()).max(240.0);
            let (map_w, map_h) = if let Some(sr) = self.stage_rect {
                (sr.w.max(64.0) as u32, sr.h.max(64.0) as u32)
            } else {
                (
                    self.workspace.last_viewport_logical.x.max(64.0) as u32,
                    self.workspace.last_viewport_logical.y.max(64.0) as u32,
                )
            };
            let win_w = logical_w as u32;
            let win_h = logical_h as u32;
            let ws_vp_key = (map_w, map_h, win_w, win_h);
            if self.last_ws_viewport != Some(ws_vp_key) {
                self.last_ws_viewport = Some(ws_vp_key);
                ws.update_viewport(ViewportMetrics {
                    map_width: map_w,
                    map_height: map_h,
                    window_width: win_w,
                    window_height: win_h,
                });
            }
            let wv_vp = WebViewViewport {
                x: 0,
                y: 0,
                width: win_w,
                height: win_h,
            };
            if self.ui_bridge.is_none() && self.last_webview_viewport != Some(wv_vp) {
                self.last_webview_viewport = Some(wv_vp);
                self.webview.set_viewport(wv_vp);
            }
        }

        // Skip all GPU work while minimized, occluded, or zero-sized (network/UI/audio already polled above).
        let is_minimized = state.window.is_minimized() == Some(true);
        if is_minimized
            || self.window_occluded
            || state.surface_config.width == 0
            || state.surface_config.height == 0
        {
            self.high_res_timer.set_active(false);
            self.maybe_reveal_initial_window(state);
            if state.pending_gpu_frames.load(Ordering::Acquire) > 0 && !state.gpu.is_device_lost() {
                state.gpu.device.poll(wgpu::Maintain::Poll);
            }
            let sleep = if matches!(self.screen, AppScreen::Launcher) {
                self.launcher_idle_interval()
            } else {
                Duration::from_millis(50)
            };
            self.next_redraw_at = Some(Instant::now() + sleep);
            return;
        }

        // Idle Launcher parking: once the static solid backdrop has presented to all swapchain
        // buffers, avoid 60 Hz wakeups and skip DX12 `device.poll` completely while no GPU frames
        // are in flight so an idle Launcher behind a running game stays isolated from GPU contention.
        if self.is_launcher_gpu_idle(state) {
            self.high_res_timer.set_active(false);
            if state.pending_gpu_frames.load(Ordering::Acquire) > 0 && !state.gpu.is_device_lost() {
                state.gpu.device.poll(wgpu::Maintain::Poll);
            }
            self.next_redraw_at = Some(Instant::now() + self.launcher_idle_interval());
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
            .and_then(|h| h.is_app_window_foreground())
        {
            if os_fg != self.window_focused {
                self.window_focused = os_fg;
                self.audio.set_window_focused(os_fg, &self.config.audio);
                if os_fg {
                    self.swapchain_dirty = true;
                    self.static_present_count = 0;
                    self.egui_needs_repaint = true;
                    self.last_rendered_at = None;
                    self.frame_time_tracker.on_idle_or_occlusion(Instant::now());
                } else {
                    let mut acts = Vec::new();
                    self.workspace.release_all_keys(&mut acts);
                    self.flush_workspace_macro_side_effects();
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
        let want_high_res = should_activate_high_res_timer(
            matches!(self.screen, AppScreen::Workspace),
            self.window_focused,
            is_minimized,
            self.window_occluded,
            self.launch_opts.headless_gpu
                || self.launch_opts.benchmark_frames.is_some()
                || self.launch_opts.agent_api_port.is_some()
                || self.bench.is_some(),
        );
        self.high_res_timer.set_active(want_high_res);
        let eff_max_fps = effective_max_fps(self.config.render.max_fps, is_software_gpu);
        let effective_vsync = effective_swapchain_vsync(self.config.render.vsync, eff_max_fps);
        let pacing_now = Instant::now();
        let target_frame_interval = compute_target_frame_interval(
            eff_max_fps,
            effective_vsync,
            is_low_vram,
            self.window_focused,
        );
        let is_uncapped_mode = !effective_vsync
            && target_frame_interval.is_none()
            && self.window_focused
            && self.bench.is_none();
        // Non-blocking presentation backpressure: drive completed work callbacks and enforce
        // single-frame `ScenePace` backpressure under VSync/capped gameplay (preventing 70-player
        // frame-queue pileup while a bounded safety timeout guarantees it can never wedge),
        // preserving hardware pipelining for explicit uncapped FPS rendering.
        if state.pending_gpu_frames.load(Ordering::Acquire) > 0 && !state.gpu.is_device_lost() {
            state.gpu.device.poll(wgpu::Maintain::Poll);
        }
        let pending_gpu_now = state.pending_gpu_frames.load(Ordering::Acquire);
        self.scene_pace
            .sync_in_flight(pending_gpu_now, false, pacing_now);
        let max_in_flight: u32 = max_in_flight_frames_for_gpu(is_software_gpu);
        let backpressure_hold = if self.launch_opts.benchmark_frames.is_some() {
            false
        } else if is_uncapped_mode {
            pending_gpu_now >= max_in_flight
        } else {
            self.scene_pace.in_flight() || pending_gpu_now >= max_in_flight
        };
        if backpressure_hold {
            self.maybe_reveal_initial_window(state);
            let retry_delay = compute_backpressure_retry_delay(
                target_frame_interval,
                effective_vsync,
                self.window_focused,
                self.camera.has_active_glides(now_ms),
            );
            self.next_redraw_at = Some(Instant::now() + retry_delay);
            return;
        }

        let frame_start = Instant::now();
        let prep_gen = self.scene_pace.begin_prepare();
        self.last_seen_assets_rev = self.assets.revision();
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
        self.frame_time_tracker.sync_pacing_state(
            frame_start,
            effective_vsync,
            target_frame_interval,
            self.window_focused,
        );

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
            let is_benchmark =
                self.bench.is_some() || self.launch_opts.benchmark_frames.is_some();
            if matches!(self.screen, AppScreen::Workspace) && !is_benchmark {
                self.poll_background_compositor_init(state, now_s, time_ds);
                if state.compositor.is_none() {
                    self.start_background_compositor_init(state);
                }
            }
            let awaiting_first_view = Self::should_defer_workspace_compositor(
                matches!(self.screen, AppScreen::Workspace),
                state.compositor.is_some(),
                self.current_view.is_some(),
                is_benchmark,
                self.pending_initial_reveal.is_some(),
                self.revealed_frame_presented,
            );
            let awaiting_initial_reveal = matches!(self.screen, AppScreen::Workspace)
                && !is_benchmark
                && (self.pending_initial_reveal.is_some() || !self.revealed_frame_presented);
            let awaiting_bg_compositor = matches!(self.screen, AppScreen::Workspace)
                && !is_benchmark
                && state.compositor.is_none()
                && !state.bg_compositor_failed;
            let awaiting_workspace_ready =
                awaiting_first_view || awaiting_initial_reveal || awaiting_bg_compositor;
            if matches!(self.screen, AppScreen::Launcher) || awaiting_workspace_ready {
                // In Launcher mode (and while a newly launched game window is still hidden or
                // has not yet presented its first visible dark frame / awaits its first server
                // view), the transparent WebView covers the chrome; present the solid backdrop
                // immediately so the window reveals without blocking on DX12 shader compilation,
                // then park cleanly at low frequency with zero GPU polling.
                if !self.swapchain_dirty
                    && self.static_present_count >= 2
                    && (self.pending_initial_reveal.is_some() || self.revealed_frame_presented)
                {
                    self.frame_time_tracker.on_idle_or_occlusion(frame_start);
                    if self.maybe_reveal_initial_window(state) {
                        return;
                    }
                    if state.pending_gpu_frames.load(Ordering::Acquire) > 0
                        && !state.gpu.is_device_lost()
                    {
                        state.gpu.device.poll(wgpu::Maintain::Poll);
                    }
                    let sleep = if matches!(self.screen, AppScreen::Launcher) {
                        self.launcher_idle_interval()
                    } else {
                        Duration::from_millis(16)
                    };
                    self.next_redraw_at = Some(Instant::now() + sleep);
                    return;
                }
                if state.gpu.is_device_lost() {
                    self.gpu_recovery.request_recovery(false);
                    return;
                }
                let surface_texture = match state.surface.get_current_texture() {
                    Ok(tex) => tex,
                    Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                        if state.gpu.is_device_lost() || self.gpu_recovery.record_surface_error() {
                            self.gpu_recovery.request_recovery(false);
                            self.maybe_reveal_initial_window_ex(state, true);
                            self.next_redraw_at = Some(Instant::now() + Duration::from_millis(50));
                            return;
                        }
                        if self.safe_configure_surface(state) {
                            if let Some(host) = state.native_webview.as_ref() {
                                self.safe_dcomp_commit(host);
                            }
                        }
                        self.swapchain_dirty = true;
                        self.static_present_count = 0;
                        self.maybe_reveal_initial_window_ex(state, true);
                        self.next_redraw_at = Some(Instant::now() + Duration::from_millis(16));
                        return;
                    }
                    Err(wgpu::SurfaceError::Timeout) => {
                        if state.gpu.is_device_lost() || self.gpu_recovery.record_surface_error() {
                            self.gpu_recovery.request_recovery(false);
                        }
                        self.maybe_reveal_initial_window_ex(state, true);
                        self.next_redraw_at = Some(Instant::now() + Duration::from_millis(50));
                        return;
                    }
                    Err(wgpu::SurfaceError::OutOfMemory) => {
                        tracing::error!("Surface acquire OOM in Launcher backdrop; triggering GPU recovery");
                        state.gpu.mark_device_lost();
                        self.gpu_recovery.request_recovery(false);
                        self.maybe_reveal_initial_window_ex(state, true);
                        self.next_redraw_at = Some(Instant::now() + Duration::from_millis(50));
                        return;
                    }
                    Err(e) => {
                        tracing::error!("Surface acquire error: {e}");
                        if state.gpu.is_device_lost() || self.gpu_recovery.record_surface_error() {
                            self.gpu_recovery.request_recovery(false);
                        }
                        self.maybe_reveal_initial_window_ex(state, true);
                        self.next_redraw_at = Some(Instant::now() + Duration::from_millis(50));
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
                let clear_color = if awaiting_workspace_ready {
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
                let visible_before_present = self.pending_initial_reveal.is_none();
                surface_texture.present();
                self.gpu_recovery.record_present_success(Instant::now());
                self.mark_dark_frame_presented(visible_before_present);
                state.gpu.device.poll(wgpu::Maintain::Poll);
                self.swapchain_dirty = false;
                self.static_present_count = self.static_present_count.saturating_add(1);
                if self.maybe_reveal_initial_window(state) {
                    return;
                }
                if awaiting_workspace_ready
                    && self.revealed_frame_presented
                    && self.current_view.is_some()
                    && state.compositor.is_some()
                {
                    // Visible dark frame has now been presented, first server view arrived, and
                    // background compositor init is ready — render the first game frame immediately.
                    self.next_redraw_at = Some(Instant::now());
                    state.window.request_redraw();
                    return;
                }
                let next_sleep = if matches!(self.screen, AppScreen::Launcher)
                    && self.static_present_count >= 2
                    && self.pending_initial_reveal.is_none()
                {
                    self.launcher_idle_interval()
                } else {
                    Duration::from_millis(16)
                };
                self.next_redraw_at = Some(Instant::now() + next_sleep);
                return;
            }
            let mut freshly_created_compositor = false;
            let mut compositor_build_dur = None;
            let comp = state.compositor.get_or_insert_with(|| {
                freshly_created_compositor = true;
                let build_start = Instant::now();
                let mut c = WgpuCompositor::new_for_gpu(
                    &state.gpu,
                    state.surface_config.width.max(480),
                    state.surface_config.height.max(480),
                );
                compositor_build_dur = Some(build_start.elapsed());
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
            if let Some(dur) = compositor_build_dur {
                self.log_compositor_ready_milestone(dur);
            }
            if freshly_created_compositor {
                self.flush_compositor_updates(comp, now_s, time_ds);
            }
            self.flush_pending_animations(comp, sim_dt as f64, now_s);
            let logical = self.camera.logical_view_size();
            let surf_phys = (
                state.surface_config.width.max(1),
                state.surface_config.height.max(1),
            );
            let win_phys = self.live_window_phys_size.unwrap_or(surf_phys);
            let stage_bounds_win = if let Some(sr) = self.stage_rect {
                [
                    sr.phys_x.max(0) as u32,
                    sr.phys_y.max(0) as u32,
                    sr.phys_w.max(1),
                    sr.phys_h.max(1),
                ]
            } else {
                [0, 0, win_phys.0, win_phys.1]
            };
            let stage_in_surf =
                scale_stage_rect_for_swapchain(stage_bounds_win, win_phys, surf_phys);
            comp.set_stage_viewport(
                stage_in_surf[0],
                stage_in_surf[1],
                stage_in_surf[2],
                stage_in_surf[3],
            );
            let cfg = comp.viewport_config();
            let (out_w, out_h) = compute_optimal_output_dims(
                Some(stage_bounds_win),
                [logical.x.get(), logical.y.get()],
                &cfg,
                self.config.render.resolution_scale,
                self.config.render.preset,
                memory_tier,
            );
            let logical_grid = [
                logical.x.get().round().max(1.0) as u32,
                logical.y.get().round().max(1.0) as u32,
            ];
            let logical_grid_changed = self.last_resize_logical_grid != Some(logical_grid);
            if !self.swapchain_resize_debouncer.is_pending() || logical_grid_changed {
                self.last_resize_logical_grid = Some(logical_grid);
                if comp.resize_output(&state.gpu.device, out_w, out_h) {
                    self.swapchain_dirty = true;
                    self.static_present_count = 0;
                }
            }
            comp.notify_view_revision(self.view_rev);
            comp.set_render_graph_telemetry_enabled(
                self.telemetry_stream_enabled || self.workspace.show_perf_hud,
            );
            let client_anim_active = self.camera.has_active_client_anim(comp.anim().world_time());
            // When the SS13 scene is completely static (including unchanged DMI frames), skip
            // redundant swapchain acquire/present and sleep cleanly until the exact `next_change_at`
            // computed from the live compositor scene (waking immediately on any external event).
            if comp.can_skip_present(
                &self.camera,
                &self.assets,
                &self.config.render,
                &live_extras,
                now_ms,
                time_ds,
                DpiScale::new(self.cached_scale_factor as f32),
            ) && !client_anim_active
                && !self.swapchain_dirty
                && self.static_present_count >= 1
            {
                let mut hover_acts = Vec::new();
                if self.repick_stationary_hover_with_anim(
                    comp.viewport_config(),
                    comp.anim(),
                    false,
                    now_ms,
                    now_s,
                    time_ds,
                    &mut hover_acts,
                ) {
                    self.dispatch_workspace_packet_actions(hover_acts);
                }
                let next_change = comp.next_scene_change_at(
                    self.current_view.as_deref(),
                    &self.camera,
                    &self.assets,
                    &live_extras,
                    frame_start,
                    now_ms,
                    time_ds,
                    false,
                );
                let incomplete = comp.has_incomplete_work(&self.assets);
                self.scene_pace.prepared(prep_gen, next_change, incomplete);
                self.maybe_reveal_initial_window(state);

                if state.pending_gpu_frames.load(Ordering::Acquire) > 0
                    && !state.gpu.is_device_lost()
                {
                    state.gpu.device.poll(wgpu::Maintain::Poll);
                }
                self.scene_pace.sync_in_flight(
                    state.pending_gpu_frames.load(Ordering::Acquire),
                    false,
                    Instant::now(),
                );
                self.last_rendered_at = Some(frame_start);
                if let Some(sample_ms) = self.frame_time_tracker.on_static_skip(
                    frame_start,
                    false,
                    effective_vsync,
                    target_frame_interval,
                ) {
                    self.record_frame_sample(sample_ms);
                }
                self.next_redraw_at = if incomplete {
                    Some(Instant::now())
                } else {
                    match (next_change, scheduled_next_deadline) {
                        (Some(ch), Some(dl)) if ch <= frame_start => Some(dl),
                        (Some(ch), Some(dl)) => Some(ch.max(dl)),
                        (Some(ch), None) => Some(ch),
                        (None, _) => None,
                    }
                };
                return;
            }
            if state.gpu.is_device_lost() {
                self.gpu_recovery.request_recovery(false);
                return;
            }
            let surface_texture = match state.surface.get_current_texture() {
                Ok(tex) => tex,
                Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                    if state.gpu.is_device_lost() || self.gpu_recovery.record_surface_error() {
                        self.gpu_recovery.request_recovery(false);
                        self.maybe_reveal_initial_window_ex(state, true);
                        self.next_redraw_at = Some(Instant::now() + Duration::from_millis(50));
                        return;
                    }
                    self.swapchain_resize_debouncer.clear();
                    if let Some((lw, lh)) = self.live_window_phys_size {
                        if lw > 0 && lh > 0 {
                            state.surface_config.width = lw;
                            state.surface_config.height = lh;
                        }
                    }
                    if self.safe_configure_surface(state) {
                        if let Some(host) = state.native_webview.as_ref() {
                            host.set_map_scale_without_commit(1.0, 1.0);
                            self.safe_dcomp_commit(host);
                        }
                    }
                    self.swapchain_dirty = true;
                    self.static_present_count = 0;
                    self.maybe_reveal_initial_window_ex(state, true);
                    self.next_redraw_at = Some(Instant::now() + Duration::from_millis(16));
                    return;
                }
                Err(wgpu::SurfaceError::Timeout) => {
                    if state.gpu.is_device_lost() || self.gpu_recovery.record_surface_error() {
                        self.gpu_recovery.request_recovery(false);
                    }
                    self.maybe_reveal_initial_window_ex(state, true);
                    self.next_redraw_at = Some(Instant::now() + Duration::from_millis(50));
                    return;
                }
                Err(wgpu::SurfaceError::OutOfMemory) => {
                    tracing::error!("Surface acquire OOM in game frame; triggering GPU recovery");
                    state.gpu.mark_device_lost();
                    self.gpu_recovery.request_recovery(false);
                    self.maybe_reveal_initial_window_ex(state, true);
                    self.next_redraw_at = Some(Instant::now() + Duration::from_millis(50));
                    return;
                }
                Err(e) => {
                    tracing::error!("Surface acquire error: {e}");
                    if state.gpu.is_device_lost() || self.gpu_recovery.record_surface_error() {
                        self.gpu_recovery.request_recovery(false);
                    }
                    self.maybe_reveal_initial_window_ex(state, true);
                    self.next_redraw_at = Some(Instant::now() + Duration::from_millis(50));
                    return;
                }
            };
            // Re-sample presentation timestamp AFTER `get_current_texture()` returns (which may
            // block 0–6+ ms waiting for DX12/Vulkan VBlank) and smooth it through `FrameClock` so
            // glides advance evenly on the monitor's refresh cadence.
            let acquired_ms = Instant::now()
                .saturating_duration_since(self.start_instant)
                .as_secs_f64()
                * 1000.0;
            let render_now_ms = self.frame_clock.at(acquired_ms);
            let render_time_ds = self.current_time_ds(render_now_ms, render_now_ms / 1000.0);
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
                self.current_view.as_deref(),
                &self.camera,
                &self.assets,
                &self.config.render,
                DpiScale::new(self.cached_scale_factor as f32),
                render_now_ms,
                render_time_ds,
                Some(&live_extras),
            );
            let cache_hit = comp.telemetry.frame_cache_hit;
            // Re-pick hovered atom underneath a stationary cursor against the newly rendered frame.
            let mut hover_acts = Vec::new();
            if self.repick_stationary_hover_with_anim(
                comp.viewport_config(),
                comp.anim(),
                !cache_hit,
                render_now_ms,
                render_now_ms * 0.001,
                render_time_ds,
                &mut hover_acts,
            ) {
                self.dispatch_workspace_packet_actions(hover_acts);
            }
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
            let visible_before_present = self.pending_initial_reveal.is_none();
            surface_texture.present();
            let after_present = Instant::now();
            let work_ms = frame_start.elapsed().as_secs_f32() * 1000.0;
            if let Some(sample_ms) = self.frame_time_tracker.on_frame_presented(
                frame_start,
                work_ms,
                effective_vsync,
                effective_vsync,
                target_frame_interval,
            ) {
                self.record_frame_sample(sample_ms);
            }
            self.gpu_recovery.record_present_success(after_present);
            self.mark_dark_frame_presented(visible_before_present);
            state.gpu.device.poll(wgpu::Maintain::Poll);
            let next_change = comp.next_scene_change_at(
                self.current_view.as_deref(),
                &self.camera,
                &self.assets,
                &live_extras,
                after_present,
                render_now_ms,
                render_time_ds,
                false,
            );
            let incomplete = comp.has_incomplete_work(&self.assets);
            self.scene_pace.prepared(prep_gen, next_change, incomplete);
            self.scene_pace.mark_presented(after_present);
            self.scene_pace.sync_in_flight(
                state.pending_gpu_frames.load(Ordering::Acquire),
                false,
                after_present,
            );
            self.swapchain_dirty = false;
            self.last_rendered_at = Some(frame_start);
            if cache_hit {
                self.static_present_count = self.static_present_count.saturating_add(1);
            } else {
                self.static_present_count = 1;
            }
            if self.maybe_reveal_initial_window(state) {
                return;
            }
            let continuous_now = incomplete
                || self.scene_pace.has_pending_inputs()
                || next_change.is_some_and(|t| t <= after_present);
            if continuous_now {
                if let Some(next_due) = scheduled_next_deadline {
                    self.next_redraw_at = Some(next_due);
                } else if let Some(interval) = target_frame_interval {
                    self.next_redraw_at = Some(frame_start + interval);
                } else if !effective_vsync && !self.scene_pace.in_flight() {
                    self.next_redraw_at = Some(after_present);
                    state.window.request_redraw();
                } else {
                    self.next_redraw_at = Some(after_present);
                }
            } else {
                // Static or discrete future transition: sleep cleanly until `next_change` (no spin!).
                self.next_redraw_at = next_change;
            }
            return;
        }

        let is_benchmark = self.bench.is_some() || self.launch_opts.benchmark_frames.is_some();
        if matches!(self.screen, AppScreen::Workspace) && !is_benchmark {
            self.poll_background_compositor_init(state, now_s, time_ds);
            if state.compositor.is_none() {
                self.start_background_compositor_init(state);
            }
        }

        // Static-frame skip for egui fallback mode (critical on software/WARP adapters where
        // re-rasterizing an unchanged lobby/workspace UI every VSync burns 6–7 CPU cores!).
        if !is_benchmark
            && !self.swapchain_dirty
            && !self.egui_needs_repaint
            && self.static_present_count >= 2
            && self.pending_initial_reveal.is_none()
            && self.revealed_frame_presented
        {
            let scene_static = match self.screen {
                AppScreen::Launcher => true,
                AppScreen::Workspace => state.compositor.as_ref().is_some_and(|comp| {
                    let client_anim = self.camera.has_active_client_anim(comp.anim().world_time());
                    !client_anim
                        && comp.can_skip_present(
                            &self.camera,
                            &self.assets,
                            &self.config.render,
                            &live_extras,
                            now_ms,
                            time_ds,
                            dpi_scale,
                        )
                }),
            };
            if scene_static {
                if state.pending_gpu_frames.load(Ordering::Acquire) > 0
                    && !state.gpu.is_device_lost()
                {
                    state.gpu.device.poll(wgpu::Maintain::Poll);
                }
                self.last_rendered_at = Some(frame_start);
                if let Some(sample_ms) = self.frame_time_tracker.on_static_skip(
                    frame_start,
                    false,
                    effective_vsync,
                    target_frame_interval,
                ) {
                    self.record_frame_sample(sample_ms);
                }
                let next_change = if matches!(self.screen, AppScreen::Workspace) {
                    state.compositor.as_ref().and_then(|comp| {
                        comp.next_scene_change_at(
                            self.current_view.as_deref(),
                            &self.camera,
                            &self.assets,
                            &live_extras,
                            frame_start,
                            now_ms,
                            time_ds,
                            false,
                        )
                    })
                } else {
                    Some(frame_start + self.launcher_idle_interval())
                };
                let incomplete = state
                    .compositor
                    .as_ref()
                    .is_some_and(|c| c.has_incomplete_work(&self.assets));
                self.scene_pace.prepared(prep_gen, next_change, incomplete);
                self.scene_pace.sync_in_flight(
                    state.pending_gpu_frames.load(Ordering::Acquire),
                    false,
                    Instant::now(),
                );
                self.next_redraw_at = if incomplete {
                    Some(Instant::now())
                } else if matches!(self.screen, AppScreen::Launcher) {
                    Some(frame_start + self.launcher_idle_interval())
                } else {
                    next_change
                };
                return;
            }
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

        if state.gpu.is_device_lost() {
            self.gpu_recovery.request_recovery(false);
            return;
        }
        let surface_texture = match state.surface.get_current_texture() {
            Ok(tex) => tex,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                if state.gpu.is_device_lost() || self.gpu_recovery.record_surface_error() {
                    self.gpu_recovery.request_recovery(false);
                    self.maybe_reveal_initial_window_ex(state, true);
                    self.next_redraw_at = Some(Instant::now() + Duration::from_millis(50));
                    return;
                }
                if self.safe_configure_surface(state) {
                    if let Some(host) = state.native_webview.as_ref() {
                        self.safe_dcomp_commit(host);
                    }
                }
                self.maybe_reveal_initial_window_ex(state, true);
                self.next_redraw_at = Some(Instant::now() + Duration::from_millis(16));
                return;
            }
            Err(wgpu::SurfaceError::Timeout) => {
                if state.gpu.is_device_lost() || self.gpu_recovery.record_surface_error() {
                    self.gpu_recovery.request_recovery(false);
                }
                self.maybe_reveal_initial_window_ex(state, true);
                self.next_redraw_at = Some(Instant::now() + Duration::from_millis(50));
                return;
            }
            Err(wgpu::SurfaceError::OutOfMemory) => {
                tracing::error!("Surface acquire OOM in egui fallback; triggering GPU recovery");
                state.gpu.mark_device_lost();
                self.gpu_recovery.request_recovery(false);
                self.maybe_reveal_initial_window_ex(state, true);
                self.next_redraw_at = Some(Instant::now() + Duration::from_millis(50));
                return;
            }
            Err(e) => {
                tracing::error!("Surface acquire error: {e}");
                if state.gpu.is_device_lost() || self.gpu_recovery.record_surface_error() {
                    self.gpu_recovery.request_recovery(false);
                }
                self.maybe_reveal_initial_window_ex(state, true);
                self.next_redraw_at = Some(Instant::now() + Duration::from_millis(50));
                return;
            }
        };
        let acquired_ms = Instant::now()
            .saturating_duration_since(self.start_instant)
            .as_secs_f64()
            * 1000.0;
        let render_now_ms = self.frame_clock.at(acquired_ms);
        let render_time_ds = self.current_time_ds(render_now_ms, render_now_ms / 1000.0);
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
        // Interactive windows build `WgpuCompositor` asynchronously on `dmrun-compositor-init` so
        // the Win32/winit UI thread never blocks on shader compilation; benchmarks stay synchronous.
        let defer_egui_compositor = Self::should_defer_workspace_compositor(
            matches!(self.screen, AppScreen::Workspace),
            state.compositor.is_some(),
            self.current_view.is_some(),
            is_benchmark,
            self.pending_initial_reveal.is_some(),
            self.revealed_frame_presented,
        );
        let map_tex_id = if matches!(self.screen, AppScreen::Workspace) && !defer_egui_compositor {
            if is_benchmark && state.compositor.is_none() {
                let build_start = Instant::now();
                let mut c = WgpuCompositor::new_for_gpu(
                    &state.gpu,
                    state.surface_config.width.max(480),
                    state.surface_config.height.max(480),
                );
                self.log_compositor_ready_milestone(build_start.elapsed());
                self.flush_compositor_updates(&mut c, now_s, time_ds);
                state.compositor = Some(c);
            }
            if let Some(comp) = state.compositor.as_mut() {
                self.flush_pending_animations(comp, sim_dt as f64, now_s);

                let logical = self.camera.logical_view_size();
                let scale = DpiScale::new(dpi_scale.get() * self.config.render.resolution_scale);
                let phys = logical.to_physical(scale);
                let linear_present = self.config.render.anti_aliasing.enabled();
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
                    self.current_view.as_deref(),
                    &self.camera,
                    &self.assets,
                    &self.config.render,
                    dpi_scale,
                    render_now_ms,
                    render_time_ds,
                    Some(&live_extras),
                );
                Some(tex_id)
            } else {
                None
            }
        } else {
            None
        };

        let gpu_info = &state.gpu.info;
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
                        self.current_view.as_deref(),
                        &self.camera,
                        &self.assets,
                        &mut self.webview,
                        self.config.side_pane_width,
                        render_now_ms,
                        render_time_ds,
                    );
                    workspace_actions = acts;
                    let overlay_locale = UiLocale::from_code(&self.config.locale);
                    self.launcher.replays.overlay(
                        ctx,
                        overlay_locale,
                        self.workspace.last_map_rect(),
                        &self.replay,
                        &mut launcher_actions,
                    );
                }
            }

            let mut locale = UiLocale::from_code(&self.config.locale);
            self.workspace.locale = locale;
            let cache_effective_str = self.server_cache.open_dir.display().to_string();
            let cache_default_str = self.server_cache.default_dir.display().to_string();
            let cache_fallback_str = self
                .server_cache
                .fallback_error
                .as_ref()
                .map(|e| e.localized(locale))
                .or_else(|| self.server_cache.fallback_reason.clone());
            let cache_view = CacheSettingsView {
                configured_dir: &self.config.cache_dir,
                effective_dir: &cache_effective_str,
                default_dir: &cache_default_str,
                is_custom: self.server_cache.is_custom,
                env_override: self.server_cache.env_override,
                disk_cache_disabled: self.server_cache.disk_cache_disabled,
                fallback_reason: cache_fallback_str.as_deref(),
                size_bytes: self.cache_size_bytes,
                size_scanning: self.cache_size_scanning,
            };
            let prev_fog_of_war = self.config.render.fog_of_war;
            let outcome = self.settings_drawer.show(
                ctx,
                dt,
                &mut locale,
                &mut self.config.render,
                &mut self.config.audio,
                &mut self.config.prefer_binary_view,
                &mut self.config.developer_mode,
                &mut self.config.theme_mode,
                &mut self.config.ui_scale,
                &gpu_info,
                &telemetry,
                audio_backend,
                webview_backend,
                &cache_view,
            );
            if locale.as_code() != self.config.locale {
                self.config.locale = locale.as_code().to_string();
                self.workspace.locale = locale;
                workspace_actions.push(WorkspaceAction::SendPacket(ClientPacket::Locale {
                    locale: self.config.locale.clone(),
                }));
            }
            if self.config.render.fog_of_war != prev_fog_of_war {
                workspace_actions.push(WorkspaceAction::SendPacket(ClientPacket::Sight {
                    shade: self.config.render.fog_of_war,
                }));
            }
            settings_changed = outcome.changed;
            if outcome.register_protocol {
                launcher_actions.push(LauncherAction::RegisterOsProtocol);
            }
            if outcome.clear_asset_cache {
                launcher_actions.push(LauncherAction::ClearAssetCache);
            }
            if outcome.pick_cache_dir {
                launcher_actions.push(LauncherAction::PickCacheDir);
            }
            if outcome.open_cache_dir {
                launcher_actions.push(LauncherAction::OpenCacheDir);
            }
            if let Some(raw_dir) = outcome.set_cache_dir {
                launcher_actions.push(LauncherAction::SetCacheDir(raw_dir));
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

        let egui_wants_soon = full_output
            .viewport_output
            .values()
            .any(|v| v.repaint_delay < Duration::from_millis(50));
        self.egui_needs_repaint = egui_wants_soon
            || settings_changed
            || !launcher_actions.is_empty()
            || !workspace_actions.is_empty();
        let egui_scene_cache_hit = matches!(self.screen, AppScreen::Launcher)
            || state
                .compositor
                .as_ref()
                .is_some_and(|c| c.telemetry.frame_cache_hit);

        submit_frame_tracked(
            &state.gpu.queue,
            encoder.finish(),
            &state.pending_gpu_frames,
        );
        let visible_before_present = self.pending_initial_reveal.is_none();
        surface_texture.present();
        let after_present = Instant::now();
        self.gpu_recovery.record_present_success(after_present);
        self.mark_dark_frame_presented(visible_before_present);
        let just_revealed = self.maybe_reveal_initial_window(state);
        self.swapchain_dirty = false;
        self.last_rendered_at = Some(frame_start);
        let work_ms = frame_start.elapsed().as_secs_f32() * 1000.0;
        if let Some(sample_ms) = self.frame_time_tracker.on_frame_presented(
            frame_start,
            work_ms,
            effective_vsync,
            effective_vsync,
            target_frame_interval,
        ) {
            self.record_frame_sample(sample_ms);
        }
        if !self.egui_needs_repaint && egui_scene_cache_hit {
            self.static_present_count = self.static_present_count.saturating_add(1);
        } else {
            self.static_present_count = 0;
        }
        state.gpu.device.poll(wgpu::Maintain::Poll);
        let egui_next_change = if self.egui_needs_repaint || defer_egui_compositor {
            Some(after_present)
        } else if matches!(self.screen, AppScreen::Workspace) {
            state.compositor.as_ref().and_then(|comp| {
                comp.next_scene_change_at(
                    self.current_view.as_deref(),
                    &self.camera,
                    &self.assets,
                    &live_extras,
                    after_present,
                    render_now_ms,
                    render_time_ds,
                    false,
                )
            })
        } else {
            Some(after_present + self.launcher_idle_interval())
        };
        let egui_incomplete = self.egui_needs_repaint
            || defer_egui_compositor
            || state
                .compositor
                .as_ref()
                .is_some_and(|c| c.has_incomplete_work(&self.assets));
        self.scene_pace
            .prepared(prep_gen, egui_next_change, egui_incomplete);
        self.scene_pace.mark_presented(after_present);
        self.scene_pace.sync_in_flight(
            state.pending_gpu_frames.load(Ordering::Acquire),
            false,
            after_present,
        );
        let egui_continuous = egui_incomplete
            || self.scene_pace.has_pending_inputs()
            || egui_next_change.is_some_and(|t| t <= after_present);
        if just_revealed {
            // `maybe_reveal_initial_window` already cleared `next_redraw_at` and requested redraw.
        } else if defer_egui_compositor
            && self.revealed_frame_presented
            && self.current_view.is_some()
        {
            self.next_redraw_at = Some(after_present);
            state.window.request_redraw();
        } else if egui_continuous {
            if let Some(next_due) = scheduled_next_deadline {
                self.next_redraw_at = Some(next_due);
            } else if let Some(interval) = target_frame_interval {
                self.next_redraw_at = Some(frame_start + interval);
            } else if !effective_vsync && !is_low_vram && !self.scene_pace.in_flight() {
                self.next_redraw_at = Some(after_present);
                state.window.request_redraw();
            } else {
                self.next_redraw_at = Some(after_present);
            }
        } else {
            self.next_redraw_at = egui_next_change;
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
            self.workspace
                .set_drag_ghost_enabled(self.config.render.drag_ghost);
            if !self.config.render.drag_ghost && self.stage_pointer.drag_ghost.take().is_some() {
                self.swapchain_dirty = true;
            }
            self.workspace.developer_mode = self.config.developer_mode;
            self.audio.update_mixer(&self.config.audio);
            let updated_eff_max_fps =
                effective_max_fps(self.config.render.max_fps, is_software_gpu);
            let desired_mode = select_present_mode(
                &state.present_modes,
                effective_swapchain_vsync(self.config.render.vsync, updated_eff_max_fps),
            );
            if state.surface_config.present_mode != desired_mode {
                state.surface_config.present_mode = desired_mode;
                if self.safe_configure_surface(state) {
                    if let Some(host) = state.native_webview.as_ref() {
                        self.safe_dcomp_commit(host);
                    }
                    self.frame_clock.reset();
                    tracing::info!("Updated swapchain present mode to {:?}", desired_mode);
                }
            }
            let render_copy = self.config.render.clone();
            let audio_copy = self.config.audio.clone();
            let prefer_bin = self.config.prefer_binary_view;
            let dev_mode = self.config.developer_mode;
            let theme_mode = self.config.theme_mode;
            let ui_scale = self.config.ui_scale;
            let locale_copy = self.config.locale.clone();
            let _ = self.mutate_config_persisted(|cfg| {
                cfg.render = render_copy;
                cfg.audio = audio_copy;
                cfg.prefer_binary_view = prefer_bin;
                cfg.developer_mode = dev_mode;
                cfg.theme_mode = theme_mode;
                cfg.ui_scale = ui_scale;
                cfg.locale = locale_copy;
            });
            self.sync_native_host_preferences(state);
            self.push_settings_state();
        }
        for act in launcher_actions {
            match act {
                LauncherAction::Replay(a, v) => self.replay_action(a, &v),
                LauncherAction::Connect {
                    endpoint,
                    player_name,
                    session_token,
                    title,
                } => {
                    self.connect(endpoint, player_name, session_token, title);
                }
                LauncherAction::ConnectByond { raw, title } => {
                    let acct = self
                        .web_launcher
                        .byond_account
                        .as_ref()
                        .map(StoredByondAccount::to_stdin_payload)
                        .or_else(|| {
                            (!self.is_automated_run())
                                .then(load_default_byond_account)
                                .flatten()
                                .map(|a| a.to_stdin_payload())
                        });
                    self.connect_byond(&raw, title, acct);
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
                LauncherAction::ClearAssetCache => {
                    self.clear_local_asset_caches();
                    let locale = UiLocale::from_code(&self.config.locale);
                    self.toasts.push(
                        locale.tr(
                            "已清除本地资源缓存，正在重新加载最新资源。",
                            "Cleared local resource cache; reloading fresh assets.",
                        ),
                        ToastSeverity::Success,
                        4.5,
                    );
                }
                LauncherAction::PickCacheDir => {
                    self.trigger_pick_cache_dir(None);
                }
                LauncherAction::OpenCacheDir => {
                    self.trigger_open_cache_dir();
                }
                LauncherAction::SetCacheDir(raw_dir) => {
                    let _ = self.apply_cache_dir_change(&raw_dir, true);
                }
                LauncherAction::ToggleSettingsDrawer => {
                    self.settings_drawer.toggle();
                    if self.settings_drawer.is_open() {
                        self.refresh_cache_size_async();
                    }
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
                self.safe_dcomp_commit(host);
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
                self.current_view.as_deref(),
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
                self.current_view.as_deref(),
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
                self.current_view.as_deref(),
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

impl ApplicationHandler<AppWakeup> for DmrunApp {
    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: AppWakeup) {
        if self.quitting {
            return;
        }
        match event {
            AppWakeup::UiBridge => {
                self.ui_wake_queued.store(false, Ordering::Release);
                // Immediately dispatch interactive UI bridge events (e.g. MapKey -> KeyDown)
                // to the game WebSocket without waiting for the next WM_PAINT / render tick.
                let now = Instant::now();
                let now_s = (now - self.start_instant).as_secs_f64();
                let now_ms = now_s * 1000.0;
                let time_ds = self.current_time_ds(now_ms, now_s);
                let mut should_wake_render = self.next_redraw_at.is_none();
                if let Some(mut state) = self.gpu_state.take() {
                    let ui_visual_dirty = self.drain_ui_bridge_events(
                        state.compositor.as_mut(),
                        now_ms,
                        now_s,
                        time_ds,
                    );
                    if let Some(action) = self.pending_ime_action.take() {
                        if let Some(host) = state.native_webview.as_ref() {
                            match action {
                                PendingImeAction::SwitchAlphanumeric => {
                                    host.switch_ime_to_alphanumeric();
                                }
                                PendingImeAction::RestoreSaved => {
                                    host.restore_ime_state();
                                }
                            }
                        }
                    }
                    // Start frameless titlebar drags immediately (non-blocking PostMessageW on
                    // Windows) so idle/frame-paced windows never wait for the next frame tick
                    // and miss the live LMB hold.
                    self.execute_pending_window_drag(&mut state);
                    self.flush_pending_popout_commands(&mut state);
                    if ui_visual_dirty
                        || self.swapchain_dirty
                        || self.pending_window_drag
                        || self.pending_window_resize.is_some()
                        || !self.pending_popout_commands.is_empty()
                        || self.pending_window_minimize
                        || self.pending_window_toggle_maximize
                        || self.pending_fullscreen_toggle
                        || self.pending_quit
                        || self.pending_open_launcher
                        || self.pending_vsync_reconfigure
                        || self.pending_surface_resize.is_some()
                        || self.pending_initial_reveal.is_some()
                    {
                        should_wake_render = true;
                    }
                    if should_wake_render {
                        state.window.request_redraw();
                    }
                    self.gpu_state = Some(state);
                } else {
                    let ui_visual_dirty = self.drain_ui_bridge_events(None, now_ms, now_s, time_ds);
                    if ui_visual_dirty
                        || self.swapchain_dirty
                        || self.pending_window_drag
                        || self.pending_window_resize.is_some()
                        || self.pending_window_minimize
                        || self.pending_window_toggle_maximize
                        || self.pending_fullscreen_toggle
                        || self.pending_quit
                        || self.pending_open_launcher
                    {
                        should_wake_render = true;
                    }
                }
                if should_wake_render {
                    self.next_redraw_at = None;
                    self.scene_pace.bump_inputs();
                }
            }
            AppWakeup::SessionView => {
                self.session_wake_queued.store(false, Ordering::Release);
                self.scene_pace.bump_inputs();
                // Respect active frame-pacing deadlines while actively rendering; wake immediately
                // when parked/static-skipping or unscheduled (unless single-frame in_flight holds).
                if (self.next_redraw_at.is_none() || self.static_present_count > 0)
                    && !self.scene_pace.in_flight()
                {
                    self.next_redraw_at = None;
                    if let Some(state) = self.gpu_state.as_ref() {
                        state.window.request_redraw();
                    }
                }
            }
            AppWakeup::LauncherBg => {
                self.bg_wake_queued.store(false, Ordering::Release);
                // Immediately process completed background Launcher tasks (`LaunchPreflight`,
                // `HubLaunchReady`, `AuthDone`, `ServerProbe`, etc.) without waiting for the
                // 250–500 ms idle parking timer to expire.
                self.poll_web_launcher_bg();
                self.scene_pace.bump_inputs();
                if self.next_redraw_at.is_none() || self.static_present_count > 0 {
                    self.next_redraw_at = None;
                    if let Some(state) = self.gpu_state.as_ref() {
                        state.window.request_redraw();
                    }
                }
            }
            AppWakeup::CompositorReady => {
                // Background `dmrun-compositor-init` finished compiling core pipelines; install
                // the compositor immediately with 0 ms polling delay and schedule an instant redraw.
                let now = Instant::now();
                let now_s = (now - self.start_instant).as_secs_f64();
                let now_ms = now_s * 1000.0;
                let time_ds = self.current_time_ds(now_ms, now_s);
                if let Some(mut state) = self.gpu_state.take() {
                    let installed = self.poll_background_compositor_init(&mut state, now_s, time_ds);
                    if installed {
                        self.next_redraw_at = None;
                        self.scene_pace.bump_inputs();
                        state.window.request_redraw();
                    }
                    self.gpu_state = Some(state);
                }
            }
        }
    }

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
        self.log_startup_milestone("window_created");

        self.revealed_frame_presented = false;
        self.startup_revealed_logged = false;
        let initial_os_theme = window.theme();
        self.last_os_theme = initial_os_theme;
        let effective_dark = self
            .launch_opts
            .theme
            .unwrap_or(self.config.theme_mode)
            .is_dark(initial_os_theme != Some(winit::window::Theme::Light));
        if use_win_dcomp {
            apply_frameless_chrome_themed(&window, effective_dark);
            self.frameless_active = true;
            self.pending_initial_reveal = Some(Instant::now());
            self.initial_dark_frame_presented = false;
            self.initial_webview_nav_completed = false;
        } else {
            self.frameless_active = false;
            self.pending_initial_reveal = None;
            self.log_window_revealed_once();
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
        self.cached_scale_factor = scale_factor;

        #[allow(unused_mut)]
        let mut native_webview = if use_win_dcomp {
            let initial_mode = if self.launch_opts.is_game_window_mode() {
                NativeMode::InGame
            } else {
                NativeMode::Launcher
            };
            match self.start_ui_bridge_if_needed() {
                Ok(bridge) => {
                    let bridge_url = bridge.url_for_mode(initial_mode);
                    let fallback_profile_tag = if self.launch_opts.is_game_window_mode() {
                        "game"
                    } else {
                        "launcher"
                    };
                    // Share ONE WebView2 `user_data_dir` across Launcher and Game Windows so
                    // Windows WebView2 reuses a single Browser/GPU/Network/Storage process tree
                    // instead of spawning two separate Chromium trees.
                    let user_data_dir = default_user_data_dir("webview2");
                    match NativeWebViewHost::attach_to_winit_window(
                        &window,
                        NativeWebViewConfig {
                            initial_url: Some(bridge_url),
                            initial_visible: true,
                            width: size.width.max(1),
                            height: size.height.max(1),
                            scale_factor,
                            user_data_dir: Some(user_data_dir),
                            fallback_profile_tag: Some(fallback_profile_tag.to_string()),
                            transparent: self.launch_opts.is_game_window_mode(),
                            standalone_game_windows: self.config.standalone_game_windows,
                            dark_theme: effective_dark,
                            ad_frame_active: self.current_ad_frame_active(),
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

        let gpu_pref = gpu_name(self.config.render.gpu_preference).to_string();

        #[cfg(all(target_os = "windows", feature = "webview"))]
        let dcomp_result = native_webview
            .as_ref()
            .and_then(|h| h.map_composition_visual_ptr())
            .map(|_| {
                create_gpu_and_surface_for_window(&window, native_webview.as_ref(), &gpu_pref)
            });
        #[cfg(not(all(target_os = "windows", feature = "webview")))]
        let dcomp_result: Option<Result<(GpuContext, wgpu::Surface<'static>), String>> = None;
        let (gpu, surface) = match dcomp_result {
            Some(Ok(pair)) => pair,
            fallback => {
                if use_win_dcomp {
                    let reason = fallback.and_then(Result::err)
                        .unwrap_or_else(|| "WebView2 host or composition visual missing".into());
                    tracing::warn!(
                        "DirectComposition unavailable ({reason}), using a standard window surface"
                    );
                    drop(native_webview.take());
                    self.frameless_active = false;
                    window.set_decorations(true);
                    if let Some(bridge) = self.ui_bridge.take() {
                        bridge.shutdown();
                    }
                }
                match GpuContext::initialize_for_window_with_preference(
                    Arc::clone(&window),
                    &gpu_pref,
                ) {
                    Ok(pair) => pair,
                    Err(e) => {
                        self.bench_error = Some(format!("GPU initialization failed: {e}"));
                        event_loop.exit();
                        return;
                    }
                }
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

        // Configure RAM asset cache budget and one-time low-VRAM / software adapter auto-tuning.
        let memory_tier = gpu.info.memory_tier();
        let is_low_vram = gpu.info.is_low_vram();
        let is_software_gpu = gpu.info.is_software();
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
        if is_software_gpu
            && self
                .config
                .auto_tune_for_software_adapter(self.launch_opts.radiance_cascades)
        {
            tracing::info!(
                "Auto-tuned runtime render settings for software adapter '{}' (effective_max_fps={}, radiance_cascades={})",
                gpu.info.adapter_name,
                effective_max_fps(self.config.render.max_fps, true),
                self.config.render.radiance_cascades,
            );
        }

        let caps = surface.get_capabilities(&gpu.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);

        let eff_max_fps = effective_max_fps(self.config.render.max_fps, is_software_gpu);
        let present_mode = if self.launch_opts.benchmark_frames.is_some() {
            let prefer_mailbox = native_webview.is_some();
            if prefer_mailbox && caps.present_modes.contains(&wgpu::PresentMode::Mailbox) {
                wgpu::PresentMode::Mailbox
            } else if caps.present_modes.contains(&wgpu::PresentMode::Immediate) {
                wgpu::PresentMode::Immediate
            } else if caps.present_modes.contains(&wgpu::PresentMode::Mailbox) {
                wgpu::PresentMode::Mailbox
            } else {
                wgpu::PresentMode::AutoNoVsync
            }
        } else {
            select_present_mode(
                &caps.present_modes,
                effective_swapchain_vsync(self.config.render.vsync, eff_max_fps),
            )
        };
        let present_modes = caps.present_modes;

        let is_launcher_only = native_webview.is_some()
            && !self.launch_opts.is_game_window_mode()
            && matches!(self.screen, AppScreen::Launcher);
        // Never compile all 3A WGSL pipelines synchronously inside `resumed()` for interactive
        // windows (both WebView and DComp->egui fallback): reveal the window and present the
        // first visible dark/loading frame first, then lazily initialize `WgpuCompositor`.
        let defer_compositor =
            self.launch_opts.benchmark_frames.is_none() && self.bench.is_none();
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
            if let Err(err) = host.commit() {
                tracing::error!("Initial DirectComposition Commit failed: {err}");
                self.gpu_recovery.request_recovery(true);
            }
        }

        self.last_synced_dark_theme = Some(effective_dark);
        self.last_synced_standalone_windows = Some(self.config.standalone_game_windows);
        // Skip eager egui_ctx / egui_winit / egui_wgpu::Renderer initialization whenever Native
        // WebView owns the UI (~100–150 MB RAM saved); instantiated lazily only if fallback runs.
        let egui = if native_webview.is_some() {
            let _ = scale_factor;
            None
        } else {
            Some(EguiFallbackState::new(
                &window,
                &gpu,
                format,
                effective_dark,
                self.config.ui_scale,
            ))
        };
        // In interactive mode (both WebView and DComp->egui fallback), skip eager compilation of
        // all 3A game WGSL pipelines inside `resumed()` so the window opens immediately; the
        // compositor initializes lazily after the first visible loading frame has been presented.
        let compositor = if defer_compositor {
            None
        } else {
            let build_start = Instant::now();
            let comp = WgpuCompositor::new_for_gpu(
                &gpu,
                size.width.max(480),
                size.height.max(480),
            );
            self.log_compositor_ready_milestone(build_start.elapsed());
            Some(comp)
        };
        // If DirectComposition fell back to egui while the HWND was still hidden, reveal the
        // window immediately so the first visible egui loading frame presents without delay.
        if native_webview.is_none() && self.pending_initial_reveal.is_some() {
            self.pending_initial_reveal = None;
            window.set_visible(true);
            window.focus_window();
            self.log_window_revealed_once();
        }

        self.cached_gpu_info = gpu.info.clone();
        self.cached_webview_backend = native_webview
            .as_ref()
            .map_or("egui-fallback", |h| h.backend().as_str())
            .to_string();
        if native_webview.is_some() {
            self.webview_attached_at = Some(Instant::now());
            self.webview_isolated_retry_at = None;
            self.webview_nav_retry_count = 0;
            self.webview_nav_retry_at = None;
        }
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
        let mut gpu_state = GpuSurfaceState {
            window,
            surface,
            surface_config,
            present_modes,
            gpu,
            egui,
            compositor,
            pending_compositor: None,
            bg_compositor_failed: false,
            native_webview,
            pending_gpu_frames: Arc::new(AtomicU32::new(0)),
        };
        // In interactive Workspace / `--game-window` mode, kick off background shader compilation
        // immediately on `dmrun-compositor-init` so pipeline compilation overlaps with WebView2
        // warmup and initial dark reveal without EVER blocking the Win32/winit UI thread.
        if defer_compositor && matches!(self.screen, AppScreen::Workspace) {
            self.start_background_compositor_init(&mut gpu_state);
        }
        self.gpu_state = Some(gpu_state);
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
                    MouseButton::Left => {
                        self.pointer_mods.left_button = pressed;
                        if !pressed {
                            self.pending_window_drag = false;
                        }
                    }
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
                        self.egui_needs_repaint = true;
                        self.static_present_count = 0;
                        self.scene_pace.bump_inputs();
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
                        let (w, h) = self
                            .pending_surface_resize
                            .unwrap_or((state.surface_config.width, state.surface_config.height));
                        let edge = if !self.window_maximized && !self.window_fullscreen {
                            hit_test_resize_edge(
                                position.x as f32,
                                position.y as f32,
                                w,
                                h,
                                6.0 * self.cached_scale_factor as f32,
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
                if let Some(os) = self
                    .gpu_state
                    .as_ref()
                    .and_then(|s| s.native_webview.as_ref())
                    .and_then(|h| h.query_os_pointer_state())
                {
                    self.reconcile_pointer_mods(WebViewMouseEventKind::Move, os);
                }
                self.pending_webview_move =
                    Some((position.x as f32, position.y as f32, self.pointer_mods));
            }
            WindowEvent::MouseInput {
                state: btn_state,
                button,
                ..
            } if webview_visible => {
                self.flush_pending_webview_move();
                if self.frameless_active
                    && btn_state == ElementState::Pressed
                    && button == MouseButton::Left
                {
                    if let Some(edge) = self.active_resize_edge {
                        let started_resize = if let Some(state) = self.gpu_state.as_ref() {
                            if !self.window_maximized && !self.window_fullscreen {
                                self.pointer_mods.left_button = false;
                                let _ = start_native_window_resize(&state.window, edge);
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
                if let Some(btn) = mapped {
                    let kind = if btn_state == ElementState::Pressed {
                        WebViewMouseEventKind::Down(btn)
                    } else {
                        WebViewMouseEventKind::Up(btn)
                    };
                    if let Some(os) = self
                        .gpu_state
                        .as_ref()
                        .and_then(|s| s.native_webview.as_ref())
                        .and_then(|h| h.query_os_pointer_state())
                    {
                        self.reconcile_pointer_mods(kind, os);
                    }
                    let mods = self.pointer_mods;
                    let phys = self.last_pointer_phys;
                    if let Some(host) = self
                        .gpu_state
                        .as_mut()
                        .and_then(|s| s.native_webview.as_mut())
                    {
                        let _ = host.forward_mouse_input(kind, phys[0], phys[1], mods);
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } if webview_visible => {
                self.flush_pending_webview_move();
                let (dx, dy) = scroll_delta_to_wheel_units(delta);
                if let Some(os) = self
                    .gpu_state
                    .as_ref()
                    .and_then(|s| s.native_webview.as_ref())
                    .and_then(|h| h.query_os_pointer_state())
                {
                    self.reconcile_pointer_mods(
                        WebViewMouseEventKind::Wheel {
                            delta_x: dx,
                            delta_y: dy,
                        },
                        os,
                    );
                }
                let mods = self.pointer_mods;
                let phys = self.last_pointer_phys;
                if let Some(host) = self
                    .gpu_state
                    .as_mut()
                    .and_then(|s| s.native_webview.as_mut())
                {
                    let _ = host.forward_wheel(dx, dy, phys[0], phys[1], mods);
                }
            }
            WindowEvent::CursorLeft { .. } if webview_visible => {
                self.flush_pending_webview_move();
                if let Some(os) = self
                    .gpu_state
                    .as_ref()
                    .and_then(|s| s.native_webview.as_ref())
                    .and_then(|h| h.query_os_pointer_state())
                {
                    self.reconcile_pointer_mods(WebViewMouseEventKind::Leave, os);
                }
                let mods = self.pointer_mods;
                let phys = self.last_pointer_phys;
                if let Some(host) = self
                    .gpu_state
                    .as_mut()
                    .and_then(|s| s.native_webview.as_mut())
                {
                    let _ = host.forward_mouse_input(
                        WebViewMouseEventKind::Leave,
                        phys[0],
                        phys[1],
                        mods,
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
                let (parent_fg, app_fg) = self
                    .gpu_state
                    .as_ref()
                    .and_then(|s| s.native_webview.as_ref())
                    .map_or((None, None), |h| {
                        (h.is_parent_window_foreground(), h.is_app_window_foreground())
                    });
                let effective_focused = resolve_effective_window_focus(focused, app_fg);
                let focus_loss_action =
                    resolve_focus_loss_input_action(focused, parent_fg, app_fg);
                let focus_changed = effective_focused != self.window_focused;
                self.window_focused = effective_focused;
                self.audio
                    .set_window_focused(effective_focused, &self.config.audio);
                if effective_focused && focus_changed {
                    self.swapchain_dirty = true;
                    self.static_present_count = 0;
                    self.next_redraw_at = None;
                    self.scene_pace.bump_inputs();
                    self.stage_pointer.hover.mark_scene_dirty();
                    self.last_rendered_at = None;
                    self.frame_time_tracker.on_idle_or_occlusion(Instant::now());
                }
                if focused {
                    // Defer `MoveFocus` out of synchronous `WM_SETFOCUS` WndProc to avoid
                    // Chromium/WebView2 TSF IME document-manager desync and crashes.
                    self.pending_webview_focus = true;
                    if let Some(state) = self.gpu_state.as_ref() {
                        state.window.request_redraw();
                    }
                } else if focus_loss_action != FocusLossInputAction::None {
                    self.pending_webview_focus = false;
                    self.pending_window_drag = false;
                }
                self.push_window_state();
                if focus_loss_action != FocusLossInputAction::None {
                    let mut acts = Vec::new();
                    match focus_loss_action {
                        FocusLossInputAction::ReleaseAllInputs => {
                            self.release_input_on_focus_loss(&mut acts);
                        }
                        FocusLossInputAction::ClearPointerState => {
                            self.clear_pointer_state_on_focus_loss(&mut acts);
                        }
                        FocusLossInputAction::None => {}
                    }
                    for act in acts {
                        if let WorkspaceAction::SendPacket(pkt) = act {
                            if let Some(ws) = self.ws.as_ref() {
                                ws.send(pkt);
                            }
                        }
                    }
                }
                self.sync_launcher_webview_suspension();
                self.sync_high_res_timer();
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
                            self.pending_fullscreen_toggle = true;
                            if let Some(state) = &self.gpu_state {
                                state.window.request_redraw();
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
                self.cached_scale_factor = scale_factor;
                self.pending_surface_resize = None;
                self.swapchain_dirty = true;
                self.static_present_count = 0;
                self.next_redraw_at = None;
                self.scene_pace.bump_inputs();
                self.stage_pointer.hover.mark_scene_dirty();
                let mut need_gpu_recovery = false;
                let mut need_dcomp_recovery = false;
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
                        let size_changed =
                            state.surface_config.width != w || state.surface_config.height != h;
                        if size_changed {
                            state.surface_config.width = w;
                            state.surface_config.height = h;
                            if self.gpu_recovery.is_recovery_pending() || state.gpu.is_device_lost() {
                                need_gpu_recovery = true;
                            } else {
                                state
                                    .surface
                                    .configure(&state.gpu.device, &state.surface_config);
                                if state.gpu.is_device_lost() {
                                    need_gpu_recovery = true;
                                }
                            }
                        }
                        if let Some(host) = state.native_webview.as_mut() {
                            let _ = host.resize(w, h, scale_factor);
                            if size_changed && !host.is_ready() {
                                if let Err(err) = host.commit() {
                                    tracing::error!(
                                        "DirectComposition Commit(scale_factor) failed: {err}"
                                    );
                                    need_dcomp_recovery = true;
                                }
                            }
                        }
                    }
                    if let Some(egui) = state.egui.as_ref() {
                        egui.ctx.set_zoom_factor(self.config.ui_scale);
                    }
                    state.window.request_redraw();
                }
                if need_gpu_recovery || need_dcomp_recovery {
                    self.gpu_recovery.request_recovery(need_dcomp_recovery);
                }
            }
            WindowEvent::ThemeChanged(theme) => {
                self.last_os_theme = Some(theme);
                self.swapchain_dirty = true;
                self.static_present_count = 0;
                self.next_redraw_at = None;
                self.scene_pace.bump_inputs();
                let effective_mode = self.launch_opts.theme.unwrap_or(self.config.theme_mode);
                let dark = effective_mode.is_dark(theme != winit::window::Theme::Light);
                if let Some(mut state) = self.gpu_state.take() {
                    self.sync_native_host_preferences(&mut state);
                    if let Some(egui) = state.egui.as_ref() {
                        if egui.ctx.style().visuals.dark_mode != dark {
                            apply_theme(&egui.ctx, dark);
                        }
                    }
                    state.window.request_redraw();
                    self.gpu_state = Some(state);
                }
                if self.config.theme_mode == ThemeMode::System {
                    self.push_settings_state();
                }
            }
            WindowEvent::Resized(new_size) => {
                self.swapchain_dirty = true;
                self.static_present_count = 0;
                self.next_redraw_at = None;
                self.scene_pace.bump_inputs();
                self.stage_pointer.hover.mark_scene_dirty();
                let mut resized_window_state = None;
                if let Some(state) = self.gpu_state.as_ref() {
                    #[cfg(all(target_os = "windows", feature = "webview"))]
                    let (w, h) =
                        crate::native_webview::windows_dcomp::client_rect_physical_size_for_window(
                            &state.window,
                        )
                        .unwrap_or((new_size.width, new_size.height));
                    #[cfg(not(all(target_os = "windows", feature = "webview")))]
                    let (w, h) = (new_size.width, new_size.height);
                    if w > 0 && h > 0 {
                        self.pending_surface_resize = Some((w, h));
                        let sf = self.cached_scale_factor as f32;
                        self.config.window_size = [w as f32 / sf, h as f32 / sf];
                        state.window.request_redraw();
                    }
                    resized_window_state = Some((
                        state.window.is_maximized(),
                        state.window.fullscreen().is_some(),
                    ));
                } else if let Some(detached) = self.gpu_recovery_detached.as_mut() {
                    if new_size.width > 0 && new_size.height > 0 {
                        detached.last_surface_size = (new_size.width, new_size.height);
                    }
                }
                if let Some((maximized, fullscreen)) = resized_window_state {
                    let state_changed = self.window_maximized != maximized
                        || self.window_fullscreen != fullscreen;
                    self.window_maximized = maximized;
                    self.window_fullscreen = fullscreen;
                    if state_changed {
                        self.push_window_state();
                    }
                }
                self.sync_launcher_webview_suspension();
                self.sync_high_res_timer();
            }
            WindowEvent::Occluded(occluded) => {
                self.window_occluded = occluded;
                if !occluded {
                    self.swapchain_dirty = true;
                    self.static_present_count = 0;
                    self.egui_needs_repaint = true;
                    self.next_redraw_at = None;
                    self.scene_pace.bump_inputs();
                }
                self.sync_launcher_webview_suspension();
                self.sync_high_res_timer();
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
        let now = Instant::now();
        let pending_move_due = self.flush_pending_webview_move_throttled(now);
        self.flush_pending_webview_focus();
        if self.launch_opts.benchmark_frames.is_some() {
            event_loop.set_control_flow(ControlFlow::Poll);
            if let Some(state) = self.gpu_state.as_ref() {
                state.window.request_redraw();
            }
            return;
        }
        // Poll completed GPU submissions non-blockingly so single-frame `ScenePace` backpressure
        // releases as soon as the presented frame completes without issuing redundant redraws.
        if let Some(state) = self.gpu_state.as_ref() {
            let pending_gpu = state.pending_gpu_frames.load(Ordering::Acquire);
            if pending_gpu > 0 && !state.gpu.is_device_lost() {
                state.gpu.device.poll(wgpu::Maintain::Poll);
            }
            self.scene_pace.sync_in_flight(
                state.pending_gpu_frames.load(Ordering::Acquire),
                false,
                now,
            );
        }
        // Wake scene pacing immediately whenever background HTTP asset downloads finish.
        let assets_rev = self.assets.revision();
        if assets_rev != self.last_seen_assets_rev {
            self.last_seen_assets_rev = assets_rev;
            self.scene_pace.bump_inputs();
            self.next_redraw_at = None;
        }
        // Flush any coalesced trailing-edge `MapHover` move even while GPU rendering is parked.
        let now_ms = now
            .saturating_duration_since(self.start_instant)
            .as_secs_f64()
            * 1000.0;
        let mut hover_acts = Vec::new();
        self.flush_due_hover_moves(now_ms, &mut hover_acts);
        if self.workspace.has_held_keys() {
            self.workspace.tick_held_movement(now_ms, &mut hover_acts);
            self.flush_workspace_macro_side_effects();
        }
        if !hover_acts.is_empty() {
            self.dispatch_workspace_packet_actions(hover_acts);
        }
        let hover_flush_due = self.stage_pointer.hover.next_flush_at(now, now_ms);
        let held_move_due = self
            .workspace
            .has_held_keys()
            .then(|| now + Duration::from_millis(25));

        // While the Win11 DComp window is still hidden awaiting its first dark wgpu present +
        // WebView2 ready/navigation completion, Win32 suppresses WM_PAINT/RedrawRequested. Drive
        // the frame loop directly from about_to_wait so the window reveals promptly (~100-300ms).
        if self.pending_initial_reveal.is_some() {
            self.render_frame(event_loop);
            if !self.quitting {
                let mut wait_until = Instant::now() + Duration::from_millis(16);
                if let Some(move_due) = pending_move_due {
                    wait_until = wait_until.min(move_due);
                }
                if let Some(h_due) = hover_flush_due {
                    wait_until = wait_until.min(h_due);
                }
                event_loop.set_control_flow(ControlFlow::WaitUntil(wait_until));
            }
            return;
        }

        let launcher_idle = self
            .gpu_state
            .as_ref()
            .is_some_and(|s| self.is_launcher_gpu_idle(s));
        let in_gpu_recovery = self.gpu_recovery_detached.is_some()
            || self.gpu_recovery.is_recovery_pending();
        let workspace_paced = matches!(self.screen, AppScreen::Workspace)
            && self.current_view.is_some()
            && !launcher_idle
            && !in_gpu_recovery
            && !self.swapchain_dirty
            && self.pending_surface_resize.is_none()
            && !self.swapchain_resize_debouncer.is_pending();

        if workspace_paced {
            let is_software_gpu = self.cached_gpu_info.is_software();
            let low_vram = self.cached_gpu_info.is_low_vram();
            let eff_max_fps = effective_max_fps(self.config.render.max_fps, is_software_gpu);
            let effective_vsync = effective_swapchain_vsync(self.config.render.vsync, eff_max_fps);
            let target_interval = compute_target_frame_interval(
                eff_max_fps,
                effective_vsync,
                low_vram,
                self.window_focused,
            );
            let uncapped_bench = self.bench.is_some();
            match self.scene_pace.poll_action(now, uncapped_bench) {
                ScenePaceAction::WaitUntil(deadline) if self.scene_pace.in_flight() => {
                    // Single-frame presentation backpressure: wait briefly to poll GPU completion
                    // without queueing redundant `request_redraw()` calls.
                    let retry = compute_backpressure_retry_delay(
                        target_interval,
                        effective_vsync,
                        self.window_focused,
                        self.camera.has_active_glides(now_ms),
                    );
                    let mut wait_until = (now + retry).min(deadline);
                    if let Some(move_due) = pending_move_due {
                        wait_until = wait_until.min(move_due);
                    }
                    if let Some(h_due) = hover_flush_due {
                        wait_until = wait_until.min(h_due);
                    }
                    event_loop.set_control_flow(ControlFlow::WaitUntil(wait_until));
                    return;
                }
                ScenePaceAction::WaitUntil(next_change) => {
                    // Scene is static until exact `next_change`: do NOT request a redraw!
                    self.poll_audio();
                    if self.ui_bridge.is_some() {
                        let gpu_info = self.cached_gpu_info.clone();
                        self.push_status_telemetry(&gpu_info, 0.016);
                    }
                    let mut wait_until = next_change;
                    if let Some(move_due) = pending_move_due {
                        wait_until = wait_until.min(move_due);
                    }
                    if let Some(h_due) = hover_flush_due {
                        wait_until = wait_until.min(h_due);
                    }
                    if let Some(m_due) = held_move_due {
                        wait_until = wait_until.min(m_due);
                    }
                    if let Some(retry) = self.retry_at {
                        wait_until = wait_until.min(retry);
                    }
                    if let Some(asset_retry) = self.assets.next_retry_at() {
                        if asset_retry <= now {
                            let _ = self.assets.enqueue_due_retries(now);
                        } else {
                            wait_until = wait_until.min(asset_retry);
                        }
                    }
                    if self.assets.in_flight_count() > 0 {
                        wait_until = wait_until.min(now + Duration::from_millis(32));
                    }
                    if self.ws.is_some() && self.ui_bridge.is_some() {
                        let status_iv = if !self.window_focused {
                            Duration::from_millis(2000)
                        } else if self.workspace.show_perf_hud || self.telemetry_stream_enabled {
                            Duration::from_millis(500)
                        } else {
                            Duration::from_millis(1000)
                        };
                        wait_until = wait_until.min(self.last_status_push + status_iv);
                    }
                    event_loop.set_control_flow(ControlFlow::WaitUntil(wait_until));
                    return;
                }
                ScenePaceAction::Park => {
                    // Scene is completely static and settled: park without GPU redraws, waking
                    // immediately on network, input, WebView, or housekeeping telemetry timers.
                    self.poll_audio();
                    if self.ui_bridge.is_some() {
                        let gpu_info = self.cached_gpu_info.clone();
                        self.push_status_telemetry(&gpu_info, 0.016);
                    }
                    let mut wait_until: Option<Instant> = None;
                    let mut clamp = |t: Instant| {
                        wait_until = Some(match wait_until {
                            Some(cur) => cur.min(t),
                            None => t,
                        });
                    };
                    if let Some(move_due) = pending_move_due {
                        clamp(move_due);
                    }
                    if let Some(h_due) = hover_flush_due {
                        clamp(h_due);
                    }
                    if let Some(m_due) = held_move_due {
                        clamp(m_due);
                    }
                    if let Some(retry) = self.retry_at {
                        clamp(retry);
                    }
                    if let Some(asset_retry) = self.assets.next_retry_at() {
                        if asset_retry <= now {
                            let _ = self.assets.enqueue_due_retries(now);
                        } else {
                            clamp(asset_retry);
                        }
                    }
                    if self.assets.in_flight_count() > 0 {
                        clamp(now + Duration::from_millis(32));
                    }
                    if self.ws.is_some() && self.ui_bridge.is_some() {
                        let status_iv = if !self.window_focused {
                            Duration::from_millis(2000)
                        } else if self.workspace.show_perf_hud || self.telemetry_stream_enabled {
                            Duration::from_millis(500)
                        } else {
                            Duration::from_millis(1000)
                        };
                        clamp(self.last_status_push + status_iv);
                    }
                    match wait_until {
                        Some(w) => event_loop.set_control_flow(ControlFlow::WaitUntil(w)),
                        None => event_loop.set_control_flow(ControlFlow::Wait),
                    }
                    return;
                }
                ScenePaceAction::RenderNow => {}
            }
        }

        let mut due = self.next_redraw_at.unwrap_or(now);
        if let Some(rem) = self.swapchain_resize_debouncer.remaining(now) {
            let settle_due = now + rem;
            if settle_due < due {
                due = settle_due;
            }
        }
        if now >= due {
            if let Some(state) = self.gpu_state.as_ref() {
                state.window.request_redraw();
            } else if let Some(detached) = self.gpu_recovery_detached.as_ref() {
                detached.window.request_redraw();
            }
            let wakeup = if in_gpu_recovery {
                Duration::from_millis(100)
            } else if launcher_idle {
                self.launcher_idle_interval()
            } else if matches!(self.screen, AppScreen::Workspace) && self.current_view.is_some() {
                let is_software_gpu = self.cached_gpu_info.is_software();
                let low_vram = self.cached_gpu_info.is_low_vram();
                match compute_target_frame_interval_for_gpu(
                    self.config.render.max_fps,
                    self.config.render.vsync,
                    low_vram,
                    is_software_gpu,
                    self.window_focused,
                ) {
                    Some(interval) => {
                        (interval / 2).clamp(Duration::from_millis(1), Duration::from_millis(8))
                    }
                    None => Duration::from_millis(2),
                }
            } else {
                Duration::from_millis(8)
            };
            let mut wait_until = now + wakeup;
            if let Some(move_due) = pending_move_due {
                wait_until = wait_until.min(move_due);
            }
            if let Some(h_due) = hover_flush_due {
                wait_until = wait_until.min(h_due);
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(wait_until));
        } else {
            let mut wait_until = due;
            if let Some(move_due) = pending_move_due {
                wait_until = wait_until.min(move_due);
            }
            if let Some(h_due) = hover_flush_due {
                wait_until = wait_until.min(h_due);
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(wait_until));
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
                name: name.into(),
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
                pose: None,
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
            name: format!("prop_{i}").into(),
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
            pose: None,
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
        ack_seq: None,
        eye_step_frac: None,
        sight_solid_opaque: None,
        visible_lights: None,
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

/// Non-blocking waiter registered by `GET /events` and polled inside the headless tick loop.
struct PendingEventWaiter {
    since_rev: u64,
    since_chat: usize,
    since_prompt: Option<u64>,
    since_tgui: u64,
    was_connected: bool,
    started_at: Instant,
    deadline: Instant,
    reply: std::sync::mpsc::SyncSender<crate::agent_api::HttpResponse>,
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
    /// Effective headless FPS target (`0` = uncapped, default `30`).
    target_fps: u32,
    /// Target inter-frame pacing budget (`None` = uncapped).
    frame_interval: Option<Duration>,
    /// Wall-clock start instant of the previous `step_frame` for true paced FPS telemetry.
    last_step_at: Option<Instant>,
    /// Rolling wall-clock inter-frame intervals (ms) for accurate `GET /state` `fps` reporting.
    frame_intervals_ms: VecDeque<f32>,
    /// Monotonic count of GPU frames rendered by `step_frame`.
    frames_rendered: u64,
    /// Currently held modifier keys (persisted across idle headless ticks for `POST /key` down/up).
    held_modifiers: egui::Modifiers,
}

impl HeadlessAgentRuntime {
    fn new(
        gpu: GpuContext,
        app: DmrunApp,
        width: u32,
        height: u32,
        target_fps: u32,
        frame_interval: Option<Duration>,
    ) -> Self {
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
            target_fps,
            frame_interval,
            last_step_at: None,
            frame_intervals_ms: VecDeque::with_capacity(60),
            frames_rendered: 0,
            held_modifiers: egui::Modifiers::NONE,
        }
    }

    /// Clear warmup cadence samples before accepting agent HTTP traffic so `/state` reports
    /// accurate paced FPS immediately.
    fn reset_frame_timing(&mut self) {
        self.frame_intervals_ms.clear();
        self.last_step_at = Some(Instant::now());
        let seed_fps = if self.target_fps > 0 {
            self.target_fps as f32
        } else {
            self.app.settings_drawer.last_fps
        };
        self.app.settings_drawer.reset_frame_times(seed_fps);
    }

    /// Measured paced render FPS from actual wall-clock inter-frame intervals.
    fn measured_fps(&self) -> f32 {
        if self.frame_intervals_ms.is_empty() {
            return if self.target_fps > 0 {
                self.target_fps as f32
            } else {
                self.app.settings_drawer.last_fps
            };
        }
        let sum: f32 = self.frame_intervals_ms.iter().sum();
        let avg_ms = sum / (self.frame_intervals_ms.len() as f32);
        if avg_ms > 0.01 {
            1000.0 / avg_ms
        } else {
            self.app.settings_drawer.last_fps
        }
    }

    /// Poll network packets, held movement repeats, audio, toasts, and `/events` waiters
    /// without submitting a GPU render pass.
    fn poll_background_events(&mut self, event_waiters: &mut Vec<PendingEventWaiter>) {
        let (now_ms, _) = self.sync_sim_clock();
        self.app.drain_network_events(now_ms);
        if self.app.workspace.has_held_keys() {
            let mut move_acts = Vec::new();
            self.app.workspace.tick_held_movement(now_ms, &mut move_acts);
            let mut ignored = Vec::new();
            self.dispatch_workspace_actions(move_acts, &mut ignored);
        }
        self.app.poll_audio();
        self.app.sync_recent_toasts();
        if !event_waiters.is_empty() {
            self.flush_event_waiters(event_waiters, false);
        }
    }

    fn sync_sim_clock(&mut self) -> (f64, f64) {
        let wall_s = (Instant::now() - self.app.start_instant).as_secs_f64();
        self.sim_time_s = self.sim_time_s.max(wall_s);
        let now_ms = self.sim_time_s * 1000.0;
        let time_ds = self.app.server_wt + self.sim_time_s * 10.0;
        (now_ms, time_ds)
    }

    fn clean_gpu_frame_ms(&self) -> f32 {
        if self.last_gpu_frame_ms.is_finite() && self.last_gpu_frame_ms > 0.0 {
            self.last_gpu_frame_ms
        } else {
            0.0
        }
    }

    /// Pre-warm any cold or RAM-LRU-evicted icon sheets referenced by `target_id` before running
    /// pixel-accurate hit-test coordinate resolution (prevents 16×16 HUD buttons from falling back
    /// to 32×32 `+16,+16` coordinates while their sheet reloads from disk cache).
    fn prewarm_target_assets(&self, view: &DecodedView, target_id: u64) {
        use std::time::Duration;
        let paths = crate::agent_api::collect_target_icon_paths(view, target_id);
        if paths.is_empty() {
            return;
        }
        let mut pending: Vec<String> = Vec::new();
        for p in paths {
            if self.app.assets.get_or_request(&p).is_none() && self.app.assets.is_in_flight(&p) {
                pending.push(p);
            }
        }
        if pending.is_empty() {
            return;
        }
        let deadline = Instant::now() + Duration::from_millis(200);
        while !pending.is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(4));
            pending.retain(|p| {
                self.app.assets.get_or_request(p).is_none() && self.app.assets.is_in_flight(p)
            });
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
        self.app.flush_workspace_macro_side_effects();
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
        let wall_interval_ms = self
            .last_step_at
            .map(|prev| now.saturating_duration_since(prev).as_secs_f32() * 1000.0);
        self.last_step_at = Some(now);
        self.frames_rendered = self.frames_rendered.wrapping_add(1);
        let real_dt = (now - self.app.last_frame).as_secs_f32().clamp(0.0005, 0.1);
        self.app.last_frame = now;
        let dt = dt_override.unwrap_or(real_dt).clamp(0.0005, 0.1);
        let wall_s = (now - self.app.start_instant).as_secs_f64();
        self.sim_time_s = (self.sim_time_s + f64::from(dt)).max(wall_s);
        let now_s = self.sim_time_s;
        let now_ms = now_s * 1000.0;
        let time_ds = self.app.server_wt + now_s * 10.0;

        self.app.drain_network_events(now_ms);
        self.app.poll_audio();
        self.app.toasts.step(dt);
        self.app.sync_recent_toasts();

        let dark = self.effective_dark();
        if self.egui_ctx.style().visuals.dark_mode != dark {
            apply_theme(&self.egui_ctx, dark);
        }
        let ui_scale = self.app.config.ui_scale.clamp(0.85, 1.60);
        self.egui_ctx.set_zoom_factor(ui_scale);
        let dpi_scale = DpiScale::new(ui_scale);
        let gpu_info = &self.gpu.info;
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
                .flush_compositor_updates(&mut self.compositor, now_s, time_ds);
            self.app
                .flush_pending_animations(&mut self.compositor, f64::from(dt), now_s);
            let logical = self.app.camera.logical_view_size();
            let scale = DpiScale::new(dpi_scale.get() * self.app.config.render.resolution_scale);
            let phys = logical.to_physical(scale);
            let linear_present = self.app.config.render.anti_aliasing.enabled();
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
                self.app.current_view.as_deref(),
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

        let hud_fps = self.measured_fps();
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
                        hud_fps,
                        &gpu_info,
                        &telemetry,
                        map_tex_id,
                        self.app.current_view.as_deref(),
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
            let cache_effective_str = self.app.server_cache.open_dir.display().to_string();
            let cache_default_str = self.app.server_cache.default_dir.display().to_string();
            let cache_fallback_str = self
                .app
                .server_cache
                .fallback_error
                .as_ref()
                .map(|e| e.localized(locale))
                .or_else(|| self.app.server_cache.fallback_reason.clone());
            let cache_view = CacheSettingsView {
                configured_dir: &self.app.config.cache_dir,
                effective_dir: &cache_effective_str,
                default_dir: &cache_default_str,
                is_custom: self.app.server_cache.is_custom,
                env_override: self.app.server_cache.env_override,
                disk_cache_disabled: self.app.server_cache.disk_cache_disabled,
                fallback_reason: cache_fallback_str.as_deref(),
                size_bytes: self.app.cache_size_bytes,
                size_scanning: self.app.cache_size_scanning,
            };
            let prev_fog_of_war = self.app.config.render.fog_of_war;
            let outcome = self.app.settings_drawer.show(
                ctx,
                dt,
                &mut locale,
                &mut self.app.config.render,
                &mut self.app.config.audio,
                &mut self.app.config.prefer_binary_view,
                &mut self.app.config.developer_mode,
                &mut self.app.config.theme_mode,
                &mut self.app.config.ui_scale,
                &gpu_info,
                &telemetry,
                audio_backend,
                webview_backend,
                &cache_view,
            );
            if locale.as_code() != self.app.config.locale {
                self.app.config.locale = locale.as_code().to_string();
                self.app.workspace.locale = locale;
                workspace_actions.push(WorkspaceAction::SendPacket(ClientPacket::Locale {
                    locale: self.app.config.locale.clone(),
                }));
            }
            if self.app.config.render.fog_of_war != prev_fog_of_war {
                workspace_actions.push(WorkspaceAction::SendPacket(ClientPacket::Sight {
                    shade: self.app.config.render.fog_of_war,
                }));
            }
            settings_changed = outcome.changed;
            if outcome.register_protocol {
                launcher_actions.push(LauncherAction::RegisterOsProtocol);
            }
            if outcome.clear_asset_cache {
                launcher_actions.push(LauncherAction::ClearAssetCache);
            }
            if outcome.pick_cache_dir {
                launcher_actions.push(LauncherAction::PickCacheDir);
            }
            if outcome.open_cache_dir {
                launcher_actions.push(LauncherAction::OpenCacheDir);
            }
            if let Some(raw_dir) = outcome.set_cache_dir {
                launcher_actions.push(LauncherAction::SetCacheDir(raw_dir));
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
        // Record true wall-clock inter-frame cadence (not raw GPU pass duration) so `fps`
        // reports actual paced display FPS (~30 FPS by default) while `gpu_frame_ms` /
        // `render_fps` continue reporting raw GPU frame speed.
        let cadence_ms = wall_interval_ms.unwrap_or_else(|| {
            self.frame_interval
                .map_or(gpu_frame_ms, |d| d.as_secs_f32() * 1000.0)
        });
        let clamped_cadence = cadence_ms.clamp(0.05, 1000.0);
        if self.frame_intervals_ms.len() >= 60 {
            self.frame_intervals_ms.pop_front();
        }
        self.frame_intervals_ms.push_back(clamped_cadence);
        self.app.settings_drawer.record_frame_time(clamped_cadence);

        // Dispatch UI actions identically to desktop `render_frame`.
        if settings_changed {
            if prev_preset != self.app.config.render.preset {
                self.app.config.render.radiance_cascades =
                    matches!(self.app.config.render.preset, GraphicsPreset::Ultra);
            }
            self.app.camera.smooth_camera = self.app.config.render.smooth_camera;
            self.app
                .workspace
                .set_drag_ghost_enabled(self.app.config.render.drag_ghost);
            if !self.app.config.render.drag_ghost
                && self.app.stage_pointer.drag_ghost.take().is_some()
            {
                self.app.swapchain_dirty = true;
            }
            self.app.audio.update_mixer(&self.app.config.audio);
        }
        for act in launcher_actions {
            match act {
                LauncherAction::Replay(a, v) => self.app.replay_action(a, &v),
                LauncherAction::Connect {
                    endpoint,
                    player_name,
                    session_token,
                    title,
                } => {
                    self.app
                        .connect(endpoint, player_name, session_token, title);
                }
                LauncherAction::ConnectByond { raw, title } => {
                    self.app.connect_byond(&raw, title, None);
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
                LauncherAction::ClearAssetCache => {
                    self.app.clear_local_asset_caches();
                }
                LauncherAction::PickCacheDir => {
                    self.app.trigger_pick_cache_dir(None);
                }
                LauncherAction::OpenCacheDir => {
                    self.app.trigger_open_cache_dir();
                }
                LauncherAction::SetCacheDir(raw_dir) => {
                    let _ = self.app.apply_cache_dir_change(&raw_dir, true);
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
            alt: payload.alt || self.held_modifiers.alt,
            ctrl: payload.ctrl || self.held_modifiers.ctrl,
            shift: payload.shift || self.held_modifiers.shift,
            mac_cmd: false,
            command: payload.ctrl || self.held_modifiers.ctrl,
        };
        let restore_mods = self.held_modifiers;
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
                self.step_frame(Vec::new(), restore_mods, Some(0.016), &mut packets);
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
                self.step_frame(Vec::new(), restore_mods, Some(0.016), &mut packets);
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
                self.step_frame(Vec::new(), restore_mods, Some(0.016), &mut packets);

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

    fn handle_request(
        &mut self,
        req: crate::agent_api::AgentRequest,
        event_waiters: &mut Vec<PendingEventWaiter>,
        should_shutdown: &mut bool,
    ) {
        use crate::agent_api::{AgentCommand, visible_tgui_signature};
        use std::time::Duration;

        if let AgentCommand::WaitEvents(query) = req.command {
            let (now_ms, _) = self.sync_sim_clock();
            self.app.drain_network_events(now_ms);
            self.app.poll_audio();
            self.app.sync_recent_toasts();

            let started_at = Instant::now();
            let timeout_ms = query.timeout_ms.min(crate::agent_api::MAX_EVENTS_TIMEOUT_MS);
            let cur_tgui_sig =
                visible_tgui_signature(&self.app.webview, &self.app.known_webview_ids);
            let waiter = PendingEventWaiter {
                since_rev: query.since_rev.unwrap_or(self.app.view_rev),
                since_chat: query
                    .since_chat
                    .unwrap_or_else(|| self.app.workspace.chat_total()),
                since_prompt: query.since_prompt,
                since_tgui: query.since_tgui.unwrap_or(cur_tgui_sig),
                was_connected: self.app.workspace.connected,
                started_at,
                deadline: started_at + Duration::from_millis(timeout_ms),
                reply: req.reply,
            };
            if let Some(resp) = self.evaluate_event_waiter(&waiter, timeout_ms == 0) {
                let _ = waiter.reply.send(resp);
            } else {
                event_waiters.push(waiter);
            }
            return;
        }

        let resp = self.handle_command(req.command, should_shutdown);
        let _ = req.reply.send(resp);
    }

    fn evaluate_event_waiter(
        &self,
        waiter: &PendingEventWaiter,
        force_return: bool,
    ) -> Option<crate::agent_api::HttpResponse> {
        use crate::agent_api::{
            AgentPromptInfo, HttpResponse, build_compact_player_info, collect_chat_since,
            collect_compact_webviews, visible_tgui_signature,
        };

        let mut reasons: Vec<&'static str> = Vec::new();
        if self.app.view_rev > waiter.since_rev {
            reasons.push("view");
        }
        let chat_total = self.app.workspace.chat_total();
        if chat_total > waiter.since_chat {
            reasons.push("chat");
        }
        let prompt_triggered = match (&self.app.workspace.pending_prompt, waiter.since_prompt) {
            (Some(_), None) => true,
            (Some(p), Some(seen_id)) => p.id != seen_id,
            (None, _) => false,
        };
        if prompt_triggered {
            reasons.push("prompt");
        }
        let cur_tgui_sig = visible_tgui_signature(&self.app.webview, &self.app.known_webview_ids);
        if cur_tgui_sig != waiter.since_tgui {
            reasons.push("tgui");
        }
        let disconnected = (waiter.was_connected && !self.app.workspace.connected)
            || (matches!(self.app.screen, AppScreen::Workspace) && !self.app.workspace.connected);
        if disconnected {
            reasons.push("disconnected");
        }

        if reasons.is_empty() && !force_return {
            return None;
        }

        let (_, chat_entries) = collect_chat_since(&self.app.workspace, Some(waiter.since_chat));
        let player = build_compact_player_info(
            self.app.current_view.as_deref(),
            &self.app.camera,
            self.app.view_rev,
            self.app.server_wt,
            self.app.server_tl,
        );
        let payload = serde_json::json!({
            "ok": true,
            "changed": !reasons.is_empty(),
            "timed_out": reasons.is_empty(),
            "reasons": reasons,
            "elapsed_ms": waiter.started_at.elapsed().as_secs_f64() * 1000.0,
            "connected": self.app.workspace.connected,
            "view_rev": self.app.view_rev,
            "chat_total": chat_total,
            "tgui_sig": format!("{cur_tgui_sig:016x}"),
            "pending_prompt": self.app.workspace.pending_prompt.as_ref().map(AgentPromptInfo::from),
            "visible_webviews": collect_compact_webviews(&self.app.webview, &self.app.known_webview_ids),
            "chat": chat_entries,
            "player": player,
        });
        Some(HttpResponse::json(200, &payload))
    }

    fn flush_event_waiters(&mut self, waiters: &mut Vec<PendingEventWaiter>, force_all: bool) {
        if waiters.is_empty() {
            return;
        }
        let (now_ms, _) = self.sync_sim_clock();
        self.app.drain_network_events(now_ms);
        self.app.poll_audio();
        self.app.sync_recent_toasts();

        let now = Instant::now();
        let mut i = 0;
        while i < waiters.len() {
            let expired = force_all || now >= waiters[i].deadline;
            if let Some(resp) = self.evaluate_event_waiter(&waiters[i], expired) {
                let waiter = waiters.swap_remove(i);
                let _ = waiter.reply.send(resp);
            } else {
                i += 1;
            }
        }
    }

    fn execute_step(
        &mut self,
        payload: &crate::agent_api::StepPayload,
    ) -> Result<serde_json::Value, crate::agent_api::HttpResponse> {
        use crate::agent_api::build_player_info;
        use std::time::Duration;

        let target_frames = payload.frames.unwrap_or(1).clamp(1, 600);
        let wait_ms = payload.wait_ms.unwrap_or(0).min(30_000);
        let t0 = Instant::now();
        let deadline = t0 + Duration::from_millis(wait_ms);
        let mut rendered = 0u32;
        let mut ignored = Vec::new();
        let mut next_paced_render = t0;
        loop {
            let now_iter = Instant::now();
            let should_render = rendered < target_frames
                || self.frame_interval.is_none()
                || now_iter >= next_paced_render;
            if should_render {
                let mods = self.held_modifiers;
                self.step_frame(Vec::new(), mods, None, &mut ignored);
                rendered += 1;
                if let Some(budget) = self.frame_interval {
                    next_paced_render = advance_headless_frame_deadline(
                        next_paced_render,
                        now_iter,
                        Instant::now(),
                        budget,
                    );
                }
            } else {
                let (tick_now_ms, _) = self.sync_sim_clock();
                self.app.drain_network_events(tick_now_ms);
                if self.app.workspace.has_held_keys() {
                    let mut move_acts = Vec::new();
                    self.app
                        .workspace
                        .tick_held_movement(tick_now_ms, &mut move_acts);
                    self.dispatch_workspace_actions(move_acts, &mut ignored);
                }
                self.app.poll_audio();
                self.app.sync_recent_toasts();
            }
            let now = Instant::now();
            if rendered >= target_frames && now >= deadline {
                break;
            }
            if now < deadline {
                let rem = deadline.saturating_duration_since(now);
                let sleep_dur = if rendered < target_frames {
                    let rem_frames = (target_frames - rendered).max(1);
                    let max_slice = self.frame_interval.unwrap_or(Duration::from_millis(33));
                    (rem / rem_frames).min(max_slice)
                } else if let Some(budget) = self.frame_interval {
                    let until_render = next_paced_render.saturating_duration_since(now);
                    rem.min(until_render)
                        .min(Duration::from_millis(10))
                        .min(budget)
                } else {
                    rem.min(Duration::from_millis(20))
                };
                if !sleep_dur.is_zero() {
                    std::thread::sleep(sleep_dur);
                }
            }
        }
        let player = build_player_info(
            self.app.current_view.as_deref(),
            &self.app.camera,
            self.app.view_rev,
            self.app.server_wt,
            self.app.server_tl,
        );
        Ok(serde_json::json!({
            "ok": true,
            "frames_rendered": rendered,
            "elapsed_ms": t0.elapsed().as_secs_f64() * 1000.0,
            "view_rev": self.app.view_rev,
            "connected": self.app.workspace.connected,
            "screen": self.screen_label(),
            "player": player,
        }))
    }

    fn execute_key(
        &mut self,
        payload: &crate::agent_api::KeyPayload,
        render_frame: bool,
    ) -> Result<serde_json::Value, crate::agent_api::HttpResponse> {
        use crate::agent_api::{HttpResponse, build_player_info, normalize_agent_key};
        use std::time::Duration;

        let action = payload.action.trim().to_ascii_lowercase();
        if !matches!(action.as_str(), "down" | "up" | "tap" | "hold") {
            return Err(HttpResponse::error(
                400,
                format!("Unsupported key action '{action}' (expected down|up|tap|hold)"),
            ));
        }
        let (byond_key, egui_key) = normalize_agent_key(&payload.key);
        let modifiers = egui::Modifiers {
            alt: payload.alt || self.held_modifiers.alt,
            ctrl: payload.ctrl || self.held_modifiers.ctrl,
            shift: payload.shift || self.held_modifiers.shift,
            mac_cmd: false,
            command: payload.ctrl || self.held_modifiers.ctrl,
        };
        let mut packets = Vec::new();

        // Update tracked held modifier flags so `down` / `up` on Shift/Ctrl/Alt survive idle frames.
        let update_held_mod = |held: &mut egui::Modifiers, key: &str, pressed: bool| match key {
            "Shift" => held.shift = pressed,
            "Ctrl" => {
                held.ctrl = pressed;
                held.command = pressed;
            }
            "Alt" => held.alt = pressed,
            _ => {}
        };
        match action.as_str() {
            "down" => update_held_mod(&mut self.held_modifiers, &byond_key, true),
            "up" => update_held_mod(&mut self.held_modifiers, &byond_key, false),
            _ => {}
        }

        if byond_key == "F3"
            && !payload.ctrl
            && !payload.shift
            && ((!payload.alt && !self.app.workspace.has_macro_or_any("F3"))
                || (payload.alt
                    && !self.app.workspace.has_explicit_macro("F3", true, false, false)))
            && matches!(action.as_str(), "down" | "tap")
        {
            self.app.workspace.toggle_f3();
            if render_frame {
                let mods = self.held_modifiers;
                self.step_frame(Vec::new(), mods, Some(0.016), &mut packets);
            }
        } else if byond_key == "F8"
            && payload.ctrl
            && payload.alt
            && !payload.shift
            && matches!(action.as_str(), "down" | "tap")
        {
            self.app.config.render.radiance_cascades = !self.app.config.render.radiance_cascades;
            if render_frame {
                let mods = self.held_modifiers;
                self.step_frame(Vec::new(), mods, Some(0.016), &mut packets);
            }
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
                    "down" => {
                        self.step_frame(vec![ev(true)], modifiers, Some(0.016), &mut packets)
                    }
                    "up" => {
                        let mods = self.held_modifiers;
                        self.step_frame(vec![ev(false)], mods, Some(0.016), &mut packets);
                    }
                    "tap" | "hold" => {
                        self.step_frame(vec![ev(true)], modifiers, Some(0.016), &mut packets);
                        let wait = payload
                            .hold_ms
                            .unwrap_or(if action == "hold" { 250 } else { 30 })
                            .min(15_000);
                        if wait > 0 {
                            std::thread::sleep(Duration::from_millis(wait));
                        }
                        let mods = self.held_modifiers;
                        self.step_frame(vec![ev(false)], mods, Some(0.016), &mut packets);
                    }
                    _ => {}
                }
            } else if render_frame {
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
            let (now_ms, _) = self.sync_sim_clock();
            match action.as_str() {
                "down" => {
                    let mut acts = Vec::new();
                    self.app.workspace.handle_key_down(
                        &byond_key,
                        modifiers.alt,
                        modifiers.ctrl,
                        modifiers.shift,
                        now_ms,
                        &mut acts,
                    );
                    self.dispatch_workspace_actions(acts, &mut packets);
                    if render_frame {
                        let mods = self.held_modifiers;
                        self.step_frame(Vec::new(), mods, Some(0.016), &mut packets);
                    }
                }
                "up" => {
                    let mut acts = Vec::new();
                    self.app.workspace.handle_key_up(&byond_key, &mut acts);
                    self.dispatch_workspace_actions(acts, &mut packets);
                    if render_frame {
                        let mods = self.held_modifiers;
                        self.step_frame(Vec::new(), mods, Some(0.016), &mut packets);
                    }
                }
                "tap" => {
                    let mut acts = Vec::new();
                    self.app.workspace.handle_key_down(
                        &byond_key,
                        modifiers.alt,
                        modifiers.ctrl,
                        modifiers.shift,
                        now_ms,
                        &mut acts,
                    );
                    self.dispatch_workspace_actions(acts, &mut packets);
                    if render_frame {
                        self.step_frame(Vec::new(), modifiers, Some(0.016), &mut packets);
                    }
                    let wait = payload.hold_ms.unwrap_or(35).min(15_000);
                    if wait > 0 {
                        std::thread::sleep(Duration::from_millis(wait));
                    }
                    let mut up_acts = Vec::new();
                    self.app.workspace.handle_key_up(&byond_key, &mut up_acts);
                    self.dispatch_workspace_actions(up_acts, &mut packets);
                    if render_frame {
                        let mods = self.held_modifiers;
                        self.step_frame(Vec::new(), mods, Some(0.016), &mut packets);
                    }
                }
                "hold" => {
                    let hold_ms = payload.hold_ms.unwrap_or(500).min(15_000);
                    let mut acts = Vec::new();
                    self.app.workspace.handle_key_down(
                        &byond_key,
                        modifiers.alt,
                        modifiers.ctrl,
                        modifiers.shift,
                        now_ms,
                        &mut acts,
                    );
                    self.dispatch_workspace_actions(acts, &mut packets);

                    let hold_start = Instant::now();
                    let deadline = hold_start + Duration::from_millis(hold_ms);
                    let mut next_hold_render = hold_start;
                    while Instant::now() < deadline {
                        let iter_now = Instant::now();
                        let (tick_now_ms, _) = self.sync_sim_clock();
                        self.app.drain_network_events(tick_now_ms);
                        let mut move_acts = Vec::new();
                        self.app
                            .workspace
                            .tick_held_movement(tick_now_ms, &mut move_acts);
                        self.dispatch_workspace_actions(move_acts, &mut packets);
                        if self.frame_interval.is_none() || iter_now >= next_hold_render {
                            self.step_frame(Vec::new(), modifiers, None, &mut packets);
                            if let Some(budget) = self.frame_interval {
                                next_hold_render = advance_headless_frame_deadline(
                                    next_hold_render,
                                    iter_now,
                                    Instant::now(),
                                    budget,
                                );
                            }
                        }
                        let rem = deadline.saturating_duration_since(Instant::now());
                        if !rem.is_zero() {
                            std::thread::sleep(rem.min(Duration::from_millis(16)));
                        }
                    }

                    let mut up_acts = Vec::new();
                    self.app.workspace.handle_key_up(&byond_key, &mut up_acts);
                    self.dispatch_workspace_actions(up_acts, &mut packets);
                    if render_frame {
                        let mods = self.held_modifiers;
                        self.step_frame(Vec::new(), mods, Some(0.016), &mut packets);
                    }
                }
                _ => {}
            }
        }

        let player = build_player_info(
            self.app.current_view.as_deref(),
            &self.app.camera,
            self.app.view_rev,
            self.app.server_wt,
            self.app.server_tl,
        );
        Ok(serde_json::json!({
            "ok": true,
            "action": action,
            "key": byond_key,
            "held_keys": self.app.workspace.held_keys(),
            "packets_sent": packets,
            "player": player,
        }))
    }

    fn execute_click_atom(
        &mut self,
        payload: &crate::agent_api::ClickAtomPayload,
    ) -> Result<serde_json::Value, crate::agent_api::HttpResponse> {
        use crate::agent_api::{
            HttpResponse, MousePayload, detect_click_ui_occlusion, find_clickable_target_screen_pos,
        };

        let (now_ms, time_ds) = self.sync_sim_clock();
        self.app.drain_network_events(now_ms);
        let Some(view) = self.app.current_view.clone() else {
            return Err(HttpResponse::error(400, "No active world view"));
        };
        let map_rect = self.map_rect_array();
        if map_rect[2] <= 1.0 || map_rect[3] <= 1.0 {
            return Err(HttpResponse::error(
                400,
                "Map canvas is not currently visible",
            ));
        }
        self.prewarm_target_assets(&view, payload.id);
        let Some([cx, cy]) = find_clickable_target_screen_pos(
            payload.id,
            map_rect,
            &view,
            &self.app.camera,
            &self.app.assets,
            now_ms,
            time_ds,
        ) else {
            return Err(HttpResponse::error(
                404,
                format!("Atom or HUD object id={} not found in current view", payload.id),
            ));
        };

        let click_pos = egui::pos2(cx, cy);
        let pre_visible_windows = self.app.webview.visible_window_ids();
        let pre_prompt_open = self.app.workspace.pending_prompt.is_some();
        let pre_settings_open = self.app.settings_drawer.is_open();
        let (pre_occluded, pre_blocking) = detect_click_ui_occlusion(
            &self.egui_ctx,
            click_pos,
            &pre_visible_windows,
            pre_prompt_open,
            pre_settings_open,
        );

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
            button: payload.button.clone(),
            mid_screenshot: None,
        };
        let res = self.execute_mouse(&mouse_req)?;
        let packets_sent = res
            .get("packets_sent")
            .cloned()
            .unwrap_or_else(|| serde_json::json!([]));
        let packets_empty = packets_sent
            .as_array()
            .is_none_or(|arr| arr.is_empty());

        let mut out = serde_json::json!({
            "ok": true,
            "id": payload.id,
            "clicked_x": cx,
            "clicked_y": cy,
            "packets_sent": packets_sent,
        });

        if packets_empty {
            let post_visible_windows = self.app.webview.visible_window_ids();
            let post_prompt_open = self.app.workspace.pending_prompt.is_some();
            let post_settings_open = self.app.settings_drawer.is_open();
            let (post_occluded, post_blocking) = detect_click_ui_occlusion(
                &self.egui_ctx,
                click_pos,
                &post_visible_windows,
                post_prompt_open,
                post_settings_open,
            );
            if pre_occluded || post_occluded {
                let mut visible_windows = pre_blocking;
                for wid in post_blocking {
                    if !visible_windows.iter().any(|existing| existing == &wid) {
                        visible_windows.push(wid);
                    }
                }
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("occluded_by_ui".to_string(), serde_json::json!(true));
                    obj.insert(
                        "visible_windows".to_string(),
                        serde_json::json!(visible_windows),
                    );
                    if pre_prompt_open || post_prompt_open {
                        obj.insert("pending_prompt_open".to_string(), serde_json::json!(true));
                    }
                    if pre_settings_open || post_settings_open {
                        obj.insert("settings_open".to_string(), serde_json::json!(true));
                    }
                }
            }
        }
        Ok(out)
    }

    fn execute_drag_atom(
        &mut self,
        payload: &crate::agent_api::DragAtomPayload,
    ) -> Result<serde_json::Value, crate::agent_api::HttpResponse> {
        use crate::agent_api::{HttpResponse, MousePayload, find_clickable_target_screen_pos};

        let (now_ms, time_ds) = self.sync_sim_clock();
        self.app.drain_network_events(now_ms);
        let Some(view) = self.app.current_view.clone() else {
            return Err(HttpResponse::error(400, "No active world view"));
        };
        let map_rect = self.map_rect_array();
        if map_rect[2] <= 1.0 || map_rect[3] <= 1.0 {
            return Err(HttpResponse::error(
                400,
                "Map canvas is not currently visible",
            ));
        }
        self.prewarm_target_assets(&view, payload.from_id);
        self.prewarm_target_assets(&view, payload.to_id);
        let Some([fx, fy]) = find_clickable_target_screen_pos(
            payload.from_id,
            map_rect,
            &view,
            &self.app.camera,
            &self.app.assets,
            now_ms,
            time_ds,
        ) else {
            return Err(HttpResponse::error(
                404,
                format!("Source atom/HUD id={} not found in current view", payload.from_id),
            ));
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
            return Err(HttpResponse::error(
                404,
                format!("Target atom/HUD id={} not found in current view", payload.to_id),
            ));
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
            button: payload.button.clone(),
            mid_screenshot: payload.mid_screenshot.clone(),
        };
        let res = self.execute_mouse(&mouse_req)?;
        Ok(serde_json::json!({
            "ok": true,
            "from_id": payload.from_id,
            "to_id": payload.to_id,
            "from_pos": [fx, fy],
            "to_pos": [tx, ty],
            "was_dragging": res.get("was_dragging").and_then(serde_json::Value::as_bool).unwrap_or(false),
            "ghost_atom_id": res.get("ghost_atom_id").cloned().unwrap_or(serde_json::Value::Null),
            "mid_screenshot": res.get("mid_screenshot").cloned().unwrap_or(serde_json::Value::Null),
            "packets_sent": res.get("packets_sent").cloned().unwrap_or(serde_json::json!([])),
        }))
    }

    fn execute_command(
        &mut self,
        payload: &crate::agent_api::CommandPayload,
        render_frame: bool,
    ) -> Result<serde_json::Value, crate::agent_api::HttpResponse> {
        use crate::agent_api::HttpResponse;
        let Some(ws) = &self.app.ws else {
            return Err(HttpResponse::error(400, "Not connected to any server"));
        };
        ws.send(ClientPacket::Command {
            text: payload.text.clone(),
        });
        if render_frame {
            let mut ignored = Vec::new();
            let mods = self.held_modifiers;
            self.step_frame(Vec::new(), mods, Some(0.016), &mut ignored);
        }
        Ok(serde_json::json!({ "ok": true, "sent": payload.text }))
    }

    fn execute_topic(
        &mut self,
        payload: &crate::agent_api::TopicPayload,
        render_frame: bool,
    ) -> Result<serde_json::Value, crate::agent_api::HttpResponse> {
        use crate::agent_api::HttpResponse;
        let Some(ws) = &self.app.ws else {
            return Err(HttpResponse::error(400, "Not connected to any server"));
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
        if render_frame {
            let mut ignored = Vec::new();
            let mods = self.held_modifiers;
            self.step_frame(Vec::new(), mods, Some(0.016), &mut ignored);
        }
        Ok(serde_json::json!({ "ok": true, "href": normalized }))
    }

    fn execute_tgui_act(
        &mut self,
        payload: &crate::agent_api::TguiActPayload,
        render_frame: bool,
    ) -> Result<serde_json::Value, crate::agent_api::HttpResponse> {
        use crate::agent_api::HttpResponse;
        let Some(ws) = &self.app.ws else {
            return Err(HttpResponse::error(400, "Not connected to any server"));
        };
        let href = match crate::agent_api::build_tgui_act_topic(
            &payload.window_id,
            &payload.action,
            payload.params.as_ref(),
        ) {
            Ok(h) => h,
            Err(err) => return Err(HttpResponse::error(400, err)),
        };
        ws.send(ClientPacket::Topic { href: href.clone() });
        if render_frame {
            let mut ignored = Vec::new();
            let mods = self.held_modifiers;
            self.step_frame(Vec::new(), mods, Some(0.016), &mut ignored);
        }
        Ok(serde_json::json!({
            "ok": true,
            "window_id": payload.window_id,
            "action": payload.action,
            "href": href,
        }))
    }

    fn execute_prompt_reply(
        &mut self,
        payload: &crate::agent_api::PromptReplyPayload,
        render_frame: bool,
    ) -> Result<serde_json::Value, crate::agent_api::HttpResponse> {
        use crate::agent_api::HttpResponse;
        let Some(ws) = &self.app.ws else {
            return Err(HttpResponse::error(400, "Not connected to any server"));
        };
        let Some(prompt_id) = payload
            .id
            .or_else(|| self.app.workspace.pending_prompt.as_ref().map(|p| p.id))
        else {
            return Err(HttpResponse::error(400, "No pending server prompt"));
        };
        ws.send(ClientPacket::PromptReply {
            id: prompt_id,
            value: payload.value.clone(),
        });
        self.app.workspace.pending_prompt = None;
        self.app.workspace.prompt_text_input.clear();
        if render_frame {
            let mut ignored = Vec::new();
            let mods = self.held_modifiers;
            self.step_frame(Vec::new(), mods, Some(0.016), &mut ignored);
        }
        Ok(serde_json::json!({
            "ok": true,
            "prompt_id": prompt_id,
            "value": payload.value,
        }))
    }

    fn execute_batch(
        &mut self,
        payload: &crate::agent_api::BatchPayload,
    ) -> crate::agent_api::HttpResponse {
        use crate::agent_api::{BatchAction, HttpResponse, build_compact_player_info};

        let mut results: Vec<serde_json::Value> = Vec::with_capacity(payload.actions.len());
        let mut all_ok = true;

        for action in &payload.actions {
            let outcome = match action {
                BatchAction::Key(p) => self.execute_key(p, false),
                BatchAction::ClickAtom(p) => self.execute_click_atom(p),
                BatchAction::DragAtom(p) => self.execute_drag_atom(p),
                BatchAction::Mouse(p) => self.execute_mouse(p),
                BatchAction::Command(p) => self.execute_command(p, false),
                BatchAction::Topic(p) => self.execute_topic(p, false),
                BatchAction::TguiAct(p) => self.execute_tgui_act(p, false),
                BatchAction::PromptReply(p) => self.execute_prompt_reply(p, false),
                BatchAction::Step(p) => self.execute_step(p),
            };
            match outcome {
                Ok(val) => results.push(val),
                Err(err_resp) => {
                    all_ok = false;
                    let mut err_json = serde_json::from_slice::<serde_json::Value>(&err_resp.body)
                        .unwrap_or_else(|_| {
                            serde_json::json!({ "ok": false, "error": "Action failed" })
                        });
                    if let Some(obj) = err_json.as_object_mut() {
                        obj.insert("status".to_string(), serde_json::json!(err_resp.status));
                    }
                    results.push(err_json);
                    if payload.stop_on_error {
                        break;
                    }
                }
            }
        }

        let (now_ms, _) = self.sync_sim_clock();
        self.app.drain_network_events(now_ms);
        self.app.poll_audio();
        self.app.sync_recent_toasts();

        let player = build_compact_player_info(
            self.app.current_view.as_deref(),
            &self.app.camera,
            self.app.view_rev,
            self.app.server_wt,
            self.app.server_tl,
        );
        let gpu_frame_ms = self.clean_gpu_frame_ms();
        let fps = self.measured_fps();

        HttpResponse::json(
            200,
            &serde_json::json!({
                "ok": all_ok,
                "executed": results.len(),
                "results": results,
                "x": player.x,
                "y": player.y,
                "view_rev": self.app.view_rev,
                "fps": fps,
                "gpu_frame_ms": gpu_frame_ms,
                "player": player,
            }),
        )
    }

    fn handle_command(
        &mut self,
        command: crate::agent_api::AgentCommand,
        should_shutdown: &mut bool,
    ) -> crate::agent_api::HttpResponse {
        use crate::agent_api::{
            AgentCommand, HttpResponse, build_compact_state_snapshot, build_player_info,
            build_state_snapshot_with_assets, collect_webviews_full, side_tab_label,
        };
        use crate::ui::workspace::SideTab;
        use std::time::Duration;

        match command {
            AgentCommand::Health => {
                HttpResponse::json(200, &serde_json::json!({ "ok": true, "ready": true }))
            }
            AgentCommand::GetState {
                compact,
                since_chat,
            } => {
                let (now_ms, time_ds) = self.sync_sim_clock();
                self.app.drain_network_events(now_ms);
                self.app.poll_audio();
                self.app.sync_recent_toasts();
                if compact {
                    let snapshot = build_compact_state_snapshot(
                        matches!(self.app.screen, AppScreen::Workspace),
                        &self.app.workspace,
                        self.measured_fps(),
                        self.last_gpu_frame_ms,
                        self.app.current_view.as_deref(),
                        &self.app.camera,
                        Some(&self.app.assets),
                        &self.app.webview,
                        &self.app.known_webview_ids,
                        self.app.view_rev,
                        self.app.server_wt,
                        self.app.server_tl,
                        time_ds,
                        since_chat,
                    );
                    HttpResponse::json(200, &snapshot)
                } else {
                    let snapshot = build_state_snapshot_with_assets(
                        matches!(self.app.screen, AppScreen::Workspace),
                        &self.app.workspace,
                        self.measured_fps(),
                        self.last_gpu_frame_ms,
                        self.effective_dark(),
                        self.app.config.ui_scale,
                        &self.gpu.info,
                        &self.compositor.telemetry,
                        self.app.current_view.as_deref(),
                        &self.app.camera,
                        Some(&self.app.assets),
                        &self.app.webview,
                        &self.app.known_webview_ids,
                        &self.app.audio,
                        self.app.settings_drawer.is_open(),
                        self.app.view_rev,
                        self.app.server_wt,
                        self.app.server_tl,
                        now_ms,
                        time_ds,
                        &self.app.recent_toast_log,
                    );
                    HttpResponse::json(200, &snapshot)
                }
            }
            AgentCommand::WaitEvents(_) => {
                HttpResponse::error(500, "WaitEvents must be handled via headless waiter queue")
            }
            AgentCommand::GetWebView { id } => {
                let (now_ms, _) = self.sync_sim_clock();
                self.app.drain_network_events(now_ms);
                let body = collect_webviews_full(
                    &self.app.webview,
                    &self.app.known_webview_ids,
                    id.as_deref(),
                );
                HttpResponse::json(200, &body)
            }
            AgentCommand::Screenshot { out } => {
                let mut ignored = Vec::new();
                let mods = self.held_modifiers;
                self.step_frame(Vec::new(), mods, None, &mut ignored);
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
                match parse_address(&payload.url) {
                    Ok(ParsedAddress::Dmrun(ep)) => {
                        if let Some(k) = payload.key.as_deref().filter(|s| !s.trim().is_empty()) {
                            self.app.config.player_name = k.trim().to_string();
                        }
                        let key = self.app.config.player_name.clone();
                        let session = payload
                            .session_token
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .or_else(|| self.app.config.session_tokens.get(&ep.http_base).cloned());
                        let title = payload
                            .title
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| ep.display_host.clone());
                        self.held_modifiers = egui::Modifiers::NONE;
                        self.app.connect(ep, key, session, title);
                    }
                    Ok(ParsedAddress::Byond { raw, host, port }) => {
                        let title = payload
                            .title
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| {
                                ParsedAddress::Byond {
                                    host,
                                    port,
                                    raw: raw.clone(),
                                }
                                .display_label()
                            });
                        self.held_modifiers = egui::Modifiers::NONE;
                        self.app.connect_byond(&raw, title, None);
                    }
                    Err(e) => return HttpResponse::error(400, e),
                }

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
                    self.app.current_view.as_deref(),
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
            AgentCommand::Step(payload) => match self.execute_step(&payload) {
                Ok(val) => HttpResponse::json(200, &val),
                Err(resp) => resp,
            },
            AgentCommand::Key(payload) => match self.execute_key(&payload, true) {
                Ok(val) => HttpResponse::json(200, &val),
                Err(resp) => resp,
            },
            AgentCommand::Mouse(payload) => match self.execute_mouse(&payload) {
                Ok(val) => HttpResponse::json(200, &val),
                Err(resp) => resp,
            },
            AgentCommand::ClickAtom(payload) => match self.execute_click_atom(&payload) {
                Ok(val) => HttpResponse::json(200, &val),
                Err(resp) => resp,
            },
            AgentCommand::DragAtom(payload) => match self.execute_drag_atom(&payload) {
                Ok(val) => HttpResponse::json(200, &val),
                Err(resp) => resp,
            },
            AgentCommand::Command(payload) => match self.execute_command(&payload, true) {
                Ok(val) => HttpResponse::json(200, &val),
                Err(resp) => resp,
            },
            AgentCommand::Topic(payload) => match self.execute_topic(&payload, true) {
                Ok(val) => HttpResponse::json(200, &val),
                Err(resp) => resp,
            },
            AgentCommand::TguiAct(payload) => match self.execute_tgui_act(&payload, true) {
                Ok(val) => HttpResponse::json(200, &val),
                Err(resp) => resp,
            },
            AgentCommand::PromptReply(payload) => match self.execute_prompt_reply(&payload, true) {
                Ok(val) => HttpResponse::json(200, &val),
                Err(resp) => resp,
            },
            AgentCommand::Batch(payload) => self.execute_batch(&payload),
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
                        self.held_modifiers = egui::Modifiers::NONE;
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
        let rows = state.directory_servers_json(false);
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
                "movementPrediction": true,
                "developerMode": true,
                "render": {
                    "preset": "ultra",
                    "resolutionScale": 1.5,
                    "smoothCamera": false,
                    "giIntensity": 1.4,
                    "volumetricBeams": false,
                    "dustDensity": 0.75,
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
                    "acousticHud": "accessibility",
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
        assert!(app.config.developer_mode);
        assert_eq!(app.config.render.preset, GraphicsPreset::Ultra);
        assert!(!app.config.render.volumetric_beams);
        assert_eq!(app.config.render.dust_density,0.75);
        assert_eq!(app.config.audio.acoustic_hud,crate::audio::AcousticHud::Accessibility);
        assert!(app.config.render.radiance_cascades);
        assert!(app.config.render.anti_aliasing.enabled());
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
    fn map_cursor_and_drag_ghost_setting_control_stage_drag_ghost() {
        let opts = LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        };
        let mut app = DmrunApp::new(opts).expect("init app");
        app.config = AppConfig::default();
        assert!(app.config.render.drag_ghost);
        assert!(!app.has_custom_map_cursor);

        let item = AtomRow {
            id: 50,
            x: 5,
            y: 5,
            rank: 1,
            name: "Toolbox".into(),
            app: Arc::new(App {
                i: Some("icons/obj/storage.dmi".into()),
                s: Some("red".into()),
                dp: Some(1),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        };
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
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
            sight_turf_opaque: None,
            sight_flags: 0,
            cx: 5,
            cy: 5,
            cz: Some(1),
            rx: 2,
            ry: 2,
            wt: Some(10.0),
            tl: 0.5,
            pipeline: true,
            atoms: vec![item],
            screen: Vec::new(),
        };
        let ops = crate::scene::build_hit_test_ops(&view);
        let capture = || {
            let mut g = crate::scene::flatten::DragGhostState::capture_from_ops(
                &view,
                &ops,
                50,
                false,
                0,
                2.0,
                [16.0, 16.0],
                |op| [op.px, op.py],
            )
            .expect("dp=1 item captures drag ghost");
            g.activate();
            g
        };

        // Custom map cursor (e.g. weapon reticle) immediately clears active drag ghost.
        app.stage_pointer.drag_ghost = Some(capture());
        app.swapchain_dirty = false;
        app.apply_map_cursor_state(true);
        assert!(app.has_custom_map_cursor);
        assert!(app.stage_pointer.drag_ghost.is_none());
        assert!(app.swapchain_dirty);

        // Clearing map cursor restores eligibility.
        app.apply_map_cursor_state(false);
        assert!(!app.has_custom_map_cursor);

        // Disabling render.dragGhost via settings_bridge clears active ghost and persists.
        app.stage_pointer.drag_ghost = Some(capture());
        app.swapchain_dirty = false;
        let mut ws_actions = Vec::new();
        app.apply_settings_patch(
            &serde_json::json!({ "render": { "dragGhost": false } }),
            &mut ws_actions,
        );
        assert!(!app.config.render.drag_ghost);
        assert!(app.stage_pointer.drag_ghost.is_none());
        assert!(app.swapchain_dirty);

        // Re-enabling via snake_case alias works too.
        app.apply_settings_patch(
            &serde_json::json!({ "render": { "drag_ghost": true } }),
            &mut ws_actions,
        );
        assert!(app.config.render.drag_ghost);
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

        // Focus moving to an owned standalone TGUI popout keeps effective_focused=true (app
        // foreground FPS & audio) while clearing main-window pointer state so releases over the
        // popout never wedge clicks. Child WebView2 focus inside the main window keeps presses.
        assert_eq!(
            resolve_focus_loss_input_action(false, Some(true), Some(true)),
            FocusLossInputAction::None
        );
        assert_eq!(
            resolve_focus_loss_input_action(false, Some(false), Some(true)),
            FocusLossInputAction::ClearPointerState
        );
        assert_eq!(
            resolve_focus_loss_input_action(false, Some(false), Some(false)),
            FocusLossInputAction::ReleaseAllInputs
        );
        assert_eq!(
            resolve_focus_loss_input_action(false, None, None),
            FocusLossInputAction::ReleaseAllInputs
        );
        assert_eq!(
            resolve_focus_loss_input_action(true, Some(true), Some(true)),
            FocusLossInputAction::None
        );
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

        // Native 1x logical compositing on Performance / Low-VRAM,
        // <=1.5x on Balanced (<=960px on 19x15), <=2.0x on Original & Ultra (matching Web).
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
            GraphicsPreset::Original,
            GpuMemoryTier::High,
        );
        assert_eq!((w_crisp, h_crisp), (1216, 960));
        let (w_crisp_low, h_crisp_low) = compute_optimal_output_dims(
            Some([0, 0, 2100, 1560]),
            [608.0, 480.0],
            &cfg,
            1.0,
            GraphicsPreset::Original,
            GpuMemoryTier::Low,
        );
        assert_eq!((w_crisp_low, h_crisp_low), (608, 480));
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
            GraphicsPreset::High,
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
            GraphicsPreset::High,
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
        // Normal DComp startup: stays hidden until dark frame + WebView2 ready (or 200ms cap).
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
        assert!(!DmrunApp::should_reveal_initial_window(
            Duration::from_millis(199),
            true,
            false,
            false,
            false,
        ));
        // Once the first dark frame has presented, never stay invisible past 200ms waiting on WebView2.
        assert!(DmrunApp::should_reveal_initial_window(
            Duration::from_millis(200),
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
    fn workspace_compositor_defers_while_hidden_or_before_first_visible_frame_even_with_view() {
        // Hidden window (`pending_initial_reveal = true`) MUST defer even when `current_view.is_some()`.
        assert!(DmrunApp::should_defer_workspace_compositor(
            true, false, true, false, true, false,
        ));
        // Just revealed, before the first visible dark/loading frame presents: MUST still defer!
        assert!(DmrunApp::should_defer_workspace_compositor(
            true, false, true, false, false, false,
        ));
        // Visible frame presented, awaiting first server view: still defers.
        assert!(DmrunApp::should_defer_workspace_compositor(
            true, false, false, false, false, true,
        ));
        // Visible frame presented AND server view arrived: initialize compositor now!
        assert!(!DmrunApp::should_defer_workspace_compositor(
            true, false, true, false, false, true,
        ));
        // Already constructed compositor or benchmark mode never defers.
        assert!(!DmrunApp::should_defer_workspace_compositor(
            true, true, true, false, true, false,
        ));
        assert!(!DmrunApp::should_defer_workspace_compositor(
            true, false, true, true, true, false,
        ));
        // Launcher screen never enters workspace compositor deferral.
        assert!(!DmrunApp::should_defer_workspace_compositor(
            false, false, false, false, true, false,
        ));
    }

    #[test]
    fn webview_startup_watchdog_retries_isolated_profile_and_nav_before_egui_fallback_267() {
        // Already connected shell -> Healthy immediately regardless of elapsed time.
        assert_eq!(
            DmrunApp::evaluate_webview_startup_watchdog(
                Duration::from_secs(30),
                None,
                true,
                true,
                0,
                false,
            ),
            WebViewStartupAction::Healthy
        );
        // Host still initializing under 6s -> Wait.
        assert_eq!(
            DmrunApp::evaluate_webview_startup_watchdog(
                Duration::from_secs(5),
                None,
                false,
                false,
                0,
                false,
            ),
            WebViewStartupAction::Wait
        );
        // Host stalled >= 6s on shared profile -> retry with isolated profile.
        assert_eq!(
            DmrunApp::evaluate_webview_startup_watchdog(
                Duration::from_secs(6),
                None,
                false,
                false,
                0,
                false,
            ),
            WebViewStartupAction::RetryIsolatedProfile
        );
        // After isolated retry, wait up to 6s more before falling back to egui.
        assert_eq!(
            DmrunApp::evaluate_webview_startup_watchdog(
                Duration::from_secs(9),
                Some(Duration::from_secs(3)),
                false,
                false,
                0,
                false,
            ),
            WebViewStartupAction::Wait
        );
        assert_eq!(
            DmrunApp::evaluate_webview_startup_watchdog(
                Duration::from_secs(12),
                Some(Duration::from_secs(6)),
                false,
                false,
                0,
                false,
            ),
            WebViewStartupAction::FallbackToEgui
        );
        // Host ready, navigation failed and retry timer elapsed -> RetryNavigate.
        assert_eq!(
            DmrunApp::evaluate_webview_startup_watchdog(
                Duration::from_secs(2),
                None,
                true,
                false,
                1,
                true,
            ),
            WebViewStartupAction::RetryNavigate
        );
        // Host ready, silent shell hang at 5s -> RetryNavigate; exhausted 3 retries -> FallbackToEgui.
        assert_eq!(
            DmrunApp::evaluate_webview_startup_watchdog(
                Duration::from_secs(5),
                None,
                true,
                false,
                0,
                false,
            ),
            WebViewStartupAction::RetryNavigate
        );
        assert_eq!(
            DmrunApp::evaluate_webview_startup_watchdog(
                Duration::from_secs(6),
                None,
                true,
                false,
                3,
                false,
            ),
            WebViewStartupAction::FallbackToEgui
        );
        // Hard 14s ceiling with host_ready && !shell_ready -> FallbackToEgui.
        assert_eq!(
            DmrunApp::evaluate_webview_startup_watchdog(
                Duration::from_secs(14),
                None,
                true,
                false,
                1,
                false,
            ),
            WebViewStartupAction::FallbackToEgui
        );
    }

    #[test]
    fn launcher_bg_sender_wakes_event_loop_and_passport_exchange_keeps_idle_responsive() {
        let opts = LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        };
        let mut app = DmrunApp::new(opts).expect("init app");
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let wakes_cb = Arc::clone(&wakes);
        app.set_launcher_bg_wake_callback(Some(Arc::new(move || {
            wakes_cb.fetch_add(1, Ordering::SeqCst);
        })));

        app.web_launcher
            .bg_tx
            .send(WebLauncherBgMsg::WorkspaceAssets(Default::default()))
            .expect("send bg msg");
        assert_eq!(
            wakes.load(Ordering::SeqCst),
            1,
            "Sending WebLauncherBgMsg must immediately invoke the winit wakeup callback"
        );

        app.window_focused = false;
        app.window_occluded = false;
        app.launch_preflight_in_flight = None;
        app.passport_exchange_in_flight = None;
        app.pending_launch = None;
        app.updater_quit_at = None;
        assert_eq!(app.launcher_idle_interval(), Duration::from_millis(500));

        app.passport_exchange_in_flight = Some(("https://station.example".into(), Instant::now()));
        assert_eq!(
            app.launcher_idle_interval(),
            Duration::from_millis(60),
            "In-flight passport exchange must keep launcher idle interval at active 60ms cadence instead of 500ms idle"
        );
    }

    #[test]
    fn parse_session_stdin_reader_stops_after_first_json_line_without_eof() {
        struct SingleLineNoEof {
            data: &'static [u8],
            pos: usize,
            calls: usize,
        }
        impl std::io::Read for SingleLineNoEof {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.calls += 1;
                if self.calls > 1 {
                    panic!("parse_session_stdin_reader must NOT read past the first newline/EOF");
                }
                let n = self.data.len().min(buf.len());
                buf[..n].copy_from_slice(&self.data[..n]);
                self.pos += n;
                Ok(n)
            }
        }
        impl std::io::BufRead for SingleLineNoEof {
            fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
                if self.pos >= self.data.len() {
                    self.calls += 1;
                    panic!("parse_session_stdin_reader tried to read past first JSON line");
                }
                Ok(&self.data[self.pos..])
            }
            fn consume(&mut self, amt: usize) {
                self.pos += amt;
            }
        }

        let reader = SingleLineNoEof {
            data: br#"{"session_token":"tok-123","player_name":"Alice","title":"Station Alpha"}
"#,
            pos: 0,
            calls: 0,
        };
        let payload = parse_session_stdin_reader(reader);
        assert_eq!(payload.session_token.as_deref(), Some("tok-123"));
        assert_eq!(payload.player_name.as_deref(), Some("Alice"));
        assert_eq!(payload.title.as_deref(), Some("Station Alpha"));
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
    fn frame_time_tracker_eliminates_uncapped_static_skip_sawtooth() {
        let mut tracker = FrameTimeTracker::new();
        let t0 = Instant::now();
        tracker.sync_pacing_state(t0, false, None, true);

        // Active uncapped gliding at ~1.8 ms/frame (~555 FPS).
        let s0 = tracker.on_frame_presented(t0, 1.8, false, false, None).unwrap();
        let s1 = tracker
            .on_frame_presented(t0 + Duration::from_micros(1_800), 1.8, false, false, None)
            .unwrap();
        let s2 = tracker
            .on_frame_presented(t0 + Duration::from_micros(3_600), 1.8, false, false, None)
            .unwrap();
        assert!((s0 - 1.8).abs() < 0.05);
        assert!((s1 - 1.8).abs() < 0.05);
        assert!((s2 - 1.8).abs() < 0.05);

        // Scene pauses between 20 Hz ticks: immediate static skip + 16 ms / 50 ms sleeps MUST NOT emit samples.
        assert_eq!(
            tracker.on_static_skip(t0 + Duration::from_micros(5_400), false, false, None),
            None
        );
        assert_eq!(
            tracker.on_static_skip(t0 + Duration::from_millis(21), false, false, None),
            None
        );
        assert_eq!(
            tracker.on_static_skip(t0 + Duration::from_millis(71), false, false, None),
            None
        );

        // Next 20 Hz server tick wakes after 50 ms sleep and renders in 1.7 ms -> reports ~1.8 ms, NOT 50 ms!
        let wake_sample = tracker
            .on_frame_presented(t0 + Duration::from_millis(75), 1.7, false, false, None)
            .unwrap();
        assert!(
            wake_sample <= 2.5,
            "woken uncapped frame must not include static-skip sleep duration, got {wake_sample}"
        );

        // Genuine heavy 70-player frame (38 ms) immediately after static sleep is faithfully reported!
        assert_eq!(
            tracker.on_static_skip(t0 + Duration::from_millis(95), false, false, None),
            None
        );
        let heavy_sample = tracker
            .on_frame_presented(t0 + Duration::from_millis(145), 38.0, false, false, None)
            .unwrap();
        assert!((heavy_sample - 38.0).abs() < 0.05, "got {heavy_sample}");
    }

    #[test]
    fn frame_time_tracker_keeps_steady_vsync_and_capped_fps_without_sleep_spikes() {
        let mut tracker = FrameTimeTracker::new();
        let t0 = Instant::now();
        tracker.sync_pacing_state(t0, true, None, true);

        // 144 Hz VSync (~6.94 ms) steady presents and VBlank static skips.
        let mut t = t0;
        let _ = tracker.on_frame_presented(t, 1.4, true, true, None);
        for _ in 0..8 {
            t += Duration::from_micros(6_944);
            let s = tracker
                .on_frame_presented(t, 1.4, true, true, None)
                .unwrap();
            assert!((s - 6.944).abs() < 0.2, "expected ~6.94ms, got {s}");
        }
        // Static skip on VBlank stays smooth at ~6.94 ms.
        t += Duration::from_micros(6_944);
        let vsync_skip = tracker.on_static_skip(t, true, true, None).unwrap();
        assert!((vsync_skip - 6.944).abs() < 0.2, "got {vsync_skip}");

        // Pure static 50 ms non-VSync sleep emits None, and the woken frame floors to observed VSync (~6.94 ms).
        t += Duration::from_millis(50);
        assert_eq!(tracker.on_static_skip(t, false, true, None), None);
        t += Duration::from_millis(50);
        let woken_vsync = tracker
            .on_frame_presented(t, 1.2, true, true, None)
            .unwrap();
        assert!(
            woken_vsync >= 6.0 && woken_vsync <= 12.0,
            "expected woken VSync frame near observed refresh, got {woken_vsync}"
        );

        // Fixed 60 FPS cap waking from 50 ms static sleep reports 16.67 ms (60 FPS), not 1.2 ms (833 FPS) or 50 ms (20 FPS)!
        let cap60 = Some(Duration::from_micros(16_667));
        tracker.sync_pacing_state(t, false, cap60, true);
        t += Duration::from_millis(50);
        let woken_cap = tracker
            .on_frame_presented(t, 1.2, false, false, cap60)
            .unwrap();
        assert!((woken_cap - 16.667).abs() < 0.1, "got {woken_cap}");
    }

    #[test]
    fn frame_telemetry_summary_unifies_titlebar_and_settings_including_slow_frames() {
        let mut app = DmrunApp::new(LaunchOptions::default()).expect("app");
        for ms in [2.0_f32, 2.0, 2.0, 150.0] {
            app.record_frame_sample(ms);
        }
        let (fps, avg_ms, p99_ms) = app.frame_telemetry_summary();
        assert!((avg_ms - 39.0).abs() < 0.01, "avg_ms={avg_ms}");
        assert!((p99_ms - 150.0).abs() < 0.01, "p99_ms={p99_ms}");
        assert!((fps - (1000.0 / 39.0)).abs() < 0.05, "fps={fps}");
        // SettingsDrawerState now uses the exact same [0.5, 250.0] clamp as frame_history_ms.
        assert!((app.settings_drawer.average_frame_ms() - avg_ms).abs() < 0.01);
        assert!((app.settings_drawer.last_fps - fps).abs() < 0.05);
    }

    #[test]
    fn software_adapter_frame_interval_defaults_to_30_fps_and_respects_overrides() {
        // Software/WARP adapter with max_fps == 0 defaults to 30 FPS (~33.33 ms).
        let sw_default = compute_target_frame_interval_for_gpu(0, true, true, true, true)
            .expect("software adapter must pace by default");
        assert!(
            sw_default >= Duration::from_millis(33) && sw_default <= Duration::from_millis(34),
            "expected ~33.3 ms (30 FPS) for software adapter default, got {sw_default:?}"
        );
        // Explicit user override (e.g. 60 FPS) is respected even on software adapters.
        let sw_60 = compute_target_frame_interval_for_gpu(60, true, true, true, true)
            .expect("explicit 60 FPS cap");
        assert!(
            sw_60 >= Duration::from_micros(16_600) && sw_60 <= Duration::from_micros(16_700),
            "expected ~16.67 ms (60 FPS) override, got {sw_60:?}"
        );
        // Hardware discrete GPU with max_fps == 0 + vsync == true stays Display VSync (None).
        assert!(compute_target_frame_interval_for_gpu(0, true, false, false, true).is_none());
    }

    #[test]
    fn high_res_timer_guard_is_idempotent_and_tracks_window_lifecycle() {
        // Active ONLY for foreground Workspace or headless/benchmark loops.
        assert!(should_activate_high_res_timer(true, true, false, false, false));
        assert!(should_activate_high_res_timer(false, false, true, true, true));
        // Released in Launcher mode, when minimized, occluded, or unfocused-idle.
        assert!(!should_activate_high_res_timer(false, true, false, false, false));
        assert!(!should_activate_high_res_timer(true, false, false, false, false));
        assert!(!should_activate_high_res_timer(true, true, true, false, false));
        assert!(!should_activate_high_res_timer(true, true, false, true, false));

        // Idempotent activation/deactivation and clean drop.
        let mut guard = HighResTimerGuard::new(false);
        assert!(!guard.is_active());
        guard.set_active(false);
        assert!(!guard.is_active());
        guard.set_active(true);
        assert!(guard.is_active());
        guard.set_active(true);
        assert!(guard.is_active());
        guard.set_active(false);
        assert!(!guard.is_active());
        guard.set_active(true);
        assert!(guard.is_active());
        drop(guard);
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
        assert!(!app.config.render.anti_aliasing.enabled());
        assert!(!app.config.render.fog_of_war);
        assert_eq!(
            app.config.render.gpu_preference,
            dmrun_client_core::GpuPreference::LowPower
        );
        assert_eq!(
            serde_json::to_value(app.config.render.preset).unwrap(),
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
        assert_eq!(app.config.render.preset, GraphicsPreset::High);
        assert!(!app.config.render.radiance_cascades);
        assert!(!app.config.render.reduce_plane_filters);

        // Toggling fogOfWar (directly or via presets) emits ClientPacket::Sight { shade }.
        assert!(ws_actions.iter().any(|a| matches!(
            a,
            WorkspaceAction::SendPacket(ClientPacket::Sight { shade: false })
        )));
        assert!(ws_actions.iter().any(|a| matches!(
            a,
            WorkspaceAction::SendPacket(ClientPacket::Sight { shade: true })
        )));
        ws_actions.clear();
        app.apply_settings_patch(
            &serde_json::json!({ "render": { "fogOfWar": false } }),
            &mut ws_actions,
        );
        assert!(!app.config.render.fog_of_war);
        assert!(matches!(
            ws_actions.as_slice(),
            [WorkspaceAction::SendPacket(ClientPacket::Sight { shade: false })]
        ));
        // Redundant patch with same value must not emit a duplicate packet.
        ws_actions.clear();
        app.apply_settings_patch(
            &serde_json::json!({ "render": { "fogOfWar": false } }),
            &mut ws_actions,
        );
        assert!(ws_actions.is_empty());
        app.apply_settings_patch(
            &serde_json::json!({ "render": { "fogOfWar": true } }),
            &mut ws_actions,
        );
        assert!(app.config.render.fog_of_war);
        assert!(matches!(
            ws_actions.as_slice(),
            [WorkspaceAction::SendPacket(ClientPacket::Sight { shade: true })]
        ));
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
    fn linux_gtk_skips_occluded_background_renders_and_avoids_redundant_upscaled_readback() {
        // Inactive Wayland workspace (frame clock previously ticked, now paused, unfocused) -> skip GPU render.
        assert!(should_skip_occluded_linux_gtk_render(true, false, false));
        // Visible on active workspace (frame clock ticking) -> render even if unfocused.
        assert!(!should_skip_occluded_linux_gtk_render(true, true, false));
        assert!(!should_skip_occluded_linux_gtk_render(true, true, true));
        // Focused fallback or never-saw-vsync (e.g. headless/Xvfb) -> keep rendering.
        assert!(!should_skip_occluded_linux_gtk_render(true, false, true));
        assert!(!should_skip_occluded_linux_gtk_render(false, false, false));

        // Pixel-sharp / no-AA / no-CAS / non-blur -> read back at native offscreen dims (e.g. 480x480),
        // letting Cairo Nearest scale to physical stage rect without 12x GPU->CPU bandwidth waste.
        let mut settings = crate::render::RenderSettings::default();
        settings.anti_aliasing = crate::render::AntiAliasing::Off;
        settings.sharpening = 0.0;
        assert_eq!(
            compute_linux_gtk_present_size(
                Some([1800, 1500]),
                [480, 480],
                &settings,
                crate::scene::ZoomMode::Normal,
            ),
            [480, 480]
        );
        // When AA, CAS sharpening, or Blur zoom is active, present at display stage dims.
        settings.sharpening = 0.35;
        assert_eq!(
            compute_linux_gtk_present_size(
                Some([1800, 1500]),
                [480, 480],
                &settings,
                crate::scene::ZoomMode::Normal,
            ),
            [1800, 1500]
        );
        settings.sharpening = 0.0;
        settings.anti_aliasing = crate::render::AntiAliasing::Smaa;
        assert_eq!(
            compute_linux_gtk_present_size(
                Some([1800, 1500]),
                [480, 480],
                &settings,
                crate::scene::ZoomMode::Normal,
            ),
            [1800, 1500]
        );
        settings.anti_aliasing = crate::render::AntiAliasing::Off;
        assert_eq!(
            compute_linux_gtk_present_size(
                Some([1800, 1500]),
                [480, 480],
                &settings,
                crate::scene::ZoomMode::Blur,
            ),
            [1800, 1500]
        );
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
        assert_eq!(app.config.render.scaling_mode, MapScalingMode::Fit);
        assert_eq!(app.config.audio.background_audio, BackgroundAudio::Duck);

        let mut ws_actions = Vec::new();
        // Picking an explicit FPS cap disables VSync cleanly; mapScaling & backgroundAudio apply immediately.
        app.apply_settings_patch(
            &serde_json::json!({
                "render": {
                    "maxFps": 120,
                    "mapScaling": "integer",
                    "giIntensity": 1.65,
                    "antiAliasing": true,
                    "resolutionScale": "125%",
                },
                "audio": {
                    "backgroundAudio": "mute",
                },
            }),
            &mut ws_actions,
        );
        assert!(!app.config.render.vsync);
        assert_eq!(app.config.render.max_fps, 120);
        assert_eq!(app.config.render.scaling_mode, MapScalingMode::Integer);
        assert_eq!(app.config.render.gi_intensity, 1.5);
        assert_eq!(app.config.render.resolution_scale, 1.25);
        assert_eq!(app.config.render.anti_aliasing, crate::render::AntiAliasing::Smaa);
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
        assert_eq!(app.config.render.scaling_mode, MapScalingMode::Pixel);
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
    fn warm_rejoin_resets_round_and_preserves_sheets_and_connection_identity() {
        use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
        let mut app = DmrunApp::new(LaunchOptions::default()).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let ParsedAddress::Dmrun(mut ep) = parse_address(&format!("ws://{address}/play/")).unwrap()
        else {
            panic!()
        };
        ep.http_base = "http://127.0.0.1:1/".into();
        let (tx, rx) = std::sync::mpsc::channel();
        app.rt.handle().spawn(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            let (socket, _) = listener.accept().await.unwrap();
            let _ws =
                tokio_tungstenite::accept_hdr_async(socket, |req: &Request, resp: Response| {
                    tx.send(req.uri().to_string()).unwrap();
                    Ok(resp)
                })
                .await
                .unwrap();
        });
        app.screen = AppScreen::Workspace;
        app.active_endpoint = Some(ep.clone());
        app.last_connect_params = Some((
            ep,
            "Player".into(),
            Some("session123".into()),
            "Station".into(),
        ));
        let (view, _) = build_synthetic_station_scene(&app.assets, 500, 0);
        app.camera.on_view(&view, 0.);
        app.workspace.set_server_tl(view.tl);
        app.workspace
            .handle_key_down("W", false, false, false, 1., &mut Vec::new());
        app.current_view = Some(Arc::new(view));
        app.stage_pointer.hover_id = 99;
        app.pending_animates.push(serde_json::json!({"id":1}));
        let count = app.assets.loaded_count();
        assert!(count > 0);
        app.schedule_warm_rejoin(crate::protocol::ws::RebootNotice {
            warm: true,
            previous_boot: Some(123),
            retry_after_ms: 40,
            jitter_ms: 250,
        });
        assert!(app.current_view.is_none() && app.pending_animates.is_empty());
        let mut actions = Vec::new();
        app.workspace.tick_held_movement(2000., &mut actions);
        assert!(actions.is_empty());
        assert_eq!(app.stage_pointer.hover_id, 0);
        assert!(app.pending_round_reset && !app.pending_release_gpu_caches);
        assert!(app.retry_at.is_some());
        app.retry_at = Some(Instant::now());
        app.drain_network_events(2000.);
        let uri = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(
            uri.starts_with("/play/")
                && uri.contains("session=session123")
                && uri.ends_with("&rejoin_from=123"),
            "{uri}"
        );
        assert_eq!(app.assets.loaded_count(), count);
        assert!(!app.pending_release_gpu_caches);
        app.disconnect_inner(false);
        assert!(app.retry_at.is_none() && app.warm_rejoin.is_none());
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
    fn stage_pointer_flushes_trailing_mouse_move_after_hud_throttle_window() {
        let mut ptr = StagePointerState::default();
        let mut actions = Vec::new();
        let mk = |id, ix, iy| ClientPacket::MouseMove {
            id,
            ix,
            iy,
            vx: Some(ix),
            vy: Some(iy),
            button: "left",
            shift: false,
            ctrl: false,
            alt: false,
            sl: "1:1,1:1".into(),
            control: None,
        };

        // Leading edge emits immediately at t=100ms.
        ptr.queue_or_send_mouse_move(99, 100, 100, true, 100.0, mk(99, 100, 100), &mut actions);
        assert_eq!(actions.len(), 1);
        actions.clear();

        // Rapid cursor motion inside the 50ms HUD throttle window queues only the latest position.
        ptr.queue_or_send_mouse_move(99, 120, 140, true, 115.0, mk(99, 120, 140), &mut actions);
        ptr.queue_or_send_mouse_move(99, 160, 210, true, 130.0, mk(99, 160, 210), &mut actions);
        assert!(actions.is_empty());

        // Still inside 50ms window -> no flush yet.
        assert!(!ptr.flush_pending_mouse_move(149.0, &mut actions));
        assert!(actions.is_empty());

        // At t=150ms -> trailing edge flushes the exact final cursor coordinate (160, 210).
        assert!(ptr.flush_pending_mouse_move(150.0, &mut actions));
        assert_eq!(actions.len(), 1);
        match &actions[0] {
            WorkspaceAction::SendPacket(ClientPacket::MouseMove { id, ix, iy, .. }) => {
                assert_eq!((*id, *ix, *iy), (99, 160, 210));
            }
            other => panic!("expected trailing MouseMove, got {other:?}"),
        }
        actions.clear();
        // Subsequent tick without movement emits nothing.
        assert!(!ptr.flush_pending_mouse_move(250.0, &mut actions));
        assert!(actions.is_empty());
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

        // Spatial tolerance within 500ms: if a moving overlay/decal shifts target ID at the same spot (<= 8px),
        // the 2nd click must still reliably pair a DblClick!
        actions.clear();
        ptr.push_click_packets_at(42, 16, 16, 0, "left", false, false, false, "8:16,8:16", Some((200.0, 200.0)), 2000.0, &mut actions);
        assert_eq!(actions.len(), 1);
        actions.clear();
        ptr.push_click_packets_at(99, 17, 16, 0, "left", false, false, false, "8:17,8:16", Some((203.0, 202.0)), 2450.0, &mut actions);
        assert!(matches!(
            actions.as_slice(),
            [
                WorkspaceAction::SendPacket(ClientPacket::Click { id: 99, double: false, control: None, .. }),
                WorkspaceAction::SendPacket(ClientPacket::Click { id: 99, double: true, control: None, .. }),
            ]
        ));
    }

    #[test]
    fn stage_pointer_finish_up_orders_mouseup_before_click_and_guards_drag_and_cancel() {
        let mut ptr = StagePointerState::default();
        let mut actions = Vec::new();
        let press_left = |ptr: &mut StagePointerState, dragging: bool| {
            ptr.active_button = Some(ActiveStageButton {
                button_num: 0,
                button_name: "left",
                track_buttons: false,
                start_x: 100.0,
                start_y: 100.0,
                start_logical: [50.0, 50.0],
                press_started_ms: 0.0,
                dragging,
                last_drag_ms: f64::NEG_INFINITY,
                last_target: (42, 16, 16, "8:16,8:16".into()),
                down_hit_is_actor: false,
                down_target: (42, 16, 16, "8:16,8:16".into()),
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
            track_buttons: false,
            start_x: 100.0,
            start_y: 100.0,
            start_logical: [50.0, 50.0],
            press_started_ms: 0.0,
            dragging: false,
            last_drag_ms: f64::NEG_INFINITY,
            last_target: (42, 16, 16, "8:16,8:16".into()),
            down_hit_is_actor: false,
            down_target: (42, 16, 16, "8:16,8:16".into()),
        };
        assert!(!StagePointerState::exceeds_drag_threshold(&active, 108.0, 100.0, [54.0, 50.0]));
        assert!(StagePointerState::exceeds_drag_threshold(&active, 112.0, 100.0, [56.0, 50.0]));
    }

    #[test]
    fn frame_clock_smooths_high_refresh_jitter_and_resets_cleanly_on_stalls() {
        for hz in [60.0f64, 144.0, 165.0] {
            let mut clock = FrameClock::new();
            let period = 1000.0 / hz;
            let jitter = [0.0, 1.1, -0.9, 0.7, -1.2, 0.4];
            let mut raw_err = 0.0;
            let mut filtered_err = 0.0;
            let mut prev_raw = 0.0;
            let mut prev_filtered = 0.0;
            for i in 0..400 {
                let stamp = i as f64 * period + jitter[i % jitter.len()];
                let stamp = stamp.max(prev_raw + 0.001);
                let out = clock.at(stamp);
                if i > 40 {
                    raw_err += ((stamp - prev_raw) - period).abs();
                    filtered_err += ((out - prev_filtered) - period).abs();
                }
                if i > 0 {
                    assert!(out >= prev_filtered, "FrameClock must stay monotonic");
                }
                assert!((out - stamp).abs() <= 2.5, "phase drift exceeded bound");
                prev_raw = stamp;
                prev_filtered = out;
            }
            assert!(
                filtered_err < raw_err * 0.55,
                "{hz}Hz jitter smoothing insufficient: filtered={filtered_err:.3} raw={raw_err:.3}"
            );
        }

        // Duplicate timestamps, missed VBlanks, and long stalls jump immediately without replay.
        let mut clock = FrameClock::new();
        for stamp in [0.0, 16.0, 32.0, 32.0, 64.0, 80.0, 96.0, 4000.0, 4008.0, 4016.0] {
            assert_eq!(clock.at(stamp), stamp);
        }

        // Backpressure retry delay keeps focused VSync, high-refresh caps, and VSync-OFF unlimited
        // responsive without artificial 4-6 ms ceilings while keeping unfocused throttling intact.
        assert_eq!(
            compute_backpressure_retry_delay(None, true, true, true),
            Duration::from_millis(1)
        );
        assert_eq!(
            compute_backpressure_retry_delay(None, false, true, false),
            Duration::from_micros(300)
        );
        assert_eq!(
            compute_backpressure_retry_delay(Some(Duration::from_millis(16)), true, true, true),
            Duration::from_millis(2)
        );
        assert_eq!(
            compute_backpressure_retry_delay(Some(Duration::from_millis(6)), false, true, false),
            Duration::from_micros(1500)
        );
        assert_eq!(
            compute_backpressure_retry_delay(Some(Duration::from_millis(1)), false, true, false),
            Duration::from_micros(400)
        );
        assert_eq!(
            compute_backpressure_retry_delay(Some(Duration::from_millis(33)), true, false, false),
            Duration::from_millis(16)
        );
    }

    #[test]
    fn stage_pointer_preserves_click_on_moving_actor_when_release_falls_through_to_floor() {
        let mk_atom = |id: u64, rank: u8| AtomRow {
            id,
            x: 10,
            y: 10,
            rank,
            name: format!("a{id}").into(),
            app: Arc::new(App::default()),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        };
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
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
            sight_turf_opaque: None,
            sight_flags: 0,
            cx: 10,
            cy: 10,
            cz: Some(1),
            rx: 7,
            ry: 7,
            wt: Some(100.0),
            tl: 0.5,
            pipeline: true,
            atoms: vec![mk_atom(10, 0), mk_atom(500, 2), mk_atom(501, 2)],
            screen: Vec::new(),
        };
        let mk_hit = |id: u64, screen: bool| crate::scene::HitResult {
            id,
            ix: 15,
            iy: 15,
            vx: None,
            vy: None,
            screen,
            plane: if screen { 20 } else { 0 },
            layer: 4.0,
        };

        assert!(StagePointerState::is_world_actor_hit(&mk_hit(500, false), Some(&view)));
        assert!(!StagePointerState::is_world_actor_hit(&mk_hit(10, false), Some(&view)));
        assert!(!StagePointerState::is_world_actor_hit(&mk_hit(500, true), Some(&view)));

        let press_actor = |ptr: &mut StagePointerState, dragging: bool, is_actor: bool| {
            ptr.active_button = Some(ActiveStageButton {
                button_num: 0,
                button_name: "left",
                track_buttons: false,
                start_x: 100.0,
                start_y: 100.0,
                start_logical: [50.0, 50.0],
                press_started_ms: 0.0,
                dragging,
                last_drag_ms: f64::NEG_INFINITY,
                last_target: (500, 14, 18, "8:14,8:18".into()),
                down_hit_is_actor: is_actor,
                down_target: (500, 14, 18, "8:14,8:18".into()),
            });
        };

        // 1. Moving mob glided off cursor between down/up -> release hits floor turf (10),
        //    but Click preserves the pressed mob (500) while MouseUp still fires cleanly.
        let mut ptr = StagePointerState::default();
        press_actor(&mut ptr, false, true);
        let turf_hit = mk_hit(10, false);
        let preserved = ptr.resolve_preserved_actor_click(0, 102.0, 101.0, Some(&turf_hit), Some(&view));
        assert_eq!(preserved, Some((500, 14, 18, "8:14,8:18".into())));
        let mut actions = Vec::new();
        ptr.finish_button_up_with_click_override(
            0,
            10,
            16,
            16,
            false,
            false,
            false,
            "8:16,8:16".into(),
            preserved,
            150.0,
            &mut actions,
        );
        assert!(matches!(
            actions.as_slice(),
            [
                WorkspaceAction::SendPacket(ClientPacket::MouseUp { id: 10, button: "left", .. }),
                WorkspaceAction::SendPacket(ClientPacket::Click { id: 500, ix: 14, iy: 18, double: false, .. }),
            ]
        ));

        // 2. Empty-space fall-through (`up_hit == None`) also preserves pressed actor.
        press_actor(&mut ptr, false, true);
        assert_eq!(
            ptr.resolve_preserved_actor_click(0, 100.0, 100.0, None, Some(&view)),
            Some((500, 14, 18, "8:14,8:18".into()))
        );

        // 3. Guardrails: never override drags, large cursor moves, HUD buttons, different actors,
        //    non-actor down presses, or actors no longer present in `current_view.atoms`.
        press_actor(&mut ptr, true, true);
        assert_eq!(ptr.resolve_preserved_actor_click(0, 100.0, 100.0, Some(&turf_hit), Some(&view)), None);

        press_actor(&mut ptr, false, true);
        assert_eq!(ptr.resolve_preserved_actor_click(0, 112.0, 100.0, Some(&turf_hit), Some(&view)), None);

        let hud_hit = mk_hit(999, true);
        assert_eq!(ptr.resolve_preserved_actor_click(0, 100.0, 100.0, Some(&hud_hit), Some(&view)), None);

        let other_mob_hit = mk_hit(501, false);
        assert_eq!(ptr.resolve_preserved_actor_click(0, 100.0, 100.0, Some(&other_mob_hit), Some(&view)), None);

        press_actor(&mut ptr, false, false);
        assert_eq!(ptr.resolve_preserved_actor_click(0, 100.0, 100.0, Some(&turf_hit), Some(&view)), None);

        let mut gone_view = view.clone();
        gone_view.atoms.retain(|a| a.id != 500);
        press_actor(&mut ptr, false, true);
        assert_eq!(ptr.resolve_preserved_actor_click(0, 100.0, 100.0, Some(&turf_hit), Some(&gone_view)), None);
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
                defines: Vec::new(),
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

        let replay_args = build_replay_window_args(
            "/tmp/clip-1.dmrec",
            Some("https://spacestation14cn.com/play/"),
            &LaunchOptions::default(),
        );
        assert_eq!(
            replay_args,
            vec![
                "--game-window",
                "--replay",
                "/tmp/clip-1.dmrec",
                "--replay-assets",
                "https://spacestation14cn.com/play/",
            ]
        );
        let CliCommand::Run(parsed) =
            LaunchOptions::parse_args(&replay_args).expect("parse replay args")
        else {
            panic!("expected Run");
        };
        assert!(parsed.is_game_window_mode());
        assert_eq!(parsed.initial_replay.as_deref(), Some("/tmp/clip-1.dmrec"));
        assert_eq!(
            parsed.initial_replay_assets.as_deref(),
            Some("https://spacestation14cn.com/play/")
        );

        let CliCommand::Run(positional) =
            LaunchOptions::parse_args(["/tmp/local-clip.dmrec"]).expect("parse positional dmrec")
        else {
            panic!("expected Run");
        };
        assert!(positional.is_game_window_mode());
        assert_eq!(
            positional.initial_replay.as_deref(),
            Some("/tmp/local-clip.dmrec")
        );
    }

    #[test]
    fn swapchain_resize_debouncer_batches_live_resize_and_settles_once() {
        let mut deb = SwapchainResizeDebouncer::new();
        let t0 = Instant::now();
        // Continuous live resize events every 16 ms must NOT trigger swapchain reconfigure mid-drag.
        for step in 1..=6u32 {
            let now = t0 + Duration::from_millis(u64::from(step) * 16);
            deb.request((1000, 800), (1000 + step * 40, 800 + step * 20), now);
            assert!(deb.is_pending());
            assert_eq!(deb.take_ready((1000, 800), now), None);
        }
        let last_event = t0 + Duration::from_millis(96);
        // Before settle window expires -> still pending.
        assert_eq!(
            deb.take_ready((1000, 800), last_event + Duration::from_millis(50)),
            None
        );
        assert!(deb.remaining(last_event + Duration::from_millis(50)).unwrap() > Duration::ZERO);
        // After settle window expires -> commits ONE reconfigure with the latest size.
        assert_eq!(
            deb.take_ready((1000, 800), last_event + SWAPCHAIN_RESIZE_SETTLE),
            Some((1240, 920))
        );
        assert!(!deb.is_pending());
        // Returning back to current swapchain size clears pending without reconfiguring.
        deb.request((1240, 920), (1400, 1000), last_event + Duration::from_millis(200));
        assert!(deb.is_pending());
        deb.request((1240, 920), (1240, 920), last_event + Duration::from_millis(210));
        assert!(!deb.is_pending());
    }

    #[test]
    fn scale_stage_rect_for_swapchain_preserves_alignment_during_dcomp_stretch() {
        // Identity when swapchain matches window size.
        assert_eq!(
            scale_stage_rect_for_swapchain([0, 45, 2000, 1500], (2560, 1545), (2560, 1545)),
            [0, 45, 2000, 1500]
        );
        // Window grew 2x horizontally while swapchain is still 1000x1000 -> stage maps to 0..500.
        assert_eq!(
            scale_stage_rect_for_swapchain([0, 100, 1000, 900], (2000, 1000), (1000, 1000)),
            [0, 100, 500, 900]
        );
        // Window shrank to half width while swapchain is still 2000x1000 -> clamped cleanly.
        let r = scale_stage_rect_for_swapchain([0, 50, 800, 950], (1000, 1000), (2000, 1000));
        assert_eq!(r, [0, 50, 1600, 950]);
    }

    #[test]
    fn unresolved_map_key_guard_ignores_bare_ime_sentinels_and_maps_physical_codes() {
        assert!(is_unresolved_map_key(""));
        assert!(is_unresolved_map_key("   "));
        assert!(is_unresolved_map_key("Process"));
        assert!(is_unresolved_map_key("Unidentified"));
        assert!(is_unresolved_map_key("Dead"));
        assert!(!is_unresolved_map_key("W"));
        assert!(!is_unresolved_map_key("Shift"));
        assert!(!is_unresolved_map_key("Ctrl"));

        let w = normalize_byond_key_name("Process", Some("KeyW"));
        assert_eq!(w, "W");
        assert!(!is_unresolved_map_key(&w));

        let shift = normalize_byond_key_name("Process", Some("ShiftLeft"));
        assert_eq!(shift, "Shift");
        assert!(!is_unresolved_map_key(&shift));

        let bare = normalize_byond_key_name("Process", Some(""));
        assert!(is_unresolved_map_key(&bare));
    }

    #[test]
    fn stage_focus_triggers_ime_switch_restore_and_blur_releases_keys() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let mut app = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        })
        .expect("init app");
        app.screen = AppScreen::Workspace;
        let ws_url = app.start_ui_bridge_if_needed().expect("bridge").ws_url();

        // Press a key so workspace holds an active key, then verify StageFocus(true) preserves it
        // and queues SwitchAlphanumeric while StageFocus(false, restoreIme=false) clears only
        // SwitchAlphanumeric and StageFocus(false, restoreIme=true) queues RestoreSaved.
        let mut acts = Vec::new();
        app.workspace
            .handle_key_down("W", false, false, false, 10.0, &mut acts);
        assert_eq!(app.pending_ime_action, None);

        let rt = app.rt.handle().clone();
        rt.block_on(async {
            let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
            ws.send(Message::Text(
                r#"{"t":"stage_focus","focused":true}"#.into(),
            ))
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(30)).await;
            app.drain_ui_bridge_events(None, 20.0, 0.02, 0.2);
            assert_eq!(
                app.pending_ime_action,
                Some(PendingImeAction::SwitchAlphanumeric),
                "StageFocus(true) must queue Windows IME alphanumeric switch"
            );
            // Key W must still be held (releasing all keys should emit a release action).
            let mut probe = Vec::new();
            app.workspace.handle_key_up("W", &mut probe);
            // Re-hold W before testing StageFocus(false) without restoreIme.
            app.workspace
                .handle_key_down("W", false, false, false, 30.0, &mut probe);

            ws.send(Message::Text(
                r#"{"t":"stage_focus","focused":false}"#.into(),
            ))
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(30)).await;
            app.drain_ui_bridge_events(None, 40.0, 0.04, 0.4);
            assert_eq!(
                app.pending_ime_action, None,
                "StageFocus(false, restoreIme=false) must clear pending SwitchAlphanumeric"
            );
            // After StageFocus(false), releasing W again emits no extra release packet.
            let mut after_blur = Vec::new();
            app.workspace.handle_key_up("W", &mut after_blur);
            assert!(
                after_blur.is_empty(),
                "StageFocus(false) should have already released held keys"
            );

            // Re-hold W and focus a text input / TGUI iframe (`restoreIme: true`):
            // must queue RestoreSaved AND still release held map keys.
            app.workspace
                .handle_key_down("W", false, false, false, 50.0, &mut probe);
            ws.send(Message::Text(
                r#"{"t":"stage_focus","focused":false,"restoreIme":true}"#.into(),
            ))
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(30)).await;
            app.drain_ui_bridge_events(None, 60.0, 0.06, 0.6);
            assert_eq!(
                app.pending_ime_action,
                Some(PendingImeAction::RestoreSaved),
                "StageFocus(false, restoreIme=true) must queue RestoreSaved"
            );
            let mut after_restore = Vec::new();
            app.workspace.handle_key_up("W", &mut after_restore);
            assert!(
                after_restore.is_empty(),
                "StageFocus(false, restoreIme=true) must also release held keys"
            );

            // A subsequent non-restoring StageFocus(false) before flush must NOT wipe RestoreSaved.
            ws.send(Message::Text(
                r#"{"t":"stage_focus","focused":false}"#.into(),
            ))
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(30)).await;
            app.drain_ui_bridge_events(None, 70.0, 0.07, 0.7);
            assert_eq!(
                app.pending_ime_action,
                Some(PendingImeAction::RestoreSaved),
                "StageFocus(false, restoreIme=false) must not clobber pending RestoreSaved"
            );

            let _ = ws.close(None).await;
        });
        if let Some(bridge) = app.ui_bridge.take() {
            bridge.shutdown();
        }
    }


    #[test]
    fn stage_pointer_suppresses_hover_while_actively_dragging() {
        let mut app = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        })
        .expect("init app");
        app.screen = AppScreen::Workspace;
        app.stage_rect = Some(StageRectInfo {
            x: 0.0,
            y: 0.0,
            w: 480.0,
            h: 480.0,
            dpr: 1.0,
            vw: 480.0,
            vh: 480.0,
            phys_x: 0,
            phys_y: 0,
            phys_w: 480,
            phys_h: 480,
        });
        let mk_hud = |id: u64, screen_loc: &str| crate::protocol::ScreenObjRow {
            id,
            screen_loc: screen_loc.into(),
            name: format!("btn{id}").into(),
            app: Arc::new(App {
                m: Some(2),
                ..Default::default()
            }),
        };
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
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
            sight_turf_opaque: None,
            sight_flags: 0,
            cx: 8,
            cy: 8,
            cz: Some(1),
            rx: 7,
            ry: 7,
            wt: Some(10.0),
            tl: 1.0,
            pipeline: true,
            atoms: Vec::new(),
            screen: vec![mk_hud(101, "1,1"), mk_hud(102, "2,1")],
        };
        app.camera.on_view(&view, 0.0);
        app.current_view = Some(Arc::new(view));
        app.view_rev = 1;
        let vcfg = ViewportConfig::default();
        let anim = crate::scene::AnimationState::default();
        let mut actions = Vec::new();

        // 1. Hover btn101 (tile 1,1 -> CSS x=16, y=464) -> emits MouseEntered(101).
        app.handle_stage_pointer_with_anim(
            vcfg, &anim, "move", 16.0, 464.0, 0, 0, 0.0, 0.0, false, false, false, 100.0, 0.1, 1.0,
            &mut actions,
        );
        assert!(actions.iter().any(|a| matches!(
            a,
            WorkspaceAction::SendPacket(ClientPacket::MouseEntered { id: 101, .. })
        )));
        actions.clear();

        // 2. Press down on btn101 and drag across to btn102 (tile 2,1 -> CSS x=48, y=464).
        app.handle_stage_pointer_with_anim(
            vcfg, &anim, "down", 16.0, 464.0, 0, 1, 0.0, 0.0, false, false, false, 120.0, 0.12, 1.2,
            &mut actions,
        );
        actions.clear();
        app.handle_stage_pointer_with_anim(
            vcfg, &anim, "move", 48.0, 464.0, 0, 1, 0.0, 0.0, false, false, false, 150.0, 0.15, 1.5,
            &mut actions,
        );
        assert!(
            actions.iter().any(|a| matches!(
                a,
                WorkspaceAction::SendPacket(ClientPacket::MouseDrag { id: 102, .. })
            )),
            "dragging onto btn102 must emit MouseDrag(102), got {actions:?}"
        );
        assert!(
            !actions.iter().any(|a| matches!(
                a,
                WorkspaceAction::SendPacket(
                    ClientPacket::MouseEntered { .. }
                        | ClientPacket::MouseExited { .. }
                        | ClientPacket::MouseMove { .. }
                )
            )),
            "hover packets must be suppressed while actively dragging, got {actions:?}"
        );
    }

    #[test]
    fn stage_pointer_focus_loss_and_stale_buttons_self_heal_without_wedging_clicks() {
        let mut app = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        })
        .expect("init app");
        app.screen = AppScreen::Workspace;
        app.stage_pointer.popup_menus_enabled = false;
        app.stage_rect = Some(StageRectInfo {
            x: 0.0,
            y: 0.0,
            w: 480.0,
            h: 480.0,
            dpr: 1.0,
            vw: 480.0,
            vh: 480.0,
            phys_x: 0,
            phys_y: 0,
            phys_w: 480,
            phys_h: 480,
        });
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
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
            sight_turf_opaque: None,
            sight_flags: 0,
            cx: 8,
            cy: 8,
            cz: Some(1),
            rx: 7,
            ry: 7,
            wt: Some(10.0),
            tl: 1.0,
            pipeline: true,
            atoms: Vec::new(),
            screen: vec![crate::protocol::ScreenObjRow {
                id: 101,
                screen_loc: "1,1".into(),
                name: "btn101".into(),
                app: Arc::new(App {
                    m: Some(2),
                    ..Default::default()
                }),
            }],
        };
        app.camera.on_view(&view, 0.0);
        app.current_view = Some(Arc::new(view));
        app.view_rev = 1;
        let vcfg = ViewportConfig::default();
        let anim = crate::scene::AnimationState::default();
        let mut actions = Vec::new();

        // 1. Focus loss cancels active button, clears drag_ghost/popup_press/pointer_mods,
        //    emits MouseUp, and allows subsequent left-clicks.
        app.handle_stage_pointer_with_anim(
            vcfg, &anim, "down", 16.0, 464.0, 2, 2, 0.0, 0.0, false, false, false, 100.0, 0.1, 1.0,
            &mut actions,
        );
        app.stage_pointer.popup_press = true;
        app.pointer_mods.right_button = true;
        assert!(app.stage_pointer.active_button.is_some());
        actions.clear();

        app.release_input_on_focus_loss(&mut actions);
        assert!(app.stage_pointer.active_button.is_none());
        assert!(app.stage_pointer.drag_ghost.is_none());
        assert!(!app.stage_pointer.popup_press);
        assert!(!app.pointer_mods.right_button);
        assert!(matches!(
            actions.as_slice(),
            [WorkspaceAction::SendPacket(ClientPacket::MouseUp {
                id: 0,
                button: "right",
                ..
            })]
        ));

        // Subsequent left-click succeeds normally.
        actions.clear();
        app.handle_stage_pointer_with_anim(
            vcfg, &anim, "down", 16.0, 464.0, 0, 1, 0.0, 0.0, false, false, false, 200.0, 0.2, 2.0,
            &mut actions,
        );
        app.handle_stage_pointer_with_anim(
            vcfg, &anim, "up", 16.0, 464.0, 0, 0, 0.0, 0.0, false, false, false, 220.0, 0.22, 2.2,
            &mut actions,
        );
        assert!(actions.iter().any(|a| matches!(
            a,
            WorkspaceAction::SendPacket(ClientPacket::Click {
                id: 101,
                button: "left",
                double: false,
                ..
            })
        )));

        // 2. Missed RMB release: next LMB "down" with buttons=1 (RMB bit 2 unset) self-heals
        //    instead of swallowing clicks forever.
        actions.clear();
        app.handle_stage_pointer_with_anim(
            vcfg, &anim, "down", 16.0, 464.0, 2, 2, 0.0, 0.0, false, false, false, 300.0, 0.3, 3.0,
            &mut actions,
        );
        actions.clear();
        // Genuine chorded press (RMB bit 2 still set in buttons=3) MUST stay ignored.
        app.handle_stage_pointer_with_anim(
            vcfg, &anim, "down", 16.0, 464.0, 0, 3, 0.0, 0.0, false, false, false, 320.0, 0.32, 3.2,
            &mut actions,
        );
        assert!(actions.is_empty(), "chorded press while RMB held must be ignored");
        assert_eq!(app.stage_pointer.active_button.as_ref().map(|a| a.button_num), Some(2));

        // Now RMB was released outside view (buttons=1 only has LMB bit set): LMB must self-heal.
        app.handle_stage_pointer_with_anim(
            vcfg, &anim, "down", 16.0, 464.0, 0, 1, 0.0, 0.0, false, false, false, 350.0, 0.35, 3.5,
            &mut actions,
        );
        assert!(matches!(
            actions.as_slice(),
            [
                WorkspaceAction::SendPacket(ClientPacket::MouseUp { button: "right", .. }),
                WorkspaceAction::SendPacket(ClientPacket::MouseDown { id: 101, button: "left", .. }),
            ]
        ));
        actions.clear();
        app.handle_stage_pointer_with_anim(
            vcfg, &anim, "up", 16.0, 464.0, 0, 0, 0.0, 0.0, false, false, false, 370.0, 0.37, 3.7,
            &mut actions,
        );
        assert!(actions.iter().any(|a| matches!(
            a,
            WorkspaceAction::SendPacket(ClientPacket::Click {
                id: 101,
                button: "left",
                double: false,
                ..
            })
        )));

        // 3. Stale active_button with track_buttons=true self-heals on "move" when buttons=0.
        actions.clear();
        app.handle_stage_pointer_with_anim(
            vcfg, &anim, "down", 16.0, 464.0, 1, 4, 0.0, 0.0, false, false, false, 500.0, 0.5, 5.0,
            &mut actions,
        );
        assert_eq!(app.stage_pointer.active_button.as_ref().map(|a| a.button_num), Some(1));
        actions.clear();
        app.handle_stage_pointer_with_anim(
            vcfg, &anim, "move", 20.0, 464.0, 0, 0, 0.0, 0.0, false, false, false, 550.0, 0.55, 5.5,
            &mut actions,
        );
        assert!(app.stage_pointer.active_button.is_none());
        assert!(actions.iter().any(|a| matches!(
            a,
            WorkspaceAction::SendPacket(ClientPacket::MouseUp {
                id: 0,
                button: "middle",
                ..
            })
        )));
    }

    #[test]
    fn shell_ready_rehydrates_live_workspace_session_after_webview_recovery() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;

        let mut app = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        })
        .expect("init app");
        app.screen = AppScreen::Workspace;
        app.active_endpoint = Some(ServerEndpoint {
            http_base: "http://127.0.0.1:8390/".to_string(),
            ws_base: "ws://127.0.0.1:8390/".to_string(),
            ws_port_override: None,
            display_host: "127.0.0.1:8390".to_string(),
            secure: false,
        });
        app.workspace.server_title = "Station 13".to_string();
        app.workspace.connected = true;
        app.cache_scope = Some("11111111-2222-3333-4444-555555555555".to_string());
        app.last_view_meta = Some((480, 480));
        app.last_skin_packet = Some(serde_json::json!({
            "windows": { "mainwindow": { "elems": [] } }
        }));
        app.shell_rehydrate_needed = true;

        let ws_url = app.start_ui_bridge_if_needed().expect("bridge").ws_url();
        // Discard messages buffered at bridge startup so we strictly test ShellReady re-hydration.
        let rt = app.rt.handle().clone();
        rt.block_on(async {
            let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
            ws.send(Message::Text(r#"{"t":"shell_ready"}"#.into()))
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(30)).await;
            app.drain_ui_bridge_events(None, 50.0, 0.05, 0.5);
            assert!(!app.shell_rehydrate_needed);
            assert_eq!(app.shell_ready_count, 1);

            let mut tags = Vec::new();
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                match tokio::time::timeout(Duration::from_millis(80), ws.next()).await {
                    Ok(Some(Ok(Message::Text(txt)))) => {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                            if let Some(t) = v.get("t").and_then(|x| x.as_str()) {
                                tags.push(t.to_string());
                            }
                        }
                    }
                    _ => break,
                }
            }
            for expected in [
                "native_mode",
                "native_init",
                "cache_scope",
                "native_session_connected",
                "skin",
                "view_meta",
            ] {
                assert!(
                    tags.iter().any(|t| t == expected),
                    "expected recovered ShellReady to re-send '{expected}', saw {tags:?}"
                );
            }
            let _ = ws.close(None).await;
        });
        if let Some(bridge) = app.ui_bridge.take() {
            bridge.shutdown();
        }
    }

    #[test]
    fn initial_shell_ready_replays_skin_without_reload_and_avoids_duplicate_when_flushed() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;

        // 1. First ShellReady (`shell_ready_count == 0`, `shell_rehydrate_needed == false`):
        //    when `last_skin_packet` is present and has not yet been flushed over the current WS,
        //    ShellReady MUST still replay `{"t":"skin", ...}` so MeasureText has `skinStyle`.
        let mut app = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        })
        .expect("init app");
        app.screen = AppScreen::Workspace;
        app.active_endpoint = Some(ServerEndpoint {
            http_base: "http://127.0.0.1:8390/".to_string(),
            ws_base: "ws://127.0.0.1:8390/".to_string(),
            ws_port_override: None,
            display_host: "127.0.0.1:8390".to_string(),
            secure: false,
        });
        app.workspace.server_title = "Station 13".to_string();
        app.workspace.connected = true;
        app.last_skin_packet = Some(serde_json::json!({
            "windows": { "mainwindow": { "elems": [] } }
        }));
        assert_eq!(app.shell_ready_count, 0);
        assert!(!app.shell_rehydrate_needed);

        let ws_url = app.start_ui_bridge_if_needed().expect("bridge").ws_url();
        let rt = app.rt.handle().clone();
        rt.block_on(async {
            let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
            ws.send(Message::Text(r#"{"t":"shell_ready"}"#.into()))
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(30)).await;
            app.drain_ui_bridge_events(None, 50.0, 0.05, 0.5);
            assert_eq!(app.shell_ready_count, 1);

            let mut skin_count = 0usize;
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                match tokio::time::timeout(Duration::from_millis(80), ws.next()).await {
                    Ok(Some(Ok(Message::Text(txt)))) => {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                            if v.get("t").and_then(|x| x.as_str()) == Some("skin") {
                                skin_count += 1;
                            }
                        }
                    }
                    _ => break,
                }
            }
            assert_eq!(
                skin_count, 1,
                "initial ShellReady must replay last_skin_packet once when not already delivered"
            );
            let _ = ws.close(None).await;
        });
        if let Some(bridge) = app.ui_bridge.take() {
            bridge.shutdown();
        }

        // 2. When `skin` was already buffered and flushed on initial `shell_ready`,
        //    ShellReady must NOT send a redundant duplicate `skin` packet.
        let mut app2 = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        })
        .expect("init app2");
        app2.screen = AppScreen::Workspace;
        app2.active_endpoint = Some(ServerEndpoint {
            http_base: "http://127.0.0.1:8390/".to_string(),
            ws_base: "ws://127.0.0.1:8390/".to_string(),
            ws_port_override: None,
            display_host: "127.0.0.1:8390".to_string(),
            secure: false,
        });
        let skin_val = serde_json::json!({
            "windows": { "mainwindow": { "elems": [] } }
        });
        app2.last_skin_packet = Some(skin_val.clone());
        let ws_url2 = {
            let bridge = app2.start_ui_bridge_if_needed().expect("bridge2");
            bridge.send_server_packet(&serde_json::json!({
                "t": "skin",
                "skin": skin_val,
            }));
            bridge.ws_url()
        };
        let rt2 = app2.rt.handle().clone();
        rt2.block_on(async {
            let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url2).await.unwrap();
            ws.send(Message::Text(r#"{"t":"shell_ready"}"#.into()))
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(30)).await;
            app2.drain_ui_bridge_events(None, 50.0, 0.05, 0.5);

            let mut skin_count = 0usize;
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                match tokio::time::timeout(Duration::from_millis(80), ws.next()).await {
                    Ok(Some(Ok(Message::Text(txt)))) => {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                            if v.get("t").and_then(|x| x.as_str()) == Some("skin") {
                                skin_count += 1;
                            }
                        }
                    }
                    _ => break,
                }
            }
            assert_eq!(
                skin_count, 1,
                "buffered skin flushed on initial shell_ready should not be duplicated"
            );
            let _ = ws.close(None).await;
        });
        if let Some(bridge) = app2.ui_bridge.take() {
            bridge.shutdown();
        }
    }

    #[test]
    fn shell_ready_replays_docked_browseroutput_after_recovery_and_resets_on_round_reset() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;

        let mut app = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        })
        .expect("init app");
        app.screen = AppScreen::Workspace;
        app.active_endpoint = Some(ServerEndpoint {
            http_base: "http://127.0.0.1:8390/".to_string(),
            ws_base: "ws://127.0.0.1:8390/".to_string(),
            ws_port_override: None,
            display_host: "127.0.0.1:8390".to_string(),
            secure: false,
        });
        app.workspace.server_title = "Station 13".to_string();
        app.workspace.connected = true;
        app.cache_scope = Some("11111111-2222-3333-4444-555555555555".to_string());
        app.last_skin_packet = Some(serde_json::json!({
            "windows": { "mainwindow": { "elems": [] } }
        }));
        app.last_docked_browse.insert(
            "browseroutput".to_string(),
            (
                "window=outputwindow.browseroutput".to_string(),
                "<link rel=\"stylesheet\" href=\"tgui-panel.bundle.css\">".to_string(),
            ),
        );
        app.last_docked_browse.insert(
            "statbrowser".to_string(),
            (
                "window=statwindow.statbrowser".to_string(),
                "<div>stat</div>".to_string(),
            ),
        );
        app.shell_rehydrate_needed = true;

        let ws_url = app.start_ui_bridge_if_needed().expect("bridge").ws_url();
        let rt = app.rt.handle().clone();
        rt.block_on(async {
            let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
            ws.send(Message::Text(r#"{"t":"shell_ready"}"#.into()))
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(30)).await;
            app.drain_ui_bridge_events(None, 50.0, 0.05, 0.5);

            let mut frames = Vec::new();
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                match tokio::time::timeout(Duration::from_millis(80), ws.next()).await {
                    Ok(Some(Ok(Message::Text(txt)))) => {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                            frames.push(v);
                        }
                    }
                    _ => break,
                }
            }

            let idx_scope = frames
                .iter()
                .position(|v| v["t"].as_str() == Some("cache_scope"))
                .expect("cache_scope replayed");
            let idx_skin = frames
                .iter()
                .position(|v| v["t"].as_str() == Some("skin"))
                .expect("skin replayed");
            let idx_chat = frames
                .iter()
                .position(|v| {
                    v["t"].as_str() == Some("browse")
                        && v["options"]
                            .as_str()
                            .is_some_and(|o| o.contains("browseroutput"))
                })
                .expect("browseroutput browse replayed");
            let idx_stat = frames
                .iter()
                .position(|v| {
                    v["t"].as_str() == Some("browse")
                        && v["options"]
                            .as_str()
                            .is_some_and(|o| o.contains("statbrowser"))
                })
                .expect("statbrowser browse replayed");

            assert!(
                idx_scope < idx_skin && idx_skin < idx_chat && idx_chat < idx_stat,
                "expected cache_scope -> skin -> browseroutput -> statbrowser order, got {frames:?}"
            );
            let _ = ws.close(None).await;
        });

        app.reset_round_state();
        assert!(
            app.last_docked_browse.is_empty(),
            "reset_round_state must clear cached docked browse documents"
        );
        if let Some(bridge) = app.ui_bridge.take() {
            bridge.shutdown();
        }
    }


    #[test]
    fn launcher_idle_interval_parks_at_250ms_focused_and_500ms_background() {
        assert_eq!(
            compute_launcher_idle_interval(true, false, false),
            Duration::from_millis(250)
        );
        assert_eq!(
            compute_launcher_idle_interval(false, false, false),
            Duration::from_millis(500)
        );
        assert_eq!(
            compute_launcher_idle_interval(true, true, false),
            Duration::from_millis(500)
        );
        assert_eq!(
            compute_launcher_idle_interval(false, false, true),
            Duration::from_millis(60)
        );
    }

    #[test]
    fn headless_fps_cli_parsing_and_frame_pacing_interval() {
        // 1. Default (`--headless-gpu` without `--headless-fps` or `--benchmark-frames`): 30 FPS.
        let CliCommand::Run(default_opts) =
            LaunchOptions::parse_args(["--headless-gpu", "--agent-api", "19399"])
                .expect("parse default headless args")
        else {
            panic!("expected Run");
        };
        assert_eq!(default_opts.headless_fps, None);
        assert_eq!(default_opts.effective_headless_fps(), DEFAULT_HEADLESS_FPS);
        assert_eq!(default_opts.effective_headless_fps(), 30);
        let default_interval = default_opts
            .headless_frame_interval()
            .expect("default headless mode must be paced at 30 FPS");
        let default_ms = default_interval.as_secs_f64() * 1000.0;
        assert!(
            (default_ms - (1000.0 / 30.0)).abs() < 0.01,
            "expected ~33.33ms interval for 30 FPS, got {default_ms:.3}ms"
        );

        // 2. Explicit `--headless-fps 20` (and `--headless-fps=20`): 50 ms frame budget.
        let CliCommand::Run(fps20_opts) = LaunchOptions::parse_args([
            "--headless-gpu",
            "--agent-api",
            "19399",
            "--headless-fps",
            "20",
        ])
        .expect("parse --headless-fps 20") else {
            panic!("expected Run");
        };
        assert_eq!(fps20_opts.headless_fps, Some(20));
        assert_eq!(fps20_opts.effective_headless_fps(), 20);
        assert_eq!(
            fps20_opts.headless_frame_interval(),
            Some(Duration::from_millis(50))
        );

        let CliCommand::Run(fps20_eq) =
            LaunchOptions::parse_args(["--headless-gpu", "--headless-fps=20"])
                .expect("parse --headless-fps=20")
        else {
            panic!("expected Run");
        };
        assert_eq!(fps20_eq.headless_fps, Some(20));
        assert_eq!(
            fps20_eq.headless_frame_interval(),
            Some(Duration::from_millis(50))
        );

        // 3. Explicit `--headless-fps 0`: uncapped (`None` interval).
        let CliCommand::Run(uncapped_opts) = LaunchOptions::parse_args([
            "--headless-gpu",
            "--agent-api",
            "19399",
            "--headless-fps",
            "0",
        ])
        .expect("parse --headless-fps 0") else {
            panic!("expected Run");
        };
        assert_eq!(uncapped_opts.headless_fps, Some(0));
        assert_eq!(uncapped_opts.effective_headless_fps(), 0);
        assert_eq!(uncapped_opts.headless_frame_interval(), None);

        // 4. Benchmark mode (`--benchmark-frames`) ALWAYS stays uncapped!
        let CliCommand::Run(bench_opts) = LaunchOptions::parse_args([
            "--headless-gpu",
            "--benchmark-frames",
            "60",
            "--headless-fps",
            "30",
        ])
        .expect("parse benchmark args") else {
            panic!("expected Run");
        };
        assert_eq!(bench_opts.effective_headless_fps(), 0);
        assert_eq!(bench_opts.headless_frame_interval(), None);
        assert_eq!(compute_headless_frame_interval(None, true), None);
        assert_eq!(compute_headless_frame_interval(Some(20), true), None);

        // 5. Invalid values error cleanly.
        assert!(LaunchOptions::parse_args(["--headless-fps", "-5"]).is_err());
        assert!(LaunchOptions::parse_args(["--headless-fps", "abc"]).is_err());
        assert!(LaunchOptions::parse_args(["--headless-fps"]).is_err());

        // 6. Phase-locked deadline advancement: fast frame stays on grid, slow frame does not burst.
        let t0 = Instant::now();
        let budget = Duration::from_secs_f64(1.0 / 30.0);
        let due1 = t0 + budget;
        // Fast frame: started at due1, took 2 ms -> next due stays phase-locked at due1 + budget.
        let next_fast = advance_headless_frame_deadline(
            due1,
            due1,
            due1 + Duration::from_millis(2),
            budget,
        );
        assert_eq!(next_fast, due1 + budget);

        // Slow frame: started at due1, took 40 ms (> budget) -> next due is now_after (0 sleep, no catch-up burst).
        let slow_end = due1 + Duration::from_millis(40);
        let next_slow = advance_headless_frame_deadline(due1, due1, slow_end, budget);
        assert_eq!(next_slow, slow_end);

        // Late start after blocking HTTP work: started 100 ms late, took 1 ms -> paced 1 budget from frame_start.
        let late_start = due1 + Duration::from_millis(100);
        let late_end = late_start + Duration::from_millis(1);
        let next_late = advance_headless_frame_deadline(due1, late_start, late_end, budget);
        assert_eq!(next_late, late_start + budget);
    }

    #[test]
    fn f3_map_key_forwards_output_macro_to_ui_bridge_with_single_true_and_to_webview_fallback() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;

        let payload = "%7b%22type%22%3a%22open%22%2c%22payload%22%3a%7b%22channel%22%3a%22Admin%22%7d%7d";

        // 1. Unified Native WebView Shell path (`ui_bridge` active):
        //    F3 `MapKey` -> `workspace.handle_key_down("F3")` -> `drain_macro_outputs()` ->
        //    `{"t":"output","control":"tgui_say.browser:update","text":payload,"single":true}`.
        let mut app = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        })
        .expect("init app");
        app.screen = AppScreen::Workspace;
        app.workspace.handle_winset(
            "default-[0x1234]",
            &format!("parent=default;name=F3;command=.output tgui_say.browser:update {payload}"),
        );
        let ws_url = app.start_ui_bridge_if_needed().expect("bridge").ws_url();

        let rt = app.rt.handle().clone();
        rt.block_on(async {
            let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
            ws.send(Message::Text(r#"{"t":"shell_ready"}"#.into()))
                .await
                .unwrap();
            ws.send(Message::Text(
                r#"{"t":"map_key","kind":"down","code":"F3","key":"F3","shift":false,"ctrl":false,"alt":false,"repeat":false}"#
                    .into(),
            ))
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(30)).await;
            app.drain_ui_bridge_events(None, 50.0, 0.05, 0.5);

            let mut received_output = None;
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                match tokio::time::timeout(Duration::from_millis(80), ws.next()).await {
                    Ok(Some(Ok(Message::Text(txt)))) => {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                            if v.get("t").and_then(|x| x.as_str()) == Some("output") {
                                received_output = Some(v);
                                break;
                            }
                        }
                    }
                    _ => break,
                }
            }
            let out = received_output.expect("expected forwarded .output packet over ui_bridge");
            assert_eq!(out["control"], "tgui_say.browser:update");
            assert_eq!(out["text"], payload);
            assert_eq!(out["single"], true);
            assert!(app.workspace.chat.is_empty());
            let _ = ws.close(None).await;
        });
        if let Some(bridge) = app.ui_bridge.take() {
            bridge.shutdown();
        }

        // 2. Legacy WebViewHost path (`ui_bridge == None`, e.g., native winit / egui fallback):
        let mut legacy_app = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        })
        .expect("init legacy app");
        legacy_app.screen = AppScreen::Workspace;
        legacy_app.webview.open_or_update(
            "window=tgui_say;file=tgui_say.html;titlebar=0;size=231x30",
            "<html><head><script src='tgui-say.bundle.js'></script></head><body></body></html>",
        );
        legacy_app.workspace.handle_winset(
            "default-F3",
            &format!("parent=default;name=F3;command=\".output tgui_say.browser:update {payload}\""),
        );
        let mut acts = Vec::new();
        assert!(legacy_app
            .workspace
            .handle_key_down("F3", false, false, false, 100.0, &mut acts));
        legacy_app.flush_workspace_macro_side_effects();
        assert_eq!(legacy_app.webview.visible_window_ids(), vec!["tgui_say"]);
        assert_eq!(legacy_app.webview.pending_js_for("tgui_say").len(), 1);
        assert!(legacy_app.webview.pending_js_for("tgui_say")[0].contains(",true);"));
    }

    #[test]
    fn window_drag_action_is_guarded_against_maximized_and_fullscreen_states() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let mut app = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        })
        .expect("init app");
        app.screen = AppScreen::Workspace;
        let ws_url = app.start_ui_bridge_if_needed().expect("bridge").ws_url();

        let rt = app.rt.handle().clone();
        rt.block_on(async {
            let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();

            // Normal windowed state queues pending_window_drag.
            app.window_maximized = false;
            app.window_fullscreen = false;
            app.pending_window_drag = false;
            ws.send(Message::Text(
                r#"{"t":"native_action","action":"window_drag"}"#.into(),
            ))
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(25)).await;
            app.drain_ui_bridge_events(None, 10.0, 0.01, 0.1);
            assert!(app.pending_window_drag);

            // Maximized state rejects window_drag.
            app.window_maximized = true;
            app.pending_window_drag = false;
            ws.send(Message::Text(
                r#"{"t":"native_action","action":"window_drag"}"#.into(),
            ))
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(25)).await;
            app.drain_ui_bridge_events(None, 20.0, 0.02, 0.2);
            assert!(!app.pending_window_drag);

            // Fullscreen state rejects window_drag.
            app.window_maximized = false;
            app.window_fullscreen = true;
            app.pending_window_drag = false;
            ws.send(Message::Text(
                r#"{"t":"native_action","action":"window_drag"}"#.into(),
            ))
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(25)).await;
            app.drain_ui_bridge_events(None, 30.0, 0.03, 0.3);
            assert!(!app.pending_window_drag);

            let _ = ws.close(None).await;
        });
        if let Some(bridge) = app.ui_bridge.take() {
            bridge.shutdown();
        }
    }

    #[test]
    fn standalone_game_windows_setting_and_popout_commands_route_over_ui_bridge() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let mut app = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        })
        .expect("init app");
        app.screen = AppScreen::Workspace;
        assert!(app.config.standalone_game_windows);
        let ws_url = app.start_ui_bridge_if_needed().expect("bridge").ws_url();

        let rt = app.rt.handle().clone();
        rt.block_on(async {
            let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();

            ws.send(Message::Text(
                r#"{"t":"native_action","action":"update_settings","payload":{"standaloneGameWindows":false}}"#.into(),
            ))
            .await
            .unwrap();
            ws.send(Message::Text(
                r#"{"t":"native_action","action":"popout_window_show","payload":{"slotId":"slot_1","width":520,"height":420,"x":100,"y":80,"focus":true,"title":"Autolathe"}}"#.into(),
            ))
            .await
            .unwrap();
            ws.send(Message::Text(
                r#"{"t":"native_action","action":"popout_window_drag","payload":{"slotId":"slot_1"}}"#.into(),
            ))
            .await
            .unwrap();
            ws.send(Message::Text(
                r#"{"t":"native_action","action":"popout_window_resize","payload":{"slotId":"slot_1","dir":"se"}}"#.into(),
            ))
            .await
            .unwrap();
            ws.send(Message::Text(
                r#"{"t":"native_action","action":"popout_window_hide","payload":{"slotId":"slot_1"}}"#.into(),
            ))
            .await
            .unwrap();
            for _ in 0..40 {
                tokio::time::sleep(Duration::from_millis(10)).await;
                app.drain_ui_bridge_events(None, 10.0, 0.01, 0.1);
                if !app.config.standalone_game_windows && app.pending_popout_commands.len() == 4 {
                    break;
                }
            }

            assert!(!app.config.standalone_game_windows);
            assert_eq!(app.pending_popout_commands.len(), 4);
            assert!(matches!(
                app.pending_popout_commands.pop_front(),
                Some(PopoutWindowCommand::Show { ref slot_id, width: Some(520), height: Some(420), .. }) if slot_id == "slot_1"
            ));
            assert_eq!(
                app.pending_popout_commands.pop_front(),
                Some(PopoutWindowCommand::StartDrag { slot_id: "slot_1".into() })
            );
            assert_eq!(
                app.pending_popout_commands.pop_front(),
                Some(PopoutWindowCommand::StartResize {
                    slot_id: "slot_1".into(),
                    edge: WindowResizeEdge::SouthEast,
                })
            );
            assert_eq!(
                app.pending_popout_commands.pop_front(),
                Some(PopoutWindowCommand::Hide { slot_id: "slot_1".into() })
            );

            let _ = ws.close(None).await;
        });
        if let Some(bridge) = app.ui_bridge.take() {
            bridge.shutdown();
        }
    }

    #[test]
    fn single_target_drag_ghost_flattens_only_matched_atom_and_skips_turfs() {
        let mut view = DecodedView {
            is_delta: false,
            ack_seq: None,
            sight_solid_opaque: None,
            visible_lights: None,
            eye_step_frac: None,
            mob_id: Some(42),
            eye_id: Some(42),
            eye_step: None,
            eye_pixel: [0.0, 0.0],
            client_anim: None,
            eye_glide: None,
            eye_mount: None,
            sight_shade: None,
            sight_opaque: None,
            sight_turf_opaque: None,
            sight_flags: 0,
            cx: 10,
            cy: 10,
            cz: Some(1),
            rx: 7,
            ry: 7,
            wt: Some(0.0),
            tl: 0.5,
            pipeline: true,
            atoms: Vec::new(),
            screen: Vec::new(),
        };
        for i in 0..50u64 {
            view.atoms.push(AtomRow {
                id: 100 + i,
                x: 10 + (i as i32 % 5) - 2,
                y: 10 + (i as i32 / 5) - 2,
                rank: 0, // turf
                name: Arc::from("floor"),
                app: Arc::new(App {
                    i: Some("icons/turf/floors.dmi".into()),
                    s: Some("floor".into()),
                    m: Some(1),
                    dp: Some(0),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            });
        }
        view.atoms.push(AtomRow {
            id: 42,
            x: 10,
            y: 10,
            rank: 2,
            name: Arc::from("mob"),
            app: Arc::new(App {
                i: Some("icons/mob/human.dmi".into()),
                s: Some("human".into()),
                m: Some(1),
                dp: Some(1),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });

        let cam = CameraFollow::new(true);
        let anim = crate::scene::AnimationState::default();
        // Turf is rejected upfront by `can_preview_drag`.
        assert!(!crate::scene::flatten::can_preview_drag(&view, 100, false, 1));
        // Draggable mob flattens ONLY its own ops, never the 50 background turfs.
        assert!(crate::scene::flatten::can_preview_drag(&view, 42, false, 1));
        let ops = build_drag_ghost_ops_for_hit(&view, None, &cam, &anim, 0.0, 0.0, 0.0, 42, false);
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0].id, 42);
        let ghost = crate::scene::flatten::DragGhostState::capture_from_ops(
            &view,
            &ops,
            42,
            false,
            0,
            4.0,
            [240.0, 240.0],
            |_| [224.0, 224.0],
        );
        assert!(ghost.is_some());
    }

    #[test]
    fn ui_bridge_bare_map_pointer_move_does_not_dirty_visual_state_without_drag_ghost() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let mut app = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        })
        .expect("init app");
        app.screen = AppScreen::Workspace;
        let ws_url = app.start_ui_bridge_if_needed().expect("bridge").ws_url();

        let rt = app.rt.handle().clone();
        rt.block_on(async {
            let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
            ws.send(Message::Text(
                r#"{"t":"map_pointer","kind":"move","x":120,"y":120,"button":0,"buttons":0,"deltaX":0,"deltaY":0,"shift":false,"ctrl":false,"alt":false}"#
                    .into(),
            ))
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(25)).await;
            let dirty_move = app.drain_ui_bridge_events(None, 25.0, 0.025, 0.25);
            assert!(
                !dirty_move,
                "bare map_pointer move over static scene without drag ghost must not wake GPU rendering"
            );

            ws.send(Message::Text(
                r#"{"t":"stage_rect","x":0,"y":36,"w":800,"h":600,"dpr":1,"vw":1280,"vh":720,"physX":0,"physY":36,"physW":800,"physH":600}"#
                    .into(),
            ))
            .await
            .unwrap();
            let mut dirty_stage = false;
            for _ in 0..30 {
                tokio::time::sleep(Duration::from_millis(10)).await;
                if app.drain_ui_bridge_events(None, 35.0, 0.035, 0.35) {
                    dirty_stage = true;
                    break;
                }
            }
            assert!(dirty_stage, "stage_rect update must dirty visual state");

            let _ = ws.close(None).await;
        });
        if let Some(bridge) = app.ui_bridge.take() {
            bridge.shutdown();
        }
    }

    #[test]
    fn webview_move_flush_throttles_to_4ms_and_delivers_trailing_edge() {
        let mut app = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        })
        .expect("init app");
        let t0 = Instant::now();
        app.pending_webview_move = Some((10.0, 20.0, WebViewModifierKeys::default()));
        assert_eq!(app.flush_pending_webview_move_throttled(t0), None);
        assert!(app.pending_webview_move.is_none());

        // Second move 1 ms later is deferred until `last + 4 ms` so 1 kHz mice and uncapped
        // render frames coalesce instead of spamming synchronous WebView2 COM IPC.
        let last = app.last_webview_move_flushed_at.expect("recorded flush");
        app.pending_webview_move = Some((12.0, 22.0, WebViewModifierKeys::default()));
        assert!(app.webview_move_flush_due(last + Duration::from_millis(1)).is_some());
        let due = app.flush_pending_webview_move_throttled(last + Duration::from_millis(1));
        assert!(due.is_some());
        assert!(app.pending_webview_move.is_some());

        // Once 4 ms elapses, the trailing move flushes cleanly.
        assert_eq!(app.webview_move_flush_due(last + WEBVIEW_MOVE_FLUSH_INTERVAL), None);
        assert_eq!(
            app.flush_pending_webview_move_throttled(last + WEBVIEW_MOVE_FLUSH_INTERVAL),
            None
        );
        assert!(app.pending_webview_move.is_none());
    }

    #[test]
    fn stage_dir_for_async_delete_renames_directory_and_tracks_probe_in_flight() {
        let tmp_base = std::env::temp_dir().join(format!(
            "dmrun_async_del_test_{}_{}",
            std::process::id(),
            CACHE_DELETE_SEQ.load(Ordering::Relaxed)
        ));
        let target = tmp_base.join("cache_root");
        std::fs::create_dir_all(&target).expect("create temp dir");
        std::fs::write(target.join("sample.bin"), b"abc").expect("write sample");

        let staged = stage_dir_for_async_delete(&target).expect("staged rename");
        assert!(!target.exists());
        assert!(staged.join("sample.bin").is_file());
        assert!(
            staged
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("cache_root.deleting.")
        );
        assert!(stage_dir_for_async_delete(&target).is_none());
        let _ = std::fs::remove_dir_all(&tmp_base);

        // Launcher probe slot in-flight tracking ignores stale request completions.
        let mut st = WebLauncherState::new();
        assert!(!st.has_in_flight_probes());
        let req1 = st.begin_probe("https://example.test");
        assert!(st.has_in_flight_probes());
        let req2 = st.begin_probe("https://example.test");
        assert_ne!(req1, req2);
        st.finish_probe(
            "https://example.test".into(),
            req1,
            WebServerProbe {
                online: false,
                rtt_ms: None,
                error: Some("stale".into()),
                status: None,
                auth_config: None,
                byond: None,
            },
        );
        assert!(st.has_in_flight_probes(), "stale req1 must not clear req2");
        st.finish_probe(
            "https://example.test".into(),
            req2,
            WebServerProbe {
                online: true,
                rtt_ms: Some(12.0),
                error: None,
                status: None,
                auth_config: None,
                byond: None,
            },
        );
        assert!(!st.has_in_flight_probes());
    }

    #[test]
    fn set_cache_dir_action_validates_hot_swaps_and_resets_safely() {
        let mut opts = LaunchOptions::default();
        opts.headless_gpu = true; // Keep config.json untouched on disk.
        let mut app = DmrunApp::new(opts).expect("create DmrunApp");
        let _ = app.start_ui_bridge_if_needed().expect("start UiBridge");

        let seq = CACHE_DELETE_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_base = std::env::temp_dir().join(format!(
            "dmrun_app_cache_dir_test_{}_{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp_base);
        let custom_dir = tmp_base.join("custom-server-cache");

        // 1. Setting a valid custom cache directory hot-swaps assets, audio, ui_bridge, and bridge_root_override.
        assert!(app.handle_launcher_native_action(
            "set_cache_dir",
            &serde_json::json!({ "path": custom_dir.display().to_string() }),
        ));
        let canon = crate::cache_paths::canonicalize_clean(&custom_dir);
        assert_eq!(app.config.cache_dir, canon.display().to_string());
        if !app.server_cache.env_override {
            assert!(app.server_cache.is_custom);
            assert_eq!(app.server_cache.open_dir, canon);
            assert_eq!(
                app.server_cache.bridge_root_override(),
                Some(canon.join("dmrun-bridge"))
            );
            assert_eq!(
                app.ui_bridge.as_ref().unwrap().cache_dir(),
                canon.join("dmrun-ui-cache")
            );
            if !app.server_cache.disk_cache_disabled {
                assert_eq!(
                    app.assets.disk_cache_dir(),
                    Some(canon.join("dmrun-assets"))
                );
                assert_eq!(
                    app.audio.disk_cache_dir(),
                    Some(canon.join("dmrun-audio"))
                );
            }
        }

        // 2. Clearing local asset caches MUST NOT delete user files sitting directly inside `custom_dir`.
        let user_file = canon.join("user-important.txt");
        std::fs::write(&user_file, b"keep-me").unwrap();
        let asset_file = canon.join("dmrun-assets").join("srv").join("sprite.bin");
        std::fs::create_dir_all(asset_file.parent().unwrap()).unwrap();
        std::fs::write(&asset_file, b"cached-sprite").unwrap();
        assert!(app.handle_launcher_native_action("clear_asset_cache", &serde_json::json!({})));
        assert!(user_file.is_file(), "clear_asset_cache must never delete user files in custom root");
        assert!(!asset_file.exists(), "clear_asset_cache must remove cached assets");

        // 3. Invalid relative path is rejected without clobbering existing valid cache_dir.
        assert!(app.handle_launcher_native_action(
            "set_cache_dir",
            &serde_json::json!({ "path": "relative/not/allowed" }),
        ));
        assert_eq!(app.config.cache_dir, canon.display().to_string());

        // 4. Empty path resets back to OS defaults cleanly.
        assert!(app.handle_launcher_native_action(
            "set_cache_dir",
            &serde_json::json!({ "path": "" }),
        ));
        assert_eq!(app.config.cache_dir, "");
        if !app.server_cache.env_override {
            assert!(!app.server_cache.is_custom);
            assert_eq!(app.server_cache.bridge_root_override(), None);
        }

        // 5. Async CacheSizeComputed updates cache_size_bytes for matching sequence while ignoring
        //    stale background scan results spawned by step 4 above.
        let stale_seq = app.cache_size_seq;
        app.cache_size_seq = stale_seq.wrapping_add(1).max(1);
        app.cache_size_scanning = true;
        let cur_seq = app.cache_size_seq;
        app.web_launcher
            .bg_tx
            .send(WebLauncherBgMsg::CacheSizeComputed {
                seq: cur_seq,
                bytes: 4096,
            })
            .unwrap();
        app.web_launcher
            .bg_tx
            .send(WebLauncherBgMsg::CacheSizeComputed {
                seq: stale_seq,
                bytes: 0,
            })
            .unwrap();
        app.poll_web_launcher_bg();
        assert_eq!(app.cache_size_bytes, Some(4096));
        assert!(!app.cache_size_scanning);

        let _ = std::fs::remove_dir_all(&tmp_base);
    }

    #[test]
    fn stage_pointer_map_hover_coalesces_1_64s_and_repicks_stationary_cursor_on_new_frame() {
        let mut app = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        })
        .expect("init app");
        app.screen = AppScreen::Workspace;
        app.stage_rect = Some(StageRectInfo {
            x: 0.0,
            y: 0.0,
            w: 480.0,
            h: 480.0,
            dpr: 1.0,
            vw: 480.0,
            vh: 480.0,
            phys_x: 0,
            phys_y: 0,
            phys_w: 480,
            phys_h: 480,
        });
        let mk_atom = |id: u64, x: i32, y: i32, rank: u8, name: &str| AtomRow {
            id,
            x,
            y,
            rank,
            name: name.into(),
            app: Arc::new(App {
                m: Some(2),
                l: Some(if rank == 0 { 2.0 } else { 4.0 }),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        };
        let mk_view = |atoms: Vec<AtomRow>| DecodedView {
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
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
            sight_turf_opaque: None,
            sight_flags: 0,
            cx: 8,
            cy: 8,
            cz: Some(1),
            rx: 7,
            ry: 7,
            wt: Some(10.0),
            tl: 0.5,
            pipeline: true,
            atoms,
            screen: Vec::new(),
        };

        // Center tile (8, 8) maps to CSS (240, 240) in a 15x15 480x480 stage.
        let view1 = mk_view(vec![mk_atom(10, 8, 8, 0, "steel floor")]);
        app.camera.on_view(&view1, 0.0);
        app.current_view = Some(Arc::new(view1));
        app.view_rev = 1;
        let vcfg = ViewportConfig::default();
        let anim = crate::scene::AnimationState::default();
        let mut actions = Vec::new();

        // 1. Move cursor onto floor tile (8, 8) -> immediate MouseEntered(10) + status-bar name.
        app.handle_stage_pointer_with_anim(
            vcfg, &anim, "move", 240.0, 240.0, 0, 0, 0.0, 0.0, false, false, false, 100.0, 0.1,
            1.0, &mut actions,
        );
        assert!(actions.iter().any(|a| matches!(
            a,
            WorkspaceAction::SendPacket(ClientPacket::MouseEntered { id: 10, .. })
        )));
        assert_eq!(app.workspace.hovered_name.as_deref(), Some("steel floor"));
        actions.clear();

        // 2. Rapid 1000 Hz pointer sweep across 10 pixels on the same tile within 10 ms coalesces
        //    with zero MouseMove flood until the 1/64 s (15.625 ms) window elapses.
        for i in 1..=10 {
            app.handle_stage_pointer_with_anim(
                vcfg,
                &anim,
                "move",
                240.0 + f64::from(i),
                240.0,
                0,
                0,
                0.0,
                0.0,
                false,
                false,
                false,
                100.0 + f64::from(i),
                (100.0 + f64::from(i)) * 0.001,
                1.0,
                &mut actions,
            );
        }
        assert!(
            actions.is_empty(),
            "1000 Hz sweep inside 1/64 s must not flood MouseMove packets, got {actions:?}"
        );
        app.flush_due_hover_moves(100.0 + MAP_HOVER_COALESCE_MS, &mut actions);
        assert_eq!(actions.len(), 1);
        assert!(matches!(
            actions[0],
            WorkspaceAction::SendPacket(ClientPacket::MouseMove { id: 10, .. })
        ));
        actions.clear();

        // 3. New frame arrives where a mob (id=77, "Assistant") walks onto tile (8, 8) underneath
        //    the **stationary** cursor -> stationary re-pick emits MouseExited(10) + MouseEntered(77)
        //    and updates the hovered status-bar name without any mouse movement!
        let view2 = mk_view(vec![
            mk_atom(10, 8, 8, 0, "steel floor"),
            mk_atom(77, 8, 8, 2, "Assistant"),
        ]);
        app.camera.on_view(&view2, 150.0);
        app.current_view = Some(Arc::new(view2));
        app.view_rev = 2;
        app.stage_pointer.hover.mark_scene_dirty();

        let repicked = app.repick_stationary_hover_with_anim(
            vcfg, &anim, true, 150.0, 0.15, 1.5, &mut actions,
        );
        assert!(repicked);
        assert_eq!(actions.len(), 2, "expected MouseExited + MouseEntered, got {actions:?}");
        assert!(matches!(
            actions[0],
            WorkspaceAction::SendPacket(ClientPacket::MouseExited { id: 10, .. })
        ));
        assert!(matches!(
            actions[1],
            WorkspaceAction::SendPacket(ClientPacket::MouseEntered { id: 77, .. })
        ));
        assert_eq!(app.stage_pointer.hover_id, 77);
        assert_eq!(app.workspace.hovered_name.as_deref(), Some("Assistant"));
    }
}
