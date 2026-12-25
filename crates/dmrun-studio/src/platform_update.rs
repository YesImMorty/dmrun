//! Automated platform updater for DMRun Web Client, DMRun Engine, and Studio Web UI.
//!
//! Fetches a signed/SHA-256-verified `engine-manifest.json` from a configured release channel
//! (`main` rolling prerelease, `stable` release, or custom mirror URLs), verifies every archive
//! against its SHA-256 digest before extraction, and applies updates atomically with automatic
//! rollback:
//!
//! - **Web Client** (`client_dir`, e.g. `/opt/dmrun/client`):
//!   Validates layout (`index.html`, `dist/entry.js`, `dist/main.js`, `dist/auth.js`), preserves
//!   host-specific directories (`brand/`, `tracker/`, `node_modules/`), atomically swaps `dist/`
//!   and `index.html` with `.prev` backups, runs a live HTTP 200 smoke check against
//!   `client_verify_url` (or an active instance loopback listener), and rolls back automatically
//!   on any verification failure.
//! - **DMRun Engine & Studio UI** (`releases_dir`, `game_active_link`, `studio_active_link`):
//!   Extracts into a new directory under `releases_dir`, validates the staged `dmrun` executable
//!   by running `<staged>/dmrun --help` (and verifying `web/index.html` + `web/app.js` when
//!   included), atomically flips `game_active_link` and `studio_active_link` (preserving
//!   `*-previous` rollback links), triggers `SelfUpdater` detection for Studio self-replacement,
//!   and prunes older Studio-managed releases.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{bail, Context};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::now_ms;
use crate::operator::supervisor::{EngineBinaryInfo, EngineLkgHook, EngineRollbackOutcome};
use crate::operator::OperatorManager;
use crate::self_update::SelfUpdater;

const DEFAULT_REPO_SLUG: &str = "sernseek/dmrun";
const STATE_FILENAME: &str = "platform-update-state.json";
const MANAGED_MARKER_FILENAME: &str = ".studio-managed-release.json";
const MAX_MANIFEST_BYTES: usize = 512 * 1024;
const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_EXTRACTED_BYTES: u64 = 512 * 1024 * 1024;
const MAX_EXTRACTED_FILES: usize = 10_000;
const MAX_REDIRECTS: usize = 5;
const MAX_HISTORY_EVENTS: usize = 20;
const MIN_POLL_SECS: u64 = 30;
const DEFAULT_POLL_SECS: u64 = 120;
const DEFAULT_KEEP_RELEASES: usize = 5;
const BINARY_SANITY_TIMEOUT: Duration = Duration::from_secs(10);

/// Update track selected for Studio platform updates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    #[default]
    Off,
    Main,
    Stable,
}

impl UpdateChannel {
    pub fn parse(raw: &str) -> anyhow::Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "off" | "none" | "disabled" | "false" | "0" => Ok(Self::Off),
            "main" | "edge" | "nightly" | "rolling" => Ok(Self::Main),
            "stable" | "release" | "latest" => Ok(Self::Stable),
            other => bail!("invalid update channel '{other}' (expected off, main, or stable)"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Main => "main",
            Self::Stable => "stable",
        }
    }

    pub fn default_manifest_url(self) -> Option<String> {
        match self {
            Self::Off => None,
            Self::Main => Some(format!(
                "https://github.com/{DEFAULT_REPO_SLUG}/releases/download/engine-main/engine-manifest.json"
            )),
            Self::Stable => Some(format!(
                "https://github.com/{DEFAULT_REPO_SLUG}/releases/download/engine-stable/engine-manifest.json"
            )),
        }
    }
}

/// Static CLI / environment configuration for Studio platform auto-updates.
/// Filesystem target paths are immutable at runtime (never editable over HTTP).
#[derive(Clone, Debug)]
pub struct PlatformUpdateConfig {
    pub channel: UpdateChannel,
    pub manifest_urls: Vec<String>,
    pub poll_interval_secs: u64,
    pub auto_apply_web_client: bool,
    pub auto_apply_engine: bool,
    pub client_dir: Option<PathBuf>,
    pub client_verify_url: Option<String>,
    pub releases_dir: Option<PathBuf>,
    pub game_active_link: Option<PathBuf>,
    pub studio_active_link: Option<PathBuf>,
    pub keep_releases: usize,
    pub auth_token: Option<String>,
    pub platform_override: Option<String>,
}

impl Default for PlatformUpdateConfig {
    fn default() -> Self {
        Self {
            channel: UpdateChannel::Off,
            manifest_urls: Vec::new(),
            poll_interval_secs: DEFAULT_POLL_SECS,
            auto_apply_web_client: true,
            auto_apply_engine: true,
            client_dir: None,
            client_verify_url: None,
            releases_dir: None,
            game_active_link: None,
            studio_active_link: None,
            keep_releases: DEFAULT_KEEP_RELEASES,
            auth_token: None,
            platform_override: None,
        }
    }
}

impl PlatformUpdateConfig {
    pub fn web_client_configured(&self) -> bool {
        self.client_dir.is_some()
    }

    pub fn engine_configured(&self) -> bool {
        self.releases_dir.is_some()
            && (self.game_active_link.is_some() || self.studio_active_link.is_some())
    }

    pub fn any_target_configured(&self) -> bool {
        self.web_client_configured() || self.engine_configured()
    }

    pub fn platform_key(&self) -> String {
        self.platform_override
            .clone()
            .unwrap_or_else(current_platform_key)
    }
}

/// Runtime-adjustable update policy (editable by Owner via API/UI and persisted across restarts).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PolicyOverrides {
    #[serde(default)]
    pub channel: Option<UpdateChannel>,
    #[serde(default)]
    pub poll_interval_secs: Option<u64>,
    #[serde(default)]
    pub auto_apply_web_client: Option<bool>,
    #[serde(default)]
    pub auto_apply_engine: Option<bool>,
}

#[derive(Clone, Debug)]
struct EffectivePolicy {
    channel: UpdateChannel,
    manifest_urls: Vec<String>,
    poll_interval_secs: u64,
    auto_apply_web_client: bool,
    auto_apply_engine: bool,
}

