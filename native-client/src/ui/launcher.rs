use crate::config::{AppConfig, default_directory_mirrors};
use crate::protocol::{
    AuthConfig, ByondStatusProbe, DirectoryResponse, DirectoryServerEntry, HttpClient,
    LocalIdentity, ParsedAddress, ServerEndpoint, ServerStatus, fetch_directory_with_fallback,
    fetch_server_banner_bytes, mirror_display_host, normalize_directory_mirror_url, parse_address,
    probe_byond_status, validate_http_url,
};
use crate::render::{GpuBackendInfo, GraphicsPreset};
use crate::studio_bridge::{
    DetectedWorkspace, StudioInstanceSummary, WorkspaceAssetCounts, detect_local_workspaces,
    discover_vscode_extension_path, probe_studio_instances, scan_workspace_assets,
};
use crate::ui::i18n::{UiLocale, localize_auth_error};
use crate::ui::icons::{VectorIcon, draw_icon, paint_icon};
use crate::ui::motion::ToastSeverity;
use crate::ui::theme::{ThemeColors, semibold_font_id};

use egui::{Color32, CornerRadius, Pos2, Rect, Stroke, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavSection {
    Replays,
    Discover,
    DirectConnect,
    Favorites,
    LocalWorlds,
    Atelier,
    Operator,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthTab {
    Legacy,
    PubkeyTofu,
    EmailLogin,
    EmailRegister,
    ResetPassword,
}

#[derive(Debug, Clone)]
pub struct LiveServerProbe {
    pub status: Option<ServerStatus>,
    pub auth_config: Option<AuthConfig>,
    pub rtt_ms: Option<f32>,
    pub online: bool,
    pub error: Option<String>,
}

/// Actions emitted by the Launcher to the top-level application controller.
#[derive(Debug, Clone)]
pub enum LauncherAction {
    Replay(&'static str,serde_json::Value),
    Connect {
        endpoint: ServerEndpoint,
        player_name: String,
        session_token: Option<String>,
        title: String,
    },
    ByondUnsupported {
        raw: String,
        host: String,
        port: u16,
    },
    SaveConfig,
    RegisterOsProtocol,
    ToggleSettingsDrawer,
    OpenStudio {
        persona: String,
        workspace: String,
        remote_url: String,
        remote_token: String,
        in_webview: bool,
    },
    Toast(String, ToastSeverity),
}

enum ProbeMsg {
    Status {
        address: String,
        probe: LiveServerProbe,
    },
    AuthConfig {
        address: String,
        config: Result<AuthConfig, String>,
        auto_connect_title: Option<String>,
    },
    AuthDone {
        address: String,
        result: Result<(String, String), String>, // (key, session_token)
    },
    CodeSent {
        purpose: String,
        result: Result<(), String>,
    },
    PasswordReset(Result<(), String>),
    ByondStatus {
        address: String,
        result: Result<ByondStatusProbe, String>,
    },
    Directory {
        result: Result<(String, DirectoryResponse), String>,
    },
    WorkspaceAssets {
        revision: u64,
        counts: WorkspaceAssetCounts,
    },
    StudioInstances {
        revision: u64,
        result: Result<Vec<StudioInstanceSummary>, String>,
    },
    Banner {
        url: String,
        result: Result<(usize, usize, Vec<u8>), String>,
    },
}

/// Compute exact `object-fit: cover` UV coordinates so a texture of `tex_size`
/// fills `container_size` with ZERO aspect-ratio distortion at any window shape
/// (ultrawide, 16:9, 16:10, or narrow tiling-WM splits).
pub fn cover_uv_rect(container_size: Vec2, tex_size: Vec2, focal_x: f32, focal_y: f32) -> Rect {
    let cw = container_size.x.max(1.0);
    let ch = container_size.y.max(1.0);
    let tw = tex_size.x.max(1.0);
    let th = tex_size.y.max(1.0);

    let container_aspect = cw / ch;
    let tex_aspect = tw / th;
    let fx = focal_x.clamp(0.0, 1.0);
    let fy = focal_y.clamp(0.0, 1.0);

    if container_aspect > tex_aspect {
        // Container is wider than image: fit width (u=0..1), crop vertically.
        let v_span = (tex_aspect / container_aspect).clamp(0.05, 1.0);
        let max_v0 = 1.0 - v_span;
        let v0 = (fy - v_span * 0.5).clamp(0.0, max_v0);
        Rect::from_min_max(Pos2::new(0.0, v0), Pos2::new(1.0, v0 + v_span))
    } else {
        // Container is taller than image: fit height (v=0..1), crop horizontally.
        let u_span = (container_aspect / tex_aspect).clamp(0.05, 1.0);
        let max_u0 = 1.0 - u_span;
        let u0 = (fx - u_span * 0.5).clamp(0.0, max_u0);
        Rect::from_min_max(Pos2::new(u0, 0.0), Pos2::new(u0 + u_span, 1.0))
    }
}

// An input edit invalidates the displayed result immediately. Let any outstanding
// read finish before starting another one, even when the user types quickly.
struct StudioRead<T> {
    revision: u64,
    busy: bool,
    value: Option<T>,
    next_read_s: f64,
}

impl<T> Default for StudioRead<T> {
    fn default() -> Self {
        Self {
            revision: 0,
            busy: false,
            value: None,
            next_read_s: 0.,
        }
    }
}

impl<T> StudioRead<T> {
    fn invalidate(&mut self, next_read_s: f64) {
        self.revision += 1;
        self.value = None;
        self.next_read_s = next_read_s;
    }

    fn finish(&mut self, revision: u64, value: T) {
        self.busy = false;
        if self.revision == revision {
            self.value = Some(value);
        }
    }
}

/// Station selection, connection workflows, and the launcher presentation state.
pub struct LauncherState {
    pub active_nav: NavSection,
    pub replays: crate::replay::ui::Browser,
    inspector_open: bool,
    directory_only: bool,
    add_open: bool,
    current_art: Option<Backdrop>,
    previous_art: Option<Backdrop>,
    art_changed: f64,
    world_dir: String,
    world_entries: Option<Result<Vec<(PathBuf, bool)>, String>>,
    world_file: Option<PathBuf>,
    pub selected_station_addr: Option<String>,

    pub quick_connect_open: bool,
    pub quick_connect_input: String,
    pub direct_input: String,
    pub fav_name_input: String,
    pub fav_addr_input: String,

    atelier_open: bool,
    detected_workspaces: Option<Vec<DetectedWorkspace>>,
    vscode_extension: Option<PathBuf>,
    workspace_assets: StudioRead<WorkspaceAssetCounts>,
    operator_remote: bool,
    fleet: StudioRead<Result<Vec<StudioInstanceSummary>, String>>,

    // Auth modal state (Email Login / Email Register + Code / Password Reset / Community SSO / Legacy)
    pub auth_modal_open: bool,
    pub auth_target_address: String,
    pub auth_target_name: String,
    pub auth_tab: AuthTab,
    pub auth_config: Option<AuthConfig>,
    pub auth_email: String,
    pub auth_password: String,
    pub auth_code: String,
    pub auth_token_paste: String,
    pub auth_token_paste_open: bool,
    pub auth_passport_paste: String,
    pub auth_passport_paste_open: bool,
    pub auth_feedback: Option<(String, bool)>,
    pub auth_busy: bool,
    code_cooldown_until: Option<Instant>,

    // Local Ed25519 zero-server identity (lazy-loaded; ephemeral in headless/test runs)
    local_identity: Option<Arc<LocalIdentity>>,
    ephemeral_identity_only: bool,

    // Multi-mirror community server directory
    pub directory_servers: Vec<DirectoryServerEntry>,
    pub directory_active_mirror: Option<String>,
    pub directory_error: Option<String>,
    pub directory_loading: bool,
    directory_last_poll_s: f64,
    pub mirror_editor_open: bool,
    pub mirror_input: String,

    // Live background `/status`, `/auth/config`, and BYOND 516 `0x0083` probes
    probes: HashMap<String, LiveServerProbe>,
    byond_probes: HashMap<String, Result<ByondStatusProbe, String>>,
    probe_tx: mpsc::Sender<ProbeMsg>,
    probe_rx: mpsc::Receiver<ProbeMsg>,
    last_poll_s: f64,

    // Hero banner texture (`assets/hero-station.png` + per-server custom `banner_url` cache)
    hero_texture: Option<egui::TextureHandle>,
    hero_checked: bool,
    banner_textures: HashMap<String, Option<egui::TextureHandle>>,
    banner_inflight: HashSet<String>,
    pending_banners: Vec<(String, Result<(usize, usize, Vec<u8>), String>)>,

    // Spring motion state
    offline_preview: bool,
    sso: Option<crate::protocol::desktop_sso::DesktopSsoListener>,
    discovered_mirrors: Vec<crate::protocol::DirectoryMirrorEntry>,
}

impl Default for LauncherState {
    fn default() -> Self {
        Self::new()
    }
}

impl LauncherState {
    pub fn new() -> Self {
        let (probe_tx, probe_rx) = mpsc::channel();
        Self {
            active_nav: NavSection::Discover,
            replays: Default::default(),
            inspector_open: false,
            directory_only: false,
            add_open: false,
            current_art: None,
            previous_art: None,
            art_changed: 0.,
            world_dir: std::env::current_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
                .display()
                .to_string(),
            world_entries: None,
            world_file: None,
            selected_station_addr: None,
            quick_connect_open: false,
            quick_connect_input: String::new(),
            direct_input: "https://station.example.org/play/".to_string(),
            fav_name_input: String::new(),
            fav_addr_input: String::new(),
            atelier_open: false,
            detected_workspaces: None,
            vscode_extension: None,
            workspace_assets: StudioRead::default(),
            operator_remote: false,
            fleet: StudioRead::default(),
            auth_modal_open: false,
            auth_target_address: String::new(),
            auth_target_name: String::new(),
            auth_tab: AuthTab::EmailLogin,
            auth_config: None,
            auth_email: String::new(),
            auth_password: String::new(),
            auth_code: String::new(),
            auth_token_paste: String::new(),
            auth_token_paste_open: false,
            auth_passport_paste: String::new(),
            auth_passport_paste_open: false,
            auth_feedback: None,
            auth_busy: false,
            code_cooldown_until: None,
            local_identity: None,
            ephemeral_identity_only: false,
            directory_servers: Vec::new(),
            directory_active_mirror: None,
            directory_error: None,
            directory_loading: false,
            directory_last_poll_s: -1000.0,
            mirror_editor_open: false,
            mirror_input: String::new(),
            probes: HashMap::new(),
            byond_probes: HashMap::new(),
            probe_tx,
            probe_rx,
            last_poll_s: -100.0,
            hero_texture: None,
            hero_checked: false,
            banner_textures: HashMap::new(),
            banner_inflight: HashSet::new(),
            pending_banners: Vec::new(),
            offline_preview: false,
            sso: None,
            discovered_mirrors: Vec::new(),
        }
    }

    /// Ensure headless/automated runs never touch `~/.config/dmrun-client/identity.pkcs8`.
    pub fn prepare_offline_preview(&mut self, config: &AppConfig, show_auth: bool) {
        self.offline_preview = true;
        self.set_ephemeral_identity_only(true);
        if let Some(station) = self.active_featured_station(config).cloned() {
            let auth = AuthConfig {
                mode: "email-verify".into(),
                pubkey_auth: true,
                sso: Some(crate::protocol::AuthSsoConfig {
                    enabled: true,
                    label: "社区账号".into(),
                    label_en: Some("Community SSO".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            self.probes.insert(
                station.address.clone(),
                LiveServerProbe {
                    status: Some(ServerStatus {
                        name: "[MRP] Orbit Station · Sample Preview".into(),
                        players: 1,
                        ..Default::default()
                    }),
                    auth_config: Some(auth.clone()),
                    online: true,
                    rtt_ms: Some(34.),
                    error: None,
                },
            );
            let mirror = "https://directory.example/api/v1/servers".to_owned();
            self.directory_active_mirror = Some(mirror.clone());
            self.discovered_mirrors = vec![crate::protocol::DirectoryMirrorEntry {
                url: mirror,
                operator: "Community".into(),
                region: "CN".into(),
                last_verified_ms: 1,
            }];
            self.directory_servers = vec![DirectoryServerEntry {
                address: station.address.clone(),
                name: station.name.clone(),
                tagline: Some(station.description.clone()),
                language: Some("中文".into()),
                codebase: Some("NovaSector".into()),
                tags: vec!["MRP".into()],
                players: 1,
                ..Default::default()
            }];
            if show_auth {
                self.auth_target_name = station.name;
                self.auth_target_address = station.address;
                self.auth_modal_open = true;
                self.apply_auth_config(auth);
            }
        }
    }

    pub fn set_ephemeral_identity_only(&mut self, ephemeral: bool) {
        self.ephemeral_identity_only = ephemeral;
    }

    fn ensure_local_identity(&mut self) -> Result<Arc<LocalIdentity>, String> {
        if let Some(id) = &self.local_identity {
            return Ok(Arc::clone(id));
        }
        let id = if self.ephemeral_identity_only {
            LocalIdentity::generate_ephemeral()?
        } else {
            match LocalIdentity::load_or_create_default() {
                Ok(id) => id,
                Err(err) => {
                    tracing::warn!(
                        "Falling back to ephemeral Ed25519 identity (persistent load failed: {err})"
                    );
                    LocalIdentity::generate_ephemeral()?
                }
            }
        };
        let arc = Arc::new(id);
        self.local_identity = Some(Arc::clone(&arc));
        Ok(arc)
    }

    fn local_identity_fingerprint(&mut self) -> Option<String> {
        self.ensure_local_identity().ok().map(|id| id.fingerprint())
    }

    /// Open the sign-in modal for a server with an explicit notice (used when a
    /// server denies a connection with `session_expired` or missing credentials).
    pub fn open_auth_modal_with_notice(
        &mut self,
        rt: &tokio::runtime::Handle,
        address: String,
        name: String,
        notice: String,
        is_err: bool,
    ) {
        self.open_auth_modal(rt, address, name);
        self.auth_feedback = Some((notice, is_err));
    }

    pub fn poll_probes(&mut self, config: &mut AppConfig, actions: &mut Vec<LauncherAction>) {
        let locale = UiLocale::from_code(&config.locale);
        if let Some(listener) = &self.sso {
            match listener.receiver.try_recv() {
                Ok(callback) => {
                    self.sso = None;
                    let name = if callback.key.is_empty() {
                        callback.ckey
                    } else {
                        callback.key
                    };
                    let _ = self.probe_tx.send(ProbeMsg::AuthDone {
                        address: callback.server_address,
                        result: Ok((name, callback.token)),
                    });
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.sso = None;
                    self.auth_feedback = Some((
                        locale
                            .tr(
                                "授权已超时，请重试。",
                                "Authorization expired. Please retry.",
                            )
                            .into(),
                        true,
                    ));
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        while let Ok(msg) = self.probe_rx.try_recv() {
            match msg {
                ProbeMsg::Status { address, probe } => {
                    if address == self.auth_target_address {
                        if let Some(cfg) = &probe.auth_config {
                            self.apply_auth_config(cfg.clone());
                        }
                    }
                    self.probes.insert(address, probe);
                }
                ProbeMsg::AuthConfig {
                    address,
                    config: res,
                    auto_connect_title,
                } => {
                    if let Ok(cfg) = res {
                        if let Some(existing) = self.probes.get_mut(&address) {
                            existing.auth_config = Some(cfg.clone());
                        }
                        if address == self.auth_target_address {
                            self.apply_auth_config(cfg.clone());
                        }
                        if let Some(title) = auto_connect_title {
                            self.finish_connect_with_auth_config(
                                config, &address, &title, &cfg, actions,
                            );
                        }
                    } else if let Some(title) = auto_connect_title {
                        // Server did not expose /auth/config (legacy/local): proceed directly.
                        self.dispatch_direct_connect(config, &address, &title, actions);
                    }
                }
                ProbeMsg::AuthDone { address, result } => {
                    self.auth_busy = false;
                    match result {
                        Ok((key, token)) => {
                            if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(&address) {
                                config
                                    .session_tokens
                                    .insert(ep.http_base.clone(), token.clone());
                                if !key.is_empty() {
                                    config.player_name = key.clone();
                                }
                                self.auth_modal_open = false;
                                self.auth_feedback = None;
                                self.auth_password.clear();
                                self.auth_code.clear();
                                self.auth_token_paste.clear();
                                self.auth_passport_paste.clear();
                                actions.push(LauncherAction::SaveConfig);
                                actions.push(LauncherAction::Toast(
                                    format!(
                                        "{} {}",
                                        locale.tr("登录成功：", "Signed in as:"),
                                        config.player_name
                                    ),
                                    ToastSeverity::Success,
                                ));
                                actions.push(LauncherAction::Connect {
                                    endpoint: ep,
                                    player_name: config.player_name.clone(),
                                    session_token: Some(token),
                                    title: self.auth_target_name.clone(),
                                });
                            }
                        }
                        Err(e) => {
                            self.auth_feedback =
                                Some((localize_launcher_auth_error(locale, &e), true));
                        }
                    }
                }
                ProbeMsg::CodeSent { purpose, result } => {
                    self.auth_busy = false;
                    match result {
                        Ok(()) => {
                            self.code_cooldown_until =
                                Some(Instant::now() + Duration::from_secs(60));
                            let note = if purpose == "reset" {
                                locale.tr(
                                    "重置验证码已发送（15 分钟内有效），请查收邮箱（含垃圾邮件箱）。",
                                    "Reset code sent (valid 15 min). Check your inbox and spam folder.",
                                )
                            } else {
                                locale.tr(
                                    "验证码已发送（15 分钟内有效）。若该邮箱已注册过，请直接切换「邮箱登录」或使用社区 SSO 登录。",
                                    "Verification code sent (valid 15 min). If this email is already registered, switch to Email Sign In or SSO.",
                                )
                            };
                            self.auth_feedback = Some((note.to_string(), false));
                        }
                        Err(e) => {
                            self.auth_feedback = Some((localize_auth_error(locale, &e), true));
                        }
                    }
                }
                ProbeMsg::PasswordReset(res) => {
                    self.auth_busy = false;
                    match res {
                        Ok(()) => {
                            self.auth_tab = AuthTab::EmailLogin;
                            self.auth_code.clear();
                            self.auth_password.clear();
                            self.auth_feedback = Some((
                                locale
                                    .tr(
                                        "密码已重置成功，请使用新密码登录。",
                                        "Password reset complete. Sign in with your new password.",
                                    )
                                    .to_string(),
                                false,
                            ));
                        }
                        Err(e) => {
                            self.auth_feedback = Some((localize_auth_error(locale, &e), true));
                        }
                    }
                }
                ProbeMsg::ByondStatus { address, result } => {
                    self.byond_probes.insert(address, result);
                }
                ProbeMsg::Directory { result } => {
                    self.directory_loading = false;
                    match result {
                        Ok((mirror_url, dir)) => {
                            self.directory_active_mirror = Some(mirror_url);
                            self.discovered_mirrors = dir.mirrors;
                            self.directory_servers = dir.servers;
                            self.directory_error = None;
                        }
                        Err(e) => {
                            self.directory_error = Some(e);
                        }
                    }
                }
                ProbeMsg::WorkspaceAssets { revision, counts } => {
                    self.workspace_assets.finish(revision, counts);
                }
                ProbeMsg::StudioInstances { revision, result } => {
                    self.fleet.finish(revision, result);
                }
                ProbeMsg::Banner { url, result } => {
                    self.banner_inflight.remove(&url);
                    self.pending_banners.push((url, result));
                }
            }
        }
    }

    fn apply_auth_config(&mut self, cfg: AuthConfig) {
        if cfg.mode == "pubkey" {
            self.auth_tab = AuthTab::PubkeyTofu;
        } else if cfg.mode == "legacy" {
            self.auth_tab = if cfg.pubkey_auth {
                AuthTab::PubkeyTofu
            } else {
                AuthTab::Legacy
            };
        } else if self.auth_tab == AuthTab::Legacy
            || (!cfg.pubkey_auth && self.auth_tab == AuthTab::PubkeyTofu)
        {
            self.auth_tab = AuthTab::EmailLogin;
        }
        self.auth_config = Some(cfg);
    }

    fn trigger_directory_poll(
        &mut self,
        rt: &tokio::runtime::Handle,
        config: &AppConfig,
        now_s: f64,
    ) {
        if now_s - self.directory_last_poll_s < 60.0 {
            return;
        }
        self.force_refresh_directory(rt, config, now_s);
    }

    fn force_refresh_directory(
        &mut self,
        rt: &tokio::runtime::Handle,
        config: &AppConfig,
        now_s: f64,
    ) {
        self.directory_last_poll_s = now_s;
        if config.directory_mirrors.is_empty() {
            self.directory_loading = false;
            self.directory_error = Some("No directory mirrors configured".to_string());
            return;
        }
        self.directory_loading = true;
        let mirrors = config.directory_mirrors.clone();
        let tx = self.probe_tx.clone();
        rt.spawn_blocking(move || {
            let result = fetch_directory_with_fallback(&mirrors);
            let _ = tx.send(ProbeMsg::Directory { result });
        });
    }

    fn ensure_banner_texture(&mut self, rt: &tokio::runtime::Handle, raw_url: &str) {
        let Ok(url) = validate_http_url(raw_url) else {
            return;
        };
        if self.banner_textures.contains_key(&url) || self.banner_inflight.contains(&url) {
            return;
        }
        self.banner_inflight.insert(url.clone());
        let tx = self.probe_tx.clone();
        rt.spawn_blocking(move || {
            let result = fetch_server_banner_bytes(&url).and_then(|bytes| {
                let img = image::load_from_memory(&bytes)
                    .map_err(|e| format!("Invalid banner image format: {e}"))?;
                let rgba = img.to_rgba8();
                let w = rgba.width() as usize;
                let h = rgba.height() as usize;
                Ok((w, h, rgba.into_raw()))
            });
            let _ = tx.send(ProbeMsg::Banner { url, result });
        });
    }

    fn flush_pending_banners(&mut self, ctx: &egui::Context) {
        for (url, result) in self.pending_banners.drain(..) {
            match result {
                Ok((w, h, rgba)) => {
                    let color_img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                    let tex = ctx.load_texture(
                        format!("dmrun_banner_{url}"),
                        color_img,
                        egui::TextureOptions::LINEAR,
                    );
                    self.banner_textures.insert(url, Some(tex));
                }
                Err(err) => {
                    tracing::debug!("Skipping custom banner {url}: {err}");
                    self.banner_textures.insert(url, None);
                }
            }
        }
    }

    pub fn trigger_status_polls(
        &mut self,
        rt: &tokio::runtime::Handle,
        config: &AppConfig,
        now_s: f64,
    ) {
        if now_s - self.last_poll_s < 15.0 {
            return;
        }
        self.force_refresh_probes(rt, config, now_s);
    }

    fn force_refresh_probes(
        &mut self,
        rt: &tokio::runtime::Handle,
        config: &AppConfig,
        now_s: f64,
    ) {
        self.last_poll_s = now_s;
        let selected = self
            .selected_station_addr
            .as_ref()
            .filter(|addr| !config.favorites.iter().any(|f| &f.address == *addr));
        for addr in config
            .favorites
            .iter()
            .map(|f| &f.address)
            .chain(selected)
            .cloned()
        {
            match parse_address(&addr) {
                Ok(ParsedAddress::Dmrun(ep)) => {
                    let tx = self.probe_tx.clone();
                    rt.spawn_blocking(move || {
                        let http = HttpClient::new();
                        let auth_cfg = http.fetch_auth_config(&ep).ok();
                        let probe = match http.fetch_status(&ep) {
                            Ok((status, rtt)) => LiveServerProbe {
                                status: Some(status),
                                auth_config: auth_cfg,
                                rtt_ms: Some(rtt.as_secs_f32() * 1000.0),
                                online: true,
                                error: None,
                            },
                            Err(e) => LiveServerProbe {
                                status: None,
                                auth_config: auth_cfg,
                                rtt_ms: None,
                                online: false,
                                error: Some(e),
                            },
                        };
                        let _ = tx.send(ProbeMsg::Status {
                            address: addr,
                            probe,
                        });
                    });
                }
                Ok(ParsedAddress::Byond { host, port, .. }) => {
                    self.spawn_byond_probe(rt, addr, host, port);
                }
                Err(_) => {}
            }
        }
    }

    /// Launch a background BYOND 516 `0x0083` TCP status probe for a `byond://host:port` server.
    pub fn spawn_byond_probe(
        &self,
        rt: &tokio::runtime::Handle,
        address: String,
        host: String,
        port: u16,
    ) {
        let tx = self.probe_tx.clone();
        rt.spawn_blocking(move || {
            let result = probe_byond_status(&host, port, Duration::from_secs(3));
            let _ = tx.send(ProbeMsg::ByondStatus { address, result });
        });
    }

    /// Inspect the latest cached BYOND 516 `0x0083` probe result for an address.
    pub fn byond_probe(&self, address: &str) -> Option<&Result<ByondStatusProbe, String>> {
        self.byond_probes.get(address)
    }

    fn clear_auth_inputs(&mut self) {
        self.auth_token_paste.clear();
        self.auth_passport_paste.clear();
        self.auth_password.clear();
        self.auth_code.clear();
        self.auth_token_paste_open = false;
        self.auth_passport_paste_open = false;
    }

    fn cancel_pending_sso(&mut self) {
        if let Some(mut listener) = self.sso.take() {
            listener.cancel();
        }
    }

    fn open_auth_modal(&mut self, rt: &tokio::runtime::Handle, address: String, name: String) {
        self.cancel_pending_sso();
        self.auth_target_address = address.clone();
        self.auth_target_name = name;
        self.auth_modal_open = true;
        self.auth_feedback = None;
        self.auth_busy = false;
        self.clear_auth_inputs();

        // Seed from cached probe auth_config immediately if available.
        let cached_cfg = self
            .probes
            .get(&address)
            .and_then(|p| p.auth_config.clone());
        if let Some(cfg) = cached_cfg {
            self.apply_auth_config(cfg);
        } else {
            self.auth_config = None;
            self.auth_tab = AuthTab::EmailLogin;
        }

        if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(&address) {
            let tx = self.probe_tx.clone();
            rt.spawn_blocking(move || {
                let res = HttpClient::new().fetch_auth_config(&ep);
                let _ = tx.send(ProbeMsg::AuthConfig {
                    address,
                    config: res,
                    auto_connect_title: None,
                });
            });
        }
    }

    fn ensure_hero_texture(&mut self, ctx: &egui::Context) {
        if self.hero_checked {
            return;
        }
        self.hero_checked = true;
        let mut candidates = vec![
            PathBuf::from("assets/hero-station.png"),
            PathBuf::from("native-client/assets/hero-station.png"),
            PathBuf::from(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/hero-station.png"
            )),
        ];
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("assets/hero-station.png"));
            }
        }
        for path in candidates {
            if let Ok(bytes) = std::fs::read(&path) {
                if let Ok(img) = image::load_from_memory(&bytes) {
                    let rgba = img.to_rgba8();
                    let size = [rgba.width() as usize, rgba.height() as usize];
                    let color_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                    self.hero_texture = Some(ctx.load_texture(
                        "dmrun_hero_station",
                        color_img,
                        egui::TextureOptions::LINEAR,
                    ));
                    break;
                }
            }
        }
    }

    fn has_session_for(&self, config: &AppConfig, address: &str) -> bool {
        if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(address) {
            return config
                .session_tokens
                .get(&ep.http_base)
                .is_some_and(|t| !t.trim().is_empty());
        }
        false
    }

    fn active_featured_station<'a>(
        &self,
        config: &'a AppConfig,
    ) -> Option<&'a crate::config::FavoriteServer> {
        if let Some(sel) = &self.selected_station_addr {
            if let Some(found) = config.favorites.iter().find(|f| &f.address == sel) {
                return Some(found);
            }
        }
        config
            .favorites
            .iter()
            .find(|f| f.featured)
            .or_else(|| config.favorites.first())
    }

    pub fn apply_preview_fixture(&mut self, config: &AppConfig, show_auth: bool) {
        self.prepare_offline_preview(config, show_auth);
    }

    fn stations(&self, config: &AppConfig) -> Vec<Station> {
        let mut stations = Vec::new();
        let mut by_address = HashMap::new();
        for fav in &config.favorites {
            let key = station_key(&fav.address);
            by_address.insert(key, stations.len());
            stations.push(Station {
                name: fav.name.clone(),
                address: fav.address.clone(),
                description: fav.description.clone(),
                saved: true,
                featured: fav.featured,
                ..Default::default()
            });
        }
        for entry in &self.directory_servers {
            let key = station_key(&entry.address);
            let index = *by_address.entry(key).or_insert_with(|| {
                stations.push(Station {
                    name: entry.name.clone(),
                    address: entry.address.clone(),
                    ..Default::default()
                });
                stations.len() - 1
            });
            let station = &mut stations[index];
            if let Some(note) = &entry.tagline {
                station.description.clone_from(note);
            }
            station.online = Some(entry.online);
            station.players = Some(entry.players);
            station.tags = entry
                .codebase
                .iter()
                .chain(entry.language.iter())
                .chain(&entry.tags)
                .cloned()
                .collect();
            station.banner.clone_from(&entry.banner_url);
        }
        for station in &mut stations {
            if station.name.trim().is_empty() {
                station.name = mirror_display_host(&station.address);
            }
            if let Some(p) = self.probes.get(&station.address) {
                station.online = Some(p.online);
                station.latency = p.rtt_ms;
                station.players = p.status.as_ref().map(|s| s.players);
                if let Some(s) = &p.status {
                    if let Some(url) = &s.banner_url {
                        station.banner = Some(url.clone());
                    }
                    if let Some(tagline) = &s.tagline {
                        station.description.clone_from(tagline);
                    }
                    station.live_name.clone_from(&s.name);
                    for tag in s.codebase.iter().chain(s.language.iter()).chain(&s.tags) {
                        if !station.tags.contains(tag) {
                            station.tags.push(tag.clone());
                        }
                    }
                }
            } else if let Some(result) = self.byond_probes.get(&station.address) {
                station.online = Some(result.is_ok());
                if let Ok(p) = result {
                    station.players = p.players.map(u64::from);
                    station.latency = Some(p.rtt_ms);
                }
            }
        }
        stations
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        rt: &tokio::runtime::Handle,
        config: &mut AppConfig,
        gpu_info: &GpuBackendInfo,
        _dt: f32,
        now_s: f64,
    ) -> (Vec<LauncherAction>, bool) {
        self.ensure_hero_texture(ctx);
        if !self.offline_preview {
            self.trigger_status_polls(rt, config, now_s);
            self.trigger_directory_poll(rt, config, now_s);
        }
        let mut actions = Vec::new();
        self.poll_probes(config, &mut actions);
        self.flush_pending_banners(ctx);
        let locale = UiLocale::from_code(&config.locale);
        let colors = ThemeColors::launcher(ctx.style().visuals.dark_mode);
        let stations = self.stations(config);
        let selected = self
            .selected_station_addr
            .as_ref()
            .and_then(|addr| stations.iter().position(|s| &s.address == addr))
            .or_else(|| stations.iter().position(|s| s.featured))
            .unwrap_or(0);
        let station = stations.get(selected);
        if !self.auth_modal_open
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K))
        {
            self.quick_connect_open = !self.quick_connect_open;
        }
        if let Some(url) = station
            .and_then(|s| s.banner.as_deref())
            .filter(|_| !self.offline_preview)
        {
            self.ensure_banner_texture(rt, url);
        }
        let scrim_top = egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(colors.bg_canvas))
            .show(ctx, |ui| {
                let bounds = ui.max_rect();
                let compact = bounds.width() < 780.;
                let inset = (bounds.width() * 0.043).clamp(18., 86.);
                let header_h = if compact { 60. } else { 76. };
                let footer_h = 34.;
                let ribbon_h = (bounds.height() * 0.205).clamp(136., 238.);
                let stage = Rect::from_min_max(
                    bounds.left_top() + egui::vec2(0., header_h),
                    bounds.right_bottom() - egui::vec2(0., ribbon_h + footer_h),
                );
                let header = Rect::from_min_max(bounds.min, stage.right_top());
                self.header(ui, header, inset, config, locale, &mut actions);
                self.stage(ui, stage, inset, station, rt, config, locale, &mut actions);
                let ribbon = Rect::from_min_max(
                    stage.left_bottom(),
                    bounds.right_bottom() - egui::vec2(0., footer_h),
                );
                self.ribbon(ui, ribbon, inset, &stations, selected, locale);
                let footer = Rect::from_min_max(ribbon.left_bottom(), bounds.max);
                let p = ui.painter();
                p.hline(
                    footer.x_range(),
                    footer.top(),
                    colors.border_subtle_stroke(),
                );
                let left = if gpu_info.adapter_name.trim().is_empty() {
                    "DMRun Native".into()
                } else {
                    format!(
                        "{}   /   {}",
                        shorten_gpu_name(&gpu_info.adapter_name),
                        gpu_info.backend
                    )
                };
                p.text(
                    footer.left_center() + egui::vec2(inset, 0.),
                    egui::Align2::LEFT_CENTER,
                    left,
                    egui::FontId::monospace(11.),
                    colors.text_muted,
                );
                if let Some(mirror) = &self.directory_active_mirror {
                    fitted_text(
                        p,
                        Rect::from_min_max(
                            egui::pos2(footer.center().x, footer.top()),
                            footer.max - egui::vec2(inset, 0.),
                        ),
                        &mirror_display_host(mirror),
                        egui::FontId::monospace(11.),
                        colors.text_muted,
                        egui::Align2::RIGHT_CENTER,
                    );
                }
                stage.top()
            })
            .inner;
        if self.auth_modal_open {
            self.show_auth_modal(ctx, rt, config, locale, &mut actions);
        } else if self.quick_connect_open {
            self.show_quick_connect_modal(ctx, scrim_top, rt, config, locale, &mut actions);
        } else if self.mirror_editor_open {
            self.mirror_manager(ctx, scrim_top, rt, config, locale, now_s, &mut actions);
        } else if self.inspector_open {
            if let Some(s) = station {
                let closed = sheet(
                    ctx,
                    scrim_top,
                    "station-inspector",
                    locale.tr("站点档案", "Station dossier"),
                    600.,
                    |ui| {
                        ui.heading(&s.name);
                        ui.label(&s.address);
                        ui.separator();
                        if !s.live_name.is_empty() {
                            ui.label(&s.live_name);
                        }
                        ui.label(&s.description);
                        ui.horizontal_wrapped(|ui| {
                            for tag in &s.tags {
                                pill_badge(ui, tag, colors.accent_cyan);
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(locale.tr("进入空间站", "Play station")).clicked() {
                                self.inspector_open = false;
                                self.connect_or_prompt(
                                    rt,
                                    config,
                                    &s.address,
                                    &s.name,
                                    &mut actions,
                                );
                            }
                            if ui.button(s.save_label(locale)).clicked() {
                                toggle_favorite(config, s, &mut actions);
                            }
                            if ui.button(locale.tr("账号登录", "Sign in")).clicked() {
                                self.inspector_open = false;
                                self.open_auth_modal(rt, s.address.clone(), s.name.clone());
                            }
                            if self.has_session_for(config, &s.address)
                                && ui.button(locale.tr("退出登录", "Sign out")).clicked()
                            {
                                self.sign_out_server(rt, config, &s.address, locale, &mut actions);
                            }
                        });
                    },
                );
                self.inspector_open &= !closed;
            } else {
                self.inspector_open = false;
            }
        } else if self.active_nav != NavSection::Discover {
            let section = self.active_nav;
            let closed = sheet(
                ctx,
                scrim_top,
                match section {
                    NavSection::Favorites => "directory",
                    NavSection::LocalWorlds => "worlds",
                    NavSection::DirectConnect => "direct",
                    NavSection::Atelier => "atelier",
                    NavSection::Operator => "operator",
                    _ => "settings",
                },
                section_title(section, locale),
                if matches!(
                    section,
                    NavSection::Atelier | NavSection::LocalWorlds | NavSection::Operator
                ) {
                    760.
                } else {
                    600.
                },
                |ui| match section {
                    NavSection::Favorites => {
                        self.station_browser(ui, &stations, rt, config, locale, now_s, &mut actions)
                    }
                    NavSection::DirectConnect => self.direct(ui, rt, config, locale, &mut actions),
                    NavSection::LocalWorlds => self.local(ui, rt, config, locale, &mut actions),
                    NavSection::Atelier => {
                        self.atelier(ui, rt, config, locale, now_s, &mut actions)
                    }
                    NavSection::Operator => {
                        self.operator(ui, rt, config, locale, now_s, &mut actions)
                    }
                    NavSection::Settings => {
                        self.controls(ui, config, gpu_info, locale, &mut actions)
                    }
                    NavSection::Replays => self.replays.browse(ui, &mut actions),
                    NavSection::Discover => {}
                },
            );
            if closed {
                self.active_nav = NavSection::Discover;
            }
        }
        self.atelier_open &= self.active_nav == NavSection::Atelier;
        let animating = self.sso.is_some() || self.auth_busy || self.code_cooldown_until.is_some();
        if animating {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        (actions, animating)
    }

    fn clear_transient_sheets(&mut self) {
        self.inspector_open = false;
        self.quick_connect_open = false;
        self.mirror_editor_open = false;
    }

    fn header(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        inset: f32,
        config: &mut AppConfig,
        l: UiLocale,
        actions: &mut Vec<LauncherAction>,
    ) {
        let c = ThemeColors::launcher(ui.visuals().dark_mode);
        let compact = rect.width() < 780.;
        let p = ui.painter().clone();
        let x = rect.left() + inset;
        let y = rect.center().y;
        let mark = Rect::from_center_size(egui::pos2(x + 16., y), Vec2::splat(32.));
        paint_icon(&p, mark, VectorIcon::OrbitMark, c.accent_cyan);
        let brand_right = if rect.width() >= 860. {
            p.text(
                egui::pos2(x + 42., y - 1.),
                egui::Align2::LEFT_CENTER,
                "DMRun",
                semibold_font_id(25.),
                c.text_primary,
            )
            .right()
        } else {
            mark.right()
        };
        let nav = [
            (NavSection::Discover, "探索", "Discover"),
            (NavSection::Favorites, "站点", "Stations"),
            (NavSection::DirectConnect, "直连", "Direct"),
            (NavSection::Atelier, "工坊", "Workshop"),
            (NavSection::Replays,"回放","Replays"),
        ];
        let right = rect.right() - inset;
        let step = if compact { 32. } else { 42. };
        let left_limit = brand_right + 10.;
        let right_limit = right - step * if compact { 2. } else { 3. } - 10.;
        let width = (right_limit - left_limit).clamp(0., 84. * nav.len() as f32 + 8.);
        let left = (rect.center().x - width * 0.5)
            .clamp(left_limit, (right_limit - width).max(left_limit));
        let group = Rect::from_min_size(egui::pos2(left, y - 19.), egui::vec2(width, 38.));
        let w = (width - 8.).max(0.) / nav.len() as f32;
        p.rect_filled(group, 20., c.bg_elevated);
        p.rect_stroke(
            group,
            20.,
            c.border_subtle_stroke(),
            egui::StrokeKind::Inside,
        );
        for (idx, (section, zh, en)) in nav.into_iter().enumerate() {
            let cell = Rect::from_center_size(
                egui::pos2(group.left() + 4. + (idx as f32 + 0.5) * w, y),
                egui::vec2(w, 30.),
            );
            let resp = ui
                .interact(cell, ui.id().with(("atlas-nav", idx)), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let active = section == self.active_nav
                || (section == NavSection::Atelier
                    && matches!(
                        self.active_nav,
                        NavSection::LocalWorlds | NavSection::Operator
                    ));
            if active || resp.hovered() {
                p.rect_filled(cell, 16., if active { c.text_primary } else { c.bg_hover });
            }
            p.text(
                cell.center(),
                egui::Align2::CENTER_CENTER,
                l.tr(zh, en),
                semibold_font_id(if compact { 12. } else { 14. }),
                if active {
                    c.bg_canvas
                } else {
                    c.text_secondary
                },
            );
            if resp.clicked() {
                self.clear_transient_sheets();
                self.active_nav = section;
            }
        }
        let mut x = right;
        for (icon, tip) in [
            (VectorIcon::Settings, l.tr("快捷设置", "Quick settings")),
            (
                VectorIcon::Search,
                l.tr("快速连接 · Ctrl+K", "Quick connect · Ctrl+K"),
            ),
            (VectorIcon::Globe, l.tr("切换语言 · EN", "Language · 中文")),
        ] {
            if compact && icon == VectorIcon::Globe {
                continue;
            }
            let cell =
                Rect::from_center_size(egui::pos2(x - step * 0.5, y), Vec2::splat(step - 2.));
            let hit = ui
                .interact(cell, ui.id().with(tip), egui::Sense::click())
                .on_hover_text(tip)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if hit.hovered() {
                p.rect_filled(cell, 20., c.bg_hover);
            }
            if icon == VectorIcon::Globe {
                p.text(
                    cell.center(),
                    egui::Align2::CENTER_CENTER,
                    l.short_label(),
                    semibold_font_id(14.),
                    c.text_primary,
                );
            } else {
                paint_icon(
                    &p,
                    Rect::from_center_size(cell.center(), Vec2::splat(18.)),
                    icon,
                    c.text_primary,
                );
            }
            if hit.clicked() {
                if matches!(icon, VectorIcon::Settings | VectorIcon::Search) {
                    self.clear_transient_sheets();
                }
                match icon {
                    VectorIcon::Settings => self.active_nav = NavSection::Settings,
                    VectorIcon::Search => self.quick_connect_open = true,
                    _ => {
                        config.locale = l.toggle().as_code().into();
                        actions.push(LauncherAction::SaveConfig);
                    }
                }
            }
            x -= step;
        }
        if x - group.right() > 205. {
            let utilities = Rect::from_min_max(
                egui::pos2(x - 205., rect.top()),
                egui::pos2(x - 8., rect.bottom()),
            );
            let mut controls = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("header-display")
                    .max_rect(utilities)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
            );
            crate::ui::theme::apply_launcher_visuals(&mut controls);
            let mut changed = crate::ui::theme::scale_selector(&mut controls, &mut config.ui_scale);
            controls.menu_button(l.tr("外观", "Theme"), |ui| {
                changed |= choose_theme(ui, &mut config.theme_mode, l);
            });
            if changed {
                actions.push(LauncherAction::SaveConfig);
            }
        }
    }

    fn art(&self, station: &Station) -> Option<&egui::TextureHandle> {
        station
            .banner
            .as_ref()
            .and_then(|url| self.banner_textures.get(url.trim()))
            .and_then(Option::as_ref)
            .or_else(|| {
                station
                    .featured
                    .then_some(self.hero_texture.as_ref())
                    .flatten()
            })
    }

    fn stage(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        inset: f32,
        station: Option<&Station>,
        rt: &tokio::runtime::Handle,
        config: &mut AppConfig,
        l: UiLocale,
        actions: &mut Vec<LauncherAction>,
    ) {
        let dark = ui.visuals().dark_mode;
        let c = ThemeColors::launcher(dark);
        let p = ui.painter().with_clip_rect(rect);
        let portrait = rect.height() > rect.width() * 0.70;
        let tightly = rect.height() < 400.;
        let base = if dark {
            Color32::from_rgb(15, 17, 24)
        } else {
            Color32::from_rgb(244, 240, 231)
        };
        let art_rect = if portrait {
            Rect::from_min_max(
                rect.min,
                egui::pos2(rect.right(), rect.top() + rect.height() * 0.76),
            )
        } else {
            Rect::from_min_max(
                egui::pos2(rect.left() + rect.width() * 0.18, rect.top()),
                rect.max,
            )
        };
        let art = station
            .and_then(|s| self.art(s))
            .map(|tex| (tex.id(), tex.size_vec2()));
        let seed = station.map_or(0, |s| art_seed(&s.address));
        let next = Backdrop { art, seed };
        if self.current_art != Some(next) {
            self.previous_art = self.current_art;
            self.current_art = Some(next);
            self.art_changed = ui.input(|i| i.time);
        }
        p.rect_filled(rect, 0., base);
        let fraction = ((ui.input(|i| i.time) - self.art_changed) as f32 / 0.32).clamp(0., 1.);
        if fraction < 1.
            && let Some(prev) = self.previous_art
        {
            draw_backdrop(&p, art_rect, prev, 1.);
            draw_backdrop(&p, art_rect, next, fraction);
            ui.ctx().request_repaint();
        } else {
            draw_backdrop(&p, art_rect, next, 1.);
        }
        if portrait {
            gradient(
                &p,
                art_rect,
                true,
                base,
                &[(0., 0), (0.38, 0), (0.69, 195), (0.86, 252), (1., 255)],
            );
        } else {
            gradient(
                &p,
                art_rect,
                false,
                base,
                &[
                    (0., 255),
                    (0.16, 252),
                    (0.32, 219),
                    (0.48, 75),
                    (0.65, 0),
                    (1., 0),
                ],
            );
        }
        let content_w = if portrait {
            rect.width() - 2. * inset
        } else {
            (rect.width() * 0.49 - inset).max(335.)
        };
        let x = rect.left() + inset;
        let bottom = rect.bottom()
            - if tightly {
                18.
            } else {
                (rect.height() * 0.085).clamp(24., 70.)
            };
        let button_h = if tightly { 40. } else { 48. };
        let button_top = bottom - button_h;
        let subtitle_h = if tightly { 24. } else { 43. };
        let meta_top = button_top - if tightly { 29. } else { 44. };
        let title_bottom = meta_top - subtitle_h - 6.;
        let title_size = (rect.width() * 0.058)
            .clamp(38., 104.)
            .min(rect.height() * 0.165);
        let title = station.map_or(l.tr("选择空间站", "Choose a station"), |s| {
            s.name.strip_suffix(" · DMRun").unwrap_or(&s.name)
        });
        let title_galley = typeset(
            &p,
            title,
            semibold_font_id(title_size),
            c.text_primary,
            content_w,
            2,
        );
        // Balance a lone short final word against the first line of a display title.
        let title_galley = if let [first, last] = title_galley.rows.as_slice()
            && last.rect.width() < first.rect.width() * 0.40
        {
            let balanced = typeset(
                &p,
                title,
                semibold_font_id(title_size),
                c.text_primary,
                content_w * 0.84,
                2,
            );
            if balanced.elided {
                title_galley
            } else {
                balanced
            }
        } else {
            title_galley
        };
        let title_y = title_bottom - title_galley.size().y;
        p.galley(egui::pos2(x, title_y), title_galley, c.text_primary);
        let label = if station.is_some_and(|s| s.featured) {
            l.tr("精选空间站", "Featured station")
        } else {
            l.tr("当前空间站", "Selected station")
        };
        let eyebrow = egui::pos2(x, (title_y - 18.).max(rect.top() + 14.));
        p.line_segment(
            [eyebrow, eyebrow + egui::vec2(28., 0.)],
            Stroke::new(3_f32, c.accent_cyan),
        );
        p.text(
            eyebrow + egui::vec2(40., 0.),
            egui::Align2::LEFT_CENTER,
            label,
            semibold_font_id(14.),
            c.accent_cyan,
        );
        if let Some(s) = station {
            let desc = if !s.live_name.is_empty() {
                &s.live_name
            } else {
                &s.description
            };
            fitted_text(
                &p,
                Rect::from_min_size(
                    egui::pos2(x, title_bottom + 2.),
                    egui::vec2(content_w, subtitle_h),
                ),
                desc,
                egui::FontId::proportional(if tightly { 13. } else { 16. }),
                c.text_secondary,
                egui::Align2::LEFT_CENTER,
            );
            let online_color = match s.online {
                Some(true) => c.status_online,
                Some(false) => c.status_coral,
                None => c.text_muted,
            };
            let y = meta_top + 8.;
            p.circle_filled(egui::pos2(x + 4., y), 4., online_color);
            let mut details = vec![s.status_label(l).to_owned()];
            if let Some(players) = s.players {
                details.push(format!(
                    "{players} {}",
                    l.tr("名玩家", if players == 1 { "player" } else { "players" })
                ));
            }
            if let Some(ms) = s.latency {
                details.push(format!("{ms:.0} ms"));
            }
            details.extend(s.tags.iter().take(3).cloned());
            fitted_text(
                &p,
                Rect::from_center_size(
                    egui::pos2(x + 16. + (content_w - 16.) * 0.5, y),
                    egui::vec2(content_w - 16., 22.),
                ),
                &details.join("   /   "),
                egui::FontId::proportional(13.),
                c.text_secondary,
                egui::Align2::LEFT_CENTER,
            );
        }
        let cmd = Rect::from_min_size(
            egui::pos2(x, button_top),
            egui::vec2(if tightly { 150. } else { 180. }, button_h),
        );
        let play = ui
            .interact(cmd, ui.id().with("stage-play"), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let (bg, ink) = primary_cta_colors(dark, play.hovered());
        p.rect_filled(cmd, 5., bg);
        let label = if station.is_some() {
            l.tr("进入空间站", "Play station")
        } else {
            l.tr("浏览目录", "Browse stations")
        };
        paint_cta_label(&p, cmd, VectorIcon::Play, label, 16., ink);
        if play.clicked() {
            if let Some(s) = station {
                self.connect_or_prompt(rt, config, &s.address, &s.name, actions);
            } else {
                self.active_nav = NavSection::Favorites;
            }
        }
        if station.is_some() {
            let info = Rect::from_min_size(
                cmd.right_top() + egui::vec2(12., 0.),
                egui::vec2(118., button_h),
            );
            let hit = ui
                .interact(info, ui.id().with("stage-inspector"), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            p.rect_stroke(
                info,
                5.,
                Stroke::new(1_f32, c.text_muted),
                egui::StrokeKind::Inside,
            );
            if hit.hovered() {
                p.rect_filled(info, 5., c.bg_hover);
            }
            p.text(
                info.center(),
                egui::Align2::CENTER_CENTER,
                l.tr("站点档案", "Dossier"),
                semibold_font_id(14.),
                c.text_primary,
            );
            if hit.clicked() {
                self.inspector_open = true;
            }
        }
        // Viewfinder marks stay inside the artwork and scale independently of its crop.
        let film = if portrait {
            Rect::from_min_max(
                rect.left_top(),
                egui::pos2(rect.right(), rect.top() + rect.height() * 0.33),
            )
        } else {
            Rect::from_min_max(
                egui::pos2(rect.left() + rect.width() * 0.62, rect.top()),
                rect.max,
            )
        };
        let frame = film.shrink2(egui::vec2(inset * 0.7, if tightly { 18. } else { 34. }));
        for (pos, dx, dy) in [
            (frame.left_top(), 1., 1.),
            (frame.right_top(), -1., 1.),
            (frame.right_bottom(), -1., -1.),
            (frame.left_bottom(), 1., -1.),
        ] {
            let stroke = Stroke::new(1_f32, Color32::from_white_alpha(145));
            p.line_segment([pos, pos + egui::vec2(dx * 13., 0.)], stroke);
            p.line_segment([pos, pos + egui::vec2(0., dy * 13.)], stroke);
        }
    }
    fn ribbon(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        inset: f32,
        stations: &[Station],
        selected: usize,
        l: UiLocale,
    ) {
        let c = ThemeColors::launcher(ui.visuals().dark_mode);
        let p = ui.painter().clone();
        p.rect_filled(rect, 0., c.bg_canvas);
        p.hline(rect.x_range(), rect.top(), c.border_subtle_stroke());
        let inner = rect.shrink2(egui::vec2(inset, (rect.height() * 0.12).clamp(12., 26.)));
        let y = inner.top() + 13.;
        p.text(
            egui::pos2(inner.left(), y),
            egui::Align2::LEFT_CENTER,
            l.tr("站点航线", "Station line"),
            semibold_font_id(21.),
            c.text_primary,
        );
        let nav = Rect::from_min_size(
            egui::pos2(inner.right() - 110., inner.top() - 2.),
            egui::vec2(110., 30.),
        );
        let hit = ui
            .interact(nav, ui.id().with("open-hub"), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        p.text(
            nav.right_center() - egui::vec2(23., 0.),
            egui::Align2::RIGHT_CENTER,
            l.tr("社区目录", "Directory"),
            semibold_font_id(14.),
            c.text_secondary,
        );
        paint_icon(
            &p,
            Rect::from_center_size(nav.right_center() - egui::vec2(8., 0.), Vec2::splat(14.)),
            VectorIcon::ExternalLink,
            c.accent_cyan,
        );
        if hit.clicked() {
            self.active_nav = NavSection::Favorites;
            self.directory_only = true;
        }
        let track = Rect::from_min_max(inner.left_top() + egui::vec2(0., 40.), inner.max);
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("ribbon")
                .max_rect(track)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let slots = ((track.width() + 12.) / 292.).floor().clamp(1., 4.) as usize;
        let visible = slots.min(stations.len() + 1);
        let width = (track.width() - 12. * (visible - 1) as f32) / visible as f32;
        let mut scroll = 0.;
        if visible < stations.len() + 1 {
            for (offset, direction, tip) in [
                (72., 1., l.tr("向前浏览", "Scroll back")),
                (38., -1., l.tr("向后浏览", "Scroll forward")),
            ] {
                let center = egui::pos2(nav.left() - offset, y);
                let arrow = Rect::from_center_size(center, Vec2::splat(30.));
                let hit = ui
                    .interact(arrow, ui.id().with(tip), egui::Sense::click())
                    .on_hover_text(tip);
                p.circle_stroke(center, 13., c.border_subtle_stroke());
                let stroke = Stroke::new(
                    1.5_f32,
                    if hit.hovered() {
                        c.accent_cyan
                    } else {
                        c.text_primary
                    },
                );
                let point = center - egui::vec2(direction * 2.5, 0.);
                p.line_segment([center + egui::vec2(direction * 2., -4.), point], stroke);
                p.line_segment([point, center + egui::vec2(direction * 2., 4.)], stroke);
                if hit.clicked() {
                    scroll = direction * (width + 12.);
                }
            }
        }
        let h = track.height() - 5.;
        egui::ScrollArea::horizontal()
            .id_salt("destinations")
            .auto_shrink([false, false])
            .show(&mut row, |ui| {
                ui.spacing_mut().item_spacing.x = 12.;
                if scroll != 0. {
                    ui.scroll_with_delta(egui::vec2(scroll, 0.));
                }
                for (idx, s) in stations.iter().enumerate() {
                    let (r, hit) =
                        ui.allocate_exact_size(egui::vec2(width, h), egui::Sense::click());
                    let hit = hit
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(&s.name);
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(r));
                    p.rect_filled(
                        r,
                        3.,
                        if hit.hovered() {
                            c.bg_hover
                        } else {
                            c.bg_elevated
                        },
                    );
                    let thumb_w = (width * 0.32).min(h * 1.55);
                    let thumb = Rect::from_min_size(r.min, egui::vec2(thumb_w, h));
                    draw_backdrop(
                        &p,
                        thumb,
                        Backdrop {
                            art: self.art(s).map(|t| (t.id(), t.size_vec2())),
                            seed: art_seed(&s.address),
                        },
                        1.,
                    );
                    let x = thumb.right() + 14.;
                    let w = r.right() - x - 12.;
                    let title = typeset(
                        &p,
                        &s.name,
                        semibold_font_id(if width > 430. { 19. } else { 15. }),
                        c.text_primary,
                        w,
                        2,
                    );
                    let text_y = r.center().y - (title.size().y + 18.) * 0.5;
                    let address_y = text_y + title.size().y;
                    p.galley(egui::pos2(x, text_y), title, c.text_primary);
                    fitted_text(
                        &p,
                        Rect::from_min_size(egui::pos2(x, address_y), egui::vec2(w, 19.)),
                        &mirror_display_host(&s.address),
                        egui::FontId::monospace(11.),
                        c.text_muted,
                        egui::Align2::LEFT_CENTER,
                    );
                    if idx == selected {
                        p.rect_stroke(
                            r,
                            3.,
                            Stroke::new(1.5_f32, c.accent_cyan),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if hit.clicked() {
                        self.selected_station_addr = Some(s.address.clone());
                        self.last_poll_s = -100.;
                    }
                }
                let (r, hit) = ui.allocate_exact_size(egui::vec2(width, h), egui::Sense::click());
                let p = ui.painter();
                p.rect_stroke(r, 3., c.border_subtle_stroke(), egui::StrokeKind::Inside);
                if hit.hovered() {
                    p.rect_filled(r, 3., c.bg_hover);
                }
                let center = r.left_center() + egui::vec2(40., 0.);
                p.circle_stroke(center, 19., Stroke::new(1_f32, c.text_muted));
                paint_icon(
                    p,
                    Rect::from_center_size(center, Vec2::splat(15.)),
                    VectorIcon::Plus,
                    c.accent_cyan,
                );
                p.text(
                    center + egui::vec2(34., 0.),
                    egui::Align2::LEFT_CENTER,
                    l.tr("添加空间站", "Add station"),
                    semibold_font_id(15.),
                    c.text_secondary,
                );
                if hit.clicked() {
                    self.active_nav = NavSection::Favorites;
                    self.add_open = true;
                    self.directory_only = false;
                }
            });
    }

    fn station_browser(
        &mut self,
        ui: &mut egui::Ui,
        stations: &[Station],
        rt: &tokio::runtime::Handle,
        config: &mut AppConfig,
        l: UiLocale,
        now: f64,
        actions: &mut Vec<LauncherAction>,
    ) {
        let c = ThemeColors::launcher(ui.visuals().dark_mode);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.directory_only, false, l.tr("我的收藏", "Saved"));
            ui.selectable_value(
                &mut self.directory_only,
                true,
                l.tr("社区目录", "Directory"),
            );
            if ui.button(l.tr("添加地址", "Add address")).clicked() {
                self.add_open = !self.add_open;
            }
            if ui.button(l.tr("镜像管理", "Hub mirrors")).clicked() {
                self.mirror_editor_open = true;
            }
            if ui.button(l.tr("刷新", "Refresh")).clicked() {
                self.force_refresh_directory(rt, config, now);
                self.force_refresh_probes(rt, config, now);
            }
        });
        if self.add_open {
            ui.add_space(10.);
            ui.add(
                egui::TextEdit::singleline(&mut self.fav_name_input)
                    .hint_text(l.tr("站点名称", "Station name"))
                    .desired_width(f32::INFINITY),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.fav_addr_input)
                    .hint_text(l.tr("服务器地址", "Server address"))
                    .desired_width(f32::INFINITY),
            );
            if ui.button(l.tr("保存站点", "Save station")).clicked() {
                let addr = self.fav_addr_input.trim();
                match parse_address(addr) {
                    Ok(_) => {
                        let name = self.fav_name_input.trim();
                        config.add_favorite(
                            if name.is_empty() { addr } else { name }.into(),
                            addr.into(),
                            String::new(),
                        );
                        self.selected_station_addr = Some(addr.into());
                        self.last_poll_s = -100.;
                        actions.push(LauncherAction::SaveConfig);
                        self.fav_addr_input.clear();
                        self.fav_name_input.clear();
                        self.add_open = false;
                        self.directory_only = false;
                    }
                    Err(e) => actions.push(LauncherAction::Toast(e, ToastSeverity::Error)),
                }
            }
        }
        ui.add_space(8.);
        if self.directory_only {
            if self.directory_loading {
                ui.spinner();
            }
            if let Some(error) = &self.directory_error {
                ui.colored_label(c.status_amber, error);
            }
            if let Some(active) = &self.directory_active_mirror {
                ui.label(mirror_display_host(active));
            }
        }
        let directory_keys: HashSet<_> = self
            .directory_servers
            .iter()
            .map(|s| station_key(&s.address))
            .collect();
        let mut count = 0;
        let directory_only = self.directory_only;
        for s in stations.iter().filter(|s| {
            if directory_only {
                directory_keys.contains(&station_key(&s.address))
            } else {
                s.saved
            }
        }) {
            count += 1;
            ui.separator();
            ui.add_space(4.);
            ui.label(egui::RichText::new(&s.name).font(semibold_font_id(20.)));
            ui.label(&s.address);
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(c.text_secondary, s.status_label(l));
                if let Some(n) = s.players {
                    ui.label(format!("{n} {}", l.tr("名玩家", "players")));
                }
                for tag in &s.tags {
                    ui.colored_label(c.accent_cyan, tag);
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui.button(l.tr("进入空间站", "Play station")).clicked() {
                    self.selected_station_addr = Some(s.address.clone());
                    self.connect_or_prompt(rt, config, &s.address, &s.name, actions);
                }
                if ui.button(l.tr("在舞台查看", "Show on stage")).clicked() {
                    self.selected_station_addr = Some(s.address.clone());
                    self.active_nav = NavSection::Discover;
                    self.last_poll_s = -100.;
                }
                if ui.button(s.save_label(l)).clicked() {
                    toggle_favorite(config, s, actions);
                }
            });
            ui.add_space(8.);
        }
        if count == 0 {
            ui.label(l.tr("暂无站点", "No stations to display"));
        }
    }

    fn mirror_manager(
        &mut self,
        ctx: &egui::Context,
        scrim_top: f32,
        rt: &tokio::runtime::Handle,
        config: &mut AppConfig,
        l: UiLocale,
        now: f64,
        actions: &mut Vec<LauncherAction>,
    ) {
        let mut changed = false;
        let close = sheet(
            ctx,
            scrim_top,
            "hub-mirrors",
            l.tr("社区镜像", "Hub mirrors"),
            600.,
            |ui| {
                let c = ThemeColors::launcher(ui.visuals().dark_mode);
                ui.label(l.tr("镜像按以下顺序查询。", "Mirrors are queried in this order."));
                let mut remove = None;
                for (i, url) in config.directory_mirrors.iter().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button(l.tr("移除", "Remove")).clicked() {
                            remove = Some(i);
                        }
                        ui.label(url);
                    });
                }
                if let Some(i) = remove {
                    config.directory_mirrors.remove(i);
                    changed = true;
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.mirror_input)
                        .desired_width(f32::INFINITY)
                        .hint_text("https://…/api/v1/servers"),
                );
                ui.horizontal_wrapped(|ui| {
                    if ui.button(l.tr("添加镜像", "Add mirror")).clicked() {
                        match normalize_directory_mirror_url(&self.mirror_input) {
                            Ok(url) => {
                                config.directory_mirrors.retain(|m| {
                                    normalize_directory_mirror_url(m).ok().as_ref() != Some(&url)
                                });
                                config.directory_mirrors.insert(0, url);
                                self.mirror_input.clear();
                                changed = true;
                            }
                            Err(e) => actions.push(LauncherAction::Toast(e, ToastSeverity::Error)),
                        }
                    }
                    if ui
                        .button(l.tr("恢复默认镜像", "Restore defaults"))
                        .clicked()
                    {
                        config.directory_mirrors = default_directory_mirrors();
                        changed = true;
                    }
                });
                ui.separator();
                ui.heading(l.tr("已发现的社区镜像", "Discovered mirrors"));
                for mirror in &self.discovered_mirrors {
                    ui.horizontal_wrapped(|ui| {
                        if !mirror.region.is_empty() {
                            pill_badge(ui, &mirror.region, c.accent_cyan);
                        }
                        ui.label(mirror_display_host(&mirror.url))
                            .on_hover_text(&mirror.url);
                        ui.label(&mirror.operator);
                        if let Ok(url) = normalize_directory_mirror_url(&mirror.url) {
                            if ui.small_button(l.tr("设为首选", "Prioritize")).clicked() {
                                config.directory_mirrors.retain(|m| {
                                    normalize_directory_mirror_url(m).ok().as_ref() != Some(&url)
                                });
                                config.directory_mirrors.insert(0, url);
                                changed = true;
                            }
                        }
                    });
                }
            },
        );
        if changed {
            actions.push(LauncherAction::SaveConfig);
            self.force_refresh_directory(rt, config, now);
        }
        self.mirror_editor_open &= !close;
    }

    fn direct(
        &mut self,
        ui: &mut egui::Ui,
        rt: &tokio::runtime::Handle,
        config: &mut AppConfig,
        l: UiLocale,
        actions: &mut Vec<LauncherAction>,
    ) {
        ui.label(l.tr("服务器地址", "Server address"));
        let enter = ui
            .add(egui::TextEdit::singleline(&mut self.direct_input).desired_width(f32::INFINITY))
            .lost_focus()
            && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.small("http(s)://   ·   ws(s)://   ·   dmrun://   ·   byond://");
        ui.label(l.tr("免密服务器昵称", "Player name for legacy servers"));
        if ui.text_edit_singleline(&mut config.player_name).changed() {
            actions.push(LauncherAction::SaveConfig);
        }
        let addr = self.direct_input.trim().to_owned();
        ui.horizontal_wrapped(|ui| {
            if ui.button(l.tr("连接", "Connect")).clicked() || enter {
                self.connect_or_prompt(rt, config, &addr, &addr, actions);
            }
            if let Ok(ParsedAddress::Byond { raw, host, port }) = parse_address(&addr) {
                if ui.button(l.tr("探测 BYOND", "Probe BYOND")).clicked() {
                    self.spawn_byond_probe(rt, raw, host, port);
                }
            } else if ui.button(l.tr("账号登录", "Sign in")).clicked() {
                self.open_auth_modal(rt, addr.clone(), addr.clone());
            }
        });
        if let Some(p) = self.byond_probe(&addr) {
            match p {
                Ok(p) => {
                    ui.label(format!(
                        "{}   /   {:.0} ms",
                        p.version.as_deref().unwrap_or("BYOND"),
                        p.rtt_ms
                    ));
                    if let Some(n) = p.players {
                        ui.label(format!("{n} {}", l.tr("名玩家", "players")));
                    }
                    if let Some(mode) = &p.mode {
                        ui.label(mode);
                    }
                }
                Err(e) => {
                    ui.label(e);
                }
            }
        }
        if !config.recent_addresses.is_empty() {
            ui.separator();
            ui.label(l.tr("最近连接", "Recent connections"));
            for addr in config.recent_addresses.clone() {
                if ui.link(&addr).clicked() {
                    self.direct_input = addr.clone();
                    self.connect_or_prompt(rt, config, &addr, &addr, actions);
                }
            }
        }
    }

    fn local(
        &mut self,
        ui: &mut egui::Ui,
        rt: &tokio::runtime::Handle,
        config: &mut AppConfig,
        l: UiLocale,
        actions: &mut Vec<LauncherAction>,
    ) {
        ui.add_space(4.);
        if ui.button(l.tr("← 返回工坊", "← Back to Workshop")).clicked() {
            self.active_nav = NavSection::Atelier;
            return;
        }
        ui.add_space(6.);
        ui.label(l.tr(
            "浏览本地文件夹，选择 .dme 世界。",
            "Browse a folder and select a .dme world.",
        ));
        let path_edit =
            ui.add(egui::TextEdit::singleline(&mut self.world_dir).desired_width(f32::INFINITY));
        let enter = path_edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let mut visit = None;
        ui.horizontal(|ui| {
            if ui.button(l.tr("打开文件夹", "Open folder")).clicked()
                || enter
                || self.world_entries.is_none()
            {
                visit = Some(PathBuf::from(&self.world_dir));
            }
            if ui.button(l.tr("上一级", "Parent folder")).clicked() {
                visit = PathBuf::from(&self.world_dir)
                    .parent()
                    .map(ToOwned::to_owned);
            }
        });
        if let Some(Ok(entries)) = &self.world_entries {
            for (path, folder) in entries {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                if *folder {
                    if ui.link(format!("{name}/")).clicked() {
                        visit = Some(path.clone());
                    }
                } else if ui
                    .selectable_label(self.world_file.as_ref() == Some(path), name.as_ref())
                    .clicked()
                {
                    self.world_file = Some(path.clone());
                }
            }
            if entries.is_empty() {
                ui.label(l.tr(
                    "此处没有子目录或 .dme 文件",
                    "No folders or .dme files here",
                ));
            }
        } else if let Some(Err(e)) = &self.world_entries {
            ui.label(e);
        }
        if let Some(dir) = visit {
            self.world_dir = dir.display().to_string();
            self.world_file = None;
            self.world_entries = Some(
                std::fs::read_dir(&dir)
                    .map(|entries| {
                        let mut files = entries
                            .flatten()
                            .filter_map(|entry| {
                                let path = entry.path();
                                let folder = path.is_dir();
                                (folder
                                    || path
                                        .extension()
                                        .is_some_and(|e| e.eq_ignore_ascii_case("dme")))
                                .then_some((path, folder))
                            })
                            .collect::<Vec<_>>();
                        files.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                        files
                    })
                    .map_err(|e| e.to_string()),
            );
        }
        ui.separator();
        if let Some(path) = &self.world_file {
            ui.label(l.tr(
                "在终端启动世界，再连接本地服务。",
                "Start the world in a terminal, then connect below.",
            ));
            ui.monospace(format!("dmrun run \"{}\" --http 8380", path.display()));
        }
        if ui
            .button(l.tr(
                "连接本机 · 127.0.0.1:8380",
                "Connect to localhost · 127.0.0.1:8380",
            ))
            .clicked()
        {
            self.connect_or_prompt(
                rt,
                config,
                "http://127.0.0.1:8380",
                l.tr("本地世界", "Local world"),
                actions,
            );
        }
    }

    fn atelier(
        &mut self,
        ui: &mut egui::Ui,
        rt: &tokio::runtime::Handle,
        config: &mut AppConfig,
        l: UiLocale,
        now_s: f64,
        actions: &mut Vec<LauncherAction>,
    ) {
        let c = ThemeColors::launcher(ui.visuals().dark_mode);
        let projects = self
            .detected_workspaces
            .get_or_insert_with(detect_local_workspaces);
        if !self.atelier_open && config.studio_workspace.trim().is_empty() {
            config.studio_workspace = projects.first().map_or(".", |p| &p.path).to_owned();
            self.workspace_assets.invalidate(now_s);
            actions.push(LauncherAction::SaveConfig);
        }
        self.atelier_open = true;
        ui.add_space(8.);
        ui.label(egui::RichText::new(l.tr("工作区", "Workspace")).font(semibold_font_id(17.)));
        let mut changed = ui
            .add(
                egui::TextEdit::singleline(&mut config.studio_workspace)
                    .desired_width(f32::INFINITY),
            )
            .changed();
        ui.horizontal_wrapped(|ui| {
            for project in projects.iter() {
                let label = if project.has_dme {
                    format!("{}  ·  .dme", project.label)
                } else {
                    project.label.clone()
                };
                let selected = config.studio_workspace == project.path;
                if studio_chip(ui, &label, selected, c)
                    .on_hover_text(&project.path)
                    .clicked()
                    && !selected
                {
                    config.studio_workspace.clone_from(&project.path);
                    changed = true;
                }
            }
        });
        if changed {
            actions.push(LauncherAction::SaveConfig);
            self.workspace_assets.invalidate(now_s + 0.35);
        }
        let assets = &mut self.workspace_assets;
        let has_path = !config.studio_workspace.trim().is_empty();
        let refresh = ui
            .horizontal_wrapped(|ui| {
                for (label, count) in [
                    (".dmi", assets.value.map(|v| v.dmi_files)),
                    (".dmm", assets.value.map(|v| v.dmm_files)),
                    (".dme", assets.value.map(|v| v.dme_files)),
                    ("GAGS", assets.value.map(|v| v.gags_json_files)),
                ] {
                    stat_pill(ui, label, count, assets.value.is_some_and(|v| v.truncated));
                }
                let refresh = ui
                    .add_enabled(
                        has_path && !assets.busy,
                        egui::Button::new(l.tr("刷新", "Refresh")),
                    )
                    .clicked();
                if assets.busy {
                    ui.spinner();
                }
                refresh
            })
            .inner;
        if has_path
            && !assets.busy
            && (refresh
                || (!self.offline_preview && assets.value.is_none() && now_s >= assets.next_read_s))
        {
            assets.busy = true;
            let revision = assets.revision;
            let workspace = config.studio_workspace.clone();
            let tx = self.probe_tx.clone();
            let ctx = ui.ctx().clone();
            rt.spawn_blocking(move || {
                let counts = scan_workspace_assets(&workspace);
                let _ = tx.send(ProbeMsg::WorkspaceAssets { revision, counts });
                ctx.request_repaint();
            });
        } else if has_path && !self.offline_preview && assets.value.is_none() && !assets.busy {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(
                (assets.next_read_s - now_s).max(0.),
            ));
        }
        // First-class Workshop cards: Local Worlds & Operator Console
        let mut open_section: Option<NavSection> = None;
        for (target_nav, title, subtitle, action_label) in [
            (
                NavSection::LocalWorlds,
                l.tr("本地世界", "Local Worlds"),
                l.tr(
                    "浏览本地文件夹、选择 .dme 世界并快速连接本机测试服。",
                    "Browse local folders, select a .dme world, and connect to localhost.",
                ),
                l.tr("打开本地世界", "Open Local Worlds"),
            ),
            (
                NavSection::Operator,
                l.tr("服主控制台", "Operator Console"),
                l.tr(
                    "管理本机或远程 VPS 实例、部署分支、PR 测试合并与实时日志。",
                    "Manage local or remote VPS instances, branches, PR test merges, and live logs.",
                ),
                l.tr("打开服主台", "Open Operator"),
            ),
        ] {
            ui.add_space(6.);
            studio_card(ui, c, |ui| {
                let description = |ui: &mut egui::Ui| {
                    ui.label(egui::RichText::new(title).font(semibold_font_id(17.)));
                    ui.colored_label(c.text_secondary, subtitle);
                };
                let mut clicked = false;
                let button = |ui: &mut egui::Ui| {
                    clicked = workshop_primary_button(ui, action_label, true).clicked();
                };
                if ui.available_width() >= 550. {
                    ui.horizontal(|ui| {
                        let desc_w = ui.available_width() - 180.;
                        ui.allocate_ui_with_layout(
                            egui::vec2(desc_w, ui.available_height()),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_min_width(desc_w);
                                ui.set_max_width(desc_w);
                                description(ui);
                            },
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), button);
                    });
                } else {
                    description(ui);
                    ui.horizontal_wrapped(button);
                }
                if clicked {
                    open_section = Some(target_nav);
                }
            });
        }
        if let Some(next_nav) = open_section {
            self.active_nav = next_nav;
        }
        // Built-in Studio tool cards (always native in-app; never launches an external browser)
        for (persona, title, subtitle, action_label) in [
            (
                "atelier-world",
                l.tr("世界建造", "World Builder"),
                l.tr(
                    "布置舱室和气闸，随时进站试走。可另存 DMM 副本。",
                    "Build rooms and airlocks, walk the station, and save a DMM copy.",
                ),
                l.tr("开始建造", "Start building"),
            ),
            (
                "atelier-dmi",
                l.tr("DMI 像素与动画工坊", "DMI Sprite & Animation Atelier"),
                l.tr(
                    "逐帧查看图标状态、方向与动画。",
                    "Inspect icon states, directions and animation frames.",
                ),
                l.tr("打开工坊", "Open Atelier"),
            ),
            (
                "atelier-gags",
                l.tr("GAGS 灰度调色台", "GAGS Palette Studio"),
                l.tr(
                    "调整灰度图层的配色并预览合成效果。",
                    "Edit greyscale layer colors and preview the composite.",
                ),
                l.tr("打开工坊", "Open Atelier"),
            ),
            (
                "atelier-dmm",
                l.tr("DMM 地图速览器", "DMM Map Inspector"),
                l.tr(
                    "浏览地图层级，查看地块与对象。",
                    "Browse map levels and inspect tiles and objects.",
                ),
                l.tr("打开工坊", "Open Atelier"),
            ),
            (
                "developer",
                l.tr("开发者工作台", "Developer Studio"),
                l.tr(
                    "热重载监控 · 性能火焰剖析 · BYOND 516 差异实验室",
                    "Hot Reload · Flame Profiler · BYOND 516 Diff Lab",
                ),
                l.tr("打开工作台", "Open Studio"),
            ),
        ] {
            ui.add_space(6.);
            studio_card(ui, c, |ui| {
                let description = |ui: &mut egui::Ui| {
                    ui.label(egui::RichText::new(title).font(semibold_font_id(17.)));
                    ui.colored_label(c.text_secondary, subtitle);
                };
                let buttons = |ui: &mut egui::Ui| {
                    studio_launch_buttons(ui, action_label, persona, config, false, actions);
                };
                if ui.available_width() >= 550. {
                    ui.horizontal(|ui| {
                        let desc_w = ui.available_width() - 180.;
                        ui.allocate_ui_with_layout(
                            egui::vec2(desc_w, ui.available_height()),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_min_width(desc_w);
                                ui.set_max_width(desc_w);
                                description(ui);
                            },
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), buttons);
                    });
                } else {
                    description(ui);
                    ui.horizontal_wrapped(buttons);
                }
            });
        }
        ui.add_space(10.);
        let path = self.vscode_extension.get_or_insert_with(|| {
            discover_vscode_extension_path().unwrap_or_else(|| PathBuf::from("tools/vscode-dmrun"))
        });
        ui.label(
            egui::RichText::new(format!("VS Code  ·  {}", path.display()))
                .font(egui::FontId::monospace(12.))
                .color(c.text_muted),
        );
        ui.add_space(10.);
    }

    fn operator(
        &mut self,
        ui: &mut egui::Ui,
        rt: &tokio::runtime::Handle,
        config: &mut AppConfig,
        l: UiLocale,
        now_s: f64,
        actions: &mut Vec<LauncherAction>,
    ) {
        let c = ThemeColors::launcher(ui.visuals().dark_mode);
        ui.add_space(4.);
        if ui.button(l.tr("← 返回工坊", "← Back to Workshop")).clicked() {
            self.active_nav = NavSection::Atelier;
            return;
        }
        ui.add_space(6.);
        egui::Frame::NONE
            .fill(c.bg_elevated)
            .stroke(c.border_subtle_stroke())
            .corner_radius(18)
            .inner_margin(3)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (remote, label) in [
                        (false, l.tr("本机原生服主台", "Local Native Studio")),
                        (true, l.tr("连接远程 VPS 服主台", "Remote VPS Studio")),
                    ] {
                        if studio_chip(ui, label, self.operator_remote == remote, c).clicked()
                            && self.operator_remote != remote
                        {
                            self.operator_remote = remote;
                            self.fleet.invalidate(now_s);
                        }
                    }
                });
            });
        let remote = self.operator_remote;
        let mut editing_endpoint = false;
        if remote {
            ui.label(l.tr("远程服主台地址", "Remote Studio URL"));
            let url = ui.add(
                egui::TextEdit::singleline(&mut config.studio_remote_url)
                    .hint_text("https://studio.example.org")
                    .desired_width(f32::INFINITY),
            );
            ui.label(l.tr("访问令牌", "Access token"));
            let token = ui.add(
                egui::TextEdit::singleline(&mut config.studio_remote_token)
                    .password(true)
                    .desired_width(f32::INFINITY),
            );
            editing_endpoint = url.has_focus() || token.has_focus();
            if url.changed() || token.changed() {
                actions.push(LauncherAction::SaveConfig);
                self.fleet.invalidate(now_s);
            }
        }
        let ready = !remote || !config.studio_remote_url.trim().is_empty();
        ui.add_space(8.);
        let mut play = None;
        studio_card(ui, c, |ui| {
            let row_height =
                ui.text_style_height(&egui::TextStyle::Button) + 2. * ui.spacing().button_padding.y;
            let refresh = ui
                .allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), row_height),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.label(
                            egui::RichText::new(l.tr("实例概览", "Fleet overview"))
                                .font(semibold_font_id(17.)),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let clicked = ui
                                .add_enabled(
                                    ready && !self.fleet.busy,
                                    egui::Button::new(l.tr("刷新", "Refresh")),
                                )
                                .clicked();
                            if self.fleet.busy {
                                ui.spinner();
                            }
                            clicked
                        })
                        .inner
                    },
                )
                .inner;
            if ready
                && !self.fleet.busy
                && (refresh
                    || (!editing_endpoint
                        && !self.offline_preview
                        && now_s >= self.fleet.next_read_s))
            {
                let (url, token) = if remote {
                    (
                        config.studio_remote_url.clone(),
                        config.studio_remote_token.clone(),
                    )
                } else {
                    ("http://127.0.0.1:8400".into(), String::new())
                };
                self.fleet.busy = true;
                self.fleet.next_read_s = now_s + 15.;
                let revision = self.fleet.revision;
                let tx = self.probe_tx.clone();
                let ctx = ui.ctx().clone();
                rt.spawn_blocking(move || {
                    let result = probe_studio_instances(&url, &token);
                    let _ = tx.send(ProbeMsg::StudioInstances { revision, result });
                    ctx.request_repaint();
                });
            }
            if ready && !editing_endpoint && !self.offline_preview && !self.fleet.busy {
                ui.ctx().request_repaint_after(Duration::from_secs_f64(
                    (self.fleet.next_read_s - now_s).max(0.),
                ));
            }
            ui.add_space(4.);
            if !ready {
                ui.colored_label(
                    c.text_secondary,
                    l.tr("请输入远程服主台地址。", "Enter the remote Studio URL."),
                );
                return;
            }
            match &self.fleet.value {
                Some(Ok(instances)) if !instances.is_empty() => {
                    for inst in instances {
                        ui.separator();
                        if studio_instance_row(ui, inst, l, c) {
                            play = Some((inst.connect_url.clone(), inst.name.clone()));
                        }
                    }
                }
                Some(Ok(_)) => {
                    ui.colored_label(
                        c.text_secondary,
                        l.tr(
                            "尚无实例。打开完整服主控制台可创建实例。",
                            "No instances yet. Open the full console to create one.",
                        ),
                    );
                }
                Some(Err(err)) => {
                    let message = if err.contains("HTTP 401") {
                        l.tr(
                            "认证失败（HTTP 401），请检查访问令牌。",
                            "Authentication failed (HTTP 401). Check the access token.",
                        )
                    } else if !remote && err.starts_with("Unable to reach") {
                        l.tr("本机服主守护尚未启动 — 点击下方「打开完整服主控制台」将自动拉起并创建首个 SS13 实例",
                            "The local daemon is not running yet. Open the full console below to start it and create your first SS13 instance.")
                    } else {
                        l.tr("无法读取实例。请检查服主台地址和连接后刷新。", "Could not load instances. Check the Studio address and connection, then refresh.")
                    };
                    ui.colored_label(c.text_secondary, message)
                        .on_hover_text(err);
                }
                None => {
                    ui.colored_label(
                        c.text_muted,
                        if self.fleet.busy {
                            l.tr("正在获取实例…", "Loading instances…")
                        } else {
                            l.tr("点击刷新以查看实例。", "Refresh to see instances.")
                        },
                    );
                }
            }
        });
        if let Some((url, name)) = play {
            self.active_nav = NavSection::Discover;
            self.connect_or_prompt(rt, config, &url, &name, actions);
        }
        ui.add_space(10.);
        ui.colored_label(
            c.text_secondary,
            l.tr(
                "GitHub 自动更新 · PR 测试合并 · 可视化参数配置 · SSE 实时日志",
                "GitHub auto-updates · PR test merges · Visual configuration · Live SSE logs",
            ),
        );
        ui.horizontal_wrapped(|ui| {
            studio_launch_buttons(
                ui,
                l.tr("打开完整服主控制台", "Open Full Operator Console"),
                "operator",
                config,
                remote,
                actions,
            );
        });
        ui.add_space(8.);
    }

    fn controls(
        &mut self,
        ui: &mut egui::Ui,
        config: &mut AppConfig,
        gpu: &GpuBackendInfo,
        l: UiLocale,
        actions: &mut Vec<LauncherAction>,
    ) {
        let mut changed = false;
        ui.label(l.tr("外观", "Appearance"));
        ui.horizontal_wrapped(|ui| {
            changed |= choose_theme(ui, &mut config.theme_mode, l);
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(l.tr("界面缩放", "UI scale"));
            changed |= crate::ui::theme::scale_selector(ui, &mut config.ui_scale);
            ui.label(l.tr("语言", "Language"));
            let mut selected_locale = l;
            egui::ComboBox::from_id_salt("dmrun_launcher_locale")
                .selected_text(selected_locale.full_label())
                .show_ui(ui, |ui| {
                    for candidate in UiLocale::ALL {
                        if ui
                            .selectable_value(
                                &mut selected_locale,
                                candidate,
                                candidate.full_label(),
                            )
                            .changed()
                        {
                            config.locale = selected_locale.as_code().into();
                            changed = true;
                        }
                    }
                });
        });
        ui.separator();
        ui.label(l.tr("图形预设", "Graphics preset"));
        ui.small(format!("{}   /   {}", gpu.adapter_name, gpu.backend));
        ui.horizontal_wrapped(|ui| {
            for (preset, zh, en) in [
                (GraphicsPreset::Performance, "性能", "Performance"),
                (GraphicsPreset::Original, "原版", "Original"),
                (GraphicsPreset::High, "高画质", "High"),
                (GraphicsPreset::Ultra, "极致 GI", "Ultra"),
                (GraphicsPreset::Custom, "自定义", "Custom"),
            ] {
                if ui
                    .selectable_value(&mut config.render.preset, preset, l.tr(zh, en))
                    .changed()
                {
                    config.render.apply_preset(preset);
                    changed = true;
                }
            }
        });
        changed |= ui
            .checkbox(
                &mut config.render.radiance_cascades,
                l.tr("全局光照 GI", "Global illumination (GI)"),
            )
            .changed();
        changed |= ui
            .checkbox(
                &mut config.prefer_binary_view,
                l.tr("DMRB 二进制视野", "DMRB binary view"),
            )
            .changed();
        changed |= ui
            .checkbox(
                &mut config.movement_prediction,
                l.tr("客户端移动预测", "Movement prediction"),
            )
            .changed();
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(l.tr("注册 dmrun:// 协议", "Register dmrun:// links"))
                .clicked()
            {
                actions.push(LauncherAction::RegisterOsProtocol);
            }
            if ui.button(l.tr("完整设置", "All settings")).clicked() {
                self.active_nav = NavSection::Discover;
                actions.push(LauncherAction::ToggleSettingsDrawer);
            }
        });
        if changed {
            actions.push(LauncherAction::SaveConfig);
        }
    }

    fn show_quick_connect_modal(
        &mut self,
        ctx: &egui::Context,
        scrim_top: f32,
        rt: &tokio::runtime::Handle,
        config: &mut AppConfig,
        locale: UiLocale,
        actions: &mut Vec<LauncherAction>,
    ) {
        let colors = crate::ui::theme::ThemeColors::launcher(ctx.style().visuals.dark_mode);
        let closed = sheet(
            ctx,
            scrim_top,
            "quick-connect",
            locale.tr("快速连接", "Quick connect"),
            600.,
            |ui| {
                ui.label(
                    egui::RichText::new(locale.tr(
                        "搜索空间站名称，或粘贴服务器地址",
                        "Search stations by name or paste a server address",
                    ))
                    .size(12.5)
                    .color(colors.text_secondary),
                );
                ui.add_space(6.0);
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.quick_connect_input)
                        .desired_width(f32::INFINITY)
                        .hint_text("https://station.example.org/play/"),
                );
                resp.request_focus();
                let query = self.quick_connect_input.trim().to_lowercase();
                let mut seen = HashSet::new();
                let matches: Vec<_> = config
                    .favorites
                    .iter()
                    .map(|f| (&f.name, &f.address))
                    .chain(self.directory_servers.iter().map(|s| (&s.name, &s.address)))
                    .filter(|(n, a)| {
                        !query.is_empty()
                            && (n.to_lowercase().contains(&query)
                                || a.to_lowercase().contains(&query))
                            && seen.insert(a.as_str())
                    })
                    .take(6)
                    .map(|(n, a)| (n.clone(), a.clone()))
                    .collect();
                for (name, addr) in &matches {
                    if ui
                        .selectable_label(false, name)
                        .on_hover_text(addr)
                        .clicked()
                    {
                        self.quick_connect_open = false;
                        self.connect_or_prompt(rt, config, addr, name, actions);
                    }
                }
                let pressed_enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if primary_cta_button(
                        ui,
                        VectorIcon::Play,
                        locale.tr("连接", "Connect"),
                        120.0,
                        36.0,
                    )
                    .clicked()
                        || pressed_enter
                    {
                        let addr = matches
                            .first()
                            .map(|(_, a)| a.clone())
                            .unwrap_or_else(|| self.quick_connect_input.trim().to_string());
                        if !addr.is_empty() {
                            self.quick_connect_open = false;
                            self.connect_or_prompt(rt, config, &addr, &addr, actions);
                        }
                    }
                    if secondary_button(
                        ui,
                        VectorIcon::Close,
                        locale.tr("取消", "Cancel"),
                        96.0,
                        36.0,
                    )
                    .clicked()
                    {
                        self.quick_connect_open = false;
                    }
                });
            },
        );
        self.quick_connect_open &= !closed;
    }

    fn show_auth_modal(
        &mut self,
        ctx: &egui::Context,
        rt: &tokio::runtime::Handle,
        config: &mut AppConfig,
        locale: UiLocale,
        actions: &mut Vec<LauncherAction>,
    ) {
        let colors = crate::ui::theme::ThemeColors::launcher(ctx.style().visuals.dark_mode);
        let mut open = self.auth_modal_open;
        let is_legacy_server = self
            .auth_config
            .as_ref()
            .is_some_and(|c| c.mode == "legacy");
        let is_pubkey_only = self
            .auth_config
            .as_ref()
            .is_some_and(|c| c.mode == "pubkey");
        let pubkey_auth_enabled = self
            .auth_config
            .as_ref()
            .is_some_and(auth_config_allows_pubkey);
        let verify_email = self
            .auth_config
            .as_ref()
            .is_none_or(|c| c.mode == "email-verify");
        let sso_cfg = self
            .auth_config
            .as_ref()
            .and_then(|c| c.sso.as_ref())
            .filter(|s| s.enabled)
            .cloned();
        let passport_hub_cfg = self
            .auth_config
            .as_ref()
            .and_then(|c| c.passport_hub.as_ref())
            .filter(|h| h.enabled)
            .cloned();
        let already_signed_in = self.has_session_for(config, &self.auth_target_address);
        let local_fp = if pubkey_auth_enabled {
            self.local_identity_fingerprint()
        } else {
            None
        };

        let cooldown_secs = self
            .code_cooldown_until
            .and_then(|until| until.checked_duration_since(Instant::now()))
            .map(|d| d.as_secs() + 1)
            .unwrap_or(0);
        if cooldown_secs == 0 {
            self.code_cooldown_until = None;
        }

        let response = egui::Modal::new(egui::Id::new("station-passport"))
            .frame(egui::Frame::window(&ctx.style()).fill(colors.bg_canvas).inner_margin(24).corner_radius(9.))
            .backdrop_color(Color32::from_black_alpha(150))
            .show(ctx, |ui| {
                crate::ui::theme::apply_launcher_visuals(ui);
                ui.set_max_height((ctx.screen_rect().height()-64.).max(160.));
                ui.set_width((ctx.screen_rect().width()-76.).clamp(230.,560.));
                let (cover, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(),106.),egui::Sense::hover());
                let painter = ui.painter().with_clip_rect(cover);
                let art = self.current_art.unwrap_or(Backdrop {art:None,seed:art_seed(&self.auth_target_address)});
                draw_backdrop(&painter,cover,art,1.);
                gradient(&painter,cover,false,Color32::from_rgb(19,21,29),&[(0.,250),(0.4,235),(0.8,130),(1.,90)]);
                let origin = cover.min + egui::vec2(18.,15.);
                paint_icon(&painter,Rect::from_min_size(origin,Vec2::splat(22.)),VectorIcon::OrbitMark,Color32::from_rgb(255,187,126));
                painter.text(origin + egui::vec2(32.,10.),egui::Align2::LEFT_CENTER,"DMRun",semibold_font_id(15.),Color32::WHITE);
                painter.text(origin+egui::vec2(0.,49.),egui::Align2::LEFT_CENTER,locale.tr("站点通行证","Station access"),semibold_font_id(29.),Color32::WHITE);
                let close_rect = Rect::from_min_size(cover.right_top() + egui::vec2(-42.,8.),Vec2::splat(34.));
                let close = ui.interact(close_rect,ui.id().with("close-passport"),egui::Sense::click()).on_hover_text("Esc");
                painter.circle_filled(close_rect.center(),15.,Color32::from_black_alpha(if close.hovered(){210}else{150}));
                paint_icon(&painter,Rect::from_center_size(close_rect.center(),Vec2::splat(14.)),VectorIcon::Close,Color32::WHITE);
                if close.clicked(){ open = false; }
                ui.label(egui::RichText::new(&self.auth_target_name).font(semibold_font_id(17.)));
                ui.small(&self.auth_target_address);
                ui.separator();
                if self.sso.is_some() {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    ui.horizontal_wrapped(|ui| {
                        ui.spinner();
                        ui.label(locale.tr("正在等待浏览器完成 SSO 授权并自动返回客户端…","Waiting for the browser to return your session…"));
                        if ui.button(locale.tr("取消","Cancel")).clicked() {
                            self.cancel_pending_sso();
                        }
                    });
                }

                egui::ScrollArea::vertical()
                    .max_height((ctx.screen_rect().height()-265.).max(120.))
                    .auto_shrink([false,true])
                    .show(ui,|ui| {
                // Prominent feedback banner at TOP so users NEVER miss an error or confirmation!
                if let Some((msg, is_err)) = &self.auth_feedback {
                    let accent = if *is_err {
                        colors.status_coral
                    } else {
                        colors.status_online
                    };
                    egui::Frame::NONE
                        .fill(Color32::from_rgba_unmultiplied(
                            accent.r(),
                            accent.g(),
                            accent.b(),
                            26,
                        ))
                        .stroke(Stroke::new(1.0_f32, accent))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                egui::RichText::new(msg).size(12.5).color(accent),
                            );
                        });
                    ui.add_space(12.0);
                }

                // Current signed-in status bar (with Sign Out button)
                if already_signed_in {
                    egui::Frame::NONE
                        .fill(Color32::from_rgba_unmultiplied(0x4A, 0xDE, 0x80, 20))
                        .stroke(Stroke::new(
                            1.0_f32,
                            Color32::from_rgba_unmultiplied(0x4A, 0xDE, 0x80, 90),
                        ))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                draw_icon(ui, 14.0, VectorIcon::Check, colors.status_online);
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} {}",
                                        locale.tr("当前已保存凭证：", "Active session:"),
                                        config.player_name
                                    ))
                                    .size(12.5)
                                    .color(colors.status_online),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .small_button(locale.tr("退出登录", "Sign out"))
                                            .clicked()
                                        {
                                            let addr = self.auth_target_address.clone();
                                            self.sign_out_server(
                                                rt, config, &addr, locale, actions,
                                            );
                                        }
                                    },
                                );
                            });
                        });
                    ui.add_space(12.0);
                }

                // Community SSO banner when enabled by server `/auth/config`
                if let Some(sso) = &sso_cfg {
                    let provider = if locale.is_zh() {
                        sso.label.as_str()
                    } else {
                        sso.label_en.as_deref().unwrap_or(sso.label.as_str())
                    };
                    egui::Frame::NONE
                        .fill(colors.bg_card)
                        .stroke(colors.border_accent_stroke(70))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(egui::Margin::same(14))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                draw_icon(
                                    ui,
                                    16.0,
                                    VectorIcon::ExternalLink,
                                    colors.accent_cyan,
                                );
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} · {provider}",
                                        locale.tr("社区账号一键认证", "Community SSO")
                                    ))
                                    .family(crate::ui::theme::semibold())
                                    .size(13.0)
                                    .color(colors.text_primary),
                                );
                            });
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(locale.tr(
                                    "在浏览器中完成授权后会自动返回。",
                                    "Your browser will return you here after sign-in.",
                                ))
                                .size(11.5)
                                .color(colors.text_secondary),
                            );
                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                                let login_label = if locale.is_zh() {
                                    format!("登录「{provider}」账号")
                                } else {
                                    format!("Sign in to {provider}")
                                };
                                let entry_label = if locale.is_zh() {
                                    format!("使用{provider}一键登录 (SSO)")
                                } else {
                                    format!("Continue with {provider}")
                                };
                                for (action, label) in [("entry", entry_label), ("login", login_label)] {
                                    if ui.add_enabled(self.sso.is_none() && !self.auth_busy, if action == "entry" {egui::Button::new(egui::RichText::new(label).family(crate::ui::theme::semibold()).color(Color32::WHITE)).fill(colors.accent_violet)} else {egui::Button::new(label)}).clicked() {
                                        if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(&self.auth_target_address) {
                                            match crate::protocol::desktop_sso::DesktopSsoListener::start(rt,&self.auth_target_address,&ep.http_base) {
                                                Ok(listener) => {
                                                    ctx.open_url(egui::OpenUrl::new_tab(listener.build_browser_url(&ep.http_base, action)));
                                                    self.sso = Some(listener);
                                                    self.auth_feedback = None;
                                                }
                                                Err(err) => self.auth_feedback = Some((err,true)),
                                            }
                                        }
                                    }
                                }
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new(locale.tr(
                                                "粘贴会话凭证",
                                                "Paste Token",
                                            ))
                                            .size(12.0),
                                        )
                                        .min_size(Vec2::new(0.0, 34.0)),
                                    )
                                    .clicked()
                                {
                                    self.auth_token_paste_open = !self.auth_token_paste_open;
                                }
                            });

                            if self.auth_token_paste_open {
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.auth_token_paste)
                                            .password(true)
                                            .desired_width(280.0)
                                            .hint_text(locale.tr(
                                                "粘贴 64 位十六进制会话令牌",
                                                "Paste 64-char hex session token",
                                            )),
                                    );
                                    if ui
                                        .add_enabled(
                                            !self.auth_busy,
                                            egui::Button::new(locale.tr("验证并接入", "Verify")),
                                        )
                                        .clicked()
                                    {
                                        let tok = self.auth_token_paste.trim().to_string();
                                        if tok.len() < 32 {
                                            self.auth_feedback = Some((
                                                locale
                                                    .tr(
                                                        "请输入有效的会话凭证令牌。",
                                                        "Please enter a valid session token.",
                                                    )
                                                    .to_string(),
                                                true,
                                            ));
                                        } else if let Ok(ParsedAddress::Dmrun(ep)) =
                                            parse_address(&self.auth_target_address)
                                        {
                                            self.sso = None;
                                    self.auth_busy = true;
                                            self.auth_feedback = None;
                                            let tx = self.probe_tx.clone();
                                            let addr = self.auth_target_address.clone();
                                            rt.spawn_blocking(move || {
                                                let res = HttpClient::new()
                                                    .auth_me(&ep, &tok)
                                                    .map(|s| (s.key, s.session_token));
                                                let _ = tx.send(ProbeMsg::AuthDone {
                                                    address: addr,
                                                    result: res,
                                                });
                                            });
                                        }
                                    }
                                });
                            }
                        });
                    ui.add_space(14.0);
                }

                // Offline Ed25519 Hub Passport (`dmrp1`) card when enabled by server `/auth/config`
                if let Some(hub) = &passport_hub_cfg {
                    egui::Frame::NONE
                        .fill(colors.bg_card)
                        .stroke(colors.border_subtle_stroke())
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(egui::Margin::same(14))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                draw_icon(ui, 15.0, VectorIcon::Globe, colors.accent_lavender);
                                ui.label(
                                    egui::RichText::new(locale.tr(
                                        "跨服 Hub 离线通行证 (dmrp1)",
                                        "Hub Offline Passport (dmrp1)",
                                    ))
                                    .family(crate::ui::theme::semibold())
                                    .size(13.0)
                                    .color(colors.text_primary),
                                );
                                if let Some(issuer) = hub.issuer.as_deref().filter(|s| !s.is_empty())
                                {
                                    pill_badge(ui, issuer, colors.accent_cyan);
                                }
                            });
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                if secondary_button(
                                    ui,
                                    VectorIcon::Shield,
                                    locale.tr(
                                        "粘贴 Hub 通行证 (dmrp1)",
                                        "Paste Hub Passport (dmrp1)",
                                    ),
                                    210.0,
                                    32.0,
                                )
                                .clicked()
                                {
                                    self.auth_passport_paste_open = !self.auth_passport_paste_open;
                                }
                                if let Some(url) = hub.url.as_deref().filter(|s| !s.is_empty()) {
                                    if ui
                                        .add(
                                            egui::Button::new(locale.tr(
                                                "打开 Hub 签发页",
                                                "Open Hub Portal",
                                            ))
                                            .min_size(Vec2::new(0.0, 32.0)),
                                        )
                                        .clicked()
                                    {
                                        ctx.open_url(egui::OpenUrl::new_tab(url));
                                    }
                                }
                            });

                            if self.auth_passport_paste_open {
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.auth_passport_paste)
                                            .desired_width(300.0)
                                            .hint_text("dmrp1.<payload>.<signature>"),
                                    );
                                    if ui
                                        .add_enabled(
                                            !self.auth_busy,
                                            egui::Button::new(locale.tr(
                                                "验证通行证",
                                                "Exchange",
                                            )),
                                        )
                                        .clicked()
                                    {
                                        let passport = self.auth_passport_paste.trim().to_string();
                                        if !passport.starts_with("dmrp1.") || passport.len() < 32 {
                                            self.auth_feedback = Some((
                                                locale
                                                    .tr(
                                                        "请输入有效的 Hub 通行证（以 dmrp1. 开头）。",
                                                        "Enter a valid Hub passport starting with dmrp1.",
                                                    )
                                                    .to_string(),
                                                true,
                                            ));
                                        } else if let Ok(ParsedAddress::Dmrun(ep)) =
                                            parse_address(&self.auth_target_address)
                                        {
                                            self.sso = None;
                                    self.auth_busy = true;
                                            self.auth_feedback = None;
                                            let tx = self.probe_tx.clone();
                                            let addr = self.auth_target_address.clone();
                                            rt.spawn_blocking(move || {
                                                let res = HttpClient::new()
                                                    .auth_passport_exchange(&ep, &passport)
                                                    .map(|s| (s.key, s.session_token));
                                                let _ = tx.send(ProbeMsg::AuthDone {
                                                    address: addr,
                                                    result: res,
                                                });
                                            });
                                        }
                                    }
                                });
                            }
                        });
                    ui.add_space(12.0);
                }

                // Segmented Auth Tab Selector (automatically hides Legacy on email/pubkey servers!)
                ui.horizontal_wrapped(|ui| {
                    let mut tabs: Vec<(AuthTab, &str)> = Vec::new();
                    if pubkey_auth_enabled {
                        tabs.push((
                            AuthTab::PubkeyTofu,
                            locale.tr("本机 Ed25519 密钥", "Ed25519 Key"),
                        ));
                    }
                    if is_legacy_server {
                        tabs.push((AuthTab::Legacy, locale.tr("免密昵称", "Legacy Name")));
                    } else if !is_pubkey_only {
                        tabs.push((AuthTab::EmailLogin, locale.tr("邮箱登录", "Email Sign In")));
                        tabs.push((
                            AuthTab::EmailRegister,
                            locale.tr("邮箱注册", "Register + Code"),
                        ));
                        tabs.push((
                            AuthTab::ResetPassword,
                            locale.tr("重置密码", "Reset Password"),
                        ));
                    }
                    if !tabs.iter().any(|(t, _)| *t == self.auth_tab) {
                        if let Some((first, _)) = tabs.first() {
                            self.auth_tab = *first;
                        }
                    }
                    for (tab, label) in tabs {
                        let active = self.auth_tab == tab;
                        let btn = egui::Button::new(
                            egui::RichText::new(label)
                                .family(crate::ui::theme::semibold())
                                .size(12.5)
                                .color(if active {
                                    Color32::WHITE
                                } else {
                                    colors.text_primary
                                }),
                        )
                        .fill(if active {
                            colors.accent_violet
                        } else {
                            colors.bg_card
                        })
                        .corner_radius(CornerRadius::same(8))
                        .min_size(Vec2::new(0.0, 32.0));
                        if ui.add(btn).clicked() {
                            self.auth_tab = tab;
                            self.auth_feedback = None;
                        }
                    }
                });

                ui.add_space(14.0);
                match self.auth_tab {
                    AuthTab::PubkeyTofu => {
                        egui::Frame::NONE
                            .fill(colors.bg_card)
                            .stroke(colors.border_accent_stroke(65))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(egui::Margin::same(14))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    draw_icon(ui, 16.0, VectorIcon::Shield, colors.accent_cyan);
                                    ui.label(
                                        egui::RichText::new(locale.tr(
                                            "本机 Ed25519 密钥一键登录（零服务器认证）",
                                            "Local Ed25519 Keypair Sign In (Zero-Server Auth)",
                                        ))
                                        .family(crate::ui::theme::semibold())
                                        .size(13.0)
                                        .color(colors.text_primary),
                                    );
                                });
                                ui.add_space(6.0);
                                ui.label(
                                    egui::RichText::new(locale.tr(
                                        "无需邮箱、密码或外部认证服；首次连接自动将本机公钥与游戏名绑定（TOFU），后续凭离线签名秒登。",
                                        "No email, password, or external auth server required. Binds your local public key on first use (TOFU) and signs challenges locally.",
                                    ))
                                    .size(11.5)
                                    .color(colors.text_secondary),
                                );
                                if let Some(fp) = &local_fp {
                                    ui.add_space(8.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            egui::RichText::new(locale.tr(
                                                "本机密钥指纹：",
                                                "Local key fingerprint:",
                                            ))
                                            .size(11.5)
                                            .color(colors.text_muted),
                                        );
                                        pill_badge(ui, fp, colors.accent_cyan);
                                    });
                                }
                            });
                        ui.add_space(12.0);
                        ui.label(locale.tr(
                            "游戏名 / ckey（1-24 位字母、数字、下划线）",
                            "Game Name / ckey (1-24 letters, digits, underscores)",
                        ));
                        ui.add_space(4.0);
                        let enter = ui
                            .add(
                                egui::TextEdit::singleline(&mut config.player_name)
                                    .desired_width(f32::INFINITY)
                                    .hint_text("MySpaceman"),
                            )
                            .lost_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        ui.add_space(14.0);
                        let btn_lbl = if self.auth_busy {
                            locale.tr("正在执行 Ed25519 签名验证...", "Signing Ed25519 challenge...")
                        } else {
                            locale.tr(
                                "本机 Ed25519 密钥一键登录",
                                "One-Click Ed25519 Key Sign In",
                            )
                        };
                        let clicked = ui
                            .add_enabled(
                                !self.auth_busy,
                                egui::Button::new(
                                    egui::RichText::new(btn_lbl)
                                        .family(crate::ui::theme::semibold())
                                        .size(13.5)
                                        .color(Color32::WHITE),
                                )
                                .fill(colors.accent_violet)
                                .corner_radius(CornerRadius::same(10))
                                .min_size(Vec2::new(ui.available_width(), 42.0)),
                            )
                            .clicked();
                        if (clicked || enter) && !self.auth_busy {
                            if self
                                .auth_config
                                .as_ref()
                                .is_some_and(|c| !auth_config_allows_pubkey(c))
                            {
                                self.auth_feedback = Some((
                                    localize_launcher_auth_error(locale, "pubkey_disabled"),
                                    true,
                                ));
                                return;
                            }
                            let key = config.player_name.trim().to_string();
                            if key.is_empty() || key.len() > 24 {
                                self.auth_feedback = Some((
                                    locale
                                        .tr(
                                            "请输入 1-24 位有效的游戏名 / ckey。",
                                            "Enter a valid 1-24 character game name / ckey.",
                                        )
                                        .to_string(),
                                    true,
                                ));
                            } else if let Ok(ParsedAddress::Dmrun(ep)) =
                                parse_address(&self.auth_target_address)
                            {
                                match self.ensure_local_identity() {
                                    Ok(identity) => {
                                        self.sso = None;
                                        self.auth_busy = true;
                                        self.auth_feedback = None;
                                        let tx = self.probe_tx.clone();
                                        let addr = self.auth_target_address.clone();
                                        let check_cfg = self.auth_config.is_none();
                                        rt.spawn_blocking(move || {
                                            let http = HttpClient::new();
                                            let res = if check_cfg
                                                && http
                                                    .fetch_auth_config(&ep)
                                                    .ok()
                                                    .is_some_and(|cfg| {
                                                        !auth_config_allows_pubkey(&cfg)
                                                    })
                                            {
                                                Err("pubkey_disabled".to_string())
                                            } else {
                                                http.auth_pubkey_tofu_login(&ep, &key, &identity)
                                                    .map(|s| (s.key, s.session_token))
                                                    .map_err(map_pubkey_auth_error)
                                            };
                                            let _ = tx.send(ProbeMsg::AuthDone {
                                                address: addr,
                                                result: res,
                                            });
                                        });
                                    }
                                    Err(err) => {
                                        self.auth_feedback = Some((err, true));
                                    }
                                }
                            }
                        }
                    }
                    AuthTab::Legacy => {
                        ui.label(locale.tr("玩家游戏名 / ckey", "Player Name / ckey"));
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut config.player_name)
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(14.0);
                        if primary_cta_button(
                            ui,
                            VectorIcon::Play,
                            locale.tr("进入空间站", "Enter Station"),
                            ui.available_width(),
                            40.0,
                        )
                        .clicked()
                        {
                            self.auth_modal_open = false;
                            let addr = self.auth_target_address.clone();
                            let name = self.auth_target_name.clone();
                            self.dispatch_direct_connect(config, &addr, &name, actions);
                        }
                    }
                    AuthTab::EmailLogin => {
                        ui.label(locale.tr("邮箱地址", "Email Address"));
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.auth_email)
                                .desired_width(f32::INFINITY)
                                .hint_text("name@example.com"),
                        );
                        ui.add_space(10.0);
                        ui.label(locale.tr("密码", "Password"));
                        ui.add_space(4.0);
                        let enter = ui
                            .add(
                                egui::TextEdit::singleline(&mut self.auth_password)
                                    .password(true)
                                    .desired_width(f32::INFINITY),
                            )
                            .lost_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        ui.add_space(16.0);
                        let lbl = if self.auth_busy {
                            locale.tr("正在登录验证...", "Signing in...")
                        } else {
                            locale.tr("登录并进入空间站", "Sign In & Enter Station")
                        };
                        let clicked = ui
                            .add_enabled(
                                !self.auth_busy,
                                egui::Button::new(
                                    egui::RichText::new(lbl)
                                        .family(crate::ui::theme::semibold())
                                        .size(13.5)
                                        .color(Color32::WHITE),
                                )
                                .fill(colors.accent_violet)
                                .corner_radius(CornerRadius::same(10))
                                .min_size(Vec2::new(ui.available_width(), 42.0)),
                            )
                            .clicked();
                        if (clicked || enter) && !self.auth_busy {
                            let email = self.auth_email.trim().to_string();
                            let pass = self.auth_password.clone();
                            if !looks_like_email(&email) {
                                self.auth_feedback = Some((
                                    locale
                                        .tr("请输入有效的邮箱地址。", "Please enter a valid email address.")
                                        .to_string(),
                                    true,
                                ));
                            } else if pass.is_empty() {
                                self.auth_feedback = Some((
                                    locale
                                        .tr("请输入密码。", "Please enter your password.")
                                        .to_string(),
                                    true,
                                ));
                            } else if let Ok(ParsedAddress::Dmrun(ep)) =
                                parse_address(&self.auth_target_address)
                            {
                                self.sso = None;
                                    self.auth_busy = true;
                                self.auth_feedback = None;
                                let tx = self.probe_tx.clone();
                                let addr = self.auth_target_address.clone();
                                rt.spawn_blocking(move || {
                                    let res = HttpClient::new()
                                        .auth_login(&ep, &email, &pass)
                                        .map(|s| (s.key, s.session_token));
                                    let _ = tx.send(ProbeMsg::AuthDone {
                                        address: addr,
                                        result: res,
                                    });
                                });
                            }
                        }
                    }
                    AuthTab::EmailRegister => {
                        ui.label(locale.tr("邮箱地址", "Email Address"));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let input_w = (ui.available_width() - 140.0).max(180.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut self.auth_email)
                                    .desired_width(input_w)
                                    .hint_text("name@example.com"),
                            );
                            let send_lbl = if cooldown_secs > 0 {
                                format!("{} ({cooldown_secs}s)", locale.tr("重发", "Wait"))
                            } else if self.auth_busy {
                                locale.tr("发送中...", "Sending...").to_string()
                            } else {
                                locale.tr("发送验证码", "Send Code").to_string()
                            };
                            if ui
                                .add_enabled(
                                    !self.auth_busy && cooldown_secs == 0,
                                    egui::Button::new(send_lbl)
                                        .min_size(Vec2::new(130.0, 28.0)),
                                )
                                .clicked()
                            {
                                let email = self.auth_email.trim().to_string();
                                if !looks_like_email(&email) {
                                    self.auth_feedback = Some((
                                        locale
                                            .tr(
                                                "请先输入有效的邮箱地址，再点击发送验证码。",
                                                "Enter a valid email address before requesting a code.",
                                            )
                                            .to_string(),
                                        true,
                                    ));
                                } else if let Ok(ParsedAddress::Dmrun(ep)) =
                                    parse_address(&self.auth_target_address)
                                {
                                    self.sso = None;
                                    self.auth_busy = true;
                                    self.auth_feedback = None;
                                    let tx = self.probe_tx.clone();
                                    rt.spawn_blocking(move || {
                                        let res = HttpClient::new()
                                            .auth_send_code(&ep, &email, "register");
                                        let _ = tx.send(ProbeMsg::CodeSent {
                                            purpose: "register".to_string(),
                                            result: res,
                                        });
                                    });
                                }
                            }
                        });

                        if verify_email {
                            ui.add_space(10.0);
                            ui.label(locale.tr("邮箱 6 位验证码", "6-Digit Verification Code"));
                            ui.add_space(4.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut self.auth_code)
                                    .desired_width(180.0)
                                    .hint_text("000000"),
                            );
                        }

                        ui.add_space(10.0);
                        ui.label(locale.tr(
                            "游戏名 / ckey（1-24 位字母、数字、下划线）",
                            "Game Name / ckey (1-24 letters, digits, underscores)",
                        ));
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut config.player_name)
                                .desired_width(f32::INFINITY)
                                .hint_text("MySpaceman"),
                        );

                        ui.add_space(10.0);
                        ui.label(locale.tr("设置密码（至少 8 位）", "Password (8+ characters)"));
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.auth_password)
                                .password(true)
                                .desired_width(f32::INFINITY),
                        );

                        ui.add_space(16.0);
                        let reg_lbl = if self.auth_busy {
                            locale.tr("正在提交注册...", "Creating account...")
                        } else {
                            locale.tr("完成注册并进入空间站", "Create Account & Enter")
                        };
                        if ui
                            .add_enabled(
                                !self.auth_busy,
                                egui::Button::new(
                                    egui::RichText::new(reg_lbl)
                                        .family(crate::ui::theme::semibold())
                                        .size(13.5)
                                        .color(Color32::WHITE),
                                )
                                .fill(colors.accent_violet)
                                .corner_radius(CornerRadius::same(10))
                                .min_size(Vec2::new(ui.available_width(), 42.0)),
                            )
                            .clicked()
                        {
                            let email = self.auth_email.trim().to_string();
                            let code = self.auth_code.trim().to_string();
                            let key = config.player_name.trim().to_string();
                            let pass = self.auth_password.clone();

                            if !looks_like_email(&email) {
                                self.auth_feedback = Some((
                                    locale
                                        .tr("请输入有效的邮箱地址。", "Please enter a valid email address.")
                                        .to_string(),
                                    true,
                                ));
                            } else if verify_email
                                && (code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()))
                            {
                                self.auth_feedback = Some((
                                    locale
                                        .tr(
                                            "请先点击「发送验证码」并填写邮箱收到的 6 位数字验证码。",
                                            "Click 'Send Code' first and enter the 6-digit verification code.",
                                        )
                                        .to_string(),
                                    true,
                                ));
                            } else if key.is_empty() || key.len() > 24 {
                                self.auth_feedback = Some((
                                    locale
                                        .tr(
                                            "请输入 1-24 位有效的游戏名 / ckey。",
                                            "Enter a valid 1-24 character game name / ckey.",
                                        )
                                        .to_string(),
                                    true,
                                ));
                            } else if pass.chars().count() < 8 {
                                self.auth_feedback = Some((
                                    locale
                                        .tr(
                                            "密码长度不能少于 8 个字符。",
                                            "Password must be at least 8 characters long.",
                                        )
                                        .to_string(),
                                    true,
                                ));
                            } else if let Ok(ParsedAddress::Dmrun(ep)) =
                                parse_address(&self.auth_target_address)
                            {
                                self.sso = None;
                                    self.auth_busy = true;
                                self.auth_feedback = None;
                                let tx = self.probe_tx.clone();
                                let addr = self.auth_target_address.clone();
                                rt.spawn_blocking(move || {
                                    let res = HttpClient::new()
                                        .auth_register(
                                            &ep,
                                            &email,
                                            &pass,
                                            &key,
                                            if code.is_empty() { None } else { Some(&code) },
                                        )
                                        .map(|s| (s.key, s.session_token));
                                    let _ = tx.send(ProbeMsg::AuthDone {
                                        address: addr,
                                        result: res,
                                    });
                                });
                            }
                        }
                    }
                    AuthTab::ResetPassword => {
                        ui.label(locale.tr("注册邮箱", "Registered Email"));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let input_w = (ui.available_width() - 140.0).max(180.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut self.auth_email)
                                    .desired_width(input_w)
                                    .hint_text("name@example.com"),
                            );
                            let send_lbl = if cooldown_secs > 0 {
                                format!("{} ({cooldown_secs}s)", locale.tr("重发", "Wait"))
                            } else {
                                locale.tr("发送验证码", "Send Code").to_string()
                            };
                            if ui
                                .add_enabled(
                                    !self.auth_busy && cooldown_secs == 0,
                                    egui::Button::new(send_lbl)
                                        .min_size(Vec2::new(130.0, 28.0)),
                                )
                                .clicked()
                            {
                                let email = self.auth_email.trim().to_string();
                                if !looks_like_email(&email) {
                                    self.auth_feedback = Some((
                                        locale
                                            .tr("请输入有效的邮箱地址。", "Please enter a valid email.")
                                            .to_string(),
                                        true,
                                    ));
                                } else if let Ok(ParsedAddress::Dmrun(ep)) =
                                    parse_address(&self.auth_target_address)
                                {
                                    self.sso = None;
                                    self.auth_busy = true;
                                    self.auth_feedback = None;
                                    let tx = self.probe_tx.clone();
                                    rt.spawn_blocking(move || {
                                        let res = HttpClient::new()
                                            .auth_send_code(&ep, &email, "reset");
                                        let _ = tx.send(ProbeMsg::CodeSent {
                                            purpose: "reset".to_string(),
                                            result: res,
                                        });
                                    });
                                }
                            }
                        });
                        ui.add_space(10.0);
                        ui.label(locale.tr("6 位重置验证码", "6-Digit Reset Code"));
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.auth_code)
                                .desired_width(180.0)
                                .hint_text("000000"),
                        );
                        ui.add_space(10.0);
                        ui.label(locale.tr("新密码（至少 8 位）", "New Password (8+ characters)"));
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.auth_password)
                                .password(true)
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(16.0);
                        if ui
                            .add_enabled(
                                !self.auth_busy,
                                egui::Button::new(
                                    egui::RichText::new(locale.tr("确认重置密码", "Reset Password"))
                                        .family(crate::ui::theme::semibold())
                                        .size(13.5)
                                        .color(Color32::WHITE),
                                )
                                .fill(colors.accent_violet)
                                .corner_radius(CornerRadius::same(10))
                                .min_size(Vec2::new(ui.available_width(), 42.0)),
                            )
                            .clicked()
                        {
                            let email = self.auth_email.trim().to_string();
                            let code = self.auth_code.trim().to_string();
                            let pass = self.auth_password.clone();
                            if !looks_like_email(&email)
                                || code.len() != 6
                                || pass.chars().count() < 8
                            {
                                self.auth_feedback = Some((
                                    locale
                                        .tr(
                                            "请完整填写有效邮箱、6 位验证码与至少 8 位新密码。",
                                            "Enter a valid email, 6-digit code, and 8+ character password.",
                                        )
                                        .to_string(),
                                    true,
                                ));
                            } else if let Ok(ParsedAddress::Dmrun(ep)) =
                                parse_address(&self.auth_target_address)
                            {
                                self.sso = None;
                                    self.auth_busy = true;
                                self.auth_feedback = None;
                                let tx = self.probe_tx.clone();
                                rt.spawn_blocking(move || {
                                    let res = HttpClient::new()
                                        .auth_reset_password(&ep, &email, &code, &pass);
                                    let _ = tx.send(ProbeMsg::PasswordReset(res));
                                });
                            }
                        }
                    }
                }
                    });
            });
        self.auth_modal_open &= open && !response.should_close();
        if !self.auth_modal_open {
            self.cancel_pending_sso();
        }
    }

    fn sign_out_server(
        &mut self,
        rt: &tokio::runtime::Handle,
        config: &mut AppConfig,
        address: &str,
        locale: UiLocale,
        actions: &mut Vec<LauncherAction>,
    ) {
        if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(address) {
            if let Some(tok) = config.session_tokens.remove(&ep.http_base) {
                actions.push(LauncherAction::SaveConfig);
                rt.spawn_blocking(move || {
                    let _ = HttpClient::new().auth_logout(&ep, &tok);
                });
                actions.push(LauncherAction::Toast(
                    locale
                        .tr(
                            "已清除本地登录凭证。",
                            "Signed out and cleared saved session.",
                        )
                        .to_string(),
                    ToastSeverity::Info,
                ));
            }
        }
    }

    /// Auth-aware connection entrypoint: checks server `/auth/config` before opening WS so
    /// `email` / `email-verify` servers prompt cleanly for Sign-In instead of immediately
    /// failing with `session_expired`.
    fn connect_or_prompt(
        &mut self,
        rt: &tokio::runtime::Handle,
        config: &mut AppConfig,
        address: &str,
        title: &str,
        actions: &mut Vec<LauncherAction>,
    ) {
        let locale = UiLocale::from_code(&config.locale);
        match parse_address(address) {
            Ok(ParsedAddress::Dmrun(endpoint)) => {
                let has_session = config
                    .session_tokens
                    .get(&endpoint.http_base)
                    .is_some_and(|t| !t.trim().is_empty());

                if has_session {
                    self.dispatch_direct_connect(config, address, title, actions);
                    return;
                }

                if let Some(cfg) = self.probes.get(address).and_then(|p| p.auth_config.clone()) {
                    self.finish_connect_with_auth_config(config, address, title, &cfg, actions);
                    return;
                }

                // Auth config not yet cached: fetch `/auth/config` quickly before connecting!
                let tx = self.probe_tx.clone();
                let addr = address.to_string();
                let title_owned = title.to_string();
                actions.push(LauncherAction::Toast(
                    locale
                        .tr("正在检查服务器认证方式...", "Checking station auth mode...")
                        .to_string(),
                    ToastSeverity::Info,
                ));
                rt.spawn_blocking(move || {
                    let res = HttpClient::new().fetch_auth_config(&endpoint);
                    let _ = tx.send(ProbeMsg::AuthConfig {
                        address: addr,
                        config: res,
                        auto_connect_title: Some(title_owned),
                    });
                });
            }
            Ok(ParsedAddress::Byond { host, port, raw }) => {
                actions.push(LauncherAction::ByondUnsupported { raw, host, port });
            }
            Err(e) => {
                actions.push(LauncherAction::Toast(e, ToastSeverity::Error));
            }
        }
    }

    fn finish_connect_with_auth_config(
        &mut self,
        config: &mut AppConfig,
        address: &str,
        title: &str,
        auth_cfg: &AuthConfig,
        actions: &mut Vec<LauncherAction>,
    ) {
        let locale = UiLocale::from_code(&config.locale);
        let has_session = self.has_session_for(config, address);
        if auth_cfg.mode != "legacy" && !has_session {
            self.clear_auth_inputs();
            self.sso = None;
            self.auth_target_address = address.to_string();
            self.auth_target_name = title.to_string();
            self.apply_auth_config(auth_cfg.clone());
            self.auth_modal_open = true;
            self.auth_busy = false;
            self.auth_feedback = Some((
                if auth_cfg.mode == "pubkey" {
                    locale
                        .tr(
                            "该空间站使用本机 Ed25519 密钥零服务器认证，确认游戏名后一键签名即可入局。",
                            "This station uses zero-server Ed25519 key authentication. Confirm your name and sign in with 1 click.",
                        )
                        .to_string()
                } else if auth_cfg.pubkey_auth {
                    locale
                        .tr(
                            "该空间站需要认证：支持本机 Ed25519 密钥一键登录、邮箱登录/注册或社区 SSO。",
                            "This station requires authentication: use 1-click Ed25519 key, email sign-in, or community SSO.",
                        )
                        .to_string()
                } else {
                    locale
                        .tr(
                            "该空间站需要账号认证，请先通过邮箱登录 / 注册，或使用社区 SSO 登录。",
                            "This station requires account authentication. Please sign in or register first.",
                        )
                        .to_string()
                },
                false,
            ));
            return;
        }
        self.dispatch_direct_connect(config, address, title, actions);
    }

    fn dispatch_direct_connect(
        &mut self,
        config: &mut AppConfig,
        address: &str,
        title: &str,
        actions: &mut Vec<LauncherAction>,
    ) {
        if let Ok(ParsedAddress::Dmrun(endpoint)) = parse_address(address) {
            config.record_recent(address);
            actions.push(LauncherAction::SaveConfig);
            let session = config.session_tokens.get(&endpoint.http_base).cloned();
            actions.push(LauncherAction::Connect {
                endpoint,
                player_name: config.player_name.clone(),
                session_token: session,
                title: title.to_string(),
            });
        }
    }
}

