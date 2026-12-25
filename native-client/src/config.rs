#[cfg(test)]
use crate::render::settings::AntiAliasingExt;
pub use crate::audio::{AudioConfig, AudioMixerConfig, BackgroundAudio};
use crate::render::{DEFAULT_MAX_FPS, RenderSettings};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static ATOMIC_SAVE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Default effective FPS cap applied on software/CPU adapters (Windows DX12 WARP, Mesa
/// llvmpipe/Lavapipe, SwiftShader) when `render.max_fps == 0` so multi-threaded software
/// rasterization does not burn 6–8 CPU cores rendering redundant 60–165 Hz frames.
pub const SOFTWARE_ADAPTER_DEFAULT_MAX_FPS: u32 = 30;

/// Resolve effective FPS cap for the active GPU adapter:
/// - Explicit user caps (`max_fps > 0`) are always preserved.
/// - On software/CPU adapters, `max_fps == 0` defaults to [`SOFTWARE_ADAPTER_DEFAULT_MAX_FPS`] (30 FPS).
/// - On hardware GPUs, `max_fps == 0` stays `0` (follow display VSync / uncapped).
#[inline]
pub const fn effective_max_fps(max_fps: u32, is_software_adapter: bool) -> u32 {
    if max_fps > 0 {
        max_fps
    } else if is_software_adapter {
        SOFTWARE_ADAPTER_DEFAULT_MAX_FPS
    } else {
        0
    }
}

/// Saved station entry displayed in Discover & Favorites.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FavoriteServer {
    pub name: String,
    pub address: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub featured: bool,
}

impl FavoriteServer {
    /// Returns the browser-playable `http(s)://` URL if this favorite points to a web server.
    pub fn resolved_web_url(&self) -> Option<&str> {
        let addr = self.address.trim();
        let lower = addr.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") {
            Some(addr)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
    System,
}

impl ThemeMode {
    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            Self::Dark => true,
            Self::Light => false,
            Self::System => system_dark,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::System => "system",
        }
    }

    pub fn parse_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            "system" => Some(Self::System),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeStyle {
    #[default]
    Default,
    Flat,
}

impl ThemeStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Flat => "flat",
        }
    }

    pub fn from_value(value: &serde_json::Value) -> Self {
        match value.as_str() {
            Some("flat") => Self::Flat,
            _ => Self::Default,
        }
    }
}

impl<'de> Deserialize<'de> for ThemeStyle {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self::from_value(&serde_json::Value::deserialize(d)?))
    }
}

/// Protocol kind for a configurable community SSO provider.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SsoProviderKind {
    /// Delegates to the target server's `/?desktop_sso_port=...&desktop_sso_state=...&desktop_sso_action=...` flow.
    #[default]
    ServerHandoff,
    /// Redirects through an external OAuth2 / OIDC / community portal URL template.
    Oauth2Pkce,
    /// Opens a federated DMRun Hub portal issuing offline Ed25519 `dmrp1` passports.
    HubPassport,
}

/// Configurable community SSO provider stored in `config.json` or seeded from `launcher-presets.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsoProviderConfig {
    pub id: String,
    pub label: String,
    #[serde(default, alias = "label_en")]
    pub label_en: Option<String>,
    #[serde(default)]
    pub kind: SsoProviderKind,
    #[serde(default, alias = "entry_url")]
    pub entry_url: String,
    #[serde(default, alias = "login_url")]
    pub login_url: Option<String>,
    #[serde(default, alias = "server_match")]
    pub server_match: Vec<String>,
    #[serde(default, alias = "allowed_origins")]
    pub allowed_origins: Vec<String>,
    #[serde(default, alias = "icon_url")]
    pub icon_url: Option<String>,
}

impl SsoProviderConfig {
    pub fn localized_label(&self, is_en: bool) -> &str {
        if is_en {
            self.label_en
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(self.label.as_str())
        } else {
            self.label.as_str()
        }
    }

    /// Check whether this SSO provider applies to `server_address` based on `server_match` patterns.
    /// Empty `server_match` matches all servers.
    pub fn matches_server(&self, server_address: &str) -> bool {
        if self.server_match.is_empty() {
            return true;
        }
        let trimmed = server_address.trim();
        let lower_addr = trimmed.to_ascii_lowercase();
        let host = url::Url::parse(trimmed)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()));

        for raw_pat in &self.server_match {
            let pat = raw_pat.trim().to_ascii_lowercase();
            if pat.is_empty() {
                continue;
            }
            if pat == "*" {
                return true;
            }
            if let Some(h) = host.as_deref() {
                let host_pat = pat.trim_start_matches("*.");
                if h == host_pat || h.ends_with(&format!(".{host_pat}")) {
                    return true;
                }
            }
            if lower_addr.starts_with(&pat) || lower_addr.contains(&pat) {
                return true;
            }
        }
        false
    }
}

/// Shared Community SSO domain session tracked across sibling servers that share the same
/// Community SSO provider/domain (Plan B). Never stores raw third-party cookies — only records
/// that the user's browser session on this SSO domain was verified so sibling servers can run
/// one-step automatic SSO handoff without prompting the manual login modal again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsoDomainSession {
    pub domain_key: String,
    #[serde(default)]
    pub provider_id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub label_en: Option<String>,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub ckey: String,
    #[serde(default)]
    pub last_verified_at: i64,
    #[serde(default)]
    pub stations: Vec<String>,
}

/// Derive a stable, generic canonical SSO domain key for a server so sibling stations sharing
/// the same Community SSO provider/origin automatically reuse the authenticated SSO state.
pub fn canonical_sso_domain_key(
    server_http_base: &str,
    sso_provider_id: Option<&str>,
    sso_domain: Option<&str>,
    sso_login_url: Option<&str>,
    matched_provider: Option<&SsoProviderConfig>,
) -> Option<String> {
    if let Some(p) = matched_provider {
        let pid = p.id.trim().to_ascii_lowercase();
        if !pid.is_empty() {
            return Some(format!("provider:{pid}"));
        }
    }
    let norm_pid = sso_provider_id
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "community-sso".to_string());

    if let Some(explicit_domain) = sso_domain
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
    {
        return Some(format!("domain:{explicit_domain}|{norm_pid}"));
    }

    let trimmed_login = sso_login_url.map(str::trim).unwrap_or("");
    if trimmed_login.starts_with("http://") || trimmed_login.starts_with("https://") {
        if let Ok(u) = url::Url::parse(trimmed_login) {
            let origin = u.origin().ascii_serialization().to_ascii_lowercase();
            return Some(format!("domain:{origin}|{norm_pid}"));
        }
    }

    let base_url = url::Url::parse(server_http_base.trim()).ok()?;
    let host = base_url.host_str()?.to_ascii_lowercase();
    // If the server declared a non-default custom `provider_id` across sibling subdomains
    // (e.g. `s1.example.org` and `s2.example.org` sharing a `.example.org` SSO cookie),
    // group by parent site + custom provider_id.
    if norm_pid != "community-sso" && host.parse::<std::net::IpAddr>().is_err() {
        let labels: Vec<&str> = host.split('.').filter(|s| !s.is_empty()).collect();
        if labels.len() >= 2 {
            let parent = format!("{}.{}", labels[labels.len() - 2], labels[labels.len() - 1]);
            return Some(format!("site:{parent}|{norm_pid}"));
        }
    }

    let origin = base_url.origin().ascii_serialization().to_ascii_lowercase();
    let login_prefix = trimmed_login
        .split('?')
        .next()
        .unwrap_or("")
        .trim_end_matches('/')
        .to_ascii_lowercase();
    Some(format!("origin:{origin}|{login_prefix}|{norm_pid}"))
}

/// Optional packager-supplied launcher branding metadata (from `launcher-presets.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetBrand {
    #[serde(default = "default_brand_name")]
    pub name: String,
    #[serde(default)]
    pub tagline: String,
    #[serde(default, alias = "hero_banner")]
    pub hero_banner: String,
}

fn default_brand_name() -> String {
    "DMRun".to_string()
}

impl Default for PresetBrand {
    fn default() -> Self {
        Self {
            name: default_brand_name(),
            tagline: String::new(),
            hero_banner: String::new(),
        }
    }
}

/// Optional external packager/community preset file (`launcher-presets.json`)
/// loaded at startup without hardcoding community branding or SSO into Rust source.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LauncherPresets {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub preset_id: String,
    #[serde(default)]
    pub brand: Option<PresetBrand>,
    #[serde(default)]
    pub directory_mirrors: Vec<String>,
    /// Optional extra independent federated Hubs queried in parallel alongside `directory_mirrors`.
    #[serde(default, alias = "federatedHubs")]
    pub federated_hubs: Vec<String>,
    #[serde(default)]
    pub default_favorites: Vec<FavoriteServer>,
    #[serde(default)]
    pub sso_providers: Vec<SsoProviderConfig>,
}