/// Upstream `engine-manifest.json` schema (`schema_version = 1`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EngineManifest {
    pub schema_version: u32,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub published_at: String,
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub short_commit: String,
    #[serde(default)]
    pub version: String,
    pub components: ManifestComponents,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ManifestComponents {
    #[serde(default)]
    pub web_client: Option<WebClientArtifact>,
    #[serde(default)]
    pub engine: BTreeMap<String, EngineArtifact>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WebClientArtifact {
    pub id: String,
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub version: String,
    pub filename: String,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub entry_js_sha256: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EngineArtifact {
    pub id: String,
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub version: String,
    pub filename: String,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub dmrun_sha256: Option<String>,
    #[serde(default)]
    pub includes_studio_web: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstalledComponent {
    pub id: String,
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub version: String,
    pub sha256: String,
    pub installed_at_ms: u64,
    #[serde(default)]
    pub release_dir: Option<String>,
}

/// Last-Known-Good (LKG) engine binary confirmed healthy by a managed instance reaching `ready: true`.
/// Permanently protected from release pruning and used for automatic cold-start boot rollback.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastKnownGoodEngine {
    pub release_dir: String,
    pub binary_path: String,
    /// SHA-256 digest of the verified `dmrun` executable binary.
    pub sha256: String,
    #[serde(default)]
    pub archive_sha256: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub commit: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    pub verified_at_ms: u64,
    #[serde(default)]
    pub verified_by_instance: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdateEvent {
    pub ts_ms: u64,
    pub kind: String,
    pub target: String,
    pub ok: bool,
    pub message: String,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub commit: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PersistedState {
    #[serde(default = "default_schema_version")]
    schema_version: u32,
    #[serde(default)]
    policy: PolicyOverrides,
    #[serde(default)]
    etag: Option<String>,
    #[serde(default)]
    last_manifest: Option<EngineManifest>,
    #[serde(default)]
    installed_web_client: Option<InstalledComponent>,
    #[serde(default)]
    installed_engine: Option<InstalledComponent>,
    #[serde(default)]
    last_known_good_engine: Option<LastKnownGoodEngine>,
    #[serde(default)]
    failed_web_client_sha256: Option<String>,
    #[serde(default)]
    failed_engine_sha256: Option<String>,
    #[serde(default)]
    failed_engine_binary_sha256: Option<String>,
    #[serde(default)]
    last_check_ms: Option<u64>,
    #[serde(default)]
    last_error: Option<String>,
    #[serde(default)]
    history: Vec<UpdateEvent>,
}

fn default_schema_version() -> u32 {
    1
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ManagedReleaseMarker {
    id: String,
    commit: String,
    version: String,
    sha256: String,
    staged_at_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyTarget {
    All,
    WebClient,
    Engine,
}

impl ApplyTarget {
    pub fn parse(raw: &str) -> anyhow::Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "all" | "both" => Ok(Self::All),
            "web" | "web_client" | "web-client" | "client" => Ok(Self::WebClient),
            "engine" | "dmrun" | "server" | "studio" => Ok(Self::Engine),
            other => bail!("invalid apply target '{other}' (expected all, web_client, or engine)"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RollbackTarget {
    WebClient,
    Engine,
    Game,
    Studio,
}

impl RollbackTarget {
    pub fn parse(raw: &str) -> anyhow::Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "web" | "web_client" | "web-client" | "client" => Ok(Self::WebClient),
            "engine" | "dmrun" | "all" => Ok(Self::Engine),
            "game" | "game_active" => Ok(Self::Game),
            "studio" | "studio_active" => Ok(Self::Studio),
            other => {
                bail!("invalid rollback target '{other}' (expected web_client, engine, game, or studio)")
            }
        }
    }
}

/// Summary returned by synchronous or queued update actions.
#[derive(Clone, Debug, Serialize)]
pub struct UpdateActionResult {
    pub ok: bool,
    pub message: String,
    pub web_client_updated: bool,
    pub engine_updated: bool,
    pub manifest_version: Option<String>,
    pub manifest_commit: Option<String>,
}

struct RuntimeProgress {
    phase: String,
    detail: Option<String>,
    started_at_ms: Option<u64>,
}

impl Default for RuntimeProgress {
    fn default() -> Self {
        Self {
            phase: "idle".to_string(),
            detail: None,
            started_at_ms: None,
        }
    }
}

/// Thread-safe coordinator for Studio's automated Web Client + DMRun Engine updates.
pub struct PlatformUpdater {
    config: PlatformUpdateConfig,
    data_dir: PathBuf,
    state_path: PathBuf,
    state: Mutex<PersistedState>,
    progress: Mutex<RuntimeProgress>,
    busy: AtomicBool,
    op_lock: Mutex<()>,
    /// Leaf lock protecting symlink flips + state updates (strictly ordered after `deployment_lock`).
    link_lock: Mutex<()>,
    shutdown: Arc<AtomicBool>,
    operator: Arc<OperatorManager>,
    self_updater: Arc<SelfUpdater>,
    wake_tx: Mutex<Option<mpsc::Sender<()>>>,
    bg_thread: Mutex<Option<JoinHandle<()>>>,
}

impl PlatformUpdater {
    pub(crate) fn new(
        config: PlatformUpdateConfig,
        data_dir: PathBuf,
        operator: Arc<OperatorManager>,
        self_updater: Arc<SelfUpdater>,
        shutdown: Arc<AtomicBool>,
        enable_background_loop: bool,
    ) -> Arc<Self> {
        let state_path = data_dir.join(STATE_FILENAME);
        let state = load_persisted_state(&state_path);
        let updater = Arc::new(Self {
            config,
            data_dir,
            state_path,
            state: Mutex::new(state),
            progress: Mutex::new(RuntimeProgress::default()),
            busy: AtomicBool::new(false),
            op_lock: Mutex::new(()),
            link_lock: Mutex::new(()),
            shutdown,
            operator,
            self_updater,
            wake_tx: Mutex::new(None),
            bg_thread: Mutex::new(None),
        });

        updater
            .operator
            .set_lkg_hook(Arc::new(WeakLkgHook(Arc::downgrade(&updater))));

        if enable_background_loop {
            updater.spawn_background_poller();
        }
        updater
    }

    pub fn last_known_good_engine(&self) -> Option<LastKnownGoodEngine> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_known_good_engine
            .clone()
    }

    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::Acquire)
    }

    pub fn stop_and_join(&self) {
        if let Some(tx) = self.wake_tx.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self
            .bg_thread
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = handle.join();
        }
    }

    fn spawn_background_poller(self: &Arc<Self>) {
        let (tx, rx) = mpsc::channel::<()>();
        *self.wake_tx.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
        let this = Arc::clone(self);
        let handle = thread::Builder::new()
            .name("studio-platform-updater".to_string())
            .spawn(move || {
                // Brief startup delay so HTTP listener and instance telemetry settle first.
                let mut next_poll = Instant::now() + Duration::from_secs(15);
                loop {
                    if this.shutdown.load(Ordering::Relaxed) {
                        break;
                    }
                    let policy = this.effective_policy();
                    let wait = if !this.config.any_target_configured()
                        || policy.manifest_urls.is_empty()
                        || policy.poll_interval_secs == 0
                    {
                        Duration::from_secs(30)
                    } else {
                        next_poll.saturating_duration_since(Instant::now())
                    };
                    let woke = rx.recv_timeout(wait.min(Duration::from_secs(5)));
                    if this.shutdown.load(Ordering::Relaxed) {
                        break;
                    }
                    if matches!(woke, Ok(())) {
                        // Config changed or shutdown requested; recompute poll cadence.
                        let policy = this.effective_policy();
                        if policy.poll_interval_secs > 0 && !policy.manifest_urls.is_empty() {
                            next_poll = Instant::now() + Duration::from_secs(5);
                        }
                        continue;
                    }
                    if !this.config.any_target_configured()
                        || policy.manifest_urls.is_empty()
                        || policy.poll_interval_secs == 0
                    {
                        continue;
                    }
                    if Instant::now() >= next_poll {
                        let _ = this.run_check_and_maybe_apply(true, ApplyTarget::All, false);
                        let interval = this
                            .effective_policy()
                            .poll_interval_secs
                            .max(MIN_POLL_SECS);
                        next_poll = Instant::now() + Duration::from_secs(interval);
                    }
                }
            });
        if let Ok(h) = handle {
            *self.bg_thread.lock().unwrap_or_else(|e| e.into_inner()) = Some(h);
        }
    }

    fn effective_policy(&self) -> EffectivePolicy {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let channel = st.policy.channel.unwrap_or(self.config.channel);
        let manifest_urls = if !self.config.manifest_urls.is_empty() {
            if st.policy.channel == Some(UpdateChannel::Off) {
                Vec::new()
            } else if let Some(override_ch) = st.policy.channel {
                if override_ch != self.config.channel {
                    override_ch.default_manifest_url().into_iter().collect()
                } else {
                    self.config.manifest_urls.clone()
                }
            } else {
                self.config.manifest_urls.clone()
            }
        } else {
            channel.default_manifest_url().into_iter().collect()
        };
        let poll_interval_secs = st
            .policy
            .poll_interval_secs
            .unwrap_or(self.config.poll_interval_secs);
        let auto_apply_web_client = st
            .policy
            .auto_apply_web_client
            .unwrap_or(self.config.auto_apply_web_client);
        let auto_apply_engine = st
            .policy
            .auto_apply_engine
            .unwrap_or(self.config.auto_apply_engine);
        EffectivePolicy {
            channel,
            manifest_urls,
            poll_interval_secs,
            auto_apply_web_client,
            auto_apply_engine,
        }
    }

    /// Update runtime policy fields (`channel`, `poll_interval_secs`, `auto_apply_*`).
    /// Never modifies configured filesystem paths or credentials.
    pub fn update_policy(&self, patch: PolicyOverrides) -> anyhow::Result<Value> {
        if let Some(secs) = patch.poll_interval_secs {
            if secs != 0 && secs < MIN_POLL_SECS {
                bail!("poll_interval_secs must be 0 (manual) or >= {MIN_POLL_SECS}");
            }
        }
        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(ch) = patch.channel {
                if st.policy.channel != Some(ch) {
                    // Reset cached ETag/manifest when switching channel so next check fetches cleanly.
                    st.etag = None;
                    st.last_manifest = None;
                    st.failed_web_client_sha256 = None;
                    st.failed_engine_sha256 = None;
                    st.failed_engine_binary_sha256 = None;
                }
                st.policy.channel = Some(ch);
            }
            if let Some(secs) = patch.poll_interval_secs {
                st.policy.poll_interval_secs = Some(secs);
            }
            if let Some(v) = patch.auto_apply_web_client {
                st.policy.auto_apply_web_client = Some(v);
            }
            if let Some(v) = patch.auto_apply_engine {
                st.policy.auto_apply_engine = Some(v);
            }
            save_persisted_state(&self.state_path, &st)?;
        }
        if let Some(tx) = self.wake_tx.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = tx.send(());
        }
        Ok(self.status_json())
    }

    fn set_progress(&self, phase: &str, detail: Option<String>) {
        let mut p = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        p.phase = phase.to_string();
        p.detail = detail;
        p.started_at_ms = if phase == "idle" {
            None
        } else {
            Some(p.started_at_ms.unwrap_or_else(now_ms))
        };
    }

    fn push_event(&self, event: UpdateEvent) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.history.insert(0, event);
        st.history.truncate(MAX_HISTORY_EVENTS);
        let _ = save_persisted_state(&self.state_path, &st);
    }

    fn resolve_verify_url(&self) -> Option<String> {
        if let Some(u) = self
            .config
            .client_verify_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(u.trim_end_matches('/').to_string());
        }
        // Fallback: infer loopback URL from the first running Studio instance.
        for inst in self.operator.store.list() {
            if inst.runtime.state == "running" && inst.config.http_port > 0 {
                let host = if inst.config.bind_addr == "0.0.0.0" || inst.config.bind_addr.is_empty() {
                    "127.0.0.1"
                } else {
                    inst.config.bind_addr.as_str()
                };
                return Some(format!("http://{host}:{}", inst.config.http_port));
            }
        }
        None
    }

    /// Trigger a manifest check (and optionally apply available updates).
    /// When `automatic` is true, respects `auto_apply_web_client`/`auto_apply_engine` and skips
    /// previously failed SHA-256 digests to avoid retry storms.
    pub fn check_now(&self, apply: bool, target: ApplyTarget) -> anyhow::Result<UpdateActionResult> {
        self.run_check_and_maybe_apply(false, target, apply)
    }

    /// Apply updates from the latest manifest (fetching fresh manifest first).
    pub fn apply_now(&self, target: ApplyTarget) -> anyhow::Result<UpdateActionResult> {
        self.run_check_and_maybe_apply(false, target, true)
    }

    /// Spawn a background manual check/apply job so HTTP requests return promptly.
    pub fn spawn_async_action(
        self: &Arc<Self>,
        apply: bool,
        target: ApplyTarget,
    ) -> Result<(), String> {
        if self.is_busy() {
            return Err("another platform update operation is already in progress".to_string());
        }
        let this = Arc::clone(self);
        thread::Builder::new()
            .name("studio-platform-update-job".to_string())
            .spawn(move || {
                let _ = this.run_check_and_maybe_apply(false, target, apply);
            })
            .map_err(|e| format!("spawn update job failed: {e}"))?;
        Ok(())
    }

    fn run_check_and_maybe_apply(
        &self,
        automatic: bool,
        target: ApplyTarget,
        force_apply: bool,
    ) -> anyhow::Result<UpdateActionResult> {
        let _guard = self.op_lock.lock().unwrap_or_else(|e| e.into_inner());
        struct BusyReset<'a>(&'a PlatformUpdater);
        impl Drop for BusyReset<'_> {
            fn drop(&mut self) {
                self.0.busy.store(false, Ordering::Release);
                self.0.set_progress("idle", None);
            }
        }
        self.busy.store(true, Ordering::Release);
        let _reset = BusyReset(self);

        let policy = self.effective_policy();
        if policy.manifest_urls.is_empty() {
            let msg = "platform update channel is off and no manifest URL is configured".to_string();
            if !automatic {
                bail!("{msg}");
            }
            return Ok(UpdateActionResult {
                ok: true,
                message: msg,
                web_client_updated: false,
                engine_updated: false,
                manifest_version: None,
                manifest_commit: None,
            });
        }

        self.set_progress("checking", Some("Fetching engine-manifest.json".to_string()));
        let cached_etag = if force_apply {
            None
        } else {
            self.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .etag
                .clone()
        };

        let fetch_res = fetch_manifest_with_fallbacks(
            &policy.manifest_urls,
            cached_etag.as_deref(),
            self.config.auth_token.as_deref(),
        );

        let manifest = match fetch_res {
            Ok(ManifestFetch::Updated { manifest, etag }) => {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.last_check_ms = Some(now_ms());
                st.last_error = None;
                st.etag = etag;
                st.last_manifest = Some(manifest.clone());
                let _ = save_persisted_state(&self.state_path, &st);
                manifest
            }
            Ok(ManifestFetch::NotModified) => {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.last_check_ms = Some(now_ms());
                st.last_error = None;
                let cached = st.last_manifest.clone();
                let _ = save_persisted_state(&self.state_path, &st);
                match cached {
                    Some(m) => m,
                    None => {
                        return Ok(UpdateActionResult {
                            ok: true,
                            message: "manifest not modified".to_string(),
                            web_client_updated: false,
                            engine_updated: false,
                            manifest_version: None,
                            manifest_commit: None,
                        });
                    }
                }
            }
            Err(err) => {
                let msg = format!("manifest check failed: {err:#}");
                {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.last_check_ms = Some(now_ms());
                    st.last_error = Some(msg.clone());
                    let _ = save_persisted_state(&self.state_path, &st);
                }
                self.push_event(UpdateEvent {
                    ts_ms: now_ms(),
                    kind: "check".to_string(),
                    target: "manifest".to_string(),
                    ok: false,
                    message: msg.clone(),
                    id: None,
                    commit: None,
                });
                if !automatic {
                    bail!("{msg}");
                }
                return Ok(UpdateActionResult {
                    ok: false,
                    message: msg,
                    web_client_updated: false,
                    engine_updated: false,
                    manifest_version: None,
                    manifest_commit: None,
                });
            }
        };

        let should_apply_web = self.config.web_client_configured()
            && matches!(target, ApplyTarget::All | ApplyTarget::WebClient)
            && (force_apply || (automatic && policy.auto_apply_web_client));
        let should_apply_engine = self.config.engine_configured()
            && matches!(target, ApplyTarget::All | ApplyTarget::Engine)
            && (force_apply || (automatic && policy.auto_apply_engine));

        let mut web_client_updated = false;
        let mut engine_updated = false;
        let mut notes: Vec<String> = Vec::new();
        let mut errors: Vec<String> = Vec::new();

        // 1. Web Client update (zero server restart, live HTTP verified with auto-rollback).
        if should_apply_web {
            if let Some(art) = manifest.components.web_client.as_ref() {
                if self.web_client_needs_update(art, automatic) {
                    match self.download_and_apply_web_client(art) {
                        Ok(msg) => {
                            web_client_updated = true;
                            notes.push(msg);
                        }
                        Err(err) => {
                            let msg = format!("web_client update failed: {err:#}");
                            {
                                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                                st.failed_web_client_sha256 = Some(art.sha256.to_ascii_lowercase());
                                st.last_error = Some(msg.clone());
                                let _ = save_persisted_state(&self.state_path, &st);
                            }
                            self.push_event(UpdateEvent {
                                ts_ms: now_ms(),
                                kind: "apply".to_string(),
                                target: "web_client".to_string(),
                                ok: false,
                                message: msg.clone(),
                                id: Some(art.id.clone()),
                                commit: Some(art.commit.clone()),
                            });
                            errors.push(msg);
                        }
                    }
                } else {
                    // Record baseline installed state if local disk already matches entry_js_sha256.
                    self.record_web_client_baseline_if_matched(art);
                }
            }
        }

        // 2. DMRun Engine + Studio Web UI update (atomic stage + --help check + symlink flip).
        if should_apply_engine {
            let platform = self.config.platform_key();
            if let Some(art) = manifest.components.engine.get(&platform) {
                if self.engine_needs_update(art, automatic) {
                    match self.download_and_apply_engine(art) {
                        Ok(msg) => {
                            engine_updated = true;
                            notes.push(msg);
                        }
                        Err(err) => {
                            let msg = format!("engine update failed: {err:#}");
                            eprintln!("[studio][platform-update] {msg}");
                            {
                                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                                st.failed_engine_sha256 = Some(art.sha256.to_ascii_lowercase());
                                if let Some(bin_sha) = art
                                    .dmrun_sha256
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                {
                                    st.failed_engine_binary_sha256 =
                                        Some(bin_sha.to_ascii_lowercase());
                                }
                                st.last_error = Some(msg.clone());
                                let _ = save_persisted_state(&self.state_path, &st);
                            }
                            self.push_event(UpdateEvent {
                                ts_ms: now_ms(),
                                kind: "apply".to_string(),
                                target: "engine".to_string(),
                                ok: false,
                                message: msg.clone(),
                                id: Some(art.id.clone()),
                                commit: Some(art.commit.clone()),
                            });
                            errors.push(msg);
                        }
                    }
                } else {
                    self.record_engine_baseline_if_matched(art);
                }
            } else if !automatic && target == ApplyTarget::Engine {
                errors.push(format!(
                    "manifest does not provide an engine artifact for platform '{platform}'"
                ));
            }
        }

        if errors.is_empty() {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.last_error = None;
            let _ = save_persisted_state(&self.state_path, &st);
        }

        let message = if !errors.is_empty() {
            errors.join("; ")
        } else if !notes.is_empty() {
            notes.join("; ")
        } else {
            "already up to date".to_string()
        };

        if !automatic && !errors.is_empty() {
            bail!("{message}");
        }

        Ok(UpdateActionResult {
            ok: errors.is_empty(),
            message,
            web_client_updated,
            engine_updated,
            manifest_version: Some(manifest.version),
            manifest_commit: Some(manifest.commit),
        })
    }

    fn web_client_needs_update(&self, art: &WebClientArtifact, automatic: bool) -> bool {
        let want_sha = art.sha256.trim().to_ascii_lowercase();
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st
            .installed_web_client
            .as_ref()
            .is_some_and(|i| i.sha256.eq_ignore_ascii_case(&want_sha))
        {
            return false;
        }
        if automatic
            && st
                .failed_web_client_sha256
                .as_deref()
                .is_some_and(|f| f.eq_ignore_ascii_case(&want_sha))
        {
            return false;
        }
        drop(st);
        // Also compare uncompressed `dist/entry.js` digest on disk so initial bootstrap
        // does not redundantly re-download an already-deployed Web Client.
        if let (Some(want_entry), Some(client_dir)) =
            (art.entry_js_sha256.as_deref(), self.config.client_dir.as_deref())
        {
            if let Ok(local_entry) = sha256_file(&client_dir.join("dist").join("entry.js")) {
                if local_entry.eq_ignore_ascii_case(want_entry.trim()) {
                    return false;
                }
            }
        }
        true
    }

    fn record_web_client_baseline_if_matched(&self, art: &WebClientArtifact) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.installed_web_client.is_some() {
            return;
        }
        if let (Some(want_entry), Some(client_dir)) =
            (art.entry_js_sha256.as_deref(), self.config.client_dir.as_deref())
        {
            if let Ok(local_entry) = sha256_file(&client_dir.join("dist").join("entry.js")) {
                if local_entry.eq_ignore_ascii_case(want_entry.trim()) {
                    st.installed_web_client = Some(InstalledComponent {
                        id: art.id.clone(),
                        commit: art.commit.clone(),
                        version: art.version.clone(),
                        sha256: art.sha256.to_ascii_lowercase(),
                        installed_at_ms: now_ms(),
                        release_dir: None,
                    });
                    let _ = save_persisted_state(&self.state_path, &st);
                }
            }
        }
    }

    fn engine_needs_update(&self, art: &EngineArtifact, automatic: bool) -> bool {
        let want_sha = art.sha256.trim().to_ascii_lowercase();
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st
            .installed_engine
            .as_ref()
            .is_some_and(|i| i.sha256.eq_ignore_ascii_case(&want_sha))
        {
            return false;
        }
        if automatic
            && st
                .failed_engine_sha256
                .as_deref()
                .is_some_and(|f| f.eq_ignore_ascii_case(&want_sha))
        {
            return false;
        }
        if automatic {
            if let Some(want_bin) = art
                .dmrun_sha256
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if st
                    .failed_engine_binary_sha256
                    .as_deref()
                    .is_some_and(|f| f.eq_ignore_ascii_case(want_bin))
                {
                    return false;
                }
            }
        }
        drop(st);
        // Check if active dmrun binary(ies) on disk already match the manifest's binary SHA-256.
        if let Some(want_bin) = art.dmrun_sha256.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let mut checked_any = false;
            let mut all_match = true;
            for link in [
                self.config.game_active_link.as_deref(),
                self.config.studio_active_link.as_deref(),
            ]
            .into_iter()
            .flatten()
            {
                checked_any = true;
                let bin = resolve_release_binary_path(link);
                match sha256_file(&bin) {
                    Ok(digest) if digest.eq_ignore_ascii_case(want_bin) => {}
                    _ => {
                        all_match = false;
                        break;
                    }
                }
            }
            if checked_any && all_match {
                return false;
            }
        }
        true
    }

    fn record_engine_baseline_if_matched(&self, art: &EngineArtifact) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.installed_engine.is_some() {
            return;
        }
        let Some(want_bin) = art.dmrun_sha256.as_deref().map(str::trim).filter(|s| !s.is_empty())
        else {
            return;
        };
        let mut checked_any = false;
        let mut all_match = true;
        let mut matched_dir: Option<String> = None;
        for link in [
            self.config.game_active_link.as_deref(),
            self.config.studio_active_link.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            checked_any = true;
            let bin = resolve_release_binary_path(link);
            match sha256_file(&bin) {
                Ok(digest) if digest.eq_ignore_ascii_case(want_bin) => {
                    if matched_dir.is_none() {
                        matched_dir = fs::canonicalize(link)
                            .ok()
                            .map(|p| p.display().to_string());
                    }
                }
                _ => {
                    all_match = false;
                    break;
                }
            }
        }
        if checked_any && all_match {
            st.installed_engine = Some(InstalledComponent {
                id: art.id.clone(),
                commit: art.commit.clone(),
                version: art.version.clone(),
                sha256: art.sha256.to_ascii_lowercase(),
                installed_at_ms: now_ms(),
                release_dir: matched_dir,
            });
            let _ = save_persisted_state(&self.state_path, &st);
        }
    }

    fn download_and_apply_web_client(&self, art: &WebClientArtifact) -> anyhow::Result<String> {
        let client_dir = self
            .config
            .client_dir
            .as_deref()
            .context("client_dir not configured")?;
        validate_sha256_hex(&art.sha256).context("invalid web_client sha256 in manifest")?;
        validate_download_url(&art.url).context("invalid web_client url in manifest")?;

        let tmp_root = self.data_dir.join("platform-update-tmp");
        fs::create_dir_all(&tmp_root).context("create platform-update-tmp")?;
        let work_dir = tempfile::Builder::new()
            .prefix("web-client-")
            .tempdir_in(&tmp_root)
            .context("create web-client temp dir")?;
        let archive_path = work_dir.path().join("payload.tar.gz");

        self.set_progress(
            "downloading",
            Some(format!("Downloading web client {} ({})", art.id, art.filename)),
        );
        download_verified_file(
            &art.url,
            &archive_path,
            &art.sha256,
            self.config.auth_token.as_deref(),
        )
        .with_context(|| format!("download web client archive {}", art.filename))?;

        self.set_progress(
            "applying",
            Some(format!("Deploying web client {} to {}", art.id, client_dir.display())),
        );
        let extract_dir = work_dir.path().join("extracted");
        fs::create_dir_all(&extract_dir)?;
        extract_targz_safely(&archive_path, &extract_dir)
            .context("extract web client archive")?;

        let verify_url = self.resolve_verify_url();
        deploy_web_client_dir(&extract_dir, client_dir, verify_url.as_deref())?;

        let installed = InstalledComponent {
            id: art.id.clone(),
            commit: art.commit.clone(),
            version: art.version.clone(),
            sha256: art.sha256.to_ascii_lowercase(),
            installed_at_ms: now_ms(),
            release_dir: None,
        };
        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.installed_web_client = Some(installed);
            st.failed_web_client_sha256 = None;
            st.last_error = None;
            let _ = save_persisted_state(&self.state_path, &st);
        }
        let msg = format!(
            "web client updated to {} ({})",
            art.id,
            short_sha(&art.commit)
        );
        eprintln!("[studio][platform-update] {msg}");
        self.push_event(UpdateEvent {
            ts_ms: now_ms(),
            kind: "apply".to_string(),
            target: "web_client".to_string(),
            ok: true,
            message: msg.clone(),
            id: Some(art.id.clone()),
            commit: Some(art.commit.clone()),
        });
        Ok(msg)
    }

    fn download_and_apply_engine(&self, art: &EngineArtifact) -> anyhow::Result<String> {
        let releases_dir = self
            .config
            .releases_dir
            .as_deref()
            .context("releases_dir not configured")?;
        validate_sha256_hex(&art.sha256).context("invalid engine sha256 in manifest")?;
        validate_download_url(&art.url).context("invalid engine url in manifest")?;
        fs::create_dir_all(releases_dir)
            .with_context(|| format!("create releases_dir {}", releases_dir.display()))?;

        let tmp_root = self.data_dir.join("platform-update-tmp");
        fs::create_dir_all(&tmp_root).context("create platform-update-tmp")?;
        let dl_dir = tempfile::Builder::new()
            .prefix("engine-dl-")
            .tempdir_in(&tmp_root)
            .context("create engine download temp dir")?;
        let archive_path = dl_dir.path().join("engine.tar.gz");

        self.set_progress(
            "downloading",
            Some(format!("Downloading engine {} ({})", art.id, art.filename)),
        );
        download_verified_file(
            &art.url,
            &archive_path,
            &art.sha256,
            self.config.auth_token.as_deref(),
        )
        .with_context(|| format!("download engine archive {}", art.filename))?;

        self.set_progress(
            "applying",
            Some(format!("Staging & verifying engine {}", art.id)),
        );
        let stage_dir = tempfile::Builder::new()
            .prefix(".studio-stage-")
            .tempdir_in(releases_dir)
            .with_context(|| format!("create staging dir in {}", releases_dir.display()))?;
        extract_targz_safely(&archive_path, stage_dir.path())
            .context("extract engine archive")?;

        let payload_root = unwrap_single_wrapper_dir(stage_dir.path(), false);
        let bin_name = dmrun_bin_filename();
        let staged_bin = payload_root.join(bin_name);
        if !staged_bin.is_file() {
            bail!(
                "engine archive missing expected executable '{bin_name}' at {}",
                payload_root.display()
            );
        }
        ensure_executable_mode(&staged_bin)?;
        verify_dmrun_binary(&staged_bin)?;

        let staged_web = payload_root.join("web");
        let has_web = staged_web.is_dir();
        if self.config.studio_active_link.is_some() && (art.includes_studio_web || has_web) {
            validate_studio_web_dir(&staged_web)?;
        }

        // Pre-flip compile gate: validate the newly staged engine binary against EVERY managed
        // (non-external_managed) instance whose worktree + DME exist on disk and which is
        // currently running or configured with `auto_start: true`.
        //
        // If ANY managed instance fails prewarm/compile validation, abort BEFORE publishing
        // `final_dir`, BEFORE flipping `game_active_link` or `studio_active_link`, BEFORE touching
        // `*-previous` or `installed_engine`, and BEFORE notifying `SelfUpdater` (`stage_dir` is
        // automatically cleaned up on drop).
        self.set_progress(
            "verifying",
            Some(format!("Running pre-flip compile gate for engine {}", art.id)),
        );
        let gated_instances = self
            .operator
            .validate_engine_binary_pre_flip(&staged_bin, &art.id)
            .with_context(|| format!("pre-flip compile gate rejected engine {}", art.id))?;

        // Normalize into a clean directory directly under releases_dir so symlink targets
        // always have `<release_dir>/dmrun` and optional `<release_dir>/web/`.
        let final_name = format!(
            "studio-{}-{}",
            sanitize_release_id(&art.id),
            &art.sha256.to_ascii_lowercase()[..8]
        );
        let final_dir = releases_dir.join(&final_name);
        if final_dir.exists() {
            // Re-verify existing directory if already staged with the exact same hash.
            verify_dmrun_binary(&final_dir.join(bin_name))?;
        } else {
            let norm_dir = tempfile::Builder::new()
                .prefix(".studio-norm-")
                .tempdir_in(releases_dir)?;
            copy_dir_contents(&payload_root, norm_dir.path())?;
            ensure_executable_mode(&norm_dir.path().join(bin_name))?;
            let marker = ManagedReleaseMarker {
                id: art.id.clone(),
                commit: art.commit.clone(),
                version: art.version.clone(),
                sha256: art.sha256.to_ascii_lowercase(),
                staged_at_ms: now_ms(),
            };
            write_json_atomic(&norm_dir.path().join(MANAGED_MARKER_FILENAME), &marker)?;
            let keep_path = norm_dir.keep();
            if let Err(err) = fs::rename(&keep_path, &final_dir) {
                let _ = fs::remove_dir_all(&keep_path);
                return Err(err).with_context(|| {
                    format!("publish staged release dir {}", final_dir.display())
                });
            }
        }

        let canonical_final = fs::canonicalize(&final_dir).unwrap_or(final_dir.clone());
        if let Ok(final_bin_sha) =
            crate::operator::supervisor::Supervisor::pin_binary_sha256(&canonical_final.join(bin_name))
        {
            self.operator
                .supervisor
                .record_verified_engine_binary(&final_bin_sha);
        }

        let mut flipped = Vec::new();
        {
            let _link_guard = self.link_lock.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(game_link) = self.config.game_active_link.as_deref() {
                atomic_flip_release_link(game_link, &canonical_final)
                    .with_context(|| format!("flip game active link {}", game_link.display()))?;
                let link_bin = game_link.join(crate::platform_bin_name("dmrun"));
                if crate::is_executable_file(&link_bin) {
                    self.operator.set_dmrun_bin(link_bin);
                }
                flipped.push("game");
            }
            if let Some(studio_link) = self.config.studio_active_link.as_deref() {
                atomic_flip_release_link(studio_link, &canonical_final)
                    .with_context(|| format!("flip studio active link {}", studio_link.display()))?;
                flipped.push("studio");
            }

            let installed = InstalledComponent {
                id: art.id.clone(),
                commit: art.commit.clone(),
                version: art.version.clone(),
                sha256: art.sha256.to_ascii_lowercase(),
                installed_at_ms: now_ms(),
                release_dir: Some(canonical_final.display().to_string()),
            };
            {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.installed_engine = Some(installed);
                st.failed_engine_sha256 = None;
                st.failed_engine_binary_sha256 = None;
                st.last_error = None;
                let _ = save_persisted_state(&self.state_path, &st);
            }
        }

        // Immediately notify SelfUpdater so Studio sees the newly staged Studio binary.
        let _ = self.self_updater.check_staged_now();

        // Automatically arm a zero-disruption round-end engine upgrade on any running
        // Studio-managed game instance whenever the game active link was updated.
        let armed_instances = if flipped.iter().any(|l| *l == "game") {
            self.operator.arm_staged_engine_upgrades()
        } else {
            Vec::new()
        };

        // Prune older Studio-managed releases while protecting active, previous, LKG, and running exe.
        let _ = self.prune_old_releases(releases_dir);

        let gated_note = if gated_instances.is_empty() {
            String::new()
        } else {
            format!(" [compile-gated: {}]", gated_instances.join(","))
        };
        let armed_note = if armed_instances.is_empty() {
            String::new()
        } else {
            format!(" [armed round-end: {}]", armed_instances.join(","))
        };
        let msg = format!(
            "engine staged to {} ({}) [links: {}]{gated_note}{armed_note}",
            art.id,
            short_sha(&art.commit),
            flipped.join(",")
        );
        eprintln!("[studio][platform-update] {msg}");
        self.push_event(UpdateEvent {
            ts_ms: now_ms(),
            kind: "apply".to_string(),
            target: "engine".to_string(),
            ok: true,
            message: msg.clone(),
            id: Some(art.id.clone()),
            commit: Some(art.commit.clone()),
        });
        Ok(msg)
    }

    /// Roll back either Web Client (`dist.prev`/`index.html.prev`) or Engine symlinks (`*-previous`).
    pub fn rollback(&self, target: RollbackTarget) -> anyhow::Result<UpdateActionResult> {
        let _guard = self.op_lock.lock().unwrap_or_else(|e| e.into_inner());
        struct BusyReset<'a>(&'a PlatformUpdater);
        impl Drop for BusyReset<'_> {
            fn drop(&mut self) {
                self.0.busy.store(false, Ordering::Release);
                self.0.set_progress("idle", None);
            }
        }
        self.busy.store(true, Ordering::Release);
        let _reset = BusyReset(self);

        match target {
            RollbackTarget::WebClient => {
                let client_dir = self
                    .config
                    .client_dir
                    .as_deref()
                    .context("client_dir not configured")?;
                self.set_progress("applying", Some("Rolling back web client".to_string()));
                let verify_url = self.resolve_verify_url();
                rollback_web_client_dir(client_dir, verify_url.as_deref())?;
                {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    // Mark current manifest sha as failed/skipped for auto-apply so auto-update
                    // does not immediately re-apply the release the operator just rolled back!
                    if let Some(cur) = st.installed_web_client.take() {
                        st.failed_web_client_sha256 = Some(cur.sha256);
                    }
                    let _ = save_persisted_state(&self.state_path, &st);
                }
                let msg = "web client rolled back to previous bundle".to_string();
                self.push_event(UpdateEvent {
                    ts_ms: now_ms(),
                    kind: "rollback".to_string(),
                    target: "web_client".to_string(),
                    ok: true,
                    message: msg.clone(),
                    id: None,
                    commit: None,
                });
                Ok(UpdateActionResult {
                    ok: true,
                    message: msg,
                    web_client_updated: true,
                    engine_updated: false,
                    manifest_version: None,
                    manifest_commit: None,
                })
            }
            RollbackTarget::Engine | RollbackTarget::Game | RollbackTarget::Studio => {
                self.set_progress("applying", Some("Rolling back engine release".to_string()));
                let mut rolled = Vec::new();
                {
                    let _link_guard = self.link_lock.lock().unwrap_or_else(|e| e.into_inner());
                    if matches!(target, RollbackTarget::Engine | RollbackTarget::Game) {
                        if let Some(link) = self.config.game_active_link.as_deref() {
                            rollback_release_link(link)
                                .with_context(|| format!("rollback game link {}", link.display()))?;
                            let link_bin = link.join(crate::platform_bin_name("dmrun"));
                            if crate::is_executable_file(&link_bin) {
                                self.operator.set_dmrun_bin(link_bin);
                            }
                            rolled.push("game");
                        }
                    }
                    if matches!(target, RollbackTarget::Engine | RollbackTarget::Studio) {
                        if let Some(link) = self.config.studio_active_link.as_deref() {
                            rollback_release_link(link)
                                .with_context(|| format!("rollback studio link {}", link.display()))?;
                            rolled.push("studio");
                        }
                    }
                    if rolled.is_empty() {
                        bail!("no matching engine active symlink is configured");
                    }
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(cur) = st.installed_engine.take() {
                        st.failed_engine_sha256 = Some(cur.sha256);
                    }
                    let _ = save_persisted_state(&self.state_path, &st);
                }
                let _ = self.self_updater.check_staged_now();
                let armed_instances = if rolled.iter().any(|l| *l == "game") {
                    self.operator.arm_staged_engine_upgrades()
                } else {
                    Vec::new()
                };
                let armed_note = if armed_instances.is_empty() {
                    String::new()
                } else {
                    format!(" [armed round-end: {}]", armed_instances.join(","))
                };
                let msg = format!("engine rolled back [links: {}]{armed_note}", rolled.join(","));
                self.push_event(UpdateEvent {
                    ts_ms: now_ms(),
                    kind: "rollback".to_string(),
                    target: "engine".to_string(),
                    ok: true,
                    message: msg.clone(),
                    id: None,
                    commit: None,
                });
                Ok(UpdateActionResult {
                    ok: true,
                    message: msg,
                    web_client_updated: false,
                    engine_updated: true,
                    manifest_version: None,
                    manifest_commit: None,
                })
            }
        }
    }

    fn prune_old_releases(&self, releases_dir: &Path) -> anyhow::Result<()> {
        let keep = self.config.keep_releases.clamp(2, 50);
        let mut protected: HashSet<PathBuf> = HashSet::new();
        for link in [
            self.config.game_active_link.as_deref(),
            self.config.studio_active_link.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            if let Ok(c) = fs::canonicalize(link) {
                protected.insert(c);
            }
            let prev = previous_link_path(link);
            if let Ok(c) = fs::canonicalize(&prev) {
                protected.insert(c);
            }
        }
        if let Ok(cur_exe) = std::env::current_exe() {
            if let Some(parent) = cur_exe.parent() {
                if let Ok(c) = fs::canonicalize(parent) {
                    protected.insert(c);
                }
            }
        }
        // Always protect `last_known_good_engine` from pruning so a working release can never
        // be evicted by repeated newer/broken releases.
        if let Some(lkg_dir) = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_known_good_engine
            .as_ref()
            .map(|lkg| PathBuf::from(&lkg.release_dir))
        {
            if let Ok(c) = fs::canonicalize(&lkg_dir) {
                protected.insert(c);
            } else {
                protected.insert(lkg_dir);
            }
        }

        let mut managed: Vec<(u64, PathBuf)> = Vec::new();
        for entry in fs::read_dir(releases_dir)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let marker_path = path.join(MANAGED_MARKER_FILENAME);
            if !marker_path.is_file() {
                continue;
            }
            let staged_ms = fs::read_to_string(&marker_path)
                .ok()
                .and_then(|s| serde_json::from_str::<ManagedReleaseMarker>(&s).ok())
                .map(|m| m.staged_at_ms)
                .unwrap_or(0);
            let canonical = fs::canonicalize(&path).unwrap_or(path);
            managed.push((staged_ms, canonical));
        }
        // Newest first.
        managed.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, dir) in managed.into_iter().skip(keep) {
            if protected.contains(&dir) {
                continue;
            }
            let _ = fs::remove_dir_all(&dir);
        }
        Ok(())
    }

    /// Rich status payload exposed on `GET /api/v1/studio/info` and `GET /api/v1/studio/platform-update`.
    pub fn status_json(&self) -> Value {
        let policy = self.effective_policy();
        let platform = self.config.platform_key();
        let (phase, detail, started_at_ms) = {
            let p = self.progress.lock().unwrap_or_else(|e| e.into_inner());
            (p.phase.clone(), p.detail.clone(), p.started_at_ms)
        };
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner()).clone();

        let avail_web = st
            .last_manifest
            .as_ref()
            .and_then(|m| m.components.web_client.as_ref());
        let avail_engine = st
            .last_manifest
            .as_ref()
            .and_then(|m| m.components.engine.get(&platform));

        let web_update_available = self.config.web_client_configured()
            && avail_web.is_some_and(|a| self.web_client_needs_update(a, false));
        let engine_update_available = self.config.engine_configured()
            && avail_engine.is_some_and(|a| self.engine_needs_update(a, false));

        let can_rollback_web = self
            .config
            .client_dir
            .as_deref()
            .is_some_and(|d| d.join("dist.prev").is_dir());
        let can_rollback_game = self
            .config
            .game_active_link
            .as_deref()
            .is_some_and(|l| previous_link_path(l).exists());
        let can_rollback_studio = self
            .config
            .studio_active_link
            .as_deref()
            .is_some_and(|l| previous_link_path(l).exists());

        let game_active_target = self
            .config
            .game_active_link
            .as_deref()
            .and_then(|l| fs::canonicalize(l).ok())
            .map(|p| p.display().to_string());
        let studio_active_target = self
            .config
            .studio_active_link
            .as_deref()
            .and_then(|l| fs::canonicalize(l).ok())
            .map(|p| p.display().to_string());

        json!({
            "configured": self.config.any_target_configured(),
            "enabled": self.config.any_target_configured() && !policy.manifest_urls.is_empty(),
            "platform": platform,
            "channel": policy.channel.as_str(),
            "manifest_urls": policy.manifest_urls,
            "poll_interval_secs": policy.poll_interval_secs,
            "auto_apply_web_client": policy.auto_apply_web_client,
            "auto_apply_engine": policy.auto_apply_engine,
            "busy": self.is_busy(),
            "phase": phase,
            "detail": detail,
            "started_at_ms": started_at_ms,
            "last_check_ms": st.last_check_ms,
            "last_error": st.last_error,
            "targets": {
                "web_client": {
                    "configured": self.config.web_client_configured(),
                    "client_dir": self.config.client_dir.as_ref().map(|p| p.display().to_string()),
                    "verify_url": self.resolve_verify_url(),
                    "installed": st.installed_web_client,
                    "available": avail_web.map(|a| json!({
                        "id": a.id,
                        "commit": a.commit,
                        "version": a.version,
                        "sha256": a.sha256,
                        "size_bytes": a.size_bytes,
                    })),
                    "update_available": web_update_available,
                    "can_rollback": can_rollback_web,
                    "failed_sha256": st.failed_web_client_sha256,
                },
                "engine": {
                    "configured": self.config.engine_configured(),
                    "releases_dir": self.config.releases_dir.as_ref().map(|p| p.display().to_string()),
                    "game_active_link": self.config.game_active_link.as_ref().map(|p| p.display().to_string()),
                    "game_active_target": game_active_target,
                    "studio_active_link": self.config.studio_active_link.as_ref().map(|p| p.display().to_string()),
                    "studio_active_target": studio_active_target,
                    "installed": st.installed_engine,
                    "last_known_good": st.last_known_good_engine,
                    "available": avail_engine.map(|a| json!({
                        "id": a.id,
                        "commit": a.commit,
                        "version": a.version,
                        "sha256": a.sha256,
                        "size_bytes": a.size_bytes,
                        "includes_studio_web": a.includes_studio_web,
                    })),
                    "update_available": engine_update_available,
                    "can_rollback": can_rollback_game || can_rollback_studio,
                    "can_rollback_game": can_rollback_game,
                    "can_rollback_studio": can_rollback_studio,
                    "failed_sha256": st.failed_engine_sha256,
                },
            },
            "update_available": web_update_available || engine_update_available,
            "history": st.history,
        })
    }
}