// ── UI Helpers & Custom Vector Components ────────────────────────────────────

#[derive(Default)]
struct Station {
    name: String,
    address: String,
    description: String,
    live_name: String,
    saved: bool,
    featured: bool,
    online: Option<bool>,
    players: Option<u64>,
    latency: Option<f32>,
    tags: Vec<String>,
    banner: Option<String>,
}

impl Station {
    fn status_label(&self, l: UiLocale) -> &str {
        match self.online {
            Some(true) => l.tr("在线", "Online"),
            Some(false) => l.tr("离线", "Offline"),
            None => l.tr("状态未知", "Unverified"),
        }
    }
    fn save_label(&self, l: UiLocale) -> &str {
        if self.saved {
            l.tr("移除收藏", "Remove favorite")
        } else {
            l.tr("收藏", "Save station")
        }
    }
}

fn station_key(addr: &str) -> String {
    match parse_address(addr) {
        Ok(ParsedAddress::Dmrun(endpoint)) => endpoint.http_base,
        _ => addr.trim().trim_end_matches('/').to_owned(),
    }
}

fn toggle_favorite(config: &mut AppConfig, station: &Station, actions: &mut Vec<LauncherAction>) {
    if station.saved {
        config.remove_favorite(&station.address);
    } else {
        config.add_favorite(
            station.name.clone(),
            station.address.clone(),
            station.description.clone(),
        );
    }
    actions.push(LauncherAction::SaveConfig);
}