impl LauncherPresets {
    /// Candidate search paths for `launcher-presets.json` in priority order:
    /// 1. `DMRUN_LAUNCHER_PRESETS` environment variable
    /// 2. `<exe_dir>/launcher-presets.json`
    /// 3. `<exe_dir>/assets/launcher-presets.json`
    /// 4. `<exe_dir>/../share/dmrun-client/launcher-presets.json`
    /// 5. `<config_dir>/dmrun-client/launcher-presets.json`
    pub fn candidate_paths() -> Vec<PathBuf> {
        let mut out = Vec::with_capacity(5);
        if let Ok(env_path) = std::env::var("DMRUN_LAUNCHER_PRESETS") {
            let trimmed = env_path.trim();
            if !trimmed.is_empty() {
                out.push(PathBuf::from(trimmed));
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                out.push(dir.join("launcher-presets.json"));
                out.push(dir.join("assets").join("launcher-presets.json"));
                out.push(
                    dir.join("..")
                        .join("share")
                        .join("dmrun-client")
                        .join("launcher-presets.json"),
                );
            }
        }
        if let Some(cfg_dir) = dirs::config_dir() {
            out.push(cfg_dir.join("dmrun-client").join("launcher-presets.json"));
        }
        out
    }

    /// Discover and parse the first readable `launcher-presets.json`, if present.
    pub fn discover_and_load() -> Option<Self> {
        for path in Self::candidate_paths() {
            if path.is_file() {
                match Self::load_from(&path) {
                    Ok(presets) => {
                        tracing::info!(
                            "Loaded launcher presets '{}' from {}",
                            presets.preset_id,
                            path.display()
                        );
                        return Some(presets);
                    }
                    Err(err) => {
                        tracing::warn!(
                            "Ignoring invalid launcher presets at {}: {err}",
                            path.display()
                        );
                    }
                }
            }
        }
        None
    }

    pub fn load_from(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
        serde_json::from_str(&raw).map_err(|e| format!("Invalid JSON in {}: {e}", path.display()))
    }
}

// Older Native saves accepted arbitrary GPU names. Preserve the user's
// remaining settings even when the saved adapter preference is obsolete.
fn read_native_render_settings<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<RenderSettings, D::Error> {
    let mut value = serde_json::Value::deserialize(d)?;
    for key in ["gpuPreference", "gpu_preference"] {
        if let Some(serde_json::Value::String(raw)) = value.get_mut(key) {
            *raw = crate::render::settings::sanitize_gpu_preference(raw).into();
        }
    }
    serde_json::from_value(value).map_err(serde::de::Error::custom)
}

fn default_ui_scale() -> f32 {
    1.0
}

fn deserialize_scale<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    Ok(f32::deserialize(d)?.clamp(0.85, 1.60))
}

/// Persistent desktop client configuration saved to the platform config directory:
/// - Linux: `~/.config/dmrun-client/config.json`
/// - Windows: `%APPDATA%\dmrun-client\config.json`
/// - macOS: `~/Library/Application Support/dmrun-client/config.json`
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_ui_scale", deserialize_with = "deserialize_scale")]
    pub ui_scale: f32,
    #[serde(default)]
    pub theme_mode: ThemeMode,
    #[serde(default)]
    pub theme_style: ThemeStyle,
    #[serde(default = "default_player_name")]
    pub player_name: String,
    #[serde(default = "default_locale")]
    pub locale: String,
    #[serde(default = "default_favorites")]
    pub favorites: Vec<FavoriteServer>,
    #[serde(default)]
    pub recent_addresses: Vec<String>,
    /// Per-server saved legacy player name tokens (`server_base::key` -> token).
    #[serde(default)]
    pub name_tokens: HashMap<String, String>,
    /// Per-server saved email/SSO session tokens (`server_base` -> bearer token).
    #[serde(default)]
    pub session_tokens: HashMap<String, String>,
    /// Shared Community SSO domain sessions keyed by canonical SSO domain key (Plan B).
    #[serde(default)]
    pub sso_domain_sessions: HashMap<String, SsoDomainSession>,
    /// Global DMRun Hub Ed25519 passport (`dmrp1.<payload>.<sig>`) for cross-server SSO.
    #[serde(default)]
    pub hub_passport: Option<String>,
    #[serde(default, deserialize_with = "read_native_render_settings")]
    pub render: RenderSettings,
    #[serde(default)]
    pub audio: AudioMixerConfig,
    #[serde(default = "default_window_size")]
    pub window_size: [f32; 2],
    #[serde(default = "default_side_pane_width")]
    pub side_pane_width: f32,
    /// Compact binary `DMRB` v1 view protocol (`?view=bin`, auto-falls back to JSON delta).
    #[serde(default = "default_prefer_binary_view", alias = "preferBinaryView")]
    pub prefer_binary_view: bool,
    /// Automatically record full-session POV replays and save a `.dmrec` archive on round end / exit.
    #[serde(default, alias = "autoSaveReplayOnExit")]
    pub auto_save_replay_on_exit: bool,
    /// Opt-in developer diagnostics mode (default OFF for normal players).
    /// Controls visibility of live acoustic DSP telemetry, audio/TGUI backend info,
    /// GPU/Mega-Atlas telemetry cards, and developer HUD metrics.
    #[serde(default, alias = "developerMode")]
    pub developer_mode: bool,
    /// Ordered list of community server directory mirrors (canonical global Hub
    /// endpoint as automatic fallback).
    #[serde(default = "default_directory_mirrors")]
    pub directory_mirrors: Vec<String>,
    /// Optional additional independent federated Hubs queried in parallel alongside
    /// `directory_mirrors` and unioned/deduplicated by canonical `(id, address)`.
    #[serde(default, alias = "federatedHubs")]
    pub federated_hubs: Vec<String>,
    /// When true (default), query all configured Hubs/mirrors in parallel via federated
    /// directory fetch and merge results; when false, use sequential mirror failover.
    #[serde(default = "default_federated_directory", alias = "federatedDirectory")]
    pub federated_directory: bool,
    /// User- and preset-configured community SSO providers (empty by default in upstream client).
    #[serde(default)]
    pub sso_providers: Vec<SsoProviderConfig>,
    /// Tracks which `launcher-presets.json` `preset_id` was seeded so user edits/deletions persist.
    #[serde(default)]
    pub applied_preset_id: Option<String>,
    /// One-time migration guard for pruning superseded pre-v0.1.0 directory mirror defaults.
    #[serde(default)]
    pub legacy_mirrors_pruned: bool,
    /// One-time migration guard for pruning the legacy auto-seeded `Local DMRun Server` favorite.
    #[serde(default)]
    pub default_local_favorite_pruned: bool,
    /// One-time migration guard enabling v0.1.5+ default smooth movement, soft ray fog-of-war,
    /// binary view protocol, and client movement prediction on upgraded pre-v0.1.5 configs.
    #[serde(default)]
    pub render_network_defaults_v2_migrated: bool,
    /// One-time migration guard enabling v0.1.7+ default VSync (`vsync = true`) on upgraded
    /// configs so integrated GPUs (e.g. Intel Iris Plus DX12) don't inherit uncapped spin loops.
    #[serde(default)]
    pub vsync_default_v3_migrated: bool,
    /// One-time migration guard enabling v0.1.8+ default FPS cap alignment on upgraded configs.
    #[serde(default)]
    pub fps_cap_default_v4_migrated: bool,
    /// One-time runtime auto-tuning flag for low-VRAM GPUs (`<= 3 GB` dedicated VRAM like GTX 960
    /// 2 GB, integrated GPUs, or software adapters) so initial launch picks low-VRAM defaults once
    /// without overwriting subsequent manual user edits in Settings.
    #[serde(default)]
    pub low_vram_auto_tuned_v5: bool,
    /// One-time migration guard resolving legacy contradictory `{ vsync: true, max_fps: >0 }`
    /// configs to clean display VSync (`{ vsync: true, max_fps: 0 }`) while preserving explicit
    /// user-chosen FPS caps (`{ vsync: false, max_fps: N }`).
    #[serde(default)]
    pub vsync_fps_parity_v6_migrated: bool,
    /// Runtime-only brand overrides loaded from `launcher-presets.json`.
    #[serde(skip)]
    pub preset_brand: PresetBrand,
    /// Default local project workspace directory for embedded DMRun Studio / Atelier.
    #[serde(default)]
    pub studio_workspace: String,
    /// Optional remote VPS `dmrun studio` base URL (e.g. `https://ops.example.com:8400`).
    #[serde(default)]
    pub studio_remote_url: String,
    /// Optional Bearer/query token for connecting to a remote VPS `dmrun studio` instance.
    #[serde(default)]
    pub studio_remote_token: String,
}

fn default_player_name() -> String {
    "Spaceman".to_string()
}