/// Weak-reference adapter so `Supervisor -> PlatformUpdater -> OperatorManager -> Supervisor`
/// never forms an `Arc` reference cycle and always releases `.studio.lock` cleanly on drop.
struct WeakLkgHook(Weak<PlatformUpdater>);

impl EngineLkgHook for WeakLkgHook {
    fn record_healthy_engine(&self, instance_id: &str, binary: &EngineBinaryInfo) {
        if let Some(updater) = self.0.upgrade() {
            updater.record_healthy_engine(instance_id, binary);
        }
    }

    fn is_known_good_binary_sha256(&self, sha256: &str) -> bool {
        self.0
            .upgrade()
            .is_some_and(|updater| updater.is_known_good_binary_sha256(sha256))
    }

    fn try_cold_start_rollback(
        &self,
        instance_id: &str,
        broken: &EngineBinaryInfo,
        prewarm_candidate: &dyn Fn(&Path) -> anyhow::Result<()>,
    ) -> anyhow::Result<Option<EngineRollbackOutcome>> {
        match self.0.upgrade() {
            Some(updater) => {
                updater.try_cold_start_rollback(instance_id, broken, prewarm_candidate)
            }
            None => Ok(None),
        }
    }
}

impl EngineLkgHook for PlatformUpdater {
    fn record_healthy_engine(&self, instance_id: &str, binary: &EngineBinaryInfo) {
        let canon_bin = fs::canonicalize(&binary.path).unwrap_or_else(|_| binary.path.clone());
        let Some(release_dir) = canon_bin.parent().map(Path::to_path_buf) else {
            return;
        };
        if !release_dir.is_dir() || !canon_bin.is_file() {
            return;
        }
        let canon_dir = fs::canonicalize(&release_dir).unwrap_or(release_dir);
        let marker = fs::read_to_string(canon_dir.join(MANAGED_MARKER_FILENAME))
            .ok()
            .and_then(|s| serde_json::from_str::<ManagedReleaseMarker>(&s).ok());

        let platform = self.config.platform_key();
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut id = marker.as_ref().map(|m| m.id.clone());
        let mut commit = marker.as_ref().map(|m| m.commit.clone());
        let mut version = marker.as_ref().map(|m| m.version.clone());
        let mut archive_sha256 = marker.as_ref().map(|m| m.sha256.to_ascii_lowercase());

        if id.is_none() {
            if let Some(inst) = st.installed_engine.as_ref() {
                let matches_dir = inst
                    .release_dir
                    .as_deref()
                    .and_then(|d| fs::canonicalize(d).ok())
                    .is_some_and(|d| d == canon_dir);
                if matches_dir {
                    id = Some(inst.id.clone());
                    commit = Some(inst.commit.clone());
                    version = Some(inst.version.clone());
                    archive_sha256 = Some(inst.sha256.to_ascii_lowercase());
                }
            }
        }
        if id.is_none() {
            if let Some(art) = st
                .last_manifest
                .as_ref()
                .and_then(|m| m.components.engine.get(&platform))
            {
                if art
                    .dmrun_sha256
                    .as_deref()
                    .is_some_and(|d| d.trim().eq_ignore_ascii_case(&binary.sha256))
                {
                    id = Some(art.id.clone());
                    commit = Some(art.commit.clone());
                    version = Some(art.version.clone());
                    archive_sha256 = Some(art.sha256.to_ascii_lowercase());
                }
            }
        }

        let changed = st.last_known_good_engine.as_ref().is_none_or(|prev| {
            !prev.sha256.eq_ignore_ascii_case(&binary.sha256)
                || prev.release_dir != canon_dir.display().to_string()
        });
        st.last_known_good_engine = Some(LastKnownGoodEngine {
            release_dir: canon_dir.display().to_string(),
            binary_path: canon_bin.display().to_string(),
            sha256: binary.sha256.to_ascii_lowercase(),
            archive_sha256,
            id,
            commit,
            version,
            verified_at_ms: now_ms(),
            verified_by_instance: Some(instance_id.to_string()),
        });
        let _ = save_persisted_state(&self.state_path, &st);
        if changed {
            eprintln!(
                "[studio][platform-update] recorded last_known_good_engine from '{}' -> {} (sha256={})",
                instance_id,
                canon_dir.display(),
                short_sha(&binary.sha256),
            );
        }
    }