fn choose_theme(ui: &mut egui::Ui, mode: &mut crate::config::ThemeMode, l: UiLocale) -> bool {
    use crate::config::ThemeMode;
    let mut changed = false;
    for (value, zh, en) in [
        (ThemeMode::System, "跟随系统", "System"),
        (ThemeMode::Light, "浅色", "Light"),
        (ThemeMode::Dark, "深色", "Dark"),
    ] {
        changed |= ui.selectable_value(mode, value, l.tr(zh, en)).changed();
    }
    changed
}

fn studio_chip(ui: &mut egui::Ui, label: &str, active: bool, c: ThemeColors) -> egui::Response {
    let text = egui::RichText::new(label)
        .font(semibold_font_id(13.))
        .color(if active {
            c.bg_canvas
        } else {
            c.text_secondary
        });
    ui.add(
        egui::Button::new(text)
            .corner_radius(16)
            .fill(if active {
                c.text_primary
            } else {
                c.bg_elevated
            })
            .stroke(c.border_subtle_stroke()),
    )
}

fn studio_card(ui: &mut egui::Ui, c: ThemeColors, body: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::NONE
        .fill(c.bg_card)
        .stroke(c.border_subtle_stroke())
        .corner_radius(10)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            body(ui);
        });
}

fn workshop_primary_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    let dark = ui.visuals().dark_mode;
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        for (style, hovered) in [
            (&mut widgets.inactive, false),
            (&mut widgets.hovered, true),
            (&mut widgets.active, true),
        ] {
            let (bg, fg) = primary_cta_colors(dark, hovered);
            style.bg_fill = bg;
            style.weak_bg_fill = bg;
            style.bg_stroke = Stroke::new(1.0_f32, bg);
            style.fg_stroke = Stroke::new(1.0_f32, fg);
        }
        let (_, fg) = primary_cta_colors(dark, false);
        ui.add_enabled(
            enabled,
            egui::Button::new(
                egui::RichText::new(label)
                    .font(semibold_font_id(14.))
                    .color(fg),
            )
            .wrap_mode(egui::TextWrapMode::Extend)
            .corner_radius(8)
            .min_size(egui::vec2(0., 30.)),
        )
    })
    .inner
}