fn default_locale() -> String {
    "zh-Hans".to_string()
}

fn default_window_size() -> [f32; 2] {
    [1440.0, 900.0]
}

fn default_side_pane_width() -> f32 {
    360.0
}

fn default_prefer_binary_view() -> bool {
    true
}

fn default_federated_directory() -> bool {
    true
}

pub fn default_directory_mirrors() -> Vec<String> {
    vec!["https://dmrun.org/api/v1/servers".to_string()]
}

fn default_favorites() -> Vec<FavoriteServer> {
    Vec::new()
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            ui_scale: default_ui_scale(),
            theme_mode: ThemeMode::default(),
            theme_style: ThemeStyle::default(),
            player_name: default_player_name(),
            locale: default_locale(),
            favorites: default_favorites(),
            recent_addresses: Vec::new(),
            name_tokens: HashMap::new(),
            session_tokens: HashMap::new(),
            sso_domain_sessions: HashMap::new(),
            hub_passport: None,
            render: RenderSettings::default(),
            audio: AudioMixerConfig::default(),
            window_size: default_window_size(),
            side_pane_width: default_side_pane_width(),
            prefer_binary_view: default_prefer_binary_view(),
            auto_save_replay_on_exit: false,
            developer_mode: false,
            directory_mirrors: default_directory_mirrors(),
            federated_hubs: Vec::new(),
            federated_directory: default_federated_directory(),
            sso_providers: Vec::new(),
            applied_preset_id: None,
            legacy_mirrors_pruned: true,
            default_local_favorite_pruned: true,
            render_network_defaults_v2_migrated: true,
            vsync_default_v3_migrated: true,
            fps_cap_default_v4_migrated: true,
            low_vram_auto_tuned_v5: false,
            vsync_fps_parity_v6_migrated: true,
            preset_brand: PresetBrand::default(),
            studio_workspace: String::new(),
            studio_remote_url: String::new(),
            studio_remote_token: String::new(),
        }
    }
}