    fn is_known_good_binary_sha256(&self, sha256: &str) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_known_good_engine
            .as_ref()
            .is_some_and(|lkg| lkg.sha256.eq_ignore_ascii_case(sha256.trim()))
    }

    fn try_cold_start_rollback(
        &self,
        instance_id: &str,
        broken: &EngineBinaryInfo,
        prewarm_candidate: &dyn Fn(&Path) -> anyhow::Result<()>,
    ) -> anyhow::Result<Option<EngineRollbackOutcome>> {
        let Some(lkg) = self.last_known_good_engine() else {
            return Ok(None);
        };
        let lkg_dir = fs::canonicalize(&lkg.release_dir).with_context(|| {
            format!(
                "last_known_good_engine release dir missing: {}",
                lkg.release_dir
            )
        })?;
        let lkg_bin = fs::canonicalize(&lkg.binary_path)
            .or_else(|_| fs::canonicalize(resolve_release_binary_path(&lkg_dir)))
            .with_context(|| {
                format!(
                    "last_known_good_engine binary missing: {}",
                    lkg.binary_path
                )
            })?;
        if !lkg_dir.is_dir() || !lkg_bin.is_file() {
            bail!(
                "last_known_good_engine target invalid: {} / {}",
                lkg_dir.display(),
                lkg_bin.display()
            );
        }

        let broken_bin = fs::canonicalize(&broken.path).unwrap_or_else(|_| broken.path.clone());
        let broken_dir = broken_bin.parent().map(Path::to_path_buf);
        let game_active_dir = self
            .config
            .game_active_link
            .as_deref()
            .and_then(|l| fs::canonicalize(l).ok());

        let binary_differs = !broken.sha256.eq_ignore_ascii_case(&lkg.sha256)
            || broken_dir.as_deref() != Some(lkg_dir.as_path());
        let active_link_differs = game_active_dir
            .as_deref()
            .is_some_and(|d| d != lkg_dir.as_path());
        if !binary_differs && !active_link_differs {
            return Ok(None);
        }

        // Validate LKG binary cleanly BEFORE touching active links.
        verify_dmrun_binary(&lkg_bin)
            .context("last_known_good_engine binary failed --help sanity check")?;
        prewarm_candidate(&lkg_bin)
            .context("last_known_good_engine binary failed prewarm validation")?;

        let broken_marker = broken_dir
            .as_deref()
            .and_then(|d| fs::read_to_string(d.join(MANAGED_MARKER_FILENAME)).ok())
            .and_then(|s| serde_json::from_str::<ManagedReleaseMarker>(&s).ok());
        let platform = self.config.platform_key();

        let msg = {
            let _link_guard = self.link_lock.lock().unwrap_or_else(|e| e.into_inner());
            let mut rolled_links = Vec::new();
            if let Some(game_link) = self.config.game_active_link.as_deref() {
                atomic_write_symlink(game_link, &lkg_dir).with_context(|| {
                    format!(
                        "rollback game_active_link {} to LKG {}",
                        game_link.display(),
                        lkg_dir.display()
                    )
                })?;
                let link_bin = game_link.join(crate::platform_bin_name("dmrun"));
                if crate::is_executable_file(&link_bin) {
                    self.operator.set_dmrun_bin(link_bin);
                } else {
                    self.operator.set_dmrun_bin(lkg_bin.clone());
                }
                rolled_links.push("game");
            } else {
                self.operator.set_dmrun_bin(lkg_bin.clone());
            }

            if let Some(studio_link) = self.config.studio_active_link.as_deref() {
                let studio_canon = fs::canonicalize(studio_link).ok();
                let studio_on_broken = studio_canon.as_deref().is_some_and(|s| {
                    broken_dir.as_deref() == Some(s) || game_active_dir.as_deref() == Some(s)
                });
                if studio_on_broken {
                    atomic_write_symlink(studio_link, &lkg_dir).with_context(|| {
                        format!(
                            "rollback studio_active_link {} to LKG {}",
                            studio_link.display(),
                            lkg_dir.display()
                        )
                    })?;
                    rolled_links.push("studio");
                }
            }

            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let failed_archive_sha = broken_marker
                .as_ref()
                .map(|m| m.sha256.to_ascii_lowercase())
                .or_else(|| {
                    st.installed_engine.as_ref().and_then(|inst| {
                        let inst_dir = inst
                            .release_dir
                            .as_deref()
                            .and_then(|d| fs::canonicalize(d).ok());
                        (inst_dir.is_some() && inst_dir == broken_dir)
                            .then(|| inst.sha256.to_ascii_lowercase())
                    })
                })
                .or_else(|| {
                    st.last_manifest
                        .as_ref()
                        .and_then(|m| m.components.engine.get(&platform))
                        .filter(|art| {
                            art.dmrun_sha256
                                .as_deref()
                                .is_some_and(|d| d.trim().eq_ignore_ascii_case(&broken.sha256))
                        })
                        .map(|art| art.sha256.to_ascii_lowercase())
                })
                .unwrap_or_else(|| broken.sha256.to_ascii_lowercase());

            st.failed_engine_sha256 = Some(failed_archive_sha.clone());
            st.failed_engine_binary_sha256 = Some(broken.sha256.to_ascii_lowercase());

            if let Some(lkg_archive_sha) = lkg.archive_sha256.clone() {
                st.installed_engine = Some(InstalledComponent {
                    id: lkg.id.clone().unwrap_or_else(|| "last_known_good".to_string()),
                    commit: lkg.commit.clone().unwrap_or_default(),
                    version: lkg.version.clone().unwrap_or_default(),
                    sha256: lkg_archive_sha,
                    installed_at_ms: now_ms(),
                    release_dir: Some(lkg_dir.display().to_string()),
                });
            } else if st.installed_engine.as_ref().is_some_and(|inst| {
                inst.release_dir
                    .as_deref()
                    .and_then(|d| fs::canonicalize(d).ok())
                    == broken_dir
            }) {
                st.installed_engine = None;
            }

            let links_note = if rolled_links.is_empty() {
                "dmrun_bin".to_string()
            } else {
                rolled_links.join(",")
            };
            let msg = format!(
                "cold-start crash-limit rollback for '{instance_id}': restored LKG {} [links: {links_note}] (blacklisted {})",
                lkg_dir.display(),
                short_sha(&failed_archive_sha),
            );
            st.last_error = Some(msg.clone());
            st.history.insert(
                0,
                UpdateEvent {
                    ts_ms: now_ms(),
                    kind: "rollback".to_string(),
                    target: "engine".to_string(),
                    ok: true,
                    message: msg.clone(),
                    id: lkg.id.clone(),
                    commit: lkg.commit.clone(),
                },
            );
            st.history.truncate(MAX_HISTORY_EVENTS);
            let _ = save_persisted_state(&self.state_path, &st);
            msg
        };

        let _ = self.self_updater.check_staged_now();
        Ok(Some(EngineRollbackOutcome {
            binary_path: lkg_bin,
            release_dir: lkg_dir,
            message: msg,
        }))
    }
}

pub fn current_platform_key() -> String {
    let os = match std::env::consts::OS {
        "linux" => "linux",
        "windows" => "windows",
        "macos" => "macos",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "aarch64" => "aarch64",
        other => other,
    };
    format!("{os}-{arch}")
}

fn dmrun_bin_filename() -> &'static str {
    if cfg!(windows) {
        "dmrun.exe"
    } else {
        "dmrun"
    }
}

fn resolve_release_binary_path(link: &Path) -> PathBuf {
    if link.is_file() {
        return link.to_path_buf();
    }
    link.join(dmrun_bin_filename())
}

fn short_sha(s: &str) -> &str {
    let t = s.trim();
    if t.len() >= 7 {
        &t[..7]
    } else if t.is_empty() {
        "unknown"
    } else {
        t
    }
}

fn sanitize_release_id(raw: &str) -> String {
    let clean: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .take(64)
        .collect();
    if clean.is_empty() || clean.starts_with('.') {
        "release".to_string()
    } else {
        clean
    }
}

fn validate_sha256_hex(raw: &str) -> anyhow::Result<()> {
    let s = raw.trim();
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("expected 64-character hex sha256 digest");
    }
    Ok(())
}

fn is_loopback_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw) else {
        return false;
    };
    match parsed.host_str() {
        Some("127.0.0.1") | Some("localhost") | Some("[::1]") | Some("::1") => true,
        _ => false,
    }
}

fn validate_download_url(raw: &str) -> anyhow::Result<()> {
    let parsed = url::Url::parse(raw.trim()).context("malformed URL")?;
    match parsed.scheme() {
        "https" => Ok(()),
        "http" if is_loopback_url(raw) => Ok(()),
        other => bail!("unsupported download URL scheme '{other}' (https required)"),
    }
}

fn sha256_file(path: &Path) -> anyhow::Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_lower(&hasher.finalize()))
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn load_persisted_state(path: &Path) -> PersistedState {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_persisted_state(path: &Path, state: &PersistedState) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    write_json_atomic(path, state)
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> anyhow::Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let tmp = parent.join(format!(
        ".{}.tmp.{}.{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("state"),
        std::process::id(),
        now_ms()
    ));
    {
        let mut f = File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e
    })?;
    Ok(())
}

enum ManifestFetch {
    Updated {
        manifest: EngineManifest,
        etag: Option<String>,
    },
    NotModified,
}

fn http_get_following_redirects(
    initial_url: &str,
    etag: Option<&str>,
    auth_token: Option<&str>,
    timeout: Duration,
) -> anyhow::Result<ureq::Response> {
    validate_download_url(initial_url)?;
    let initial_host = url::Url::parse(initial_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase));
    let mut current_url = initial_url.to_string();

    for hop in 0..=MAX_REDIRECTS {
        let use_proxy = !is_loopback_url(&current_url);
        let send_auth = auth_token.filter(|_| {
            let cur_host = url::Url::parse(&current_url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_ascii_lowercase));
            cur_host.is_some() && cur_host == initial_host
        });

        let call_once = |proxy_from_env: bool| {
            let agent = ureq::AgentBuilder::new()
                .try_proxy_from_env(proxy_from_env)
                .redirects(0)
                .timeout(timeout)
                .build();
            let mut req = agent
                .get(&current_url)
                .set("User-Agent", "dmrun-studio-updater/1")
                .set("Accept", "application/json, application/octet-stream, */*");
            if hop == 0 {
                if let Some(tag) = etag {
                    req = req.set("If-None-Match", tag);
                }
            }
            if let Some(tok) = send_auth {
                req = req.set("Authorization", &format!("Bearer {tok}"));
            }
            req.call()
        };

        let result = match call_once(use_proxy) {
            Ok(resp) => Ok(resp),
            Err(ureq::Error::Transport(_)) if use_proxy => {
                // Retry direct once in case the configured local HTTP proxy is temporarily down.
                call_once(false)
            }
            Err(err) => Err(err),
        };

        let resp = match result {
            Ok(resp) => resp,
            Err(ureq::Error::Status(code, resp)) if code == 304 => return Ok(resp),
            Err(ureq::Error::Status(code, _)) => {
                bail!("HTTP {code} fetching {current_url}");
            }
            Err(ureq::Error::Transport(t)) => {
                bail!("network error fetching {current_url}: {t}");
            }
        };

        let status = resp.status();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            if hop == MAX_REDIRECTS {
                bail!("too many redirects fetching {initial_url}");
            }
            let loc = resp
                .header("Location")
                .context("redirect response missing Location header")?;
            let resolved = url::Url::parse(&current_url)
                .and_then(|base| base.join(loc))
                .context("invalid redirect Location URL")?;
            let next_url = resolved.to_string();
            validate_download_url(&next_url)?;
            current_url = next_url;
            continue;
        }
        return Ok(resp);
    }
    bail!("redirect loop fetching {initial_url}")
}

fn fetch_manifest_with_fallbacks(
    urls: &[String],
    etag: Option<&str>,
    auth_token: Option<&str>,
) -> anyhow::Result<ManifestFetch> {
    let mut last_err = None;
    for url in urls {
        match fetch_single_manifest(url, etag, auth_token) {
            Ok(res) => return Ok(res),
            Err(err) => {
                last_err = Some(err);
            }
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("no manifest URLs configured")))
}

fn fetch_single_manifest(
    url: &str,
    etag: Option<&str>,
    auth_token: Option<&str>,
) -> anyhow::Result<ManifestFetch> {
    let resp = http_get_following_redirects(url, etag, auth_token, Duration::from_secs(20))?;
    if resp.status() == 304 {
        return Ok(ManifestFetch::NotModified);
    }
    if resp.status() != 200 {
        bail!("unexpected HTTP {} from {url}", resp.status());
    }
    let next_etag = resp.header("ETag").map(str::to_string);
    let mut bytes = Vec::new();
    resp.into_reader()
        .take((MAX_MANIFEST_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .context("read manifest body")?;
    if bytes.len() > MAX_MANIFEST_BYTES {
        bail!("manifest exceeds {MAX_MANIFEST_BYTES} bytes");
    }
    let manifest: EngineManifest =
        serde_json::from_slice(&bytes).context("parse engine-manifest.json")?;
    if manifest.schema_version != 1 {
        bail!(
            "unsupported engine-manifest schema_version {} (expected 1)",
            manifest.schema_version
        );
    }
    Ok(ManifestFetch::Updated {
        manifest,
        etag: next_etag,
    })
}

fn download_verified_file(
    url: &str,
    dest: &Path,
    expected_sha256: &str,
    auth_token: Option<&str>,
) -> anyhow::Result<u64> {
    validate_sha256_hex(expected_sha256)?;
    let resp = http_get_following_redirects(url, None, auth_token, Duration::from_secs(180))?;
    if resp.status() != 200 {
        bail!("unexpected HTTP {} downloading {url}", resp.status());
    }
    let mut reader = resp.into_reader();
    let mut out = File::create(dest)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > MAX_ARCHIVE_BYTES {
            drop(out);
            let _ = fs::remove_file(dest);
            bail!("archive exceeds max size limit ({MAX_ARCHIVE_BYTES} bytes)");
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])?;
    }
    out.flush()?;
    out.sync_all()?;
    let actual = hex_lower(&hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_sha256.trim()) {
        drop(out);
        let _ = fs::remove_file(dest);
        bail!(
            "SHA-256 mismatch for {url}: expected {}, got {actual}",
            expected_sha256.trim()
        );
    }
    Ok(total)
}

/// Strictly safe POSIX/USTAR/GNU/PAX `.tar.gz` extractor.
/// Rejects path traversal (`..`), absolute paths, symlinks, hardlinks, devices, and bombs.
pub(crate) fn extract_targz_safely(archive_path: &Path, dest_dir: &Path) -> anyhow::Result<()> {
    let file = File::open(archive_path)?;
    let mut decoder = GzDecoder::new(BufReader::new(file));
    let mut header = [0u8; 512];
    let mut zero_blocks = 0u8;
    let mut total_bytes: u64 = 0;
    let mut total_files: usize = 0;
    let mut pending_gnu_longname: Option<String> = None;
    let mut pending_pax_path: Option<String> = None;
    let mut pending_pax_size: Option<u64> = None;
    let mut global_pax_path: Option<String> = None;

    loop {
        match read_exact_or_eof(&mut decoder, &mut header)? {
            false => break,
            true => {}
        }
        if header.iter().all(|&b| b == 0) {
            zero_blocks += 1;
            if zero_blocks >= 2 {
                break;
            }
            continue;
        }
        zero_blocks = 0;

        verify_tar_checksum(&header)?;
        let typeflag = header[156];
        let raw_size = parse_tar_number(&header[124..136])?;
        let size = pending_pax_size.take().unwrap_or(raw_size);
        let mode = parse_tar_number(&header[100..108]).unwrap_or(0o644) as u32;

        let ustar_name = parse_ustar_path(&header);
        let entry_name = pending_pax_path
            .take()
            .or_else(|| pending_gnu_longname.take())
            .or_else(|| global_pax_path.clone())
            .unwrap_or(ustar_name);

        let padded_rem = (512 - (size % 512)) % 512;

        match typeflag {
            b'L' => {
                // GNU long filename metadata block.
                if size > 64 * 1024 {
                    bail!("GNU longname entry too large ({size} bytes)");
                }
                let mut data = vec![0u8; size as usize];
                decoder.read_exact(&mut data)?;
                skip_bytes(&mut decoder, padded_rem)?;
                while data.last() == Some(&0) {
                    data.pop();
                }
                pending_gnu_longname =
                    Some(String::from_utf8(data).context("non-UTF8 GNU longname")?);
                continue;
            }
            b'x' | b'g' => {
                // PAX extended header (`<len> <key>=<value>\n`).
                if size > 256 * 1024 {
                    bail!("PAX header too large ({size} bytes)");
                }
                let mut data = vec![0u8; size as usize];
                decoder.read_exact(&mut data)?;
                skip_bytes(&mut decoder, padded_rem)?;
                let (pax_path, pax_size) = parse_pax_records(&data);
                if typeflag == b'x' {
                    if let Some(p) = pax_path {
                        pending_pax_path = Some(p);
                    }
                    if let Some(s) = pax_size {
                        pending_pax_size = Some(s);
                    }
                } else if let Some(p) = pax_path {
                    global_pax_path = Some(p);
                }
                continue;
            }
            b'0' | 0 => {
                // Regular file.
                let rel = sanitize_tar_rel_path(&entry_name)?;
                total_files += 1;
                if total_files > MAX_EXTRACTED_FILES {
                    bail!("archive exceeds max file count ({MAX_EXTRACTED_FILES})");
                }
                total_bytes = total_bytes.saturating_add(size);
                if total_bytes > MAX_EXTRACTED_BYTES {
                    bail!("archive exceeds max extracted size ({MAX_EXTRACTED_BYTES} bytes)");
                }
                let out_path = dest_dir.join(&rel);
                if let Some(parent) = out_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                let mut out = File::create(&out_path)?;
                let mut limited = (&mut decoder).take(size);
                let copied = io::copy(&mut limited, &mut out)?;
                if copied != size {
                    bail!("truncated tar entry '{entry_name}'");
                }
                out.flush()?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let perm = if mode & 0o111 != 0 { 0o755 } else { 0o644 };
                    fs::set_permissions(&out_path, fs::Permissions::from_mode(perm))?;
                }
                #[cfg(not(unix))]
                let _ = mode;
                skip_bytes(&mut decoder, padded_rem)?;
            }
            b'5' => {
                // Directory.
                let trimmed = entry_name.trim_end_matches('/');
                if !trimmed.is_empty() && trimmed != "." {
                    let rel = sanitize_tar_rel_path(trimmed)?;
                    fs::create_dir_all(dest_dir.join(rel))?;
                }
                if size > 0 {
                    skip_bytes(&mut decoder, size + padded_rem)?;
                }
            }
            other => {
                bail!(
                    "refusing unsupported tar entry type '{}' for '{}'",
                    other as char,
                    entry_name
                );
            }
        }
    }
    Ok(())
}

fn read_exact_or_eof(r: &mut impl Read, buf: &mut [u8]) -> io::Result<bool> {
    let mut read_so_far = 0;
    while read_so_far < buf.len() {
        let n = r.read(&mut buf[read_so_far..])?;
        if n == 0 {
            if read_so_far == 0 {
                return Ok(false);
            }
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "truncated tar block",
            ));
        }
        read_so_far += n;
    }
    Ok(true)
}

fn skip_bytes(r: &mut impl Read, mut remaining: u64) -> io::Result<()> {
    let mut sink = [0u8; 4096];
    while remaining > 0 {
        let chunk = (remaining as usize).min(sink.len());
        let n = r.read(&mut sink[..chunk])?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "unexpected EOF skipping tar padding",
            ));
        }
        remaining -= n as u64;
    }
    Ok(())
}

fn verify_tar_checksum(header: &[u8; 512]) -> anyhow::Result<()> {
    let expected = parse_tar_number(&header[148..156]).context("invalid tar header checksum")?;
    let mut unsigned_sum: u64 = 0;
    let mut signed_sum: i64 = 0;
    for (i, &b) in header.iter().enumerate() {
        let v = if (148..156).contains(&i) { b' ' } else { b };
        unsigned_sum += v as u64;
        signed_sum += (v as i8) as i64;
    }
    if expected != unsigned_sum && (expected as i64) != signed_sum {
        bail!("tar header checksum mismatch (expected {expected}, got {unsigned_sum})");
    }
    Ok(())
}

fn parse_tar_number(field: &[u8]) -> anyhow::Result<u64> {
    if field.first().is_some_and(|&b| b & 0x80 != 0) {
        // GNU base-256 big-endian encoding.
        let mut val: u64 = (field[0] & 0x7f) as u64;
        for &b in &field[1..] {
            val = val
                .checked_shl(8)
                .ok_or_else(|| anyhow::anyhow!("tar base-256 number overflow"))?
                | (b as u64);
        }
        return Ok(val);
    }
    let s = std::str::from_utf8(field)
        .context("non-UTF8 tar octal field")?
        .trim_matches(|c: char| c == '\0' || c.is_ascii_whitespace());
    if s.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(s, 8).with_context(|| format!("invalid tar octal field '{s}'"))
}

fn parse_ustar_path(header: &[u8; 512]) -> String {
    let name_end = header[0..100]
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(100);
    let name = String::from_utf8_lossy(&header[0..name_end]).into_owned();
    let is_ustar = &header[257..262] == b"ustar";
    if is_ustar {
        let prefix_end = header[345..500]
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(155);
        if prefix_end > 0 {
            let prefix = String::from_utf8_lossy(&header[345..345 + prefix_end]);
            return format!("{prefix}/{name}");
        }
    }
    name
}

fn parse_pax_records(data: &[u8]) -> (Option<String>, Option<u64>) {
    let mut path = None;
    let mut size = None;
    let mut pos = 0;
    while pos < data.len() {
        let Some(sp_rel) = data[pos..].iter().position(|&b| b == b' ') else {
            break;
        };
        let Ok(len_str) = std::str::from_utf8(&data[pos..pos + sp_rel]) else {
            break;
        };
        let Ok(rec_len) = len_str.parse::<usize>() else {
            break;
        };
        if rec_len == 0 || pos + rec_len > data.len() {
            break;
        }
        let body = &data[pos + sp_rel + 1..pos + rec_len];
        let body = body.strip_suffix(b"\n").unwrap_or(body);
        if let Ok(kv) = std::str::from_utf8(body) {
            if let Some((k, v)) = kv.split_once('=') {
                if k == "path" {
                    path = Some(v.to_string());
                } else if k == "size" {
                    if let Ok(parsed) = v.parse::<u64>() {
                        size = Some(parsed);
                    }
                }
            }
        }
        pos += rec_len;
    }
    (path, size)
}