fn studio_launch_buttons(
    ui: &mut egui::Ui,
    label: &str,
    persona: &str,
    config: &AppConfig,
    remote: bool,
    actions: &mut Vec<LauncherAction>,
) {
    let enabled = !remote || !config.studio_remote_url.trim().is_empty();
    let response = workshop_primary_button(ui, label, enabled);
    if response.clicked() {
        actions.push(LauncherAction::OpenStudio {
            persona: persona.into(),
            workspace: config.studio_workspace.clone(),
            remote_url: if remote {
                config.studio_remote_url.clone()
            } else {
                String::new()
            },
            remote_token: if remote {
                config.studio_remote_token.clone()
            } else {
                String::new()
            },
            in_webview: true,
        });
    }
}

fn studio_instance_row(
    ui: &mut egui::Ui,
    inst: &StudioInstanceSummary,
    l: UiLocale,
    c: ThemeColors,
) -> bool {
    let color = if inst.pending_deploy || inst.state.eq_ignore_ascii_case("starting") {
        c.status_amber
    } else if inst.online {
        c.status_online
    } else {
        c.text_muted
    };
    ui.horizontal_wrapped(|ui| {
        let (dot, _) = ui.allocate_exact_size(Vec2::splat(14.), egui::Sense::hover());
        if color != c.text_muted {
            let pulse = ui.input(|i| (i.time * 3.).sin() as f32);
            ui.painter()
                .circle_filled(dot.center(), 5.5 + pulse, color.gamma_multiply(0.24));
        }
        ui.painter().circle_filled(dot.center(), 3., color);
        ui.label(egui::RichText::new(&inst.name).font(semibold_font_id(15.)));
        let state = match inst.state.as_str() {
            "running" => l.tr("运行中", "Running"),
            "starting" => l.tr("启动中", "Starting"),
            "stopped" => l.tr("已停止", "Stopped"),
            "stopping" => l.tr("停止中", "Stopping"),
            "failed" => l.tr("失败", "Failed"),
            state => state,
        };
        pill_badge(ui, state, color);
        if inst.pending_deploy {
            pill_badge(ui, l.tr("待部署", "Pending deploy"), c.status_amber);
        }
    });
    ui.horizontal_wrapped(|ui| {
        let revision = inst.commit.as_ref().map_or_else(
            || inst.branch.clone(),
            |sha| format!("{}@{sha}", inst.branch),
        );
        ui.label(
            egui::RichText::new(revision)
                .monospace()
                .color(c.text_secondary),
        );
        ui.colored_label(
            c.text_secondary,
            format!("{} {}", inst.players, l.tr("名玩家", "players")),
        );
        ui.monospace(format!(":{}", inst.http_port));
        if inst.active_test_merges > 0 {
            pill_badge(
                ui,
                &format!(
                    "{} {}",
                    inst.active_test_merges,
                    l.tr("个 PR 测试合并", "PR test merges")
                ),
                c.accent_cyan,
            );
        }
        ui.button(l.tr("一键进服试玩", "1-Click Play")).clicked()
    })
    .inner
}