impl AppConfig {
    /// Platform-standard config file path (`dmrun-client/config.json`).
    pub fn default_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("dmrun-client")
            .join("config.json")
    }

    pub fn load_default() -> Self {
        let path = Self::default_path();
        let existed = path.is_file();
        let mut cfg = Self::load_from(&path).unwrap_or_default();
        let mut dirty = false;
        if let Some(presets) = LauncherPresets::discover_and_load() {
            if cfg.apply_presets(&presets) {
                dirty = true;
            }
        }
        if cfg.prune_superseded_legacy_mirrors() {
            dirty = true;
        }
        if cfg.prune_default_local_favorite() {
            dirty = true;
        }
        if cfg.migrate_render_network_defaults_v2() {
            dirty = true;
        }
        if cfg.migrate_vsync_default_v3() {
            dirty = true;
        }
        if cfg.migrate_fps_cap_default_v4() {
            dirty = true;
        }
        if cfg.migrate_vsync_fps_parity_v6() {
            dirty = true;
        }
        if existed && dirty {
            let _ = cfg.save_to(&path);
        }
        cfg
    }

    /// One-time cleanup of superseded pre-v0.1.0 directory mirror URLs that lingered alongside
    /// the canonical mirror (`dmrun.org`) after preset seeding.
    pub fn prune_superseded_legacy_mirrors(&mut self) -> bool {
        if self.legacy_mirrors_pruned {
            return false;
        }
        self.legacy_mirrors_pruned = true;
        let has_global_canonical = self.directory_mirrors.iter().any(|m| {
            m.trim()
                .trim_end_matches('/')
                .eq_ignore_ascii_case("https://dmrun.org/api/v1/servers")
        });
        let before = self.directory_mirrors.len();
        self.directory_mirrors.retain(|m| {
            let norm = m.trim().trim_end_matches('/');
            if has_global_canonical
                && norm.eq_ignore_ascii_case("https://hub.dmrun.org/api/v1/servers")
            {
                return false;
            }
            true
        });
        self.directory_mirrors.len() != before
    }

    /// One-time cleanup of the legacy auto-seeded `Local DMRun Server` (`http://127.0.0.1:8380`)
    /// favorite while leaving user-saved custom favorites untouched.
    pub fn prune_default_local_favorite(&mut self) -> bool {
        if self.default_local_favorite_pruned {
            return false;
        }
        self.default_local_favorite_pruned = true;
        let before = self.favorites.len();
        self.favorites.retain(|f| {
            let norm_addr = f.address.trim().trim_end_matches('/');
            let is_default_local_addr = norm_addr.eq_ignore_ascii_case("http://127.0.0.1:8380");
            let is_default_local_meta = f
                .name
                .trim()
                .eq_ignore_ascii_case("Local DMRun Server")
                || f.description
                    .trim()
                    .to_ascii_lowercase()
                    .starts_with("local development instance");
            !(is_default_local_addr && is_default_local_meta)
        });
        self.favorites.len() != before
    }

    /// One-time upgrade for configs persisted by older releases where smooth movement,
    /// soft ray shadows/fog-of-war, binary view protocol, and movement prediction defaulted OFF.
    /// Subsequent manual toggles by the user are preserved.
    pub fn migrate_render_network_defaults_v2(&mut self) -> bool {
        if self.render_network_defaults_v2_migrated {
            return false;
        }
        self.render_network_defaults_v2_migrated = true;
        self.render.smooth_camera = true;
        self.render.fog_of_war = true;
        self.prefer_binary_view = true;
        true
    }

    /// One-time upgrade enabling VSync by default for configs persisted by pre-v0.1.7 releases
    /// where `vsync` defaulted OFF (causing uncapped 100% 3D utilization & DX12 staging exhaustion
    /// on integrated GPUs). Subsequent manual toggles by the user are preserved.
    pub fn migrate_vsync_default_v3(&mut self) -> bool {
        if self.vsync_default_v3_migrated {
            return false;
        }
        self.vsync_default_v3_migrated = true;
        self.render.vsync = true;
        true
    }

    /// One-time upgrade aligning `max_fps` to `DEFAULT_MAX_FPS` (`0` = follow display VSync cleanly).
    pub fn migrate_fps_cap_default_v4(&mut self) -> bool {
        if self.fps_cap_default_v4_migrated {
            return false;
        }
        self.fps_cap_default_v4_migrated = true;
        self.render.max_fps = DEFAULT_MAX_FPS;
        true
    }

    /// One-time fix for configs written with the contradictory `{ vsync: true, max_fps: 60 }` pair:
    /// switches them cleanly to `{ vsync: true, max_fps: 0 }` (follow display refresh rate via VSync)
    /// while leaving explicit manual caps (`vsync: false, max_fps: N`) untouched.
    pub fn migrate_vsync_fps_parity_v6(&mut self) -> bool {
        if self.vsync_fps_parity_v6_migrated {
            return false;
        }
        self.vsync_fps_parity_v6_migrated = true;
        if self.render.vsync && self.render.max_fps > 0 {
            self.render.max_fps = 0;
            return true;
        }
        false
    }

    /// One-time automatic performance tuning for low-VRAM GPUs (<= 3 GB dedicated VRAM such as
    /// GTX 960 2 GB / GTX 1050 2 GB, integrated GPUs, or software adapters). Runs at most once
    /// per profile so later manual user adjustments are preserved cleanly.
    pub fn auto_tune_for_low_vram_v5(
        &mut self,
        tier: crate::render::pipeline::GpuMemoryTier,
    ) -> bool {
        if self.low_vram_auto_tuned_v5
            || tier != crate::render::pipeline::GpuMemoryTier::Low
        {
            return false;
        }
        self.low_vram_auto_tuned_v5 = true;
        self.render
            .apply_preset(crate::render::GraphicsPreset::Performance);
        self.render.resolution_scale = self.render.resolution_scale.min(1.0);
        self.render.anti_aliasing = crate::render::AntiAliasing::Off;
        self.render.fog_of_war = false;
        self.render.radiance_cascades = false;
        self.render.reduce_plane_filters = true;
        self.render.vsync = true;
        self.render.max_fps = 0;
        true
    }

    /// Runtime low-CPU auto-tuning for software/CPU adapters (DX12 WARP, llvmpipe, Lavapipe,
    /// SwiftShader). Disables 2D Radiance Cascades GI (unless explicitly forced via CLI
    /// `--radiance-cascades`) and heavy blur/bloom/post-processing passes in memory so software
    /// fallback stays responsive without overwriting explicit `max_fps` overrides or saved
    /// hardware GPU profiles.
    pub fn auto_tune_for_software_adapter(&mut self, force_radiance_cascades: bool) -> bool {
        let mut changed = false;
        if !force_radiance_cascades && self.render.radiance_cascades {
            self.render.radiance_cascades = false;
            changed = true;
        }
        if !self.render.reduce_plane_filters {
            self.render.reduce_plane_filters = true;
            changed = true;
        }
        if self.render.bloom != crate::render::Bloom::Off {
            self.render.bloom = crate::render::Bloom::Off;
            changed = true;
        }
        if self.render.volumetric_beams {
            self.render.volumetric_beams = false;
            changed = true;
        }
        if self.render.fog_of_war {
            self.render.fog_of_war = false;
            changed = true;
        }
        if self.render.anti_aliasing != crate::render::AntiAliasing::Off {
            self.render.anti_aliasing = crate::render::AntiAliasing::Off;
            changed = true;
        }
        if self.render.resolution_scale > 1.0 {
            self.render.resolution_scale = 1.0;
            changed = true;
        }
        changed
    }

    /// Persist only window geometry (`window_size`, `side_pane_width`) on exit by merging into
    /// the latest on-disk `config.json` so a closing Launcher or Game Window never clobbers
    /// settings, mirrors, favorites, or sessions saved by another concurrent window.
    pub fn save_window_layout_to(&self, path: &Path) -> Result<(), String> {
        if let Ok(mut disk) = Self::load_from(path) {
            disk.window_size = self.window_size;
            disk.side_pane_width = self.side_pane_width;
            disk.save_to(path)
        } else {
            self.save_to(path)
        }
    }

    pub fn save_window_layout_default(&self) -> Result<(), String> {
        self.save_window_layout_to(&Self::default_path())
    }

    /// Reload the full latest on-disk `config.json` into `self` while preserving
    /// runtime-only `preset_brand` (loaded from `launcher-presets.json`).
    pub fn refresh_all_from(&mut self, path: &Path) -> bool {
        if let Ok(mut disk) = Self::load_from(path) {
            disk.preset_brand = self.preset_brand.clone();
            *self = disk;
            true
        } else {
            false
        }
    }

    /// Reload the full latest on-disk default `config.json` into `self` while
    /// preserving runtime-only `preset_brand`.
    pub fn refresh_all_from_default(&mut self) {
        self.refresh_all_from(&Self::default_path());
    }

    /// Atomically update `path` by loading the latest on-disk `AppConfig` (if present),
    /// applying `mutate` onto the fresh disk config, saving atomically, and syncing
    /// the merged config back into `self` while keeping runtime-only `preset_brand`
    /// and any untouched per-window geometry (`window_size`, `side_pane_width`).
    pub fn update_file_merged(
        &mut self,
        path: &Path,
        mutate: impl FnOnce(&mut AppConfig),
    ) -> Result<(), String> {
        let local_window_size = self.window_size;
        let local_side_pane_width = self.side_pane_width;
        let (mut merged, disk_window_size, disk_side_pane_width) = match Self::load_from(path) {
            Ok(mut disk) => {
                disk.preset_brand = self.preset_brand.clone();
                let ws = disk.window_size;
                let sp = disk.side_pane_width;
                (disk, Some(ws), Some(sp))
            }
            Err(_) => (self.clone(), None, None),
        };
        mutate(&mut merged);
        let save_res = merged.save_to(path);
        if disk_window_size.is_some_and(|ws| merged.window_size == ws) {
            merged.window_size = local_window_size;
        }
        if disk_side_pane_width.is_some_and(|sp| merged.side_pane_width == sp) {
            merged.side_pane_width = local_side_pane_width;
        }
        *self = merged;
        save_res
    }

    /// Merge-update the default `config.json` without clobbering concurrent edits
    /// saved by another Launcher or `--game-window` process.
    pub fn update_default_merged(
        &mut self,
        mutate: impl FnOnce(&mut AppConfig),
    ) -> Result<(), String> {
        self.update_file_merged(&Self::default_path(), mutate)
    }

    /// Reload cross-window user preferences and mutable collections from `path`
    /// while preserving per-window geometry and runtime-only `preset_brand`.
    pub fn refresh_shared_from(&mut self, path: &Path) -> bool {
        if let Ok(disk) = Self::load_from(path) {
            self.render = disk.render;
            self.audio = disk.audio;
            self.theme_mode = disk.theme_mode;
            self.theme_style = disk.theme_style;
            self.locale = disk.locale;
            self.ui_scale = disk.ui_scale;
            self.player_name = disk.player_name;
            self.developer_mode = disk.developer_mode;
            self.prefer_binary_view = disk.prefer_binary_view;
            self.auto_save_replay_on_exit = disk.auto_save_replay_on_exit;
            self.directory_mirrors = disk.directory_mirrors;
            self.federated_hubs = disk.federated_hubs;
            self.federated_directory = disk.federated_directory;
            self.sso_providers = disk.sso_providers;
            self.session_tokens = disk.session_tokens;
            self.sso_domain_sessions = disk.sso_domain_sessions;
            self.hub_passport = disk.hub_passport;
            self.name_tokens = disk.name_tokens;
            self.favorites = disk.favorites;
            self.recent_addresses = disk.recent_addresses;
            self.studio_workspace = disk.studio_workspace;
            self.studio_remote_url = disk.studio_remote_url;
            self.studio_remote_token = disk.studio_remote_token;
            self.legacy_mirrors_pruned = disk.legacy_mirrors_pruned;
            self.default_local_favorite_pruned = disk.default_local_favorite_pruned;
            self.render_network_defaults_v2_migrated = disk.render_network_defaults_v2_migrated;
            self.vsync_default_v3_migrated = disk.vsync_default_v3_migrated;
            self.fps_cap_default_v4_migrated = disk.fps_cap_default_v4_migrated;
            self.low_vram_auto_tuned_v5 = disk.low_vram_auto_tuned_v5;
            self.vsync_fps_parity_v6_migrated = disk.vsync_fps_parity_v6_migrated;
            true
        } else {
            false
        }
    }

    /// Reload cross-window user preferences and mutable collections from disk
    /// when another window saved edits.
    pub fn refresh_shared_from_default(&mut self) {
        self.refresh_shared_from(&Self::default_path());
    }

    pub fn load_from(path: &Path) -> Result<Self, String> {
        let content = std::fs::read_to_string(path)
            .map_err(|e| format!("Failed to read config {}: {e}", path.display()))?;
        serde_json::from_str(&content)
            .map_err(|e| format!("Failed to parse config {}: {e}", path.display()))
    }

    /// Non-destructively apply an external `LauncherPresets` document once per `preset_id`.
    /// Returns `true` if persisted config collections were updated.
    pub fn apply_presets(&mut self, presets: &LauncherPresets) -> bool {
        if let Some(brand) = &presets.brand {
            if !brand.name.trim().is_empty() {
                self.preset_brand.name = brand.name.clone();
            }
            if !brand.tagline.trim().is_empty() {
                self.preset_brand.tagline = brand.tagline.clone();
            }
            if !brand.hero_banner.trim().is_empty() {
                self.preset_brand.hero_banner = brand.hero_banner.clone();
            }
        }

        let preset_id = presets.preset_id.trim();
        if !preset_id.is_empty() && self.applied_preset_id.as_deref() == Some(preset_id) {
            return false;
        }

        let mut changed = false;

        // Prepend preset mirrors not yet present (preserving user-added mirrors).
        let mut insert_at = 0usize;
        for mirror in &presets.directory_mirrors {
            let trimmed = mirror.trim();
            if trimmed.is_empty() {
                continue;
            }
            if !self
                .directory_mirrors
                .iter()
                .any(|m| m.trim().eq_ignore_ascii_case(trimmed))
            {
                self.directory_mirrors.insert(insert_at, trimmed.to_string());
                insert_at += 1;
                changed = true;
            }
        }

        // Append preset federated Hubs not yet present (preserving user edits).
        for hub in &presets.federated_hubs {
            let trimmed = hub.trim();
            if trimmed.is_empty() {
                continue;
            }
            if !self
                .federated_hubs
                .iter()
                .any(|h| h.trim().eq_ignore_ascii_case(trimmed))
                && !self
                    .directory_mirrors
                    .iter()
                    .any(|m| m.trim().eq_ignore_ascii_case(trimmed))
            {
                self.federated_hubs.push(trimmed.to_string());
                changed = true;
            }
        }

        // Prepend preset default favorites not yet present.
        let mut fav_insert_at = 0usize;
        for fav in &presets.default_favorites {
            let addr = fav.address.trim();
            if addr.is_empty() {
                continue;
            }
            let addr_norm = addr.trim_end_matches('/');
            if !self
                .favorites
                .iter()
                .any(|f| f.address.trim().trim_end_matches('/').eq_ignore_ascii_case(addr_norm))
            {
                self.favorites.insert(fav_insert_at, fav.clone());
                fav_insert_at += 1;
                changed = true;
            }
        }

        // Append preset SSO providers not yet present by id.
        for provider in &presets.sso_providers {
            if provider.id.trim().is_empty() || provider.label.trim().is_empty() {
                continue;
            }
            if !self
                .sso_providers
                .iter()
                .any(|p| p.id.eq_ignore_ascii_case(&provider.id))
            {
                self.sso_providers.push(provider.clone());
                changed = true;
            }
        }

        if !preset_id.is_empty() {
            self.applied_preset_id = Some(preset_id.to_string());
            changed = true;
        }

        changed
    }

    pub fn save_default(&self) -> Result<(), String> {
        self.save_to(&Self::default_path())
    }

    /// Atomically persist `AppConfig` via sibling temp file + rename so concurrent
    /// Launcher and `--game-window` processes never observe a partially written file.
    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create config dir {}: {e}", parent.display()))?;
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize config: {e}"))?;
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.json");
        let seq = ATOMIC_SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));
        std::fs::write(&tmp, json.as_bytes())
            .map_err(|e| format!("Failed to write temp config {}: {e}", tmp.display()))?;
        if let Err(err) = std::fs::rename(&tmp, path) {
            // Windows rename fails if the target exists; remove then retry rename.
            let _ = std::fs::remove_file(path);
            if let Err(err2) = std::fs::rename(&tmp, path) {
                let _ = std::fs::remove_file(&tmp);
                return Err(format!(
                    "Failed to atomically replace config {} ({err}; retry: {err2})",
                    path.display()
                ));
            }
        }
        Ok(())
    }

    pub fn record_recent(&mut self, addr: &str) {
        let trimmed = addr.trim();
        if trimmed.is_empty() {
            return;
        }
        self.recent_addresses.retain(|a| a != trimmed);
        self.recent_addresses.insert(0, trimmed.to_string());
        self.recent_addresses.truncate(12);
    }

    pub fn add_favorite(&mut self, name: String, address: String, description: String) {
        if let Some(existing) = self.favorites.iter_mut().find(|f| f.address == address) {
            existing.name = name;
            if !description.is_empty() {
                existing.description = description;
            }
            return;
        }
        self.favorites.push(FavoriteServer {
            name,
            address,
            description,
            featured: false,
        });
    }

    pub fn remove_favorite(&mut self, address: &str) {
        self.favorites.retain(|f| f.address != address);
    }

    pub fn token_key(server_base: &str, player_key: &str) -> String {
        format!("{server_base}::{}", player_key.to_ascii_lowercase())
    }

    /// Return the ordered, deduplicated list of all directory Hub/mirror endpoints
    /// (`directory_mirrors` — falling back to defaults if empty — plus `federated_hubs`).
    pub fn effective_directory_hubs(&self) -> Vec<String> {
        let base = if self.directory_mirrors.is_empty() {
            default_directory_mirrors()
        } else {
            self.directory_mirrors.clone()
        };
        let mut out = Vec::with_capacity(base.len() + self.federated_hubs.len());
        for raw in base.into_iter().chain(self.federated_hubs.iter().cloned()) {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let norm = trimmed.trim_end_matches('/');
            if !out
                .iter()
                .any(|existing: &String| existing.trim_end_matches('/').eq_ignore_ascii_case(norm))
            {
                out.push(trimmed.to_string());
            }
        }
        out
    }
}