fn sanitize_tar_rel_path(raw: &str) -> anyhow::Result<PathBuf> {
    if raw.contains('\0') || raw.contains('\\') {
        bail!("illegal character in tar path '{raw}'");
    }
    let trimmed = raw.trim_start_matches("./");
    if trimmed.is_empty() || trimmed.starts_with('/') {
        bail!("refusing absolute or empty tar path '{raw}'");
    }
    let mut out = PathBuf::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(seg) => out.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("refusing unsafe tar path '{raw}'");
            }
        }
    }
    if out.as_os_str().is_empty() {
        bail!("empty normalized tar path '{raw}'");
    }
    Ok(out)
}

fn unwrap_single_wrapper_dir(root: &Path, preserve_dist: bool) -> PathBuf {
    let mut cur = root.to_path_buf();
    loop {
        let Ok(rd) = fs::read_dir(&cur) else {
            break;
        };
        let entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
        if entries.len() == 1 && entries[0].path().is_dir() {
            let name = entries[0].file_name();
            if preserve_dist && name == "dist" {
                break;
            }
            cur = entries[0].path();
            continue;
        }
        break;
    }
    cur
}

fn is_valid_html_file(path: &Path) -> bool {
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    if bytes.is_empty() {
        return false;
    }
    let prefix = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_ascii_lowercase();
    prefix.contains("<!doctype html") || prefix.contains("<html")
}

fn validate_web_dist_dir(dist_dir: &Path) -> anyhow::Result<()> {
    if !dist_dir.is_dir() {
        bail!("staged dist directory missing: {}", dist_dir.display());
    }
    if dist_dir.join("dist").join("entry.js").is_file() {
        bail!("refusing double-nested dist/dist/entry.js inside staged dist directory");
    }
    for req in ["entry.js", "main.js", "auth.js"] {
        let f = dist_dir.join(req);
        let meta = fs::metadata(&f)
            .with_context(|| format!("missing required bundle file in dist/: {req}"))?;
        if !meta.is_file() || meta.len() == 0 {
            bail!("empty or invalid required bundle file in dist/: {req}");
        }
    }
    Ok(())
}

fn validate_studio_web_dir(web_dir: &Path) -> anyhow::Result<()> {
    if !web_dir.is_dir() {
        bail!("staged Studio web directory missing: {}", web_dir.display());
    }
    if !is_valid_html_file(&web_dir.join("index.html")) {
        bail!("staged Studio web/index.html missing or invalid");
    }
    let app_js = web_dir.join("app.js");
    let meta = fs::metadata(&app_js).context("staged Studio web/app.js missing")?;
    if !meta.is_file() || meta.len() == 0 {
        bail!("staged Studio web/app.js is empty");
    }
    Ok(())
}

fn copy_dir_contents(src: &Path, dst: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_contents(&from, &to)?;
        } else if ty.is_file() {
            fs::copy(&from, &to)?;
            #[cfg(unix)]
            {
                if let Ok(meta) = fs::metadata(&from) {
                    let _ = fs::set_permissions(&to, meta.permissions());
                }
            }
        }
    }
    Ok(())
}

/// Atomically deploy an extracted Web Client directory to `client_dir` (preserving host-specific
/// files like `brand/`, `tracker/`, `node_modules/`), with live HTTP 200 smoke verification and
/// automatic rollback on failure.
pub(crate) fn deploy_web_client_dir(
    extracted_root: &Path,
    client_dir: &Path,
    verify_url: Option<&str>,
) -> anyhow::Result<()> {
    let payload_root = unwrap_single_wrapper_dir(extracted_root, true);
    let (staged_dist, staged_index) =
        if payload_root.join("index.html").is_file() && payload_root.join("dist").join("entry.js").is_file() {
            (payload_root.join("dist"), Some(payload_root.join("index.html")))
        } else if payload_root.join("dist").join("entry.js").is_file() {
            (payload_root.join("dist"), None)
        } else if payload_root.join("entry.js").is_file() {
            (payload_root.clone(), None)
        } else {
            bail!(
                "unrecognized web client layout in {} (expected index.html + dist/entry.js, dist/entry.js, or flat entry.js)",
                payload_root.display()
            );
        };

    validate_web_dist_dir(&staged_dist)?;
    if let Some(idx) = staged_index.as_deref() {
        if !is_valid_html_file(idx) {
            bail!("staged index.html is empty or not valid HTML");
        }
    } else if !is_valid_html_file(&client_dir.join("index.html")) {
        bail!("target client_dir/index.html missing or invalid and payload has no index.html");
    }

    fs::create_dir_all(client_dir)?;
    let suffix = format!("{}.{}", std::process::id(), now_ms());
    let new_dist = client_dir.join(format!(".dist.new.{suffix}"));
    let new_index = client_dir.join(format!(".index.html.new.{suffix}"));
    let cleanup = || {
        let _ = fs::remove_dir_all(&new_dist);
        let _ = fs::remove_file(&new_index);
    };

    if let Err(err) = copy_dir_contents(&staged_dist, &new_dist)
        .and_then(|_| validate_web_dist_dir(&new_dist))
    {
        cleanup();
        return Err(err);
    }
    if let Some(idx) = staged_index.as_deref() {
        if let Err(err) = fs::copy(idx, &new_index) {
            cleanup();
            return Err(err).context("stage index.html on target filesystem");
        }
    }

    let live_dist = client_dir.join("dist");
    let prev_dist = client_dir.join("dist.prev");
    let live_index = client_dir.join("index.html");
    let prev_index = client_dir.join("index.html.prev");

    let had_old_dist = live_dist.is_dir();
    let had_old_index = live_index.is_file();
    let _ = fs::remove_dir_all(&prev_dist);

    if had_old_dist {
        if !try_rename_exchange(&live_dist, &new_dist) {
            fs::rename(&live_dist, &prev_dist).context("move live dist to dist.prev")?;
            if let Err(err) = fs::rename(&new_dist, &live_dist) {
                let _ = fs::rename(&prev_dist, &live_dist);
                cleanup();
                return Err(err).context("move new dist into place");
            }
        } else {
            // Exchanged atomically: `new_dist` now holds the old `dist`.
            let _ = fs::rename(&new_dist, &prev_dist);
        }
    } else if let Err(err) = fs::rename(&new_dist, &live_dist) {
        cleanup();
        return Err(err).context("move new dist into place");
    }

    let mut swapped_index = false;
    if staged_index.is_some() {
        let _ = fs::remove_file(&prev_index);
        if had_old_index {
            let _ = fs::copy(&live_index, &prev_index);
        }
        if let Err(err) = fs::rename(&new_index, &live_index) {
            // Roll back dist too.
            restore_web_client_prev(client_dir, had_old_dist, false, had_old_index);
            cleanup();
            return Err(err).context("swap index.html");
        }
        swapped_index = true;
    }

    let verify_result = verify_web_client_local(client_dir).and_then(|_| {
        if let Some(url) = verify_url {
            verify_web_client_http(url)
        } else {
            Ok(())
        }
    });

    if let Err(err) = verify_result {
        restore_web_client_prev(client_dir, had_old_dist, swapped_index, had_old_index);
        cleanup();
        bail!("post-swap verification failed (rolled back): {err:#}");
    }
    cleanup();
    Ok(())
}

fn restore_web_client_prev(
    client_dir: &Path,
    had_old_dist: bool,
    swapped_index: bool,
    had_old_index: bool,
) {
    let live_dist = client_dir.join("dist");
    let prev_dist = client_dir.join("dist.prev");
    if had_old_dist && prev_dist.is_dir() {
        if !try_rename_exchange(&live_dist, &prev_dist) {
            let _ = fs::remove_dir_all(&live_dist);
            let _ = fs::rename(&prev_dist, &live_dist);
        } else {
            let _ = fs::remove_dir_all(&prev_dist);
        }
    } else if !had_old_dist {
        let _ = fs::remove_dir_all(&live_dist);
    }

    if swapped_index {
        let live_index = client_dir.join("index.html");
        let prev_index = client_dir.join("index.html.prev");
        if had_old_index && prev_index.is_file() {
            let _ = fs::rename(&prev_index, &live_index);
        } else if !had_old_index {
            let _ = fs::remove_file(&live_index);
        }
    }
}

pub(crate) fn rollback_web_client_dir(
    client_dir: &Path,
    verify_url: Option<&str>,
) -> anyhow::Result<()> {
    let live_dist = client_dir.join("dist");
    let prev_dist = client_dir.join("dist.prev");
    if !prev_dist.is_dir() {
        bail!("no previous web client backup found at {}", prev_dist.display());
    }
    validate_web_dist_dir(&prev_dist).context("previous web client backup failed validation")?;

    if live_dist.is_dir() {
        if !try_rename_exchange(&live_dist, &prev_dist) {
            let tmp = client_dir.join(format!(".dist.rollback.{}", std::process::id()));
            let _ = fs::remove_dir_all(&tmp);
            fs::rename(&live_dist, &tmp)?;
            if let Err(err) = fs::rename(&prev_dist, &live_dist) {
                let _ = fs::rename(&tmp, &live_dist);
                return Err(err.into());
            }
            let _ = fs::rename(&tmp, &prev_dist);
        }
    } else {
        fs::rename(&prev_dist, &live_dist)?;
    }

    let live_index = client_dir.join("index.html");
    let prev_index = client_dir.join("index.html.prev");
    if prev_index.is_file() && is_valid_html_file(&prev_index) {
        let tmp_idx = client_dir.join(format!(".index.rollback.{}", std::process::id()));
        if live_index.is_file() {
            let _ = fs::copy(&live_index, &tmp_idx);
        }
        fs::rename(&prev_index, &live_index)?;
        if tmp_idx.is_file() {
            let _ = fs::rename(&tmp_idx, &prev_index);
        }
    }

    verify_web_client_local(client_dir)?;
    if let Some(url) = verify_url {
        verify_web_client_http(url)?;
    }
    Ok(())
}

fn verify_web_client_local(client_dir: &Path) -> anyhow::Result<()> {
    if !is_valid_html_file(&client_dir.join("index.html")) {
        bail!("local check failed: index.html missing or invalid");
    }
    validate_web_dist_dir(&client_dir.join("dist"))
}

fn verify_web_client_http(base_url: &str) -> anyhow::Result<()> {
    let base = base_url.trim_end_matches('/');
    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .redirects(2)
        .timeout(Duration::from_secs(8))
        .build();

    for route in ["/", "/dist/entry.js", "/dist/main.js", "/dist/auth.js"] {
        let mut ok = false;
        let mut last_status = 0u16;
        let url = format!("{base}{route}");
        for attempt in 0..3 {
            match agent.get(&url).set("Cache-Control", "no-cache").call() {
                Ok(resp) => {
                    last_status = resp.status();
                    if last_status == 200 {
                        let mut sample = Vec::new();
                        let _ = resp.into_reader().take(4096).read_to_end(&mut sample);
                        if !sample.is_empty() {
                            if route == "/" {
                                let lower = String::from_utf8_lossy(&sample).to_ascii_lowercase();
                                if lower.contains("<!doctype html") || lower.contains("<html") {
                                    ok = true;
                                    break;
                                }
                            } else {
                                ok = true;
                                break;
                            }
                        }
                    }
                }
                Err(ureq::Error::Status(code, _)) => last_status = code,
                Err(_) => last_status = 0,
            }
            if attempt < 2 {
                thread::sleep(Duration::from_millis(500));
            }
        }
        if !ok {
            bail!("HTTP smoke check failed for {url} (last status={last_status})");
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn try_rename_exchange(a: &Path, b: &Path) -> bool {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let Ok(ca) = CString::new(a.as_os_str().as_bytes()) else {
        return false;
    };
    let Ok(cb) = CString::new(b.as_os_str().as_bytes()) else {
        return false;
    };
    // RENAME_EXCHANGE = 2 on Linux.
    let rc = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            ca.as_ptr(),
            libc::AT_FDCWD,
            cb.as_ptr(),
            2u32,
        )
    };
    rc == 0
}

#[cfg(not(target_os = "linux"))]
fn try_rename_exchange(_a: &Path, _b: &Path) -> bool {
    false
}

fn ensure_executable_mode(path: &Path) -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Strictly verify a staged `dmrun` binary executes cleanly on this host (`--help` exits 0 and
/// prints `usage: dmrun`) before flipping any active symlink.
pub(crate) fn verify_dmrun_binary(bin: &Path) -> anyhow::Result<()> {
    if !bin.is_file() {
        bail!("staged dmrun binary not found: {}", bin.display());
    }
    let deadline = Instant::now() + BINARY_SANITY_TIMEOUT;
    let mut child = loop {
        let spawned = Command::new(bin)
            .arg("--help")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        match spawned {
            // A process forked while the file was being written holds it open until its own exec
            Err(e)
                if e.kind() == io::ErrorKind::ExecutableFileBusy && Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(25));
            }
            other => {
                break other.with_context(|| {
                    format!("failed to execute staged binary {}", bin.display())
                })?
            }
        }
    };

    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("staged binary {} timed out on --help check", bin.display());
        }
        thread::sleep(Duration::from_millis(25));
    };

    let mut out = String::new();
    if let Some(mut s) = child.stdout.take() {
        let _ = s.read_to_string(&mut out);
    }
    if let Some(mut s) = child.stderr.take() {
        let _ = s.read_to_string(&mut out);
    }
    // `dmrun --help` prints `usage: dmrun ...` and exits 2 (or 0 in newer/custom wrappers).
    // Reject any other exit code (e.g. 1, 126, 127), signal kills (None), or missing banner.
    let exit_ok = matches!(status.code(), Some(0) | Some(2));
    if !exit_ok {
        bail!(
            "staged binary {} failed --help check (status={status}): {}",
            bin.display(),
            out.trim()
        );
    }
    if !out.contains("usage: dmrun") {
        bail!(
            "staged binary {} did not emit expected 'usage: dmrun' banner",
            bin.display()
        );
    }
    Ok(())
}

fn previous_link_path(active_link: &Path) -> PathBuf {
    let parent = active_link.parent().unwrap_or_else(|| Path::new("."));
    let name = active_link
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("active");
    let prev_name = if let Some(stem) = name.strip_suffix("-active") {
        format!("{stem}-previous")
    } else {
        format!("{name}-previous")
    };
    parent.join(prev_name)
}

#[cfg(unix)]
fn atomic_write_symlink(link_path: &Path, target: &Path) -> anyhow::Result<()> {
    let parent = link_path
        .parent()
        .context("symlink path missing parent directory")?;
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(
        ".tmp-{}-{}-{}",
        link_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("link"),
        std::process::id(),
        now_ms()
    ));
    let _ = fs::remove_file(&tmp);
    std::os::unix::fs::symlink(target, &tmp)?;
    if let Err(err) = fs::rename(&tmp, link_path) {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    Ok(())
}

#[cfg(not(unix))]
fn atomic_write_symlink(_link_path: &Path, _target: &Path) -> anyhow::Result<()> {
    bail!("atomic symlink swap is only supported on Unix hosts")
}

fn atomic_flip_release_link(active_link: &Path, new_target: &Path) -> anyhow::Result<()> {
    let old_target = fs::canonicalize(active_link).ok();
    let new_canon = fs::canonicalize(new_target).unwrap_or_else(|_| new_target.to_path_buf());
    if let Some(old) = old_target {
        if old != new_canon && old.exists() {
            let prev = previous_link_path(active_link);
            atomic_write_symlink(&prev, &old)?;
        }
    }
    atomic_write_symlink(active_link, &new_canon)
}