fn section_title(section: NavSection, l: UiLocale) -> &'static str {
    match section {
        NavSection::Discover => l.tr("探索", "Discover"),
        NavSection::Favorites => l.tr("空间站目录", "Station directory"),
        NavSection::DirectConnect => l.tr("直接连接", "Direct connect"),
        NavSection::LocalWorlds => l.tr("本地世界", "Local worlds"),
        NavSection::Atelier => l.tr("工坊", "Workshop"),
        NavSection::Operator => l.tr("服主台", "Operator"),
        NavSection::Replays=>l.tr("回放","Replays"),
        NavSection::Settings => l.tr("快捷设置", "Quick settings"),
    }
}

fn sheet(
    ctx: &egui::Context,
    scrim_top: f32,
    id: &str,
    title: &str,
    max_width: f32,
    body: impl FnOnce(&mut egui::Ui),
) -> bool {
    let c = ThemeColors::launcher(ctx.style().visuals.dark_mode);
    let screen = ctx.screen_rect();
    let bg_rect = Rect::from_min_max(Pos2::new(screen.left(), scrim_top), screen.max);
    let any_popup_open = ctx.memory(|m| m.any_popup_open());
    let frame = egui::Frame::window(&ctx.style())
        .fill(c.bg_canvas)
        .corner_radius(8.)
        .inner_margin(22);
    let card = |ui: &mut egui::Ui| {
        crate::ui::theme::apply_launcher_visuals(ui);
        ui.set_max_height((screen.height() - scrim_top - 32.).max(160.));
        ui.set_width((screen.width() - 72.).clamp(1., max_width));
        let mut close = false;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(title).font(semibold_font_id(27.)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close =
                    icon_only_button(ui, VectorIcon::Close, 30., c.text_primary, "Esc").clicked();
            });
        });
        ui.add_space(4.);
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt(id)
            .auto_shrink([false, true])
            .max_height((screen.height() - scrim_top - 118.).max(100.))
            .show(ui, body);
        close
    };
    let (close_btn_clicked, backdrop_response) = egui::Area::new(egui::Id::new(id))
        .order(egui::Order::Middle)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0., scrim_top * 0.5))
        .sense(egui::Sense::hover())
        .interactable(true)
        .show(ctx, |ui| {
            let sense = egui::Sense::CLICK | egui::Sense::DRAG;
            let mut backdrop = ui.new_child(egui::UiBuilder::new().sense(sense).max_rect(bg_rect));
            backdrop.set_min_size(bg_rect.size());
            ui.painter()
                .rect_filled(bg_rect, 0., Color32::from_black_alpha(130));
            let backdrop_response = backdrop.response();
            let close = ui
                .scope_builder(egui::UiBuilder::new().sense(sense), |ui| {
                    frame.show(ui, card).inner
                })
                .inner;
            (close, backdrop_response)
        })
        .inner;
    close_btn_clicked
        || backdrop_response.clicked()
        || (!any_popup_open
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
}