/// Decoded UI-display summary of a `dmrp1.<payload>.<sig>` Hub Passport.
///
/// NOTE: This helper decodes the base64url JSON payload for client UI display ONLY.
/// Cryptographic Ed25519 signature verification is always enforced by the Hub and game servers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubPassportSummary {
    pub sub: String,
    pub key: String,
    pub ckey: String,
    pub email: Option<String>,
    pub email_verified: bool,
    pub byond_ckey: Option<String>,
    pub byond_display_key: Option<String>,
    pub byond_verified: bool,
    pub has_dmrun_account: bool,
    #[serde(default)]
    pub has_password: Option<bool>,
    pub exp: i64,
}

#[derive(Debug, Deserialize)]
struct RawHubPassportClaims {
    #[serde(default)]
    sub: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    ckey: String,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    email_verified: bool,
    #[serde(default)]
    byond_ckey: Option<String>,
    #[serde(default)]
    byond_display_key: Option<String>,
    #[serde(default)]
    byond_verified: bool,
    #[serde(default)]
    has_dmrun_account: Option<bool>,
    #[serde(default)]
    has_password: Option<bool>,
    #[serde(default)]
    iat: Option<i64>,
    exp: i64,
}

const MAX_HUB_PASSPORT_PAYLOAD_BYTES: usize = 16 * 1024;

/// Safely decode the base64url JSON payload of a `dmrp1.<payload>.<sig>` Hub Passport
/// for UI display only (returning `None` if malformed or expired).
pub fn decode_hub_passport_summary(raw: &str) -> Option<HubPassportSummary> {
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    decode_hub_passport_summary_at(raw, now_secs)
}

/// Deterministic variant of [`decode_hub_passport_summary`] evaluated against `now_secs`.
pub fn decode_hub_passport_summary_at(raw: &str, now_secs: i64) -> Option<HubPassportSummary> {
    let trimmed = raw.trim();
    let mut parts = trimmed.split('.');
    let (Some(prefix), Some(payload_b64), Some(sig_b64), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    if prefix != "dmrp1" || payload_b64.is_empty() || sig_b64.is_empty() {
        return None;
    }
    if !sig_b64
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'=')
    {
        return None;
    }

    let payload_bytes = decode_base64url_bytes(payload_b64)?;
    if payload_bytes.is_empty() || payload_bytes.len() > MAX_HUB_PASSPORT_PAYLOAD_BYTES {
        return None;
    }
    let raw_claims: RawHubPassportClaims = serde_json::from_slice(&payload_bytes).ok()?;
    if raw_claims.exp <= 0 || raw_claims.exp <= now_secs {
        return None;
    }
    if let Some(iat) = raw_claims.iat {
        if raw_claims.exp < iat {
            return None;
        }
    }

    let sub = raw_claims.sub.trim().to_string();
    let key = raw_claims.key.trim().to_string();
    let ckey = raw_claims.ckey.trim().to_string();
    if sub.is_empty() || key.is_empty() || ckey.is_empty() {
        return None;
    }

    let email = raw_claims
        .email
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let byond_ckey = raw_claims
        .byond_ckey
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let byond_display_key = raw_claims
        .byond_display_key
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let has_dmrun_account = raw_claims
        .has_dmrun_account
        .unwrap_or_else(|| email.is_some());

    Some(HubPassportSummary {
        sub,
        key,
        ckey,
        email,
        email_verified: raw_claims.email_verified,
        byond_ckey,
        byond_display_key,
        byond_verified: raw_claims.byond_verified,
        has_dmrun_account,
        has_password: raw_claims.has_password,
        exp: raw_claims.exp,
    })
}