fn rollback_release_link(active_link: &Path) -> anyhow::Result<()> {
    let prev_link = previous_link_path(active_link);
    let prev_target = fs::canonicalize(&prev_link)
        .with_context(|| format!("no previous release found at {}", prev_link.display()))?;
    let prev_bin = resolve_release_binary_path(&prev_target);
    verify_dmrun_binary(&prev_bin).context("previous release binary failed --help sanity check")?;
    let cur_target = fs::canonicalize(active_link).ok();
    atomic_write_symlink(active_link, &prev_target)?;
    if let Some(cur) = cur_target {
        if cur != prev_target && cur.exists() {
            let _ = atomic_write_symlink(&prev_link, &cur);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::net::TcpListener;
    use std::sync::atomic::AtomicUsize;

    fn build_targz(entries: &[(&str, &[u8], u32, u8)]) -> (tempfile::TempDir, PathBuf, String) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.tar.gz");
        let file = File::create(&path).unwrap();
        let mut gz = GzEncoder::new(file, Compression::default());
        for &(name, data, mode, typeflag) in entries {
            let mut hdr = [0u8; 512];
            let name_bytes = name.as_bytes();
            assert!(name_bytes.len() <= 100);
            hdr[..name_bytes.len()].copy_from_slice(name_bytes);
            write!(&mut hdr[100..107], "{:07o}", mode).unwrap();
            write!(&mut hdr[108..115], "{:07o}", 0u32).unwrap();
            write!(&mut hdr[116..123], "{:07o}", 0u32).unwrap();
            write!(&mut hdr[124..135], "{:011o}", data.len()).unwrap();
            write!(&mut hdr[136..147], "{:011o}", 1700000000u64).unwrap();
            hdr[148..156].fill(b' ');
            hdr[156] = typeflag;
            hdr[257..263].copy_from_slice(b"ustar\0");
            hdr[263..265].copy_from_slice(b"00");
            let sum: u64 = hdr.iter().map(|&b| b as u64).sum();
            write!(&mut hdr[148..154], "{:06o}", sum).unwrap();
            hdr[154] = 0;
            hdr[155] = b' ';
            gz.write_all(&hdr).unwrap();
            if !data.is_empty() {
                gz.write_all(data).unwrap();
                let pad = (512 - (data.len() % 512)) % 512;
                if pad > 0 {
                    gz.write_all(&vec![0u8; pad]).unwrap();
                }
            }
        }
        gz.write_all(&[0u8; 1024]).unwrap();
        gz.finish().unwrap();
        let sha = sha256_file(&path).unwrap();
        (dir, path, sha)
    }

    #[test]
    fn extract_targz_rejects_traversal_and_symlinks() {
        let (_d1, p1, _) = build_targz(&[("../escape.txt", b"bad", 0o644, b'0')]);
        let out1 = tempfile::tempdir().unwrap();
        assert!(extract_targz_safely(&p1, out1.path()).is_err());

        let (_d2, p2, _) = build_targz(&[("/etc/passwd", b"bad", 0o644, b'0')]);
        let out2 = tempfile::tempdir().unwrap();
        assert!(extract_targz_safely(&p2, out2.path()).is_err());

        let (_d3, p3, _) = build_targz(&[("evil_link", b"", 0o777, b'2')]);
        let out3 = tempfile::tempdir().unwrap();
        assert!(extract_targz_safely(&p3, out3.path()).is_err());
    }

    #[test]
    fn web_client_deploy_preserves_host_dirs_and_rolls_back_on_http_failure() {
        let client_dir = tempfile::tempdir().unwrap();
        // Existing host setup with brand/ and old bundle.
        fs::create_dir_all(client_dir.path().join("brand")).unwrap();
        fs::write(client_dir.path().join("brand/logo.txt"), b"keep-me").unwrap();
        fs::create_dir_all(client_dir.path().join("dist")).unwrap();
        fs::write(client_dir.path().join("index.html"), b"<!doctype html><html>old</html>").unwrap();
        fs::write(client_dir.path().join("dist/entry.js"), b"old-entry").unwrap();
        fs::write(client_dir.path().join("dist/main.js"), b"old-main").unwrap();
        fs::write(client_dir.path().join("dist/auth.js"), b"old-auth").unwrap();

        let (_td, archive, _) = build_targz(&[
            ("index.html", b"<!doctype html><html>new</html>", 0o644, b'0'),
            ("dist/entry.js", b"new-entry-stackSeq", 0o644, b'0'),
            ("dist/main.js", b"new-main", 0o644, b'0'),
            ("dist/auth.js", b"new-auth", 0o644, b'0'),
        ]);
        let ext = tempfile::tempdir().unwrap();
        extract_targz_safely(&archive, ext.path()).unwrap();

        // Failing HTTP mock -> must auto-rollback cleanly!
        let fail_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let fail_addr = fail_listener.local_addr().unwrap();
        let fail_server = tiny_http::Server::from_listener(fail_listener, None).unwrap();
        let fail_stop = Arc::new(AtomicBool::new(false));
        let fail_stop_t = Arc::clone(&fail_stop);
        let t1 = thread::spawn(move || {
            while !fail_stop_t.load(Ordering::Relaxed) {
                if let Ok(Some(req)) = fail_server.recv_timeout(Duration::from_millis(50)) {
                    let _ = req.respond(tiny_http::Response::empty(500));
                }
            }
        });

        let err = deploy_web_client_dir(
            ext.path(),
            client_dir.path(),
            Some(&format!("http://{fail_addr}")),
        );
        fail_stop.store(true, Ordering::Relaxed);
        let _ = t1.join();
        assert!(err.is_err(), "expected failed smoke check to error and rollback");
        assert_eq!(
            fs::read_to_string(client_dir.path().join("dist/entry.js")).unwrap(),
            "old-entry"
        );
        assert_eq!(
            fs::read_to_string(client_dir.path().join("brand/logo.txt")).unwrap(),
            "keep-me"
        );

        // Live HTTP mock serving client_dir -> succeeds and preserves brand/!
        let ok_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let ok_addr = ok_listener.local_addr().unwrap();
        let ok_server = tiny_http::Server::from_listener(ok_listener, None).unwrap();
        let ok_stop = Arc::new(AtomicBool::new(false));
        let ok_stop_t = Arc::clone(&ok_stop);
        let serve_root = client_dir.path().to_path_buf();
        let t2 = thread::spawn(move || {
            while !ok_stop_t.load(Ordering::Relaxed) {
                if let Ok(Some(req)) = ok_server.recv_timeout(Duration::from_millis(50)) {
                    let path = match req.url() {
                        "/" => serve_root.join("index.html"),
                        u => serve_root.join(u.trim_start_matches('/')),
                    };
                    if let Ok(data) = fs::read(&path) {
                        let _ = req.respond(tiny_http::Response::from_data(data));
                    } else {
                        let _ = req.respond(tiny_http::Response::empty(404));
                    }
                }
            }
        });

        deploy_web_client_dir(
            ext.path(),
            client_dir.path(),
            Some(&format!("http://{ok_addr}")),
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(client_dir.path().join("dist/entry.js")).unwrap(),
            "new-entry-stackSeq"
        );
        assert_eq!(
            fs::read_to_string(client_dir.path().join("brand/logo.txt")).unwrap(),
            "keep-me"
        );

        // Manual rollback restores old-entry cleanly!
        rollback_web_client_dir(client_dir.path(), Some(&format!("http://{ok_addr}"))).unwrap();
        assert_eq!(
            fs::read_to_string(client_dir.path().join("dist/entry.js")).unwrap(),
            "old-entry"
        );
        ok_stop.store(true, Ordering::Relaxed);
        let _ = t2.join();
    }

    #[cfg(unix)]
    #[test]
    fn platform_updater_end_to_end_web_client_engine_and_rollback() {
        let root = tempfile::tempdir().unwrap();
        let data_dir = root.path().join("data");
        let client_dir = root.path().join("client");
        let releases_dir = root.path().join("releases");
        let active_dir = root.path().join("active");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(client_dir.join("dist")).unwrap();
        fs::create_dir_all(&releases_dir).unwrap();
        fs::create_dir_all(&active_dir).unwrap();

        // Seed existing v1 release and active symlinks.
        let v1_dir = releases_dir.join("v1");
        fs::create_dir_all(v1_dir.join("web")).unwrap();
        let v1_script = b"#!/bin/sh\necho 'DMRun v1'\necho 'usage: dmrun run'\n";
        fs::write(v1_dir.join("dmrun"), v1_script).unwrap();
        ensure_executable_mode(&v1_dir.join("dmrun")).unwrap();
        fs::write(v1_dir.join("web/index.html"), b"<!doctype html><html>v1</html>").unwrap();
        fs::write(v1_dir.join("web/app.js"), b"console.log('v1');").unwrap();

        let game_link = active_dir.join("game");
        let studio_link = active_dir.join("studio");
        atomic_write_symlink(&game_link, &v1_dir).unwrap();
        atomic_write_symlink(&studio_link, &v1_dir).unwrap();

        // Seed existing web client v1.
        fs::write(client_dir.join("index.html"), b"<!doctype html><html>c1</html>").unwrap();
        fs::write(client_dir.join("dist/entry.js"), b"client-v1").unwrap();
        fs::write(client_dir.join("dist/main.js"), b"main-v1").unwrap();
        fs::write(client_dir.join("dist/auth.js"), b"auth-v1").unwrap();

        // Build v2 archives for web client & engine.
        let (_wd, web_tar, web_sha) = build_targz(&[
            ("index.html", b"<!doctype html><html>c2</html>", 0o644, b'0'),
            ("dist/entry.js", b"client-v2-stackSeq", 0o644, b'0'),
            ("dist/main.js", b"main-v2", 0o644, b'0'),
            ("dist/auth.js", b"auth-v2", 0o644, b'0'),
        ]);
        let v2_script = b"#!/bin/sh\necho 'DMRun v2' >&2\necho 'usage: dmrun studio' >&2\nexit 2\n";
        let (_ed, eng_tar, eng_sha) = build_targz(&[
            ("dmrun", v2_script, 0o755, b'0'),
            ("web/index.html", b"<!doctype html><html>studio-v2</html>", 0o644, b'0'),
            ("web/app.js", b"console.log('studio-v2');", 0o644, b'0'),
        ]);

        // Mock upstream release server with ETag support + live game client HTTP server.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tiny_http::Server::from_listener(listener, None).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_t = Arc::clone(&stop);
        let manifest_hits = Arc::new(AtomicUsize::new(0));
        let manifest_hits_t = Arc::clone(&manifest_hits);

        let web_bytes = fs::read(&web_tar).unwrap();
        let eng_bytes = fs::read(&eng_tar).unwrap();
        let manifest_json = serde_json::to_vec(&json!({
            "schema_version": 1,
            "channel": "main",
            "published_at": "2026-12-18T08:00:00Z",
            "commit": "abcdef1234567890abcdef1234567890abcdef12",
            "short_commit": "abcdef1",
            "version": "0.1.43+abcdef1",
            "components": {
                "web_client": {
                    "id": "20261218-abcdef1",
                    "commit": "abcdef1234567890abcdef1234567890abcdef12",
                    "version": "0.1.43+abcdef1",
                    "filename": "dmrun-web-client-abcdef1.tar.gz",
                    "url": format!("http://{addr}/web.tar.gz"),
                    "sha256": web_sha,
                    "size_bytes": web_bytes.len(),
                },
                "engine": {
                    "linux-x86_64": {
                        "id": "20261218-abcdef1",
                        "commit": "abcdef1234567890abcdef1234567890abcdef12",
                        "version": "0.1.43+abcdef1",
                        "filename": "dmrun-engine-linux-x86_64-abcdef1.tar.gz",
                        "url": format!("http://{addr}/engine.tar.gz"),
                        "sha256": eng_sha,
                        "size_bytes": eng_bytes.len(),
                        "includes_studio_web": true,
                    }
                }
            }
        }))
        .unwrap();

        let serve_client = client_dir.clone();
        let srv_thread = thread::spawn(move || {
            while !stop_t.load(Ordering::Relaxed) {
                let Ok(Some(req)) = server.recv_timeout(Duration::from_millis(40)) else {
                    continue;
                };
                match req.url() {
                    "/engine-manifest.json" => {
                        manifest_hits_t.fetch_add(1, Ordering::Relaxed);
                        let inm = req
                            .headers()
                            .iter()
                            .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case("If-None-Match"))
                            .map(|h| h.value.as_str());
                        if inm == Some("\"etag-v2\"") {
                            let _ = req.respond(tiny_http::Response::empty(304));
                        } else {
                            let resp = tiny_http::Response::from_data(manifest_json.clone())
                                .with_header(
                                    tiny_http::Header::from_bytes("ETag", "\"etag-v2\"").unwrap(),
                                );
                            let _ = req.respond(resp);
                        }
                    }
                    "/web.tar.gz" => {
                        let _ = req.respond(tiny_http::Response::from_data(web_bytes.clone()));
                    }
                    "/engine.tar.gz" => {
                        let _ = req.respond(tiny_http::Response::from_data(eng_bytes.clone()));
                    }
                    "/" => {
                        let data = fs::read(serve_client.join("index.html")).unwrap();
                        let _ = req.respond(tiny_http::Response::from_data(data));
                    }
                    u if u.starts_with("/dist/") => {
                        let data = fs::read(serve_client.join(u.trim_start_matches('/'))).unwrap();
                        let _ = req.respond(tiny_http::Response::from_data(data));
                    }
                    _ => {
                        let _ = req.respond(tiny_http::Response::empty(404));
                    }
                }
            }
        });

        let shutdown = Arc::new(AtomicBool::new(false));
        let operator = OperatorManager::new(
            data_dir.clone(),
            Some(v1_dir.join("dmrun")),
            Arc::clone(&shutdown),
            false,
        )
        .unwrap();
        let studio_exe_link = studio_link.join("dmrun");
        let self_updater = Arc::new(SelfUpdater::new(crate::self_update::SelfUpdateConfig {
            reboot_exe: Some(studio_exe_link),
            ..Default::default()
        }));
        assert!(!self_updater.check_staged_now());

        let updater = PlatformUpdater::new(
            PlatformUpdateConfig {
                channel: UpdateChannel::Main,
                manifest_urls: vec![format!("http://{addr}/engine-manifest.json")],
                poll_interval_secs: 0,
                auto_apply_web_client: true,
                auto_apply_engine: true,
                client_dir: Some(client_dir.clone()),
                client_verify_url: Some(format!("http://{addr}")),
                releases_dir: Some(releases_dir.clone()),
                game_active_link: Some(game_link.clone()),
                studio_active_link: Some(studio_link.clone()),
                keep_releases: 3,
                auth_token: None,
                platform_override: Some("linux-x86_64".to_string()),
            },
            data_dir.clone(),
            operator,
            Arc::clone(&self_updater),
            shutdown,
            false,
        );

        // Apply both Web Client and Engine!
        let res = updater.apply_now(ApplyTarget::All).unwrap();
        assert!(res.ok, "apply failed: {}", res.message);
        assert!(res.web_client_updated);
        assert!(res.engine_updated);

        // Web client updated on disk.
        assert_eq!(
            fs::read_to_string(client_dir.join("dist/entry.js")).unwrap(),
            "client-v2-stackSeq"
        );
        // Game & Studio symlinks flipped to v2, and SelfUpdater detected staged Studio binary!
        let v2_game = fs::canonicalize(&game_link).unwrap();
        let v2_studio = fs::canonicalize(&studio_link).unwrap();
        assert_eq!(v2_game, v2_studio);
        assert_ne!(v2_game, fs::canonicalize(&v1_dir).unwrap());
        assert!(self_updater.check_staged_now());
        assert_eq!(
            fs::canonicalize(previous_link_path(&game_link)).unwrap(),
            fs::canonicalize(&v1_dir).unwrap()
        );

        // Second check hits ETag 304 and does NOT re-apply!
        let res2 = updater.check_now(false, ApplyTarget::All).unwrap();
        assert!(!res2.web_client_updated);
        assert!(!res2.engine_updated);
        assert!(manifest_hits.load(Ordering::Relaxed) >= 2);

        // Rollback engine flips back to v1 and clears SelfUpdater staged_binary_pending!
        let rb = updater.rollback(RollbackTarget::Engine).unwrap();
        assert!(rb.ok);
        assert_eq!(
            fs::canonicalize(&game_link).unwrap(),
            fs::canonicalize(&v1_dir).unwrap()
        );
        assert_eq!(
            fs::canonicalize(&studio_link).unwrap(),
            fs::canonicalize(&v1_dir).unwrap()
        );
        assert!(!self_updater.check_staged_now());

        stop.store(true, Ordering::Relaxed);
        let _ = srv_thread.join();
    }

    #[cfg(unix)]
    #[test]
    fn corrupt_engine_binary_and_sha_mismatch_never_flip_symlinks_or_retry_storm() {
        let root = tempfile::tempdir().unwrap();
        let data_dir = root.path().join("data");
        let releases_dir = root.path().join("releases");
        let active_dir = root.path().join("active");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&releases_dir).unwrap();
        fs::create_dir_all(&active_dir).unwrap();

        let v1_dir = releases_dir.join("v1");
        fs::create_dir_all(&v1_dir).unwrap();
        fs::write(v1_dir.join("dmrun"), b"#!/bin/sh\necho 'usage: dmrun'\n").unwrap();
        ensure_executable_mode(&v1_dir.join("dmrun")).unwrap();
        let game_link = active_dir.join("game");
        atomic_write_symlink(&game_link, &v1_dir).unwrap();

        // Broken engine archive: binary exits 1 on --help.
        let (_ed, bad_tar, bad_sha) = build_targz(&[(
            "dmrun",
            b"#!/bin/sh\necho 'broken binary' >&2\nexit 1\n",
            0o755,
            b'0',
        )]);
        let bad_bytes = fs::read(&bad_tar).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tiny_http::Server::from_listener(listener, None).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_t = Arc::clone(&stop);
        let dl_hits = Arc::new(AtomicUsize::new(0));
        let dl_hits_t = Arc::clone(&dl_hits);

        let manifest_json = serde_json::to_vec(&json!({
            "schema_version": 1,
            "channel": "main",
            "published_at": "2026-12-18T08:00:00Z",
            "commit": "deadbeef1234567890deadbeef1234567890dead",
            "short_commit": "deadbee",
            "version": "0.1.43+deadbee",
            "components": {
                "engine": {
                    "linux-x86_64": {
                        "id": "20261218-deadbee",
                        "commit": "deadbeef1234567890deadbeef1234567890dead",
                        "version": "0.1.43+deadbee",
                        "filename": "dmrun-engine-bad.tar.gz",
                        "url": format!("http://{addr}/bad.tar.gz"),
                        "sha256": bad_sha,
                        "size_bytes": bad_bytes.len(),
                        "includes_studio_web": false,
                    }
                }
            }
        }))
        .unwrap();

        let srv_thread = thread::spawn(move || {
            while !stop_t.load(Ordering::Relaxed) {
                let Ok(Some(req)) = server.recv_timeout(Duration::from_millis(40)) else {
                    continue;
                };
                match req.url() {
                    "/manifest.json" => {
                        let _ = req.respond(tiny_http::Response::from_data(manifest_json.clone()));
                    }
                    "/bad.tar.gz" => {
                        dl_hits_t.fetch_add(1, Ordering::Relaxed);
                        let _ = req.respond(tiny_http::Response::from_data(bad_bytes.clone()));
                    }
                    _ => {
                        let _ = req.respond(tiny_http::Response::empty(404));
                    }
                }
            }
        });

        let shutdown = Arc::new(AtomicBool::new(false));
        let operator = OperatorManager::new(
            data_dir.clone(),
            Some(v1_dir.join("dmrun")),
            Arc::clone(&shutdown),
            false,
        )
        .unwrap();
        let self_updater = Arc::new(SelfUpdater::new(crate::self_update::SelfUpdateConfig::default()));
        let updater = PlatformUpdater::new(
            PlatformUpdateConfig {
                channel: UpdateChannel::Main,
                manifest_urls: vec![format!("http://{addr}/manifest.json")],
                poll_interval_secs: 0,
                auto_apply_web_client: false,
                auto_apply_engine: true,
                client_dir: None,
                client_verify_url: None,
                releases_dir: Some(releases_dir.clone()),
                game_active_link: Some(game_link.clone()),
                studio_active_link: None,
                keep_releases: 3,
                auth_token: None,
                platform_override: Some("linux-x86_64".to_string()),
            },
            data_dir,
            operator,
            self_updater,
            shutdown,
            false,
        );

        // Automatic poll attempts download once, rejects failing binary, keeps game_link at v1.
        let r1 = updater
            .run_check_and_maybe_apply(true, ApplyTarget::All, false)
            .unwrap();
        assert!(!r1.ok);
        assert!(!r1.engine_updated);
        assert_eq!(
            fs::canonicalize(&game_link).unwrap(),
            fs::canonicalize(&v1_dir).unwrap()
        );
        assert_eq!(dl_hits.load(Ordering::Relaxed), 1);

        // Next automatic poll MUST NOT re-download the same failed SHA-256!
        let r2 = updater
            .run_check_and_maybe_apply(true, ApplyTarget::All, false)
            .unwrap();
        assert!(r2.ok);
        assert!(!r2.engine_updated);
        assert_eq!(dl_hits.load(Ordering::Relaxed), 1);

        stop.store(true, Ordering::Relaxed);
        let _ = srv_thread.join();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn engine_check_waits_while_the_new_binary_is_still_open_for_writing() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("dmrun");
        fs::write(&bin, "#!/bin/sh\necho 'usage: dmrun run'\n").unwrap();
        ensure_executable_mode(&bin).unwrap();
        let writer = fs::OpenOptions::new().write(true).open(&bin).unwrap();
        let holder = thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            drop(writer);
        });
        let checked = verify_dmrun_binary(&bin);
        holder.join().unwrap();
        checked.unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn apply_engine_repoints_operator_dmrun_bin_to_game_active_link() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let releases_dir = tmp.path().join("releases");
        let active_dir = tmp.path().join("active");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&releases_dir).unwrap();
        fs::create_dir_all(&active_dir).unwrap();

        let v1_dir = releases_dir.join("v1");
        fs::create_dir_all(&v1_dir).unwrap();
        let v1_bin = v1_dir.join("dmrun");
        fs::write(&v1_bin, "#!/bin/sh\necho dmrun-v1\n").unwrap();
        fs::set_permissions(&v1_bin, fs::Permissions::from_mode(0o755)).unwrap();
        let game_link = active_dir.join("game");
        atomic_flip_release_link(&game_link, &v1_dir).unwrap();

        let (_tar_tmp, v2_tar_path, v2_sha) = build_targz(&[(
            "dmrun",
            b"#!/bin/sh\necho 'DMRun v2'\necho 'usage: dmrun run'\n",
            0o755,
            b'0',
        )]);
        let v2_tar = fs::read(&v2_tar_path).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tiny_http::Server::from_listener(listener, None).unwrap();
        let manifest_str = serde_json::json!({
            "schema_version": 1,
            "channel": "main",
            "published_at": "2026-12-23T15:00:00Z",
            "commit": "abcdef1234567890abcdef1234567890abcdef12",
            "short_commit": "abcdef1",
            "version": "0.1.67+abcdef1",
            "components": {
                "engine": {
                    "linux-x86_64": {
                        "id": "20261223-abcdef1",
                        "commit": "abcdef1234567890abcdef1234567890abcdef12",
                        "version": "0.1.67+abcdef1",
                        "filename": "dmrun-engine-v2.tar.gz",
                        "url": format!("http://{addr}/v2.tar.gz"),
                        "sha256": v2_sha,
                        "size_bytes": v2_tar.len(),
                        "includes_studio_web": false
                    }
                }
            }
        })
        .to_string();

        let stop = Arc::new(AtomicBool::new(false));
        let stop_t = Arc::clone(&stop);
        let srv_thread = std::thread::spawn(move || {
            while !stop_t.load(Ordering::Relaxed) {
                let Ok(Some(req)) = srv.recv_timeout(Duration::from_millis(50)) else {
                    continue;
                };
                match req.url() {
                    "/manifest.json" => {
                        let _ = req.respond(tiny_http::Response::from_string(manifest_str.clone()));
                    }
                    "/v2.tar.gz" => {
                        let _ = req.respond(tiny_http::Response::from_data(v2_tar.clone()));
                    }
                    _ => {
                        let _ = req.respond(tiny_http::Response::empty(404));
                    }
                }
            }
        });

        // Simulate Studio starting with a pinned canonical path to v1 (like std::env::current_exe()).
        let shutdown = Arc::new(AtomicBool::new(false));
        let operator = OperatorManager::new(
            data_dir.clone(),
            Some(fs::canonicalize(&v1_bin).unwrap()),
            Arc::clone(&shutdown),
            false,
        )
        .unwrap();
        let self_updater = Arc::new(SelfUpdater::new(crate::self_update::SelfUpdateConfig::default()));
        let updater = PlatformUpdater::new(
            PlatformUpdateConfig {
                channel: UpdateChannel::Main,
                manifest_urls: vec![format!("http://{addr}/manifest.json")],
                poll_interval_secs: 0,
                auto_apply_web_client: false,
                auto_apply_engine: true,
                client_dir: None,
                client_verify_url: None,
                releases_dir: Some(releases_dir.clone()),
                game_active_link: Some(game_link.clone()),
                studio_active_link: None,
                keep_releases: 3,
                auth_token: None,
                platform_override: Some("linux-x86_64".to_string()),
            },
            data_dir,
            Arc::clone(&operator),
            self_updater,
            shutdown,
            false,
        );

        let res = updater
            .run_check_and_maybe_apply(true, ApplyTarget::Engine, false)
            .unwrap();
        assert!(res.ok);
        assert!(res.engine_updated);
        // Operator must now point at the uncanonicalized game_active_link/dmrun so resolve_binary() sees v2!
        let op_bin = operator.dmrun_bin().unwrap();
        assert_eq!(op_bin, game_link.join("dmrun"));
        assert_ne!(
            fs::canonicalize(&op_bin).unwrap(),
            fs::canonicalize(&v1_bin).unwrap()
        );

        stop.store(true, Ordering::Relaxed);
        let _ = srv_thread.join();
    }

    #[cfg(unix)]
    #[test]
    fn pre_flip_compile_gate_rejects_failing_engine_without_flipping_links_or_arming_self_updater() {
        use crate::operator::store::CreateInstanceRequest;

        let root = tempfile::tempdir().unwrap();
        let data_dir = root.path().join("data");
        let releases_dir = root.path().join("releases");
        let active_dir = root.path().join("active");
        let worktree_cache = root.path().join("wt-cache");
        let worktree_nocache = root.path().join("wt-nocache");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&releases_dir).unwrap();
        fs::create_dir_all(&active_dir).unwrap();
        fs::create_dir_all(&worktree_cache).unwrap();
        fs::create_dir_all(&worktree_nocache).unwrap();
        fs::write(worktree_cache.join("tgstation.dme"), "// dummy dme\n").unwrap();
        fs::write(worktree_nocache.join("tgstation.dme"), "// dummy dme\n").unwrap();

        // Seed v0 (previous) and v1 (active) releases.
        let v0_dir = releases_dir.join("v0");
        let v1_dir = releases_dir.join("v1");
        fs::create_dir_all(v0_dir.join("web")).unwrap();
        fs::create_dir_all(v1_dir.join("web")).unwrap();
        let good_script = b"#!/bin/sh\nif [ \"$1\" = \"--help\" ]; then echo 'usage: dmrun run'; exit 0; fi\nif [ \"$1\" = \"prewarm\" ]; then exit 0; fi\nexit 0\n";
        fs::write(v0_dir.join("dmrun"), good_script).unwrap();
        fs::write(v1_dir.join("dmrun"), good_script).unwrap();
        ensure_executable_mode(&v0_dir.join("dmrun")).unwrap();
        ensure_executable_mode(&v1_dir.join("dmrun")).unwrap();
        fs::write(v1_dir.join("web/index.html"), b"<!doctype html><html>v1</html>").unwrap();
        fs::write(v1_dir.join("web/app.js"), b"console.log('v1');").unwrap();

        let game_link = active_dir.join("game-active");
        let studio_link = active_dir.join("studio-active");
        atomic_write_symlink(&previous_link_path(&game_link), &v0_dir).unwrap();
        atomic_write_symlink(&previous_link_path(&studio_link), &v0_dir).unwrap();
        atomic_write_symlink(&game_link, &v1_dir).unwrap();
        atomic_write_symlink(&studio_link, &v1_dir).unwrap();

        // Build v2 archive: `--help` PASSES, `prewarm` FAILS with a DM compile diagnostic!
        let bad_v2_script = b"#!/bin/sh\nif [ \"$1\" = \"--help\" ]; then echo 'usage: dmrun run'; exit 0; fi\nif [ \"$1\" = \"prewarm\" ]; then echo 'fatal DM syntax error in code/game/foo.dm:42' >&2; exit 1; fi\nexit 0\n";
        let (_ed, v2_tar, v2_sha) = build_targz(&[
            ("dmrun", bad_v2_script, 0o755, b'0'),
            ("web/index.html", b"<!doctype html><html>v2</html>", 0o644, b'0'),
            ("web/app.js", b"console.log('v2');", 0o644, b'0'),
        ]);
        let v2_bytes = fs::read(&v2_tar).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tiny_http::Server::from_listener(listener, None).unwrap();
        let manifest_json = serde_json::to_vec(&json!({
            "schema_version": 1,
            "channel": "main",
            "published_at": "2026-12-25T07:00:00Z",
            "commit": "badc0ffe1234567890badc0ffe1234567890badc",
            "short_commit": "badc0ff",
            "version": "0.1.70+badc0ff",
            "components": {
                "engine": {
                    "linux-x86_64": {
                        "id": "20261225-badc0ff",
                        "commit": "badc0ffe1234567890badc0ffe1234567890badc",
                        "version": "0.1.70+badc0ff",
                        "filename": "dmrun-engine-v2-bad.tar.gz",
                        "url": format!("http://{addr}/v2.tar.gz"),
                        "sha256": v2_sha,
                        "size_bytes": v2_bytes.len(),
                        "includes_studio_web": true
                    }
                }
            }
        }))
        .unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let stop_t = Arc::clone(&stop);
        let dl_hits = Arc::new(AtomicUsize::new(0));
        let dl_hits_t = Arc::clone(&dl_hits);
        let srv_thread = thread::spawn(move || {
            while !stop_t.load(Ordering::Relaxed) {
                let Ok(Some(req)) = srv.recv_timeout(Duration::from_millis(40)) else {
                    continue;
                };
                match req.url() {
                    "/manifest.json" => {
                        let _ = req.respond(tiny_http::Response::from_data(manifest_json.clone()));
                    }
                    "/v2.tar.gz" => {
                        dl_hits_t.fetch_add(1, Ordering::Relaxed);
                        let _ = req.respond(tiny_http::Response::from_data(v2_bytes.clone()));
                    }
                    _ => {
                        let _ = req.respond(tiny_http::Response::empty(404));
                    }
                }
            }
        });

        let shutdown = Arc::new(AtomicBool::new(false));
        let operator = OperatorManager::new(
            data_dir.clone(),
            Some(game_link.join("dmrun")),
            Arc::clone(&shutdown),
            false,
        )
        .unwrap();
        operator
            .store
            .create(CreateInstanceRequest {
                id: Some("prod-alpha".into()),
                name: "Prod Alpha".into(),
                worktree_dir: Some(worktree_cache.to_string_lossy().into_owned()),
                dme_path: Some("tgstation.dme".into()),
                http_port: Some(18381),
                auto_start: Some(true),
                no_cache: Some(false),
                ..Default::default()
            })
            .unwrap();
        operator
            .store
            .create(CreateInstanceRequest {
                id: Some("prod-nocache".into()),
                name: "Prod NoCache".into(),
                worktree_dir: Some(worktree_nocache.to_string_lossy().into_owned()),
                dme_path: Some("tgstation.dme".into()),
                http_port: Some(18382),
                auto_start: Some(true),
                no_cache: Some(true),
                ..Default::default()
            })
            .unwrap();

        let self_updater = Arc::new(SelfUpdater::new(crate::self_update::SelfUpdateConfig {
            reboot_exe: Some(studio_link.join("dmrun")),
            auto_restart_on_round_swap: true,
            auto_restart_idle_secs: 1,
            ..Default::default()
        }));
        assert!(!self_updater.check_staged_now());

        let updater = PlatformUpdater::new(
            PlatformUpdateConfig {
                channel: UpdateChannel::Main,
                manifest_urls: vec![format!("http://{addr}/manifest.json")],
                poll_interval_secs: 0,
                auto_apply_web_client: false,
                auto_apply_engine: true,
                client_dir: None,
                client_verify_url: None,
                releases_dir: Some(releases_dir.clone()),
                game_active_link: Some(game_link.clone()),
                studio_active_link: Some(studio_link.clone()),
                keep_releases: 3,
                auth_token: None,
                platform_override: Some("linux-x86_64".to_string()),
            },
            data_dir,
            Arc::clone(&operator),
            Arc::clone(&self_updater),
            shutdown,
            false,
        );

        let res = updater
            .run_check_and_maybe_apply(true, ApplyTarget::Engine, false)
            .unwrap();
        assert!(!res.ok, "expected pre-flip compile gate failure");
        assert!(!res.engine_updated);
        assert!(
            res.message.contains("prod-alpha") && res.message.contains("fatal DM syntax error"),
            "expected failing instance ID and diagnostic stderr in message, got: {}",
            res.message
        );

        // Symlinks, *-previous, installed_engine, and SelfUpdater MUST remain completely untouched!
        assert_eq!(
            fs::canonicalize(&game_link).unwrap(),
            fs::canonicalize(&v1_dir).unwrap()
        );
        assert_eq!(
            fs::canonicalize(&studio_link).unwrap(),
            fs::canonicalize(&v1_dir).unwrap()
        );
        assert_eq!(
            fs::canonicalize(previous_link_path(&game_link)).unwrap(),
            fs::canonicalize(&v0_dir).unwrap()
        );
        assert_eq!(
            fs::canonicalize(previous_link_path(&studio_link)).unwrap(),
            fs::canonicalize(&v0_dir).unwrap()
        );
        assert!(
            !self_updater.check_staged_now(),
            "SelfUpdater must not see a staged binary when compile gate failed"
        );

        let status = updater.status_json();
        assert!(status["targets"]["engine"]["installed"].is_null());
        assert_eq!(
            status["targets"]["engine"]["failed_sha256"].as_str(),
            Some(v2_sha.as_str())
        );
        assert!(
            status["history"][0]["ok"] == false
                && status["history"][0]["message"]
                    .as_str()
                    .unwrap_or("")
                    .contains("prod-alpha")
        );

        // Rejected staging directory must be cleaned up (only v0 and v1 remain in releases_dir).
        let remaining_dirs: Vec<String> = fs::read_dir(&releases_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            !remaining_dirs.iter().any(|n| n.starts_with("studio-") || n.starts_with(".studio-")),
            "rejected staged dir leaked in releases_dir: {remaining_dirs:?}"
        );

        // Instance Studio logs must record the compile-gate failure diagnostic.
        let logs = operator.supervisor.log_hub("prod-alpha").snapshot(50, 0);
        assert!(
            logs.iter()
                .any(|l| l.text.contains("compile gate FAILED") && l.text.contains("fatal DM syntax error")),
            "expected diagnostic in instance studio logs: {logs:?}"
        );

        // Subsequent automatic poll skips the blacklisted failed_engine_sha256 without re-downloading.
        assert_eq!(dl_hits.load(Ordering::Relaxed), 1);
        let res2 = updater
            .run_check_and_maybe_apply(true, ApplyTarget::Engine, false)
            .unwrap();
        assert!(res2.ok);
        assert!(!res2.engine_updated);
        assert_eq!(dl_hits.load(Ordering::Relaxed), 1);

        stop.store(true, Ordering::Relaxed);
        let _ = srv_thread.join();
    }

    #[cfg(unix)]
    #[test]
    fn pre_flip_compile_gate_passes_for_cache_and_no_cache_instances_and_flips_links() {
        use crate::operator::store::CreateInstanceRequest;

        let root = tempfile::tempdir().unwrap();
        let data_dir = root.path().join("data");
        let releases_dir = root.path().join("releases");
        let active_dir = root.path().join("active");
        let wt_cache = root.path().join("wt-cache");
        let wt_nocache = root.path().join("wt-nocache");
        let wt_ext = root.path().join("wt-ext");
        let trace_log = root.path().join("prewarm-trace.log");
        for d in [&data_dir, &releases_dir, &active_dir, &wt_cache, &wt_nocache, &wt_ext] {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(wt_cache.join("alpha.dme"), "// alpha\n").unwrap();
        fs::write(wt_nocache.join("beta.dme"), "// beta\n").unwrap();
        fs::write(wt_ext.join("ext.dme"), "// ext\n").unwrap();

        let v1_dir = releases_dir.join("v1");
        fs::create_dir_all(v1_dir.join("web")).unwrap();
        fs::write(v1_dir.join("dmrun"), b"#!/bin/sh\necho 'usage: dmrun run'\n").unwrap();
        ensure_executable_mode(&v1_dir.join("dmrun")).unwrap();
        fs::write(v1_dir.join("web/index.html"), b"<!doctype html><html>v1</html>").unwrap();
        fs::write(v1_dir.join("web/app.js"), b"console.log('v1');").unwrap();

        let game_link = active_dir.join("game-active");
        let studio_link = active_dir.join("studio-active");
        atomic_write_symlink(&game_link, &v1_dir).unwrap();
        atomic_write_symlink(&studio_link, &v1_dir).unwrap();

        let v2_script = format!(
            "#!/bin/sh\nif [ \"$1\" = \"--help\" ]; then echo 'usage: dmrun run'; exit 0; fi\nif [ \"$1\" = \"prewarm\" ]; then\n  echo \"PREWARM dme=$2 cache=$DMRUN_CACHE dir=$DMRUN_CACHE_DIR\" >> '{}'\n  exit 0\nfi\nexit 0\n",
            trace_log.display()
        );
        let (_ed, v2_tar, v2_sha) = build_targz(&[
            ("dmrun", v2_script.as_bytes(), 0o755, b'0'),
            ("web/index.html", b"<!doctype html><html>v2</html>", 0o644, b'0'),
            ("web/app.js", b"console.log('v2');", 0o644, b'0'),
        ]);
        let v2_bytes = fs::read(&v2_tar).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tiny_http::Server::from_listener(listener, None).unwrap();
        let manifest_json = serde_json::to_vec(&json!({
            "schema_version": 1,
            "channel": "main",
            "published_at": "2026-12-25T07:00:00Z",
            "commit": "1111222233334444555566667777888899990000",
            "short_commit": "1111222",
            "version": "0.1.71+1111222",
            "components": {
                "engine": {
                    "linux-x86_64": {
                        "id": "20261225-1111222",
                        "commit": "1111222233334444555566667777888899990000",
                        "version": "0.1.71+1111222",
                        "filename": "dmrun-engine-v2-good.tar.gz",
                        "url": format!("http://{addr}/v2.tar.gz"),
                        "sha256": v2_sha,
                        "size_bytes": v2_bytes.len(),
                        "includes_studio_web": true
                    }
                }
            }
        }))
        .unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let stop_t = Arc::clone(&stop);
        let srv_thread = thread::spawn(move || {
            while !stop_t.load(Ordering::Relaxed) {
                let Ok(Some(req)) = srv.recv_timeout(Duration::from_millis(40)) else {
                    continue;
                };
                match req.url() {
                    "/manifest.json" => {
                        let _ = req.respond(tiny_http::Response::from_data(manifest_json.clone()));
                    }
                    "/v2.tar.gz" => {
                        let _ = req.respond(tiny_http::Response::from_data(v2_bytes.clone()));
                    }
                    _ => {
                        let _ = req.respond(tiny_http::Response::empty(404));
                    }
                }
            }
        });

        let shutdown = Arc::new(AtomicBool::new(false));
        let operator = OperatorManager::new(
            data_dir.clone(),
            Some(game_link.join("dmrun")),
            Arc::clone(&shutdown),
            false,
        )
        .unwrap();
        operator
            .store
            .create(CreateInstanceRequest {
                id: Some("managed-cache".into()),
                name: "Managed Cache".into(),
                worktree_dir: Some(wt_cache.to_string_lossy().into_owned()),
                dme_path: Some("alpha.dme".into()),
                http_port: Some(18383),
                auto_start: Some(true),
                no_cache: Some(false),
                ..Default::default()
            })
            .unwrap();
        operator
            .store
            .create(CreateInstanceRequest {
                id: Some("managed-nocache".into()),
                name: "Managed NoCache".into(),
                worktree_dir: Some(wt_nocache.to_string_lossy().into_owned()),
                dme_path: Some("beta.dme".into()),
                http_port: Some(18384),
                auto_start: Some(true),
                no_cache: Some(true),
                ..Default::default()
            })
            .unwrap();
        operator
            .store
            .create(CreateInstanceRequest {
                id: Some("external-skip".into()),
                name: "External".into(),
                worktree_dir: Some(wt_ext.to_string_lossy().into_owned()),
                dme_path: Some("ext.dme".into()),
                http_port: Some(18385),
                auto_start: Some(true),
                external_managed: Some(true),
                ..Default::default()
            })
            .unwrap();

        let self_updater = Arc::new(SelfUpdater::new(crate::self_update::SelfUpdateConfig {
            reboot_exe: Some(studio_link.join("dmrun")),
            ..Default::default()
        }));
        let updater = PlatformUpdater::new(
            PlatformUpdateConfig {
                channel: UpdateChannel::Main,
                manifest_urls: vec![format!("http://{addr}/manifest.json")],
                poll_interval_secs: 0,
                auto_apply_web_client: false,
                auto_apply_engine: true,
                client_dir: None,
                client_verify_url: None,
                releases_dir: Some(releases_dir.clone()),
                game_active_link: Some(game_link.clone()),
                studio_active_link: Some(studio_link.clone()),
                keep_releases: 3,
                auth_token: None,
                platform_override: Some("linux-x86_64".to_string()),
            },
            data_dir,
            Arc::clone(&operator),
            Arc::clone(&self_updater),
            shutdown,
            false,
        );

        let res = updater.apply_now(ApplyTarget::Engine).unwrap();
        assert!(res.ok, "apply failed: {}", res.message);
        assert!(res.engine_updated);

        // Both links flipped to v2, *-previous points to v1, and SelfUpdater sees verified v2.
        let v2_game = fs::canonicalize(&game_link).unwrap();
        let v2_studio = fs::canonicalize(&studio_link).unwrap();
        assert_eq!(v2_game, v2_studio);
        assert_ne!(v2_game, fs::canonicalize(&v1_dir).unwrap());
        assert_eq!(
            fs::canonicalize(previous_link_path(&game_link)).unwrap(),
            fs::canonicalize(&v1_dir).unwrap()
        );
        assert!(self_updater.check_staged_now());

        let live_mapping = crate::live_mapping::LiveMappingManager::new();
        let worlds = crate::preview::Worlds::default();
        let busy = self_updater.busy_reasons(&operator, &live_mapping, &worlds, false);
        assert!(
            !busy.contains(&"staged_engine_unverified"),
            "verified engine must not be marked unverified: {busy:?}"
        );

        // Confirm both managed instances ran prewarm (no_cache got DMRUN_CACHE=1 + temp dir),
        // while external_managed was skipped!
        let trace = fs::read_to_string(&trace_log).unwrap();
        assert!(trace.contains("alpha.dme"), "trace: {trace}");
        assert!(
            trace.lines().any(|l| l.contains("beta.dme")
                && l.contains("cache=1")
                && l.contains("dmrun-prewarm-gate-")),
            "expected no_cache instance to run compile check with temp DMRUN_CACHE_DIR: {trace}"
        );
        assert!(!trace.contains("ext.dme"), "external instance should be skipped: {trace}");

        stop.store(true, Ordering::Relaxed);
        let _ = srv_thread.join();
    }

    #[cfg(unix)]
    #[test]
    fn prune_old_releases_always_protects_last_known_good_engine() {
        let root = tempfile::tempdir().unwrap();
        let data_dir = root.path().join("data");
        let releases_dir = root.path().join("releases");
        let active_dir = root.path().join("active");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&releases_dir).unwrap();
        fs::create_dir_all(&active_dir).unwrap();

        let mut dirs = Vec::new();
        for idx in 1..=6u64 {
            let d = releases_dir.join(format!("studio-rel-{idx}"));
            fs::create_dir_all(&d).unwrap();
            let bin = d.join("dmrun");
            fs::write(&bin, format!("#!/bin/sh\necho 'usage: dmrun rel-{idx}'\n")).unwrap();
            ensure_executable_mode(&bin).unwrap();
            let marker = ManagedReleaseMarker {
                id: format!("rel-{idx}"),
                commit: format!("{idx:040x}"),
                version: format!("0.1.{idx}"),
                sha256: format!("{idx:064x}"),
                staged_at_ms: idx * 10_000,
            };
            write_json_atomic(&d.join(MANAGED_MARKER_FILENAME), &marker).unwrap();
            dirs.push(d);
        }

        let game_link = active_dir.join("game-active");
        atomic_write_symlink(&previous_link_path(&game_link), &dirs[4]).unwrap(); // rel-5
        atomic_write_symlink(&game_link, &dirs[5]).unwrap(); // rel-6

        let shutdown = Arc::new(AtomicBool::new(false));
        let operator = OperatorManager::new(
            data_dir.clone(),
            Some(game_link.join("dmrun")),
            Arc::clone(&shutdown),
            false,
        )
        .unwrap();
        let self_updater = Arc::new(SelfUpdater::new(crate::self_update::SelfUpdateConfig::default()));
        let updater = PlatformUpdater::new(
            PlatformUpdateConfig {
                channel: UpdateChannel::Main,
                releases_dir: Some(releases_dir.clone()),
                game_active_link: Some(game_link.clone()),
                keep_releases: 2,
                ..Default::default()
            },
            data_dir.clone(),
            Arc::clone(&operator),
            Arc::clone(&self_updater),
            Arc::clone(&shutdown),
            false,
        );

        // Record the OLDEST release (rel-1) as Last-Known-Good.
        let lkg_bin = dirs[0].join("dmrun");
        let lkg_sha = sha256_file(&lkg_bin).unwrap();
        updater.record_healthy_engine(
            "tianguan",
            &EngineBinaryInfo {
                path: lkg_bin,
                sha256: lkg_sha.clone(),
            },
        );
        assert!(updater.last_known_good_engine().is_some());

        // Prune with keep_releases=2: rel-5 & rel-6 kept (newest 2 + active/prev),
        // rel-2, rel-3, rel-4 MUST be pruned, and rel-1 (LKG) MUST SURVIVE!
        updater.prune_old_releases(&releases_dir).unwrap();
        assert!(dirs[0].is_dir(), "last_known_good_engine rel-1 must NEVER be pruned");
        assert!(!dirs[1].exists(), "unprotected rel-2 should be pruned");
        assert!(!dirs[2].exists(), "unprotected rel-3 should be pruned");
        assert!(!dirs[3].exists(), "unprotected rel-4 should be pruned");
        assert!(dirs[4].is_dir(), "previous rel-5 should be kept");
        assert!(dirs[5].is_dir(), "active rel-6 should be kept");

        // Verify persistence across cold reload of PlatformUpdater.
        let updater_reloaded = PlatformUpdater::new(
            PlatformUpdateConfig {
                channel: UpdateChannel::Main,
                releases_dir: Some(releases_dir),
                game_active_link: Some(game_link),
                keep_releases: 2,
                ..Default::default()
            },
            data_dir,
            operator,
            self_updater,
            shutdown,
            false,
        );
        let lkg = updater_reloaded
            .last_known_good_engine()
            .expect("LKG must persist across restart");
        assert_eq!(lkg.sha256, lkg_sha);
        assert_eq!(lkg.id.as_deref(), Some("rel-1"));
        assert_eq!(
            updater_reloaded.status_json()["targets"]["engine"]["last_known_good"]["sha256"]
                .as_str(),
            Some(lkg_sha.as_str())
        );
    }

    #[cfg(unix)]
    #[test]
    fn cold_start_crash_limit_auto_rolls_back_to_last_known_good_without_looping() {
        use crate::operator::store::CreateInstanceRequest;

        let root = tempfile::tempdir().unwrap();
        let data_dir = root.path().join("data");
        let releases_dir = root.path().join("releases");
        let active_dir = root.path().join("active");
        let worktree = root.path().join("game-repo");
        let pid_marker = root.path().join("v1-running.pid");
        for d in [&data_dir, &releases_dir, &active_dir, &worktree] {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(worktree.join("tgstation.dme"), "// test dme\n").unwrap();

        // Bind an ephemeral HTTP port for the instance's health/ready/status probes.
        let mock_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let inst_port = mock_listener.local_addr().unwrap().port();
        drop(mock_listener);

        // v1 (good LKG release): passes `--help` and `prewarm`, and on `run` writes its PID
        // to `pid_marker` and serves HTTP health/ready/status via our helper thread until SIGTERM.
        let v1_dir = releases_dir.join("studio-v1-good");
        fs::create_dir_all(&v1_dir).unwrap();
        let v1_script = format!(
            "#!/bin/sh\nif [ \"$1\" = \"--help\" ]; then echo 'usage: dmrun run'; exit 0; fi\nif [ \"$1\" = \"prewarm\" ]; then exit 0; fi\necho $$ > '{marker}'\ntrap 'rm -f \"{marker}\"; exit 0' TERM INT\nwhile true; do sleep 1; done\n",
            marker = pid_marker.display()
        );
        fs::write(v1_dir.join("dmrun"), v1_script).unwrap();
        ensure_executable_mode(&v1_dir.join("dmrun")).unwrap();
        let v1_archive_sha = "1".repeat(64);
        write_json_atomic(
            &v1_dir.join(MANAGED_MARKER_FILENAME),
            &ManagedReleaseMarker {
                id: "20261224-goodv1".into(),
                commit: "aaaa1111aaaa1111aaaa1111aaaa1111aaaa1111".into(),
                version: "0.1.68+aaaa111".into(),
                sha256: v1_archive_sha.clone(),
                staged_at_ms: 1000,
            },
        )
        .unwrap();

        // v2 (broken release): passes `--help`, but ALWAYS crashes immediately on `run`!
        let v2_dir = releases_dir.join("studio-v2-broken");
        fs::create_dir_all(&v2_dir).unwrap();
        let v2_script = b"#!/bin/sh\nif [ \"$1\" = \"--help\" ]; then echo 'usage: dmrun run'; exit 0; fi\nif [ \"$1\" = \"prewarm\" ]; then exit 0; fi\necho 'fatal startup parse crash in v2' >&2\nexit 1\n";
        fs::write(v2_dir.join("dmrun"), v2_script).unwrap();
        ensure_executable_mode(&v2_dir.join("dmrun")).unwrap();
        let v2_archive_sha = "2".repeat(64);
        write_json_atomic(
            &v2_dir.join(MANAGED_MARKER_FILENAME),
            &ManagedReleaseMarker {
                id: "20261225-badv2".into(),
                commit: "bbbb2222bbbb2222bbbb2222bbbb2222bbbb2222".into(),
                version: "0.1.69+bbbb222".into(),
                sha256: v2_archive_sha.clone(),
                staged_at_ms: 2000,
            },
        )
        .unwrap();

        let game_link = active_dir.join("game-active");
        let studio_link = active_dir.join("studio-active");
        atomic_write_symlink(&game_link, &v1_dir).unwrap();
        atomic_write_symlink(&studio_link, &v1_dir).unwrap();

        // Phase 1: Boot instance on v1, confirm `ready: true` via telemetry poll -> records LKG!
        let shutdown1 = Arc::new(AtomicBool::new(false));
        let op1 = OperatorManager::new(
            data_dir.clone(),
            Some(game_link.join("dmrun")),
            Arc::clone(&shutdown1),
            false,
        )
        .unwrap();
        op1.store
            .create(CreateInstanceRequest {
                id: Some("game-lkg".into()),
                name: "Game LKG".into(),
                worktree_dir: Some(worktree.to_string_lossy().into_owned()),
                dme_path: Some("tgstation.dme".into()),
                http_port: Some(inst_port),
                bind_addr: Some("127.0.0.1".into()),
                auto_start: Some(true),
                auto_restart: Some(true),
                ..Default::default()
            })
            .unwrap();
        let su1 = Arc::new(SelfUpdater::new(crate::self_update::SelfUpdateConfig {
            reboot_exe: Some(studio_link.join("dmrun")),
            ..Default::default()
        }));
        let pu1 = PlatformUpdater::new(
            PlatformUpdateConfig {
                channel: UpdateChannel::Main,
                releases_dir: Some(releases_dir.clone()),
                game_active_link: Some(game_link.clone()),
                studio_active_link: Some(studio_link.clone()),
                ..Default::default()
            },
            data_dir.clone(),
            Arc::clone(&op1),
            Arc::clone(&su1),
            Arc::clone(&shutdown1),
            false,
        );

        // Start v1 and bind mock telemetry responder ONLY after v1 starts (so check_unmanaged passes!).
        let _pid1 = op1.supervisor.start("game-lkg").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !pid_marker.is_file() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(25));
        }
        assert!(pid_marker.is_file(), "v1 child failed to write pid marker");

        let probe_stop = Arc::new(AtomicBool::new(false));
        let probe_stop_t = Arc::clone(&probe_stop);
        let marker_clone = pid_marker.clone();
        let probe_srv = tiny_http::Server::http(format!("127.0.0.1:{inst_port}")).unwrap();
        let probe_thread = thread::spawn(move || {
            while !probe_stop_t.load(Ordering::Relaxed) {
                let Ok(Some(req)) = probe_srv.recv_timeout(Duration::from_millis(40)) else {
                    continue;
                };
                let pid_num: u64 = fs::read_to_string(&marker_clone)
                    .ok()
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(0);
                if pid_num == 0 {
                    let _ = req.respond(tiny_http::Response::empty(503));
                    continue;
                }
                let body = match req.url() {
                    "/healthz" => json!({"status":"ok","pid":pid_num,"boot":1000}).to_string(),
                    "/readyz" => json!({"ready":true,"phase":"ready","players":0,"tick":10}).to_string(),
                    "/status" => json!({"players":0,"boot":1000}).to_string(),
                    _ => "{}".to_string(),
                };
                let _ = req.respond(tiny_http::Response::from_string(body));
            }
        });

        op1.supervisor.poll_telemetry_tick();
        let lkg = pu1
            .last_known_good_engine()
            .expect("reaching ready: true must record last_known_good_engine");
        assert_eq!(
            fs::canonicalize(&lkg.release_dir).unwrap(),
            fs::canonicalize(&v1_dir).unwrap()
        );
        assert_eq!(lkg.id.as_deref(), Some("20261224-goodv1"));

        // Stop mock telemetry server & Studio #1 cleanly to simulate cold restart onto broken v2.
        probe_stop.store(true, Ordering::Relaxed);
        probe_thread.join().unwrap();
        op1.shutdown_and_join();
        drop(pu1);
        drop(op1);
        let _ = fs::remove_file(&pid_marker);

        // Phase 2: Point both game & studio links at broken v2 and cold-start Studio #2!
        atomic_flip_release_link(&game_link, &v2_dir).unwrap();
        atomic_flip_release_link(&studio_link, &v2_dir).unwrap();

        let reopen_operator = |bin: PathBuf, sd: Arc<AtomicBool>| {
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                match OperatorManager::new(data_dir.clone(), Some(bin.clone()), Arc::clone(&sd), false) {
                    Ok(op) => return op,
                    Err(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(40)),
                    Err(e) => panic!("failed to reopen OperatorManager on cold start: {e:#}"),
                }
            }
        };

        let shutdown2 = Arc::new(AtomicBool::new(false));
        let op2 = reopen_operator(game_link.join("dmrun"), Arc::clone(&shutdown2));
        let su2 = Arc::new(SelfUpdater::new(crate::self_update::SelfUpdateConfig {
            reboot_exe: Some(studio_link.join("dmrun")),
            ..Default::default()
        }));
        let pu2 = PlatformUpdater::new(
            PlatformUpdateConfig {
                channel: UpdateChannel::Main,
                releases_dir: Some(releases_dir.clone()),
                game_active_link: Some(game_link.clone()),
                studio_active_link: Some(studio_link.clone()),
                ..Default::default()
            },
            data_dir.clone(),
            Arc::clone(&op2),
            Arc::clone(&su2),
            Arc::clone(&shutdown2),
            false,
        );

        // Cold-start auto_start instance on broken v2!
        op2.supervisor.start_auto_start_instances();

        // Wait for 4 startup crashes (~6s) -> crash-limit triggers automatic LKG rollback ->
        // v1 starts up and writes pid_marker!
        let rb_deadline = Instant::now() + Duration::from_secs(20);
        while !pid_marker.is_file() && Instant::now() < rb_deadline {
            thread::sleep(Duration::from_millis(100));
        }
        assert!(
            pid_marker.is_file(),
            "expected cold-start crash limit to auto-rollback and bring game-lkg back up on v1! state={:?}",
            op2.store.get("game-lkg").map(|r| r.runtime)
        );
        assert!(op2.supervisor.is_running("game-lkg"));

        // Verify symlinks, Supervisor dmrun_bin, blacklist, deployment metadata, and logs!
        assert_eq!(
            fs::canonicalize(&game_link).unwrap(),
            fs::canonicalize(&v1_dir).unwrap(),
            "game_active_link must roll back to LKG"
        );
        assert_eq!(
            fs::canonicalize(&studio_link).unwrap(),
            fs::canonicalize(&v1_dir).unwrap(),
            "studio_active_link on same broken release must also roll back to LKG"
        );
        assert_eq!(
            fs::canonicalize(op2.dmrun_bin().unwrap()).unwrap(),
            fs::canonicalize(v1_dir.join("dmrun")).unwrap()
        );
        assert_eq!(
            pu2.status_json()["targets"]["engine"]["failed_sha256"].as_str(),
            Some(v2_archive_sha.as_str()),
            "broken v2 archive sha256 must be blacklisted in failed_engine_sha256"
        );
        let rec = op2.store.get("game-lkg").unwrap();
        assert_eq!(rec.runtime.deployment.rollback_count, 1);
        assert_eq!(rec.runtime.deployment.phase, "rolled_back");
        assert_eq!(
            rec.runtime.deployment.last_failure.as_deref(),
            Some("engine_boot_rollback")
        );
        let logs = op2.supervisor.log_hub("game-lkg").snapshot(80, 0);
        assert!(
            logs.iter().any(|l| l.text.contains("[studio][rollback]")),
            "expected [studio][rollback] entry in studio logs: {logs:?}"
        );

        op2.shutdown_and_join();
        drop(pu2);
        drop(op2);

        // Phase 3: Non-looping guarantee — if LKG itself crashes on boot, it stops cleanly at
        // `restart_limit` without infinite-looping or incrementing rollback_count!
        let _ = fs::remove_file(&pid_marker);
        let v1_crashing = b"#!/bin/sh\nif [ \"$1\" = \"--help\" ]; then echo 'usage: dmrun run'; exit 0; fi\nif [ \"$1\" = \"prewarm\" ]; then exit 0; fi\nexit 1\n";
        fs::write(v1_dir.join("dmrun"), v1_crashing).unwrap();
        ensure_executable_mode(&v1_dir.join("dmrun")).unwrap();
        let v1_new_sha = sha256_file(&v1_dir.join("dmrun")).unwrap();

        let shutdown3 = Arc::new(AtomicBool::new(false));
        let op3 = reopen_operator(game_link.join("dmrun"), Arc::clone(&shutdown3));
        let su3 = Arc::new(SelfUpdater::new(crate::self_update::SelfUpdateConfig::default()));
        let pu3 = PlatformUpdater::new(
            PlatformUpdateConfig {
                channel: UpdateChannel::Main,
                releases_dir: Some(releases_dir),
                game_active_link: Some(game_link),
                studio_active_link: Some(studio_link),
                ..Default::default()
            },
            data_dir,
            Arc::clone(&op3),
            su3,
            Arc::clone(&shutdown3),
            false,
        );
        // Point LKG to the updated v1 hash so broken == LKG.
        pu3.record_healthy_engine(
            "game-lkg",
            &EngineBinaryInfo {
                path: v1_dir.join("dmrun"),
                sha256: v1_new_sha,
            },
        );
        let rb_count_before = op3.store.get("game-lkg").unwrap().runtime.deployment.rollback_count;
        op3.supervisor.start_auto_start_instances();

        let stop_deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let cur = op3.store.get("game-lkg").unwrap();
            if cur.runtime.deployment.blocked.as_deref() == Some("restart_limit")
                && !op3.supervisor.is_running("game-lkg")
            {
                break;
            }
            assert!(
                Instant::now() < stop_deadline,
                "expected non-looping stop at restart_limit, got {:?}",
                cur.runtime
            );
            thread::sleep(Duration::from_millis(100));
        }
        let final_rec = op3.store.get("game-lkg").unwrap();
        assert_eq!(final_rec.runtime.deployment.rollback_count, rb_count_before);
        assert_eq!(
            final_rec.runtime.deployment.blocked.as_deref(),
            Some("restart_limit")
        );
        op3.shutdown_and_join();
    }
}