fn typeset(
    p: &egui::Painter,
    text: &str,
    font: egui::FontId,
    ink: Color32,
    width: f32,
    rows: usize,
) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, ink, width.max(1.));
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = false;
    p.layout_job(job)
}

fn fitted_text(
    p: &egui::Painter,
    rect: Rect,
    text: &str,
    font: egui::FontId,
    ink: Color32,
    anchor: egui::Align2,
) {
    let galley = typeset(p, text, font, ink, rect.width(), 1);
    let pos = anchor.align_size_within_rect(galley.size(), rect).min;
    p.galley(pos, galley, ink);
}

#[derive(Clone, Copy, PartialEq)]
struct Backdrop {
    art: Option<(egui::TextureId, Vec2)>,
    seed: u32,
}

fn art_seed(address: &str) -> u32 {
    address.bytes().fold(2166136261, |hash, b| {
        (hash ^ u32::from(b)).wrapping_mul(16777619)
    })
}

fn draw_backdrop(p: &egui::Painter, rect: Rect, backdrop: Backdrop, opacity: f32) {
    let p = p.with_clip_rect(p.clip_rect().intersect(rect));
    if let Some((id, size)) = backdrop.art {
        p.image(
            id,
            rect,
            cover_uv_rect(rect.size(), size, 0.70, 0.46),
            Color32::WHITE.gamma_multiply(opacity),
        );
        return;
    }
    // An orbital chart for destinations that do not publish a cover image.
    let seed = backdrop.seed;
    let rgb = match seed % 4 {
        0 => (84, 210, 194),
        1 => (255, 176, 111),
        2 => (179, 155, 247),
        _ => (126, 185, 239),
    };
    let tone =
        |a: u8| Color32::from_rgba_unmultiplied(rgb.0, rgb.1, rgb.2, (a as f32 * opacity) as u8);
    p.rect_filled(
        rect,
        0.,
        Color32::from_rgb(19, 29, 39).gamma_multiply(opacity),
    );
    let radius = rect.height().min(rect.width()) * 0.32;
    let center = rect.min + rect.size() * egui::vec2(0.66, 0.48);
    let mut random = seed;
    for _ in 0..85 {
        let mut unit = || {
            random = random.wrapping_mul(1664525).wrapping_add(1013904223);
            (random >> 8) as f32 / 16777216.
        };
        let pos = rect.min + egui::vec2(unit() * rect.width(), unit() * rect.height());
        p.circle_filled(pos, if rect.height() > 180. { 1. } else { 0.6 }, tone(105));
    }
    for ring in [1.32, 1.38, 1.73, 2.28] {
        p.circle_stroke(center, radius * ring, Stroke::new(1_f32, tone(45)));
    }
    p.circle_filled(center, radius, tone(45));
    p.circle_stroke(center, radius, Stroke::new(1.4_f32, tone(220)));
    let tilt = -0.35 + (seed % 25) as f32 * 0.014;
    let rot = egui::emath::Rot2::from_angle(tilt);
    for longitude in -4..=4 {
        let k = longitude as f32 / 5.;
        let points = (0..=64)
            .map(|i| {
                let t = std::f32::consts::PI * i as f32 / 64.;
                center + rot * egui::vec2(t.sin() * k, t.cos()) * radius
            })
            .collect();
        p.add(egui::Shape::line(points, Stroke::new(1_f32, tone(125))));
    }
    for latitude in -4..=4 {
        let y = latitude as f32 / 5.;
        let x = (1. - y * y).sqrt();
        p.line_segment(
            [
                center + rot * egui::vec2(-x, y) * radius,
                center + rot * egui::vec2(x, y) * radius,
            ],
            Stroke::new(1_f32, tone(100)),
        );
    }
    let satellite = center + egui::vec2(-0.92, 0.95) * radius;
    p.circle_filled(satellite, (radius * 0.046).max(2.), tone(255));
}