fn decode_base64url_bytes(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    let trimmed = if let Some(pad_pos) = bytes.iter().position(|&b| b == b'=') {
        if bytes.len() % 4 != 0 {
            return None;
        }
        let pad_len = bytes.len() - pad_pos;
        if pad_len > 2 || !bytes[pad_pos..].iter().all(|&b| b == b'=') {
            return None;
        }
        &bytes[..pad_pos]
    } else {
        bytes
    };
    let rem = trimmed.len() % 4;
    if rem == 1 {
        return None;
    }
    let val = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'-' => Some(62),
            b'_' => Some(63),
            _ => None,
        }
    };
    let full_groups = trimmed.len() / 4;
    let out_len = full_groups * 3
        + match rem {
            0 => 0,
            2 => 1,
            3 => 2,
            _ => unreachable!(),
        };
    let mut out = Vec::with_capacity(out_len);
    for chunk in trimmed[..full_groups * 4].chunks_exact(4) {
        let (a, b, c, d) = (val(chunk[0])?, val(chunk[1])?, val(chunk[2])?, val(chunk[3])?);
        out.push((a << 2) | (b >> 4));
        out.push((b << 4) | (c >> 2));
        out.push((c << 6) | d);
    }
    let tail = &trimmed[full_groups * 4..];
    match rem {
        0 => {}
        2 => {
            let (a, b) = (val(tail[0])?, val(tail[1])?);
            if b & 0x0f != 0 {
                return None;
            }
            out.push((a << 2) | (b >> 4));
        }
        3 => {
            let (a, b, c) = (val(tail[0])?, val(tail[1])?, val(tail[2])?);
            if c & 0x03 != 0 {
                return None;
            }
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        }
        _ => unreachable!(),
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_effects_follow_presets_and_persist_overrides() {
        use crate::render::GraphicsPreset::*;
        let mut cfg = AppConfig::default();
        for preset in [Ultra, High, Performance, Original, Ultra] {
            cfg.render.apply_preset(preset);
            assert_eq!(cfg.render.volumetric_beams, preset == Ultra);
        }
        let legacy: AppConfig = serde_json::from_str(r#"{"render":{"preset":"ultra"}}"#).unwrap();
        assert!(legacy.render.volumetric_beams);
        cfg.render.volumetric_beams = false;
        cfg.render.dust_density = 0.375;
        for name in ["off", "minimal", "accessibility"] {
            cfg.audio.acoustic_hud = serde_json::from_value(name.into()).unwrap();
            let saved = serde_json::to_value(&cfg).unwrap();
            assert_eq!(saved["audio"]["acoustic_hud"], name);
            assert_eq!(saved["render"]["volumetric_beams"], false);
            let restored: AppConfig = serde_json::from_value(saved).unwrap();
            assert_eq!(restored.render, cfg.render);
            assert_eq!(restored.audio.acoustic_hud, cfg.audio.acoustic_hud);
        }
    }

    #[test]
    fn theme_style_survives_old_and_unknown_config_values() {
        let old: AppConfig = serde_json::from_str(r#"{"theme_mode":"light"}"#).unwrap();
        assert_eq!(old.theme_style, ThemeStyle::Default);
        for raw in [serde_json::json!("glossy"), serde_json::json!(7), serde_json::json!(null)] {
            let cfg: AppConfig =
                serde_json::from_value(serde_json::json!({"theme_style": raw, "player_name": "Ada"})).unwrap();
            assert_eq!(cfg.theme_style, ThemeStyle::Default);
            assert_eq!(cfg.player_name, "Ada");
        }
        for style in [ThemeStyle::Default, ThemeStyle::Flat] {
            let cfg = AppConfig { theme_style: style, ..AppConfig::default() };
            let saved = serde_json::to_value(&cfg).unwrap();
            assert_eq!(saved["theme_style"], style.as_str());
            assert_eq!(serde_json::from_value::<AppConfig>(saved).unwrap().theme_style, style);
        }
    }

    #[test]
    fn defaults_are_dark_and_neutral_without_hardcoded_sso() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.theme_mode, ThemeMode::Dark);
        assert!(cfg.prefer_binary_view);
        assert!(cfg.render.smooth_camera);
        assert!(!cfg.developer_mode);
        assert!(cfg.sso_providers.is_empty());
        assert_eq!(
            cfg.directory_mirrors,
            vec!["https://dmrun.org/api/v1/servers".to_string()]
        );
        assert!(cfg.favorites.is_empty());
        assert!(cfg.default_local_favorite_pruned);
    }

    #[test]
    fn developer_mode_and_binary_view_roundtrip_and_legacy_defaults() {
        let legacy: AppConfig =
            serde_json::from_str(r#"{"player_name":"LegacyPlayer"}"#).expect("legacy config loads");
        assert!(legacy.prefer_binary_view);
        assert!(legacy.render.smooth_camera);
        assert!(!legacy.developer_mode);

        let dir = std::env::temp_dir().join(format!("dmrun-devmode-test-{}", std::process::id()));
        let path = dir.join("config.json");
        let mut cfg = AppConfig::default();
        cfg.developer_mode = true;
        cfg.prefer_binary_view = false;
        cfg.save_to(&path).expect("save succeeds");
        let loaded = AppConfig::load_from(&path).expect("reload succeeds");
        assert!(loaded.developer_mode);
        assert!(!loaded.prefer_binary_view);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_hub_subdomain_mirrors_remain_backwards_compatible() {
        let raw = r#"{
            "directory_mirrors": [
                "https://mirror.example.org/api/v1/servers",
                "https://hub.dmrun.org/api/v1/servers"
            ]
        }"#;
        let cfg: AppConfig = serde_json::from_str(raw).expect("legacy mirrors deserialize");
        assert_eq!(
            cfg.directory_mirrors,
            vec![
                "https://mirror.example.org/api/v1/servers".to_string(),
                "https://hub.dmrun.org/api/v1/servers".to_string(),
            ]
        );
    }

    #[test]
    fn presets_seed_once_and_respect_user_removals() {
        let mut cfg = AppConfig::default();
        let presets = LauncherPresets {
            schema_version: 1,
            preset_id: "community-v1".into(),
            brand: Some(PresetBrand {
                name: "Example Station".into(),
                tagline: "Community Preset".into(),
                hero_banner: String::new(),
            }),
            directory_mirrors: vec!["https://mirror.example.org/api/v1/servers".into()],
            federated_hubs: vec!["https://hub2.example.org/api/v1/servers".into()],
            default_favorites: vec![FavoriteServer {
                name: "Example Station".into(),
                address: "https://play.example.org/".into(),
                description: "Test".into(),
                featured: true,
            }],
            sso_providers: vec![SsoProviderConfig {
                id: "example-sso".into(),
                label: "示例社区".into(),
                label_en: Some("Example SSO".into()),
                kind: SsoProviderKind::ServerHandoff,
                entry_url: String::new(),
                login_url: Some("https://play.example.org/login".into()),
                server_match: vec!["play.example.org".into()],
                allowed_origins: vec!["https://play.example.org".into()],
                icon_url: None,
            }],
        };

        assert!(cfg.apply_presets(&presets));
        assert_eq!(cfg.applied_preset_id.as_deref(), Some("community-v1"));
        assert_eq!(cfg.preset_brand.name, "Example Station");
        assert_eq!(cfg.sso_providers.len(), 1);
        assert!(cfg.sso_providers[0].matches_server("https://play.example.org/play/"));
        assert!(!cfg.sso_providers[0].matches_server("https://other.example.net/"));

        // User deletes the preset favorite & SSO provider: re-applying same preset_id must not re-add.
        cfg.remove_favorite("https://play.example.org/");
        cfg.sso_providers.clear();
        assert!(!cfg.apply_presets(&presets));
        assert!(cfg.sso_providers.is_empty());
        assert!(
            cfg.favorites
                .iter()
                .all(|f| f.address != "https://play.example.org/")
        );
    }

    #[test]
    fn atomic_save_and_reload_roundtrip() {
        let dir = std::env::temp_dir().join(format!("dmrun-cfg-test-{}", std::process::id()));
        let path = dir.join("config.json");
        let mut cfg = AppConfig::default();
        cfg.player_name = "AtomicTester".into();
        cfg.save_to(&path).expect("atomic save succeeds");
        let loaded = AppConfig::load_from(&path).expect("reload succeeds");
        assert_eq!(loaded.player_name, "AtomicTester");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn federated_hubs_config_defaults_deduplicates_and_deserializes_legacy_configs() {
        let legacy: AppConfig =
            serde_json::from_str(r#"{"player_name":"OldConfig"}"#).expect("legacy config loads");
        assert!(legacy.federated_directory);
        assert!(legacy.federated_hubs.is_empty());
        assert_eq!(legacy.effective_directory_hubs(), default_directory_mirrors());

        let mut cfg = AppConfig::default();
        cfg.federated_hubs = vec![
            "https://dmrun.org/api/v1/servers/".into(), // duplicate of default mirror
            "https://hub.community.example/api/v1/servers".into(),
        ];
        assert_eq!(
            cfg.effective_directory_hubs(),
            vec![
                "https://dmrun.org/api/v1/servers".to_string(),
                "https://hub.community.example/api/v1/servers".to_string(),
            ]
        );
    }

    #[test]
    fn prune_superseded_legacy_mirrors_runs_once_and_preserves_custom_mirrors() {
        let mut cfg: AppConfig = serde_json::from_str(
            r#"{
                "directory_mirrors": [
                    "https://dmrun.org/api/v1/servers",
                    "https://hub.dmrun.org/api/v1/servers",
                    "https://custom.example/api/v1/servers"
                ]
            }"#,
        )
        .expect("legacy mirror config loads");
        assert!(!cfg.legacy_mirrors_pruned);
        assert!(cfg.prune_superseded_legacy_mirrors());
        assert!(cfg.legacy_mirrors_pruned);
        assert_eq!(
            cfg.directory_mirrors,
            vec![
                "https://dmrun.org/api/v1/servers".to_string(),
                "https://custom.example/api/v1/servers".to_string(),
            ]
        );
        // If user explicitly re-adds a mirror later, migration never runs a second time.
        cfg.directory_mirrors
            .push("https://hub.dmrun.org/api/v1/servers".to_string());
        assert!(!cfg.prune_superseded_legacy_mirrors());
        assert_eq!(cfg.directory_mirrors.len(), 3);
    }

    #[test]
    fn prune_default_local_favorite_runs_once_and_preserves_custom_favorites() {
        let mut cfg: AppConfig = serde_json::from_str(
            r#"{
                "favorites": [
                    {
                        "name": "Local DMRun Server",
                        "address": "http://127.0.0.1:8380",
                        "description": "Local development instance (dmrun run ... --http 8380)",
                        "featured": false
                    },
                    {
                        "name": "local dmrun server",
                        "address": "http://127.0.0.1:8380/",
                        "description": "",
                        "featured": false
                    },
                    {
                        "name": "Custom Name",
                        "address": "http://127.0.0.1:8380/",
                        "description": "Local development instance (legacy)",
                        "featured": false
                    },
                    {
                        "name": "My Local Dev Station",
                        "address": "http://127.0.0.1:8380",
                        "description": "Custom user-added local server",
                        "featured": false
                    },
                    {
                        "name": "Orbital Station",
                        "address": "https://station.example/play/",
                        "description": "Community station",
                        "featured": true
                    }
                ]
            }"#,
        )
        .expect("legacy config with Local DMRun Server loads");

        assert!(!cfg.default_local_favorite_pruned);
        assert!(cfg.prune_default_local_favorite());
        assert!(cfg.default_local_favorite_pruned);
        assert_eq!(cfg.favorites.len(), 2);
        assert_eq!(cfg.favorites[0].name, "My Local Dev Station");
        assert_eq!(cfg.favorites[0].address, "http://127.0.0.1:8380");
        assert_eq!(cfg.favorites[1].name, "Orbital Station");
        assert_eq!(cfg.favorites[1].address, "https://station.example/play/");

        // Re-adding manually afterwards is preserved because migration only runs once.
        cfg.add_favorite(
            "Local DMRun Server".to_string(),
            "http://127.0.0.1:8380/".to_string(),
            "Local development instance (manual)".to_string(),
        );
        assert_eq!(cfg.favorites.len(), 3);
        assert!(!cfg.prune_default_local_favorite());
        assert_eq!(cfg.favorites.len(), 3);
        assert!(cfg.favorites.iter().any(|f| f.name == "Local DMRun Server"));
    }

    #[test]
    fn multi_window_merged_updates_preserve_game_render_settings_and_launcher_state() {
        use crate::render::GraphicsPreset;

        let seq = ATOMIC_SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "dmrun-multi-win-cfg-{}-{seq}",
            std::process::id()
        ));
        let path = dir.join("config.json");

        // Initial persisted config (CrispPixel defaults).
        let initial = AppConfig::default();
        initial.save_to(&path).expect("save initial config");

        // Process A (Launcher) and Process B (Game Window) both load `config.json`.
        let mut proc_a = AppConfig::load_from(&path).expect("launcher loads config");
        proc_a.preset_brand = PresetBrand {
            name: "Community Station".into(),
            tagline: "Orbital".into(),
            hero_banner: "/hero-station.webp".into(),
        };
        proc_a.window_size = [1600.0, 960.0];
        proc_a.side_pane_width = 410.0;

        let mut proc_b = AppConfig::load_from(&path).expect("game window loads config");

        // Process B updates graphics & audio settings and persists to disk.
        proc_b
            .update_file_merged(&path, |cfg| {
                cfg.render.preset = GraphicsPreset::Ultra;
                cfg.render.anti_aliasing = crate::render::AntiAliasing::XbrLite;
                cfg.render.radiance_cascades = true;
                cfg.render.fog_of_war = false;
                cfg.render.smooth_camera = false;
                cfg.render.vsync = true;
                cfg.render.resolution_scale = 1.5;
                cfg.audio.master = 0.55;
                cfg.locale = "ja".into();
                cfg.theme_mode = ThemeMode::System;
                cfg.theme_style = ThemeStyle::Flat;
                cfg.ui_scale = 1.15;
                cfg.studio_workspace = "/tmp/ws".into();
                cfg.hub_passport = Some("dmrp1.test_payload.test_sig".into());
            })
            .expect("process B merged save succeeds");

        // Process A (still holding stale CrispPixel in memory) records a recent address
        // when launching another game window, then saves its window layout on close.
        assert_eq!(proc_a.render.preset, GraphicsPreset::Original);
        assert!(!proc_a.render.anti_aliasing.enabled());
        assert!(!proc_a.render.radiance_cascades);

        proc_a
            .update_file_merged(&path, |cfg| {
                cfg.record_recent("https://station.example/play/");
            })
            .expect("process A merged recent save succeeds");

        // Process A kept its runtime preset_brand and local window size, and synced Process B's render settings.
        assert_eq!(proc_a.preset_brand.name, "Community Station");
        assert_eq!(proc_a.window_size, [1600.0, 960.0]);
        assert_eq!(proc_a.render.preset, GraphicsPreset::Ultra);
        assert!(proc_a.render.anti_aliasing.enabled());
        assert!(proc_a.render.radiance_cascades);

        proc_a
            .save_window_layout_to(&path)
            .expect("process A saves window layout");

        // Reloading config.json proves Process B's graphics settings AND Process A's recent + layout all survived!
        let reloaded = AppConfig::load_from(&path).expect("reload final config");
        assert_eq!(reloaded.render.preset, GraphicsPreset::Ultra);
        assert!(reloaded.render.anti_aliasing.enabled());
        assert!(reloaded.render.radiance_cascades);
        assert!(!reloaded.render.fog_of_war);
        assert!(!reloaded.render.smooth_camera);
        assert!(reloaded.render.vsync);
        assert!((reloaded.render.resolution_scale - 1.5).abs() < 1e-4);
        assert!((reloaded.audio.master - 0.55).abs() < 1e-4);
        assert_eq!(reloaded.locale, "ja");
        assert_eq!(reloaded.theme_mode, ThemeMode::System);
        assert_eq!(reloaded.theme_style, ThemeStyle::Flat);
        assert!((reloaded.ui_scale - 1.15).abs() < 1e-4);
        assert_eq!(reloaded.studio_workspace, "/tmp/ws");
        assert_eq!(
            reloaded.recent_addresses,
            vec!["https://station.example/play/".to_string()]
        );
        assert_eq!(reloaded.window_size, [1600.0, 960.0]);
        assert!((reloaded.side_pane_width - 410.0).abs() < 1e-4);

        // Verify `refresh_shared_from` & `refresh_all_from` sync all settings while keeping `preset_brand`.
        let mut stale = AppConfig::default();
        stale.preset_brand.name = "KeepBrand".into();
        stale.window_size = [1280.0, 720.0];
        assert!(stale.refresh_shared_from(&path));
        assert_eq!(stale.preset_brand.name, "KeepBrand");
        assert_eq!(stale.window_size, [1280.0, 720.0]);
        assert_eq!(stale.render.preset, GraphicsPreset::Ultra);
        assert!(stale.render.radiance_cascades);
        assert_eq!(stale.locale, "ja");
        assert_eq!(stale.recent_addresses, vec!["https://station.example/play/"]);
        assert_eq!(
            stale.hub_passport.as_deref(),
            Some("dmrp1.test_payload.test_sig")
        );

        assert!(stale.refresh_all_from(&path));
        assert_eq!(stale.preset_brand.name, "KeepBrand");
        assert_eq!(stale.window_size, [1600.0, 960.0]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_legacy_render_and_network_defaults_once_and_preserves_manual_toggles() {
        let legacy_json = r#"{
            "prefer_binary_view": false,
            "movement_prediction": false,
            "render": {
                "preset": "CrispPixel",
                "resolution_scale": 1.0,
                "smooth_camera": false,
                "anti_aliasing": false,
                "fog_of_war": false
            }
        }"#;
        let mut cfg: AppConfig = serde_json::from_str(legacy_json).expect("parse legacy config");
        assert!(!cfg.render_network_defaults_v2_migrated);
        assert!(cfg.migrate_render_network_defaults_v2());
        assert!(cfg.render_network_defaults_v2_migrated);
        assert!(cfg.render.smooth_camera);
        assert!(cfg.render.fog_of_war);
        assert!(cfg.prefer_binary_view);

        // User later turns off fog_of_war manually: second migration call must NOT overwrite it.
        cfg.render.fog_of_war = false;
        assert!(!cfg.migrate_render_network_defaults_v2());
        assert!(!cfg.render.fog_of_war);
    }

    #[test]
    fn migrates_legacy_vsync_default_once_and_preserves_manual_disable() {
        let legacy_json = r#"{
            "render_network_defaults_v2_migrated": true,
            "render": {
                "preset": "CrispPixel",
                "resolution_scale": 1.0,
                "smooth_camera": true,
                "anti_aliasing": false,
                "fog_of_war": true,
                "vsync": false
            }
        }"#;
        let mut cfg: AppConfig = serde_json::from_str(legacy_json).expect("parse legacy config");
        assert!(!cfg.vsync_default_v3_migrated);
        assert!(!cfg.render.vsync);
        assert!(cfg.migrate_vsync_default_v3());
        assert!(cfg.vsync_default_v3_migrated);
        assert!(cfg.render.vsync);

        // User explicitly turns off VSync later: second migration call preserves it.
        cfg.render.vsync = false;
        assert!(!cfg.migrate_vsync_default_v3());
        assert!(!cfg.render.vsync);
    }

    #[test]
    fn low_vram_auto_tune_v5_runs_once_and_preserves_manual_edits() {
        use crate::render::{GraphicsPreset, pipeline::GpuMemoryTier};

        let mut high_cfg = AppConfig::default();
        assert!(!high_cfg.low_vram_auto_tuned_v5);
        assert!(!high_cfg.auto_tune_for_low_vram_v5(GpuMemoryTier::High));
        assert!(!high_cfg.auto_tune_for_low_vram_v5(GpuMemoryTier::Standard));
        assert_eq!(high_cfg.render.preset, GraphicsPreset::Original);
        assert!(!high_cfg.render.reduce_plane_filters);

        // First boot on a Low-VRAM GPU (e.g. GTX 960 2 GB or iGPU) auto-tunes cleanly once.
        let mut low_cfg = AppConfig::default();
        low_cfg.render.resolution_scale = 1.5;
        low_cfg.render.anti_aliasing = crate::render::AntiAliasing::XbrLite;
        low_cfg.render.radiance_cascades = true;
        assert!(low_cfg.auto_tune_for_low_vram_v5(GpuMemoryTier::Low));
        assert!(low_cfg.low_vram_auto_tuned_v5);
        assert_eq!(low_cfg.render.preset, GraphicsPreset::Performance);
        assert!(low_cfg.render.resolution_scale <= 1.0);
        assert!(!low_cfg.render.anti_aliasing.enabled());
        assert!(!low_cfg.render.fog_of_war);
        assert!(!low_cfg.render.radiance_cascades);
        assert!(low_cfg.render.reduce_plane_filters);
        assert!(low_cfg.render.vsync);

        // Later manual user change is never clobbered on subsequent launches.
        low_cfg.render.preset = GraphicsPreset::High;
        low_cfg.render.reduce_plane_filters = false;
        assert!(!low_cfg.auto_tune_for_low_vram_v5(GpuMemoryTier::Low));
        assert_eq!(low_cfg.render.preset, GraphicsPreset::High);
        assert!(!low_cfg.render.reduce_plane_filters);
    }

    #[test]
    fn software_adapter_auto_tune_caps_default_fps_and_disables_rc_unless_forced() {
        use crate::render::{AntiAliasing, Bloom, GraphicsPreset};

        // Effective FPS cap defaults to 30 FPS when max_fps == 0 on software adapters,
        // preserves 0 on hardware GPUs, and always respects explicit user overrides.
        assert_eq!(effective_max_fps(0, true), SOFTWARE_ADAPTER_DEFAULT_MAX_FPS);
        assert_eq!(effective_max_fps(0, true), 30);
        assert_eq!(effective_max_fps(0, false), 0);
        assert_eq!(effective_max_fps(60, true), 60);
        assert_eq!(effective_max_fps(20, true), 20);
        assert_eq!(effective_max_fps(120, false), 120);

        // Software auto-tune disables Radiance Cascades + heavy bloom/blur/AA/FoW by default.
        let mut cfg = AppConfig::default();
        cfg.render.apply_preset(GraphicsPreset::Ultra);
        cfg.render.resolution_scale = 1.5;
        cfg.render.max_fps = 45;
        assert!(cfg.render.radiance_cascades);
        assert_ne!(cfg.render.bloom, Bloom::Off);
        assert!(cfg.auto_tune_for_software_adapter(false));
        assert!(!cfg.render.radiance_cascades);
        assert!(cfg.render.reduce_plane_filters);
        assert_eq!(cfg.render.bloom, Bloom::Off);
        assert!(!cfg.render.volumetric_beams);
        assert!(!cfg.render.fog_of_war);
        assert_eq!(cfg.render.anti_aliasing, AntiAliasing::Off);
        assert_eq!(cfg.render.resolution_scale, 1.0);
        // Explicit user FPS cap is never overwritten.
        assert_eq!(cfg.render.max_fps, 45);
        // Second call is a no-op once already tuned.
        assert!(!cfg.auto_tune_for_software_adapter(false));

        // Explicit CLI `--radiance-cascades` keeps Radiance Cascades enabled even on software GPU.
        let mut forced = AppConfig::default();
        forced.render.apply_preset(GraphicsPreset::Ultra);
        assert!(forced.auto_tune_for_software_adapter(true));
        assert!(forced.render.radiance_cascades);
        assert_eq!(forced.render.bloom, Bloom::Off);
        assert!(forced.render.reduce_plane_filters);
    }

    #[test]
    fn vsync_fps_parity_v6_resolves_contradiction_and_preserves_manual_cap() {
        // Default config uses clean VSync with max_fps = 0.
        let def = AppConfig::default();
        assert!(def.render.vsync);
        assert_eq!(def.render.max_fps, 0);

        // Legacy contradictory `{ vsync: true, max_fps: 60 }` resolves to `{ vsync: true, max_fps: 0 }`.
        let contradictory_json = r#"{
            "fps_cap_default_v4_migrated": true,
            "render": {
                "preset": "CrispPixel",
                "resolution_scale": 1.0,
                "anti_aliasing": false,
                "vsync": true,
                "max_fps": 60
            }
        }"#;
        let mut cfg: AppConfig = serde_json::from_str(contradictory_json).expect("parse legacy config");
        assert!(!cfg.vsync_fps_parity_v6_migrated);
        assert!(cfg.migrate_vsync_fps_parity_v6());
        assert!(cfg.vsync_fps_parity_v6_migrated);
        assert!(cfg.render.vsync);
        assert_eq!(cfg.render.max_fps, 0);

        // Explicit manual cap `{ vsync: false, max_fps: 120 }` is preserved untouched.
        let manual_cap_json = r#"{
            "fps_cap_default_v4_migrated": true,
            "render": {
                "preset": "CrispPixel",
                "resolution_scale": 1.0,
                "anti_aliasing": false,
                "vsync": false,
                "max_fps": 120
            }
        }"#;
        let mut manual: AppConfig = serde_json::from_str(manual_cap_json).expect("parse manual cap");
        assert!(!manual.migrate_vsync_fps_parity_v6());
        assert!(manual.vsync_fps_parity_v6_migrated);
        assert!(!manual.render.vsync);
        assert_eq!(manual.render.max_fps, 120);
    }

    #[test]
    fn canonical_sso_domain_key_groups_sibling_stations_cleanly() {
        // 1. Sibling mount paths on the same origin share one SSO domain key.
        let s1 = canonical_sso_domain_key(
            "https://play.community.example/s1/",
            Some("community-sso"),
            None,
            Some("/feedback/"),
            None,
        );
        let s2 = canonical_sso_domain_key(
            "https://play.community.example/s2/",
            Some("community-sso"),
            None,
            Some("/feedback/"),
            None,
        );
        assert_eq!(s1, s2);

        // 2. Sibling subdomains advertising a shared absolute login_url origin share one key.
        let sub_a = canonical_sso_domain_key(
            "https://s1.community.example/",
            Some("community-sso"),
            None,
            Some("https://sso.community.example/login"),
            None,
        );
        let sub_b = canonical_sso_domain_key(
            "https://s2.community.example/",
            Some("community-sso"),
            None,
            Some("https://sso.community.example/login?next=1"),
            None,
        );
        assert_eq!(sub_a, sub_b);
        assert_ne!(sub_a, s1);

        // 3. Sibling subdomains advertising a custom non-default provider_id share one site key.
        let cust_a = canonical_sso_domain_key(
            "https://alpha.station.example/",
            Some("station-portal"),
            None,
            Some("/portal/"),
            None,
        );
        let cust_b = canonical_sso_domain_key(
            "https://beta.station.example/",
            Some("station-portal"),
            None,
            Some("/portal/"),
            None,
        );
        assert_eq!(cust_a, cust_b);
        assert_eq!(cust_a.as_deref(), Some("site:station.example|station-portal"));

        // 4. Matched SsoProviderConfig always takes deterministic priority.
        let provider = SsoProviderConfig {
            id: "my-community".into(),
            label: "Community".into(),
            ..Default::default()
        };
        assert_eq!(
            canonical_sso_domain_key(
                "https://any.example/",
                None,
                None,
                None,
                Some(&provider),
            )
            .as_deref(),
            Some("provider:my-community")
        );
    }
}

#[test]
fn legacy_graphics_save_migrates_without_resetting_other_preferences() {
    let cfg: AppConfig = serde_json::from_str(r#"{"player_name":"Engineer","render":{"preset":"balanced","anti_aliasing":true,"gpu_preference":"power_saving","gi_intensity":2.0}}"#).unwrap();
    assert_eq!(cfg.player_name, "Engineer");
    assert_eq!(
        cfg.render.gpu_preference,
        dmrun_client_core::GpuPreference::LowPower
    );
    assert_eq!(cfg.render.preset, dmrun_client_core::GraphicsPreset::High);
    assert_eq!(
        cfg.render.anti_aliasing,
        dmrun_client_core::AntiAliasingMode::Smaa
    );
    assert_eq!(cfg.render.gi_intensity, 1.5);
}