fn gradient(p: &egui::Painter, r: Rect, vertical: bool, color: Color32, stops: &[(f32, u8)]) {
    let mut mesh = egui::Mesh::default();
    for (i, &(t, a)) in stops.iter().enumerate() {
        let shade = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a);
        let (lo, hi) = if vertical {
            let y = r.top() + t * r.height();
            (egui::pos2(r.left(), y), egui::pos2(r.right(), y))
        } else {
            let x = r.left() + t * r.width();
            (egui::pos2(x, r.top()), egui::pos2(x, r.bottom()))
        };
        mesh.colored_vertex(lo, shade);
        mesh.colored_vertex(hi, shade);
        if i > 0 {
            let k = i as u32 * 2;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k, k - 1, k + 1);
        }
    }
    p.add(mesh);
}

fn icon_only_button(
    ui: &mut egui::Ui,
    icon: VectorIcon,
    size: f32,
    color: Color32,
    tooltip: &str,
) -> egui::Response {
    let colors = crate::ui::theme::ThemeColors::launcher(ui.visuals().dark_mode);
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
    let bg = if resp.hovered() {
        colors.bg_hover
    } else {
        colors.bg_card
    };
    let stroke = if resp.hovered() {
        colors.border_accent_stroke(110)
    } else {
        colors.border_subtle_stroke()
    };
    ui.painter().rect_filled(rect, CornerRadius::same(9), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(9),
        stroke,
        egui::StrokeKind::Inside,
    );
    paint_icon(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(size * 0.44)),
        icon,
        color,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn primary_cta_colors(dark: bool, hovered: bool) -> (Color32, Color32) {
    if dark {
        let bg = if hovered {
            Color32::from_rgb(0xFB, 0xBF, 0x24)
        } else {
            Color32::from_rgb(0xF5, 0x9E, 0x0B)
        };
        (bg, Color32::from_rgb(0x14, 0x12, 0x10))
    } else {
        let bg = if hovered {
            Color32::from_rgb(0x92, 0x40, 0x0E)
        } else {
            Color32::from_rgb(0xB4, 0x53, 0x09)
        };
        (bg, Color32::WHITE)
    }
}

fn paint_cta_label(
    p: &egui::Painter,
    rect: Rect,
    icon: VectorIcon,
    label: &str,
    size: f32,
    ink: Color32,
) {
    let icon_size = 14.;
    let gap = 8.;
    let galley = p.layout_no_wrap(label.to_owned(), semibold_font_id(size), ink);
    let total_w = icon_size + gap + galley.size().x;
    let start_x = rect.center().x - total_w * 0.5;
    let center_y = rect.center().y;
    paint_icon(
        p,
        Rect::from_center_size(
            egui::pos2(start_x + icon_size * 0.5, center_y),
            Vec2::splat(icon_size),
        ),
        icon,
        ink,
    );
    p.galley(
        egui::pos2(start_x + icon_size + gap, center_y - galley.size().y * 0.5),
        galley,
        ink,
    );
}

fn primary_cta_button(
    ui: &mut egui::Ui,
    icon: VectorIcon,
    label: &str,
    min_w: f32,
    height: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(min_w, height), egui::Sense::click());
    let (bg, fg) = primary_cta_colors(ui.visuals().dark_mode, resp.hovered());
    ui.painter().rect_filled(rect, CornerRadius::same(11), bg);
    paint_cta_label(ui.painter(), rect, icon, label, 14., fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn secondary_button(
    ui: &mut egui::Ui,
    icon: VectorIcon,
    label: &str,
    min_w: f32,
    height: f32,
) -> egui::Response {
    let colors = crate::ui::theme::ThemeColors::launcher(ui.visuals().dark_mode);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(min_w, height), egui::Sense::click());
    let fill = if resp.hovered() {
        colors.bg_hover
    } else {
        colors.bg_elevated
    };
    let stroke = if resp.hovered() {
        colors.border_accent_stroke(130)
    } else {
        colors.border_subtle_stroke()
    };
    ui.painter().rect_filled(rect, CornerRadius::same(11), fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(11),
        stroke,
        egui::StrokeKind::Inside,
    );
    let icon_r = Rect::from_center_size(
        Pos2::new(rect.left() + 18.0, rect.center().y),
        Vec2::splat(14.0),
    );
    paint_icon(ui.painter(), icon_r, icon, colors.text_primary);
    ui.painter().text(
        Pos2::new(rect.center().x + 11.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(13.0),
        colors.text_primary,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn format_asset_count(count: Option<usize>, truncated: bool) -> String {
    match count {
        None => "—".into(),
        Some(n) if truncated && n > 0 => format!("{n}+"),
        Some(n) => n.to_string(),
    }
}

struct PillColors {
    surface: Color32,
    border: Color32,
    label: Color32,
    value: Color32,
    neutral: Color32,
}

impl PillColors {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                surface: Color32::from_rgb(0x1D, 0x22, 0x2E),
                border: Color32::from_rgb(0x36, 0x3E, 0x52),
                label: Color32::from_rgb(0xC8, 0xD0, 0xE0),
                value: Color32::from_rgb(0xFC, 0xD3, 0x4D),
                neutral: Color32::from_rgb(0xE2, 0xE8, 0xF0),
            }
        } else {
            Self {
                surface: Color32::from_rgb(0xF2, 0xEF, 0xE6),
                border: Color32::from_rgb(0xC8, 0xC1, 0xB2),
                label: Color32::from_rgb(0x38, 0x3A, 0x33),
                value: Color32::from_rgb(0x9A, 0x3E, 0x06),
                neutral: Color32::from_rgb(0x46, 0x47, 0x3F),
            }
        }
    }

    fn frame(&self) -> egui::Frame {
        egui::Frame::NONE
            .fill(self.surface)
            .stroke(Stroke::new(1.0_f32, self.border))
            .corner_radius(CornerRadius::same(99))
            .inner_margin(egui::Margin::symmetric(10, 4))
    }
}

fn stat_pill(ui: &mut egui::Ui, label: &str, count: Option<usize>, truncated: bool) {
    let colors = PillColors::new(ui.visuals().dark_mode);
    let font = semibold_font_id(12.);
    let mut job = egui::text::LayoutJob::default();
    job.append(
        label,
        0.,
        egui::TextFormat::simple(font.clone(), colors.label),
    );
    let ink = if count.unwrap_or(0) > 0 {
        colors.value
    } else {
        colors.neutral
    };
    job.append(
        &format_asset_count(count, truncated),
        5.,
        egui::TextFormat::simple(font, ink),
    );
    colors
        .frame()
        .show(ui, |ui| ui.add(egui::Label::new(job).extend()));
}

fn contrast_ratio(a: Color32, b: Color32) -> f32 {
    let luminance = |color| {
        let rgb = egui::Rgba::from(color);
        0.2126 * rgb.r() + 0.7152 * rgb.g() + 0.0722 * rgb.b()
    };
    let a = luminance(a);
    let b = luminance(b);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn pill_badge(ui: &mut egui::Ui, text: &str, tint: Color32) {
    let colors = PillColors::new(ui.visuals().dark_mode);
    let ink = if tint.a() == 255 && contrast_ratio(tint, colors.surface) >= 4.5 {
        tint
    } else {
        colors.label
    };
    colors.frame().show(ui, |ui| {
        ui.label(
            egui::RichText::new(text)
                .font(semibold_font_id(12.))
                .color(ink),
        );
    });
}

fn looks_like_email(s: &str) -> bool {
    let trimmed = s.trim();
    if let Some((local, domain)) = trimmed.split_once('@') {
        !local.is_empty()
            && domain.contains('.')
            && !domain.starts_with('.')
            && !domain.ends_with('.')
    } else {
        false
    }
}

fn shorten_gpu_name(full: &str) -> String {
    let stripped = full
        .replace("NVIDIA GeForce ", "")
        .replace(" Laptop GPU", "")
        .replace("AMD Radeon ", "Radeon ")
        .replace("Intel(R) ", "Intel ");
    if stripped.chars().count() > 26 {
        format!("{}…", stripped.chars().take(25).collect::<String>())
    } else {
        stripped
    }
}

/// Returns `true` when the server's `/auth/config` permits local Ed25519 TOFU pubkey sign-in.
pub(crate) fn auth_config_allows_pubkey(cfg: &AuthConfig) -> bool {
    cfg.pubkey_auth || cfg.mode.eq_ignore_ascii_case("pubkey")
}

/// Normalize server errors returned by `/auth/pubkey/*` endpoints so `404 not_found` or
/// `pubkey_disabled` always surface as a clean user-facing `pubkey_disabled` error.
pub(crate) fn map_pubkey_auth_error(raw: String) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("pubkey_disabled")
        || lower.contains("pubkey_not_enabled")
        || lower.contains("pubkey_unsupported")
        || lower.contains("not_found")
        || lower.contains("http 404")
    {
        "pubkey_disabled".to_string()
    } else {
        raw
    }
}

pub(crate) fn localize_launcher_auth_error(locale: UiLocale, raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("pubkey_disabled")
        || lower.contains("pubkey_not_enabled")
        || lower.contains("pubkey_unsupported")
        || (lower.contains("not_found") && lower.contains("404"))
        || lower.trim() == "not_found"
        || lower.trim() == "http 404"
    {
        locale
            .tr(
                "该服务器未启用本机 Ed25519 密钥登录，请改用邮箱登录、社区 SSO 或该站支持的其他认证方式。",
                "This server has not enabled local Ed25519 key sign-in. Please use email sign-in, community SSO, or another supported method.",
            )
            .to_string()
    } else if lower.contains("pubkey_mismatch") || lower.contains("key_mismatch") {
        locale
            .tr(
                "该游戏名已绑定到另一台设备的 Ed25519 公钥。请更换游戏名，或从原设备迁移 identity.pkcs8 密钥文件。",
                "This game name is already bound to a different Ed25519 public key. Choose another name or copy identity.pkcs8 from your original device.",
            )
            .to_string()
    } else if lower.contains("invalid_signature") || lower.contains("challenge_expired") {
        locale
            .tr(
                "Ed25519 挑战签名无效或已过期，请重试一键登录。",
                "Ed25519 challenge signature was invalid or expired. Please try again.",
            )
            .to_string()
    } else if lower.contains("invalid_passport") || lower.contains("passport_expired") {
        locale
            .tr(
                "Hub 通行证 (dmrp1) 无效、已过期或签发方不被该服务器信任。",
                "Hub passport (dmrp1) is invalid, expired, or not trusted by this server.",
            )
            .to_string()
    } else {
        localize_auth_error(locale, raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_counts_only_mark_positive_lower_bounds() {
        for truncated in [true, false] {
            assert_eq!(format_asset_count(None, truncated), "—");
            assert_eq!(format_asset_count(Some(0), truncated), "0");
        }
        assert_eq!(format_asset_count(Some(12), true), "12+");
        assert_eq!(format_asset_count(Some(12), false), "12");
    }

    #[test]
    fn ctas_and_stat_pills_meet_wcag_aa() {
        for dark in [false, true] {
            for hovered in [false, true] {
                let (bg, fg) = primary_cta_colors(dark, hovered);
                assert!(contrast_ratio(bg, fg) >= 4.5);
            }
            let p = PillColors::new(dark);
            for fg in [p.label, p.value, p.neutral] {
                assert_eq!(p.surface.a(), 255);
                assert_eq!(fg.a(), 255);
                assert!(contrast_ratio(p.surface, fg) >= 4.5);
            }
        }
    }

    struct Preview {
        ctx: egui::Context,
        rt: tokio::runtime::Runtime,
        screen: Rect,
        launcher: LauncherState,
        config: AppConfig,
    }

    impl Preview {
        fn new(width: f32, locale: UiLocale, dark: bool) -> Self {
            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts(&ctx);
            crate::ui::theme::apply_theme(&ctx, dark);
            ctx.style_mut(|s| s.animation_time = 0.);
            let config = AppConfig {
                locale: locale.as_code().into(),
                ..Default::default()
            };
            let mut launcher = LauncherState::new();
            launcher.prepare_offline_preview(&config, false);
            launcher.detected_workspaces = Some(Vec::new());
            Self {
                ctx,
                rt: tokio::runtime::Builder::new_current_thread()
                    .build()
                    .unwrap(),
                screen: Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 960.)),
                launcher,
                config,
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(self.screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    self.launcher.show(
                        ctx,
                        self.rt.handle(),
                        &mut self.config,
                        &Default::default(),
                        0.016,
                        0.,
                    );
                },
            )
        }

        fn settled(&mut self) -> egui::FullOutput {
            self.frame(vec![]);
            self.frame(vec![]);
            self.frame(vec![])
        }

        fn click(&mut self, pos: Pos2) {
            for pressed in [true, false] {
                self.frame(vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ]);
            }
        }
    }

    fn labels(frame: &egui::FullOutput, label: &str) -> Vec<Rect> {
        frame
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(Rect::from_min_size(t.pos, t.galley.size()))
                }
                _ => None,
            })
            .collect()
    }

    fn surfaces(frame: &egui::FullOutput, color: Color32) -> impl Iterator<Item = Rect> + '_ {
        frame.shapes.iter().filter_map(move |s| match &s.shape {
            egui::Shape::Rect(r) if r.fill == color => Some(r.rect),
            _ => None,
        })
    }

    fn button_rect(frame: &egui::FullOutput, label: Rect) -> Rect {
        frame
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(r) if r.rect.contains_rect(label) => Some(r.rect),
                _ => None,
            })
            .min_by(|a, b| a.area().total_cmp(&b.area()))
            .expect("painted button")
    }

    #[test]
    fn discover_has_one_directory_link_and_only_shows_a_connected_mirror() {
        let mut view = Preview::new(1600., UiLocale::ZhHans, true);
        view.launcher.directory_active_mirror = None;
        let frame = view.settled();
        let links = labels(&frame, "社区目录");
        assert_eq!(links.len(), 1);
        assert!(links[0].bottom() < view.screen.bottom() - 34.);
        view.launcher.directory_active_mirror =
            Some("https://mirror.example/api/v1/servers".into());
        assert!(
            labels(&view.frame(vec![]), "mirror.example")[0].top() >= view.screen.bottom() - 34.
        );
        view.click(links[0].center());
        assert!(view.launcher.directory_only);
        assert_eq!(view.launcher.active_nav, NavSection::Favorites);
    }

    #[test]
    fn atelier_card_actions_share_columns_and_stack_on_narrow_screens() {
        for (l, dark) in [(UiLocale::ZhHans, true), (UiLocale::En, false)] {
            for width in [1600., 660., 500.] {
                let mut view = Preview::new(width, l, dark);
                view.screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 1280.));
                view.launcher.active_nav = NavSection::Atelier;
                let frame = view.settled();
                let open = labels(&frame, l.tr("打开工坊", "Open Atelier"));
                let browser = labels(&frame, l.tr("浏览器打开", "Browser"));
                assert_eq!(open.len(), 3);
                assert!(
                    browser.is_empty(),
                    "Workshop tools must open natively in-app without Browser buttons"
                );
                assert_eq!(
                    labels(&frame, l.tr("打开本地世界", "Open Local Worlds")).len(),
                    1
                );
                assert_eq!(
                    labels(&frame, l.tr("打开服主台", "Open Operator")).len(),
                    1
                );
                assert_eq!(
                    labels(&frame, l.tr("打开工作台", "Open Studio")).len(),
                    1
                );
                let cards: Vec<_> = surfaces(&frame, ThemeColors::launcher(dark).bg_card)
                    .filter(|r| r.width() > 300.)
                    .collect();
                assert_eq!(cards.len(), 7);
                let world = labels(&frame, l.tr("开始建造", "Start building"));
                assert_eq!(world.len(), 1);
                assert!(cards[2].contains_rect(button_rect(&frame, world[0])));
                for (a, card) in open.iter().zip(&cards[3..6]) {
                    let a = button_rect(&frame, *a);
                    assert_eq!(a.x_range(), button_rect(&frame, open[0]).x_range());
                    assert!(card.contains_rect(a));
                    if width >= 660. {
                        assert!(
                            (card.right() - a.right() - 13.).abs() <= 1.,
                            "{card:?} {a:?}"
                        );
                        assert!(
                            (card.center().y - a.center().y).abs() < 2.,
                            "{card:?} {a:?}"
                        );
                    } else {
                        assert!(a.left() - card.left() < 30. && a.center().y > card.center().y);
                    }
                }
            }
        }
    }

    #[test]
    fn workshop_local_and_operator_cards_navigate_with_back_button() {
        let mut view = Preview::new(1600., UiLocale::ZhHans, true);
        view.launcher.active_nav = NavSection::Atelier;
        let frame = view.settled();
        let local_btn = labels(&frame, "打开本地世界")[0];
        view.click(local_btn.center());
        assert_eq!(view.launcher.active_nav, NavSection::LocalWorlds);

        let local_frame = view.settled();
        let back_btn = labels(&local_frame, "← 返回工坊")[0];
        view.click(back_btn.center());
        assert_eq!(view.launcher.active_nav, NavSection::Atelier);

        let workshop_frame = view.settled();
        let op_btn = labels(&workshop_frame, "打开服主台")[0];
        view.click(op_btn.center());
        assert_eq!(view.launcher.active_nav, NavSection::Operator);

        let op_frame = view.settled();
        let op_back = labels(&op_frame, "← 返回工坊")[0];
        view.click(op_back.center());
        assert_eq!(view.launcher.active_nav, NavSection::Atelier);
    }

    #[test]
    fn fleet_refresh_is_at_the_right_edge_of_its_heading_row() {
        let mut view = Preview::new(1600., UiLocale::ZhHans, false);
        view.launcher.active_nav = NavSection::Operator;
        let frame = view.settled();
        let heading = labels(&frame, "实例概览")[0];
        let refresh = button_rect(&frame, labels(&frame, "刷新")[0]);
        let card = surfaces(&frame, ThemeColors::launcher(false).bg_card)
            .find(|r| r.contains_rect(heading) && r.contains_rect(refresh))
            .unwrap();
        assert!((card.right() - refresh.right() - 13.).abs() <= 1.);
        assert!(
            (heading.center().y - refresh.center().y).abs() <= 2.,
            "{heading:?} {refresh:?}"
        );
    }

    #[test]
    fn sheets_dim_only_the_stage_and_allow_single_click_tab_switching() {
        for (width, header_h) in [(1600., 76.), (720., 60.)] {
            let mut view = Preview::new(width, UiLocale::En, true);
            view.launcher.active_nav = NavSection::Atelier;
            for (label, target) in [
                ("Stations", NavSection::Favorites),
                ("Workshop", NavSection::Atelier),
            ] {
                let frame = view.settled();
                let expected = Rect::from_min_max(egui::pos2(0., header_h), view.screen.max);
                assert_eq!(
                    surfaces(&frame, Color32::from_black_alpha(130)).collect::<Vec<_>>(),
                    [expected]
                );
                // Local and Operator live as cards inside Workshop, not top-level header tabs.
                assert!(
                    labels(&frame, "Local")
                        .iter()
                        .all(|r| r.top() >= header_h)
                );
                assert!(
                    labels(&frame, "Operator")
                        .iter()
                        .all(|r| r.top() >= header_h)
                );
                let tab = labels(&frame, label)[0];
                assert!(tab.bottom() < header_h);
                view.click(tab.center());
                assert_eq!(view.launcher.active_nav, target);
            }
            let frame = view.settled();
            view.click(labels(&frame, "Workspace")[0].center());
            assert_eq!(view.launcher.active_nav, NavSection::Atelier);
            view.click(egui::pos2(4., header_h + 2.));
            assert_eq!(view.launcher.active_nav, NavSection::Discover);

            view.launcher.inspector_open = true;
            view.launcher.quick_connect_open = true;
            view.launcher.mirror_editor_open = true;
            let frame = view.settled();
            view.click(labels(&frame, "Workshop")[0].center());
            assert_eq!(view.launcher.active_nav, NavSection::Atelier);
            assert!(
                !view.launcher.inspector_open
                    && !view.launcher.quick_connect_open
                    && !view.launcher.mirror_editor_open
            );
        }
    }

    #[test]
    fn pubkey_auth_guard_rejects_disabled_servers_and_localizes_404_errors() {
        let disabled_cfg = AuthConfig {
            mode: "email-verify".into(),
            pubkey_auth: false,
            ..Default::default()
        };
        assert!(!auth_config_allows_pubkey(&disabled_cfg));

        let enabled_cfg = AuthConfig {
            mode: "email-verify".into(),
            pubkey_auth: true,
            ..Default::default()
        };
        assert!(auth_config_allows_pubkey(&enabled_cfg));

        let pubkey_only_cfg = AuthConfig {
            mode: "pubkey".into(),
            pubkey_auth: false,
            ..Default::default()
        };
        assert!(auth_config_allows_pubkey(&pubkey_only_cfg));

        assert_eq!(
            map_pubkey_auth_error("not_found (HTTP 404)".to_string()),
            "pubkey_disabled"
        );
        assert_eq!(
            map_pubkey_auth_error("HTTP 404".to_string()),
            "pubkey_disabled"
        );
        assert_eq!(
            map_pubkey_auth_error("pubkey_disabled (HTTP 403)".to_string()),
            "pubkey_disabled"
        );

        for raw in ["pubkey_disabled", "not_found (HTTP 404)", "HTTP 404"] {
            let zh = localize_launcher_auth_error(UiLocale::from_code("zh-Hans"), raw);
            let en = localize_launcher_auth_error(UiLocale::En, raw);
            assert!(zh.contains("Ed25519") && !zh.contains("404") && !zh.contains("not_found"));
            assert!(en.contains("Ed25519") && !en.contains("404") && !en.contains("not_found"));
        }
    }
}
