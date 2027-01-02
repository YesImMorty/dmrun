//! Persistent atomic multi-instance state store for DMRun Studio.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};

use crate::auth::generate_hex_token;

const STATE_FILE_NAME: &str = "studio-state.json";

pub const VALID_DEPLOY_MODES: &[&str] = &["hot_reload", "round_end", "immediate", "manual"];
pub const VALID_AUTH_MODES: &[&str] = &["legacy", "pubkey", "email", "email-verify", "sso"];
pub const VALID_BYOND_HUB_VISIBILITIES: &[&str] = &["auto", "visible", "hidden"];
pub const VALID_SS14_AUTH_MODES: &[&str] = &["optional", "required", "disabled"];

fn deserialize_optional_nullable<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

fn deserialize_optional_string_list<'de, D>(
    deserializer: D,
) -> Result<Option<Vec<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StringOrVec {
        Vec(Vec<String>),
        Str(String),
    }

    match Option::<StringOrVec>::deserialize(deserializer)? {
        None => Ok(Some(Vec::new())),
        Some(StringOrVec::Vec(items)) => Ok(Some(items)),
        Some(StringOrVec::Str(raw)) => {
            if raw
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            {
                return Err(serde::de::Error::custom(
                    "list string must not contain control characters",
                ));
            }
            let items = raw
                .split(['\n', '\r', ','])
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            Ok(Some(items))
        }
    }
}

fn default_branch() -> String {
    "master".to_string()
}

fn default_dme_path() -> String {
    "tgstation.dme".to_string()
}

fn default_deploy_mode() -> String {
    "manual".to_string()
}

fn default_http_port() -> u16 {
    8380
}

fn default_bind_addr() -> String {
    "127.0.0.1".to_string()
}

fn default_true() -> bool {
    true
}

fn default_auth_mode() -> String {
    "legacy".to_string()
}

fn default_stopped() -> String {
    "stopped".to_string()
}

fn default_hot_reload_interval_ms() -> u64 {
    1000
}

fn default_replay_hz() -> u32 {
    2
}

fn default_replay_keyframe_secs() -> u32 {
    60
}

fn default_replay_max_disk_mib() -> u64 {
    4096
}

fn default_replay_max_rounds() -> u32 {
    50
}

fn default_pending() -> String {
    "pending".to_string()
}

/// Persistent configuration of a managed DMRun game server instance.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstanceConfig {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub repo_url: String,
    #[serde(default = "default_branch")]
    pub branch: String,
    #[serde(default = "default_dme_path")]
    pub dme_path: String,
    #[serde(default)]
    pub worktree_dir: Option<String>,
    #[serde(default)]
    pub auto_pull_interval_mins: u32,
    #[serde(default = "default_deploy_mode")]
    pub auto_deploy_mode: String,
    #[serde(default)]
    pub webhook_secret: String,
    #[serde(default = "default_http_port")]
    pub http_port: u16,
    #[serde(default = "default_bind_addr")]
    pub bind_addr: String,
    #[serde(default)]
    pub byond_native_port: Option<u16>,
    #[serde(default)]
    pub byond_topic_port: Option<u16>,
    #[serde(default)]
    pub byond_hub: Option<String>,
    #[serde(default)]
    pub byond_hub_visibility: Option<String>,
    /// Write-only BYOND Hub secret. Persisted in `studio-state.json` (0600) and
    /// ALWAYS cleared in `Store::to_view()` before sending over HTTP/JSON APIs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub byond_hub_password: Option<String>,
    #[serde(default)]
    pub byond_hub_address: Option<String>,
    #[serde(default)]
    pub ss14_port: Option<u16>,
    #[serde(default)]
    pub ss14_client_pack: Option<String>,
    #[serde(default)]
    pub ss14_auth: Option<String>,
    #[serde(default)]
    pub ss14_public_address: Option<String>,
    #[serde(default)]
    pub ss14_hub_urls: Vec<String>,
    #[serde(default)]
    pub ss14_tags: Vec<String>,
    #[serde(default)]
    pub ss14_desc: Option<String>,
    #[serde(default = "default_true")]
    pub lenient: bool,
    #[serde(default = "default_true")]
    pub fast_init: bool,
    #[serde(default)]
    pub no_cache: bool,
    #[serde(default = "default_true")]
    pub hot_reload: bool,
    #[serde(default = "default_true")]
    pub hot_reload_watch: bool,
    #[serde(default = "default_hot_reload_interval_ms")]
    pub hot_reload_interval_ms: u64,
    #[serde(default = "default_true")]
    pub replay_enabled: bool,
    #[serde(default = "default_true")]
    pub replay_publish: bool,
    #[serde(default = "default_true")]
    pub replay_include_chat: bool,
    #[serde(default = "default_true")]
    pub replay_include_statpanel: bool,
    #[serde(default)]
    pub replay_include_inputs: bool,
    #[serde(default = "default_replay_hz")]
    pub replay_record_hz: u32,
    #[serde(default = "default_replay_keyframe_secs")]
    pub replay_keyframe_secs: u32,
    #[serde(default = "default_replay_max_disk_mib")]
    pub replay_max_disk_mib: u64,
    #[serde(default = "default_replay_max_rounds")]
    pub replay_max_rounds: u32,
    #[serde(default)]
    pub defines: Vec<String>,
    #[serde(default = "default_auth_mode")]
    pub auth_mode: String,
    #[serde(default)]
    pub server_name: String,
    #[serde(default)]
    pub server_desc: String,
    #[serde(default)]
    pub server_codebase: String,
    #[serde(default)]
    pub server_region: String,
    #[serde(default)]
    pub server_tags: Vec<String>,
    #[serde(default)]
    pub public_url: String,
    #[serde(default)]
    pub hub_url: String,
    #[serde(default)]
    pub hub_public_key: String,
    #[serde(default)]
    pub admin_token: String,
    #[serde(default)]
    pub auto_start: bool,
    #[serde(default)]
    pub auto_restart: bool,
    /// True when the instance process is managed externally (e.g. systemd) and attached to Studio.
    #[serde(default)]
    pub external_managed: bool,
    /// Optional external supervisor unit name (e.g. `dmrun-tianguan.service`).
    #[serde(default)]
    pub systemd_unit: Option<String>,
    #[serde(default)]
    pub extra_args: Vec<String>,
    #[serde(default)]
    pub extra_env: BTreeMap<String, String>,
    /// Argv run in a checkout after Git sync and before prewarm or launch, empty for none.
    #[serde(default)]
    pub build_command: Vec<String>,
    /// Optional relative path prefixes or glob patterns (e.g. `tgui/`, `strings/i18n/*/tgui.json`)
    /// that trigger re-running `build_command` when the revision advances. Empty means always build.
    #[serde(default)]
    pub build_triggers: Vec<String>,
    /// Checkout path -> outside directory it links to, kept out of Git and the storage guard.
    #[serde(default)]
    pub external_storage: BTreeMap<String, String>,
    /// Tracked paths the world rewrites at runtime. They never block a sync and are restored before one.
    #[serde(default)]
    pub runtime_generated: Vec<String>,
}

/// Pull request configured for test-merging on an instance.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TestMerge {
    pub pr_number: u64,
    #[serde(default)]
    pub title: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub commit_sha: Option<String>,
    #[serde(default = "default_pending")]
    pub last_status: String,
    #[serde(default)]
    pub last_message: String,
}

/// Live telemetry polled from `/status`, `/healthz`, `/readyz` on a running instance.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LiveTelemetry {
    // Derived from a single successful poll. Never restore permission to
    // restart from persisted telemetry or a dashboard fallback value.
    #[serde(skip)]
    pub readiness_verified: bool,
    #[serde(skip)]
    pub idle_verified: bool,
    #[serde(skip)]
    pub epoch: Option<u64>,
    #[serde(skip)]
    pub serial: Option<u64>,
    #[serde(default)]
    pub admission_idle: Option<bool>,
    #[serde(skip)]
    pub last_drain_result: Option<(u64, String)>,
    #[serde(default)]
    pub save_warnings: Option<u64>,
    #[serde(default)]
    pub runtime_errors: Option<u64>,
    #[serde(default)]
    pub control_socket: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<serde_json::Value>,
    pub online: bool,
    pub ready: bool,
    pub phase: String,
    pub players: u64,
    pub tick: u64,
    pub tick_lag_ms: f64,
    pub uptime_secs: f64,
    pub boot: u64,
    #[serde(default)]
    pub world_name: Option<String>,
    pub sampled_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub byond_hub: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_status: Option<serde_json::Value>,
}

/// Persisted evidence for the operator, never authority to end a process.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DeploymentStatus {
    pub phase: String,
    pub plan: Option<u64>,
    pub candidate_commit: Option<String>,
    pub base_commit: Option<String>,
    pub candidate_sha256: Option<String>,
    pub failed_prewarm_sha256: Option<String>,
    pub active_sha256: Option<String>,
    pub previous_sha256: Option<String>,
    pub last_success_ms: Option<u64>,
    pub last_change_ms: Option<u64>,
    pub blocked: Option<String>,
    pub last_failure: Option<String>,
    pub rollback_count: u32,
    /// No prior version existed to restore after a held boot failed.
    /// A plain Start must not bypass validation of that checkout.
    pub retry_held: bool,
}

impl DeploymentStatus {
    pub fn transition(&mut self, phase: &str, reason: Option<&str>) {
        self.phase = phase.into();
        self.last_change_ms = Some(crate::now_ms());
        self.blocked = reason.map(str::to_owned);
        if matches!(phase, "failed" | "rolled_back" | "interrupted") {
            self.last_failure.clone_from(&self.blocked);
        }
    }
}

/// Live and recent runtime metadata for an instance.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstanceRuntime {
    #[serde(default = "default_stopped")]
    pub state: String,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub started_at_ms: Option<u64>,
    #[serde(default)]
    pub git_commit: Option<String>,
    #[serde(default)]
    pub previous_commit: Option<String>,
    #[serde(default)]
    pub git_branch: Option<String>,
    #[serde(default)]
    pub git_dirty: bool,
    #[serde(default)]
    pub last_pull_at_ms: Option<u64>,
    #[serde(default)]
    pub next_pull_at_ms: Option<u64>,
    #[serde(default)]
    pub pull_failures: u32,
    #[serde(default)]
    pub deployment: DeploymentStatus,
    #[serde(default)]
    pub pending_deploy: bool,
    #[serde(default)]
    pub crash_count: u32,
    #[serde(default)]
    pub telemetry: Option<LiveTelemetry>,
    /// Revision and command of the last successful build in the live checkout.
    #[serde(default)]
    pub build_stamp: Option<String>,
    /// Git commit SHA associated with `build_stamp`, used to evaluate `build_triggers`.
    #[serde(default)]
    pub build_commit: Option<String>,
}

impl Default for InstanceRuntime {
    fn default() -> Self {
        Self {
            state: "stopped".to_string(),
            pid: None,
            started_at_ms: None,
            git_commit: None,
            previous_commit: None,
            git_branch: None,
            git_dirty: false,
            last_pull_at_ms: None,
            next_pull_at_ms: None,
            pull_failures: 0,
            deployment: DeploymentStatus::default(),
            pending_deploy: false,
            crash_count: 0,
            telemetry: None,
            build_stamp: None,
            build_commit: None,
        }
    }
}

/// Persisted record for a single instance.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstanceRecord {
    pub config: InstanceConfig,
    #[serde(default)]
    pub test_merges: Vec<TestMerge>,
    #[serde(default)]
    pub runtime: InstanceRuntime,
}

/// API-facing view combining config, test-merges, runtime, and derived paths.
#[derive(Clone, Debug, Serialize)]
pub struct InstanceView {
    #[serde(flatten)]
    pub config: InstanceConfig,
    pub byond_hub_password_configured: bool,
    pub test_merges: Vec<TestMerge>,
    pub runtime: InstanceRuntime,
    pub resolved_worktree_dir: String,
    pub webhook_path: String,
}

impl InstanceView {
    /// Strip sensitive credentials when returning instance metadata to non-owner tokens.
    pub fn redact_for_principal(&self, principal: &crate::rbac::Principal) -> Self {
        if principal.is_owner() {
            return self.clone();
        }
        let mut out = self.clone();
        out.config.admin_token.clear();
        out.config.webhook_secret.clear();
        for (k, v) in &mut out.config.extra_env {
            if crate::rbac::is_sensitive_env_key(k) {
                *v = "<redacted>".to_string();
            }
        }
        if out.config.build_command.len() > 1 {
            let program = out.config.build_command[0].clone();
            out.config.build_command = vec![program, "<redacted>".to_string()];
        }
        out
    }
}

/// Payload for `POST /api/v1/instances`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct CreateInstanceRequest {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub repo_url: String,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub dme_path: Option<String>,
    #[serde(default)]
    pub worktree_dir: Option<String>,
    #[serde(default)]
    pub auto_pull_interval_mins: Option<u32>,
    #[serde(default)]
    pub auto_deploy_mode: Option<String>,
    #[serde(default)]
    pub webhook_secret: Option<String>,
    #[serde(default)]
    pub http_port: Option<u16>,
    #[serde(default)]
    pub bind_addr: Option<String>,
    #[serde(default)]
    pub byond_native_port: Option<u16>,
    #[serde(default)]
    pub byond_topic_port: Option<u16>,
    #[serde(default)]
    pub byond_hub: Option<String>,
    #[serde(default)]
    pub byond_hub_visibility: Option<String>,
    #[serde(default)]
    pub byond_hub_password: Option<String>,
    #[serde(default)]
    pub byond_hub_address: Option<String>,
    #[serde(default)]
    pub ss14_port: Option<u16>,
    #[serde(default)]
    pub ss14_client_pack: Option<String>,
    #[serde(default)]
    pub ss14_auth: Option<String>,
    #[serde(default)]
    pub ss14_public_address: Option<String>,
    #[serde(default, deserialize_with = "deserialize_optional_string_list")]
    pub ss14_hub_urls: Option<Vec<String>>,
    #[serde(default, deserialize_with = "deserialize_optional_string_list")]
    pub ss14_tags: Option<Vec<String>>,
    #[serde(default)]
    pub ss14_desc: Option<String>,
    #[serde(default)]
    pub lenient: Option<bool>,
    #[serde(default)]
    pub fast_init: Option<bool>,
    #[serde(default)]
    pub no_cache: Option<bool>,
    #[serde(default)]
    pub hot_reload: Option<bool>,
    #[serde(default)]
    pub hot_reload_watch: Option<bool>,
    #[serde(default)]
    pub hot_reload_interval_ms: Option<u64>,
    #[serde(default)]
    pub replay_enabled: Option<bool>,
    #[serde(default)]
    pub replay_publish: Option<bool>,
    #[serde(default)]
    pub replay_include_chat: Option<bool>,
    #[serde(default)]
    pub replay_include_statpanel: Option<bool>,
    #[serde(default)]
    pub replay_include_inputs: Option<bool>,
    #[serde(default)]
    pub replay_record_hz: Option<u32>,
    #[serde(default)]
    pub replay_keyframe_secs: Option<u32>,
    #[serde(default)]
    pub replay_max_disk_mib: Option<u64>,
    #[serde(default)]
    pub replay_max_rounds: Option<u32>,
    #[serde(default)]
    pub defines: Option<Vec<String>>,
    #[serde(default)]
    pub auth_mode: Option<String>,
    #[serde(default)]
    pub server_name: Option<String>,
    #[serde(default)]
    pub server_desc: Option<String>,
    #[serde(default)]
    pub server_codebase: Option<String>,
    #[serde(default)]
    pub server_region: Option<String>,
    #[serde(default)]
    pub server_tags: Option<Vec<String>>,
    #[serde(default)]
    pub public_url: Option<String>,
    #[serde(default)]
    pub hub_url: Option<String>,
    #[serde(default)]
    pub hub_public_key: Option<String>,
    #[serde(default)]
    pub admin_token: Option<String>,
    #[serde(default)]
    pub auto_start: Option<bool>,
    #[serde(default)]
    pub auto_restart: Option<bool>,
    #[serde(default)]
    pub external_managed: Option<bool>,
    #[serde(default)]
    pub systemd_unit: Option<String>,
    #[serde(default)]
    pub extra_args: Option<Vec<String>>,
    #[serde(default)]
    pub extra_env: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub build_command: Option<Vec<String>>,
    #[serde(default)]
    pub build_triggers: Option<Vec<String>>,
    #[serde(default)]
    pub external_storage: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub runtime_generated: Option<Vec<String>>,
    #[serde(default)]
    pub test_merges: Option<Vec<TestMerge>>,
}

/// Partial update payload for `PUT`/`PATCH /api/v1/instances/:id`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct UpdateInstanceRequest {
    pub name: Option<String>,
    pub repo_url: Option<String>,
    pub branch: Option<String>,
    pub dme_path: Option<String>,
    pub worktree_dir: Option<Option<String>>,
    pub auto_pull_interval_mins: Option<u32>,
    pub auto_deploy_mode: Option<String>,
    pub webhook_secret: Option<String>,
    pub http_port: Option<u16>,
    pub bind_addr: Option<String>,
    pub byond_native_port: Option<Option<u16>>,
    pub byond_topic_port: Option<Option<u16>>,
    #[serde(default, deserialize_with = "deserialize_optional_nullable")]
    pub byond_hub: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_optional_nullable")]
    pub byond_hub_visibility: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_optional_nullable")]
    pub byond_hub_password: Option<Option<String>>,
    #[serde(default)]
    pub clear_byond_hub_password: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_optional_nullable")]
    pub byond_hub_address: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_optional_nullable")]
    pub ss14_port: Option<Option<u16>>,
    #[serde(default, deserialize_with = "deserialize_optional_nullable")]
    pub ss14_client_pack: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_optional_nullable")]
    pub ss14_auth: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_optional_nullable")]
    pub ss14_public_address: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_optional_string_list")]
    pub ss14_hub_urls: Option<Vec<String>>,
    #[serde(default, deserialize_with = "deserialize_optional_string_list")]
    pub ss14_tags: Option<Vec<String>>,
    #[serde(default, deserialize_with = "deserialize_optional_nullable")]
    pub ss14_desc: Option<Option<String>>,
    pub lenient: Option<bool>,
    pub fast_init: Option<bool>,
    pub no_cache: Option<bool>,
    pub hot_reload: Option<bool>,
    pub hot_reload_watch: Option<bool>,
    pub hot_reload_interval_ms: Option<u64>,
    pub replay_enabled: Option<bool>,
    pub replay_publish: Option<bool>,
    pub replay_include_chat: Option<bool>,
    pub replay_include_statpanel: Option<bool>,
    pub replay_include_inputs: Option<bool>,
    pub replay_record_hz: Option<u32>,
    pub replay_keyframe_secs: Option<u32>,
    pub replay_max_disk_mib: Option<u64>,
    pub replay_max_rounds: Option<u32>,
    pub defines: Option<Vec<String>>,
    pub auth_mode: Option<String>,
    pub server_name: Option<String>,
    pub server_desc: Option<String>,
    pub server_codebase: Option<String>,
    pub server_region: Option<String>,
    pub server_tags: Option<Vec<String>>,
    pub public_url: Option<String>,
    pub hub_url: Option<String>,
    pub hub_public_key: Option<String>,
    pub admin_token: Option<String>,
    pub auto_start: Option<bool>,
    pub auto_restart: Option<bool>,
    pub external_managed: Option<bool>,
    pub systemd_unit: Option<Option<String>>,
    pub extra_args: Option<Vec<String>>,
    pub extra_env: Option<BTreeMap<String, String>>,
    pub build_command: Option<Vec<String>>,
    pub build_triggers: Option<Vec<String>>,
    pub external_storage: Option<BTreeMap<String, String>>,
    pub runtime_generated: Option<Vec<String>>,
}

/// Top-level JSON structure persisted to `studio-state.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StudioState {
    pub schema_version: u32,
    #[serde(default)]
    pub instances: BTreeMap<String, InstanceRecord>,
}

/// Thread-safe, atomically persisted store of all managed instances.
pub struct Store {
    data_dir: PathBuf,
    state_path: PathBuf,
    state: RwLock<StudioState>,
    _owner: std::fs::File,
}

fn exclusive(path: &Path) -> anyhow::Result<std::fs::File> {
    if let Ok(meta) = path.symlink_metadata() {
        anyhow::ensure!(meta.is_file(), "expected regular Studio lock");
    }
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        anyhow::ensure!(file.metadata()?.nlink() == 1, "linked Studio lock");
    }
    // A concurrent Git spawn can hold an inherited descriptor between
    // fork and exec even after its owner closed it. Bound the wait, and
    // still require an actual exclusive OS lock on every success.
    for attempt in 0..=4 {
        match file.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::WouldBlock) if attempt < 4 =>
                std::thread::sleep(std::time::Duration::from_millis(5)),
            Err(e) => return Err(e).context("another Studio or managed world still holds this lock"),
        }
    }
    Ok(file)
}

/// Resolve aliases even before a clone has created its destination.
fn checkout_path(path: &Path) -> anyhow::Result<PathBuf> {
    let path = std::path::absolute(path)?;
    let mut existing = path.as_path();
    let mut suffix = Vec::new();
    while !existing.try_exists()? {
        anyhow::ensure!(!existing.is_symlink(), "broken checkout link");
        suffix.push(existing.file_name().context("ambiguous checkout path")?);
        existing = existing.parent().context("missing checkout parent")?;
    }
    let mut resolved = crate::strip_windows_verbatim_prefix(existing.canonicalize()?);
    resolved.extend(suffix.into_iter().rev());
    Ok(resolved)
}

// A second config must not reserve a listener already assigned to another
// instance. Check only on create/update, not while loading old state. This
// leaves existing pairs manageable so an operator can correct either one.
fn normalize_bind_host(value: &str) -> String {
    match value.trim().trim_matches(['[', ']']) {
        "localhost" => "127.0.0.1".to_string(),
        v => v.to_ascii_lowercase(),
    }
}

fn binds_overlap(a: &str, b: &str) -> bool {
    let ha = normalize_bind_host(a);
    let hb = normalize_bind_host(b);
    let wildcard = |s: &str| matches!(s, "" | "*" | "0.0.0.0" | "::");
    ha == hb || wildcard(&ha) || wildcard(&hb)
}

fn listener_owner<'a>(state: &'a StudioState, cfg: &InstanceConfig) -> Option<&'a str> {
    state.instances.values().find_map(|r| {
        let other = &r.config;
        let same_port = other.http_port == cfg.http_port
            || other.ss14_port.filter(|&p| p > 0) == Some(cfg.http_port);
        (other.id != cfg.id && same_port && binds_overlap(&cfg.bind_addr, &other.bind_addr))
            .then_some(other.id.as_str())
    })
}

fn ss14_listener_owner<'a>(state: &'a StudioState, cfg: &InstanceConfig) -> Option<&'a str> {
    let ss14_port = cfg.ss14_port.filter(|&p| p > 0)?;
    state.instances.values().find_map(|r| {
        let other = &r.config;
        let same_port = other.http_port == ss14_port
            || other.ss14_port.filter(|&p| p > 0) == Some(ss14_port)
            || other.byond_native_port.filter(|&p| p > 0) == Some(ss14_port)
            || other.byond_topic_port.filter(|&p| p > 0) == Some(ss14_port);
        (other.id != cfg.id && same_port && binds_overlap(&cfg.bind_addr, &other.bind_addr))
            .then_some(other.id.as_str())
    })
}

fn has_pending_handoff_in_dir(data_dir: &Path, id: &str) -> bool {
    if validate_instance_id(id).is_err() {
        return false;
    }
    let Ok(root) = data_dir.canonicalize() else {
        return false;
    };
    let dir = root.join("instances").join(id);
    if dir.canonicalize().ok().as_deref() != Some(dir.as_path()) {
        return false;
    }
    dir.join("handoff.json")
        .symlink_metadata()
        .is_ok_and(|m| m.is_file())
}

impl Store {
    pub fn open(data_dir: impl AsRef<Path>) -> anyhow::Result<Self> {
        let data_dir = data_dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&data_dir)
            .with_context(|| format!("create studio data dir {}", data_dir.display()))?;
        let owner = exclusive(&data_dir.join(".studio.lock"))?;
        let state_path = data_dir.join(STATE_FILE_NAME);
        let mut state = if state_path.exists() {
            let raw = std::fs::read_to_string(&state_path)
                .with_context(|| format!("read {}", state_path.display()))?;
            serde_json::from_str::<StudioState>(&raw)
                .with_context(|| format!("parse {}", state_path.display()))?
        } else {
            StudioState {
                schema_version: 1,
                instances: BTreeMap::new(),
            }
        };
        if state.schema_version == 0 {
            state.schema_version = 1;
        }
        // Any previously running process belongs to a prior daemon invocation;
        // clear stale live PIDs/state cleanly on boot while preserving git commits.
        // For instances with a pending zero-downtime handoff manifest whose
        // deployment was peacefully `waiting` (e.g. armed round-end upgrade),
        // defer clearing `pending_deploy` / `waiting` to `adopt_handed_off_children()`.
        let mut needs_persist = false;
        for rec in state.instances.values_mut() {
            let preserve_waiting_handoff = rec.runtime.deployment.phase == "waiting"
                && has_pending_handoff_in_dir(&data_dir, &rec.config.id);
            if matches!(
                rec.runtime.state.as_str(),
                "running" | "starting" | "deploying" | "orphaned"
            ) {
                rec.runtime.state = "stopped".to_string();
            }
            rec.runtime.pid = None;
            rec.runtime.started_at_ms = None;
            rec.runtime.telemetry = None;
            if !preserve_waiting_handoff {
                if rec.runtime.deployment.phase == "waiting" {
                    // `waiting` only queued a future idle/round-end swap and never
                    // began draining, switching, verifying, or opening. Clear it
                    // cleanly so `auto_start` can launch on the active binary
                    // instead of stranding the instance in `interrupted`. (If an
                    // orphaned child still holds `.world.lock`, the lease check
                    // below still transitions it to `orphaned` + `interrupted`.)
                    rec.runtime.pending_deploy = false;
                    rec.runtime.deployment.plan = None;
                    rec.runtime.deployment.candidate_sha256 = None;
                    rec.runtime.deployment.candidate_commit = None;
                    rec.runtime.deployment.base_commit = None;
                    rec.runtime.deployment.transition("cancelled", None);
                    needs_persist = true;
                } else if rec.runtime.pending_deploy
                    || matches!(
                        rec.runtime.deployment.phase.as_str(),
                        "draining" | "verifying" | "opening" | "switching" | "recovering"
                    )
                {
                    rec.runtime.pending_deploy = false;
                    rec.runtime.deployment.transition("interrupted", Some("supervisor_changed"));
                }
            }
            if rec.config.webhook_secret.trim().is_empty() {
                rec.config.webhook_secret = generate_hex_token(16);
            }
        }
        let store = Self {
            data_dir,
            state_path,
            state: RwLock::new(state),
            _owner: owner,
        };
        let mut interrupted = Vec::new();
        for rec in store.list_records() {
            // Preserve live worlds handed off across a zero-downtime Studio
            // self-replacement; Supervisor::adopt_handed_off_children() will
            // either re-adopt them or fail-closed to orphaned/interrupted.
            if store.has_pending_handoff(&rec.config.id) {
                continue;
            }
            if store.reserve_world(&rec.config, None).is_err() {
                interrupted.push(rec.config.id);
            }
        }
        if !interrupted.is_empty() || needs_persist {
            let mut state = store.state.write().unwrap();
            for id in interrupted {
                let rec = state.instances.get_mut(&id).context("invalid Studio instance id")?;
                rec.runtime.state = "orphaned".into();
                rec.runtime.deployment.transition("interrupted", Some("world_lease_held"));
            }
            // Another Studio restart after the child exits must still require
            // explicit review of the interrupted checkout before auto-pull, and
            // cleared `waiting` plans remain persisted cleanly on disk.
            store.persist_locked(&state)?;
        }
        Ok(store)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn prepared_cache_dir(&self, config: &InstanceConfig, create: bool) -> anyhow::Result<PathBuf> {
        use std::os::unix::fs::DirBuilderExt;
        validate_instance_id(&config.id)?;
        self.validate_checkout(config, &self.state.read().unwrap())?;
        let mut dir = self.data_dir.canonicalize()?;
        for name in ["instances", &config.id, "prepared-cache"] {
            dir.push(name);
            if create && !dir.try_exists()? {
                std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
            }
            anyhow::ensure!(dir.is_dir() && dir.canonicalize()? == dir, "redirected Studio cache directory");
        }
        Ok(dir)
    }

    pub(super) fn instance_dir(&self, id: &str) -> anyhow::Result<PathBuf> {
        validate_instance_id(id)?;
        let root = self.data_dir.canonicalize()?;
        let dir = root.join("instances").join(id);
        std::fs::create_dir_all(&dir)?;
        anyhow::ensure!(
            dir.canonicalize()? == dir,
            "redirected Studio instance directory"
        );
        Ok(dir)
    }

    pub(super) fn handoff_path(&self, id: &str) -> anyhow::Result<PathBuf> {
        Ok(self.instance_dir(id)?.join("handoff.json"))
    }

    pub(super) fn has_pending_handoff(&self, id: &str) -> bool {
        has_pending_handoff_in_dir(&self.data_dir, id)
    }

    /// Acquire the instance exclusively before its checkout can be reused.
    /// Invalidate every pending ticket while locked, including a child that
    /// was spawned but not yet scheduled when the prior Studio disappeared.
    pub(super) fn reserve_world(&self, config: &InstanceConfig, ticket: Option<&str>) -> anyhow::Result<PathBuf> {
        use std::io::Write;
        validate_instance_id(&config.id)?;
        self.validate_checkout(config, &self.state.read().unwrap())?;
        let root = self.data_dir.canonicalize()?;
        let dir = root.join("instances").join(&config.id);
        std::fs::create_dir_all(&dir)?;
        anyhow::ensure!(dir.canonicalize()? == dir, "redirected Studio instance directory");
        let path = dir.join(".world.lock");
        let mut file = exclusive(&path)?;
        file.set_len(0)?;
        if let Some(token) = ticket { file.write_all(token.as_bytes())?; }
        // A concurrent fork can briefly inherit this descriptor before
        // exec. Release the reservation before joining it in shared mode.
        file.unlock()?;
        Ok(path)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn state_path(&self) -> &Path {
        &self.state_path
    }

    /// Resolve the game working directory for an instance.
    pub fn resolve_worktree_dir(&self, config: &InstanceConfig) -> PathBuf {
        if let Some(custom) = config
            .worktree_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            PathBuf::from(custom)
        } else {
            self.data_dir.join("instances").join(&config.id).join("repo")
        }
    }

    fn validate_checkout(&self, config: &InstanceConfig, state: &StudioState) -> anyhow::Result<()> {
        validate_layout_disjoint(&config.external_storage, &config.runtime_generated)?;
        let raw_live = self.resolve_worktree_dir(config);
        let live = checkout_path(&raw_live)?;
        let lex_live = lexical_normalize_abs(&raw_live)?;
        let root = crate::strip_windows_verbatim_prefix(self.data_dir.canonicalize()?);
        let lex_root = lexical_normalize_abs(&self.data_dir)?;
        let own = root.join("instances").join(&config.id).join("repo");
        anyhow::ensure!(!paths_overlap_fs(&root, &live) || (live == own),
            "keep Studio locks and staged checkouts separate from live worlds");
        anyhow::ensure!(!root.starts_with(&live) && !live.starts_with(root.join("candidates"))
            && (!live.starts_with(root.join("instances")) || live == own),
            "keep Studio locks and staged checkouts separate from live worlds");
        let mut other_checkouts = Vec::new();
        for rec in state.instances.values().filter(|r| r.config.id != config.id) {
            let other_raw = self.resolve_worktree_dir(&rec.config);
            let other = checkout_path(&other_raw)?;
            let lex_other = lexical_normalize_abs(&other_raw)?;
            anyhow::ensure!(!paths_overlap_fs(&live, &other),
                "checkout overlaps instance '{}'", rec.config.id);
            other_checkouts.push((rec.config.id.as_str(), other, lex_other));
        }
        for (key, target) in &config.external_storage {
            if target.is_empty() {
                continue;
            }
            let target_path = Path::new(target);
            let lex_target = lexical_normalize_abs(target_path)?;
            let resolved_target = checkout_path(target_path)?;
            anyhow::ensure!(
                !paths_overlap_fs(&resolved_target, &live) && !paths_overlap_fs(&lex_target, &lex_live),
                "external storage target for '{key}' must not overlap the live checkout"
            );
            anyhow::ensure!(
                !paths_overlap_fs(&resolved_target, &root) && !paths_overlap_fs(&lex_target, &lex_root),
                "external storage target for '{key}' must not overlap Studio data_dir or candidates"
            );
            anyhow::ensure!(
                !has_git_component(&resolved_target) && !has_git_component(&lex_target),
                "external storage target for '{key}' must not reference a .git directory"
            );
            for (other_id, other, lex_other) in &other_checkouts {
                anyhow::ensure!(
                    !paths_overlap_fs(&resolved_target, other)
                        && !paths_overlap_fs(&lex_target, lex_other),
                    "external storage target for '{key}' overlaps instance '{other_id}' checkout"
                );
            }
        }
        Ok(())
    }

    /// This directory is never watched or used as the live world's cwd.
    pub(super) fn candidate_dir(&self, config: &InstanceConfig) -> anyhow::Result<PathBuf> {
        validate_instance_id(&config.id)?;
        let root = self.data_dir.join("candidates");
        let dir = root.join(&config.id);
        if !dir.try_exists()? {
            super::lock_checkout(&dir, true)?;
        }
        let dir = dir.canonicalize()?;
        let live = checkout_path(&self.resolve_worktree_dir(config))?;
        if dir != self.data_dir.canonicalize()?.join("candidates").join(&config.id)
            || dir.starts_with(&live) || live.starts_with(&dir)
        {
            bail!("candidate must be a separate checkout outside the live world");
        }
        Ok(dir)
    }

    pub fn to_view(&self, rec: &InstanceRecord) -> InstanceView {
        let dir = self.resolve_worktree_dir(&rec.config);
        let byond_hub_password_configured = rec
            .config
            .byond_hub_password
            .as_deref()
            .is_some_and(|s| !s.is_empty());
        let mut config = rec.config.clone();
        // Write-only secret: NEVER return the BYOND Hub password in API views.
        config.byond_hub_password = None;
        InstanceView {
            webhook_path: format!("/api/v1/webhooks/github/{}", rec.config.id),
            resolved_worktree_dir: dir.to_string_lossy().into_owned(),
            config,
            byond_hub_password_configured,
            test_merges: rec.test_merges.clone(),
            runtime: rec.runtime.clone(),
        }
    }

    fn persist_locked(&self, state: &StudioState) -> anyhow::Result<()> {
        let bytes = serde_json::to_vec_pretty(state).context("serialize studio-state.json")?;
        dmrun_core::persistence::replace_private(&self.state_path, &bytes)
            .with_context(|| format!("persist {}", self.state_path.display()))
    }

    pub fn list(&self) -> Vec<InstanceView> {
        let guard = self.state.read().unwrap();
        guard
            .instances
            .values()
            .map(|rec| self.to_view(rec))
            .collect()
    }

    pub fn list_records(&self) -> Vec<InstanceRecord> {
        let guard = self.state.read().unwrap();
        guard.instances.values().cloned().collect()
    }

    pub fn get(&self, id: &str) -> Option<InstanceRecord> {
        let guard = self.state.read().unwrap();
        guard.instances.get(id).cloned()
    }

    pub fn get_view(&self, id: &str) -> Option<InstanceView> {
        let guard = self.state.read().unwrap();
        guard.instances.get(id).map(|rec| self.to_view(rec))
    }

    pub fn create(&self, req: CreateInstanceRequest) -> anyhow::Result<InstanceView> {
        let name = req.name.trim().to_string();
        if name.is_empty() {
            bail!("instance name must not be empty");
        }
        let id = match req.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(explicit) => {
                validate_instance_id(explicit)?;
                explicit.to_string()
            }
            None => slugify_id(&name),
        };
        let auto_deploy_mode = req.auto_deploy_mode.unwrap_or_else(|| {
            if req.external_managed.unwrap_or(false) {
                "hot_reload".to_string()
            } else {
                default_deploy_mode()
            }
        });
        validate_deploy_mode(&auto_deploy_mode)?;
        let auth_mode = req.auth_mode.unwrap_or_else(default_auth_mode);
        validate_auth_mode(&auth_mode)?;

        let webhook_secret = req
            .webhook_secret
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| generate_hex_token(16));

        let branch = req
            .branch
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(default_branch);
        let dme_path = req
            .dme_path
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(default_dme_path);
        let worktree_dir = req
            .worktree_dir
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let byond_hub = req
            .byond_hub
            .as_deref()
            .map(|v| validate_byond_hub_text("byond_hub", v))
            .transpose()?
            .flatten();
        let byond_hub_visibility = req
            .byond_hub_visibility
            .as_deref()
            .map(validate_byond_hub_visibility_opt)
            .transpose()?
            .flatten();
        let byond_hub_password = req
            .byond_hub_password
            .as_deref()
            .map(validate_byond_hub_password)
            .transpose()?
            .flatten();
        let byond_hub_address = req
            .byond_hub_address
            .as_deref()
            .map(|v| validate_byond_hub_text("byond_hub_address", v))
            .transpose()?
            .flatten();
        let ss14_port = req.ss14_port.filter(|&p| p > 0);
        let ss14_client_pack = req
            .ss14_client_pack
            .as_deref()
            .map(|v| validate_ss14_text("ss14_client_pack", v))
            .transpose()?
            .flatten();
        let ss14_auth = req
            .ss14_auth
            .as_deref()
            .map(validate_ss14_auth_opt)
            .transpose()?
            .flatten();
        let ss14_public_address = req
            .ss14_public_address
            .as_deref()
            .map(|v| validate_ss14_text("ss14_public_address", v))
            .transpose()?
            .flatten();
        let ss14_hub_urls =
            validate_ss14_list("ss14_hub_urls", req.ss14_hub_urls.unwrap_or_default())?;
        let ss14_tags = validate_ss14_list("ss14_tags", req.ss14_tags.unwrap_or_default())?;
        let ss14_desc = req
            .ss14_desc
            .as_deref()
            .map(|v| validate_ss14_text("ss14_desc", v))
            .transpose()?
            .flatten();

        let config = InstanceConfig {
            id: id.clone(),
            name,
            repo_url: req.repo_url.trim().to_string(),
            branch: branch.clone(),
            dme_path,
            worktree_dir,
            auto_pull_interval_mins: req.auto_pull_interval_mins.unwrap_or(0),
            auto_deploy_mode,
            webhook_secret,
            http_port: req.http_port.unwrap_or_else(default_http_port),
            bind_addr: req
                .bind_addr
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(default_bind_addr),
            byond_native_port: req.byond_native_port.filter(|&p| p > 0),
            byond_topic_port: req.byond_topic_port.filter(|&p| p > 0),
            byond_hub,
            byond_hub_visibility,
            byond_hub_password,
            byond_hub_address,
            ss14_port,
            ss14_client_pack,
            ss14_auth,
            ss14_public_address,
            ss14_hub_urls,
            ss14_tags,
            ss14_desc,
            lenient: req.lenient.unwrap_or(true),
            fast_init: req.fast_init.unwrap_or(true),
            no_cache: req.no_cache.unwrap_or(false),
            hot_reload: req.hot_reload.unwrap_or(true),
            hot_reload_watch: req.hot_reload_watch.unwrap_or(true),
            hot_reload_interval_ms: req
                .hot_reload_interval_ms
                .unwrap_or_else(default_hot_reload_interval_ms)
                .clamp(250, 10_000),
            replay_enabled: req.replay_enabled.unwrap_or(true),
            replay_publish: req.replay_publish.unwrap_or(true),
            replay_include_chat: req.replay_include_chat.unwrap_or(true),
            replay_include_statpanel: req.replay_include_statpanel.unwrap_or(true),
            replay_include_inputs: req.replay_include_inputs.unwrap_or(false),
            replay_record_hz: req
                .replay_record_hz
                .unwrap_or_else(default_replay_hz)
                .clamp(1, 100),
            replay_keyframe_secs: req
                .replay_keyframe_secs
                .unwrap_or_else(default_replay_keyframe_secs)
                .max(1),
            replay_max_disk_mib: req
                .replay_max_disk_mib
                .unwrap_or_else(default_replay_max_disk_mib),
            replay_max_rounds: req
                .replay_max_rounds
                .unwrap_or_else(default_replay_max_rounds),
            defines: req.defines.unwrap_or_default(),
            auth_mode,
            server_name: req.server_name.map(|s| s.trim().to_string()).unwrap_or_default(),
            server_desc: req.server_desc.map(|s| s.trim().to_string()).unwrap_or_default(),
            server_codebase: req.server_codebase.map(|s| s.trim().to_string()).unwrap_or_default(),
            server_region: req.server_region.map(|s| s.trim().to_string()).unwrap_or_default(),
            server_tags: req.server_tags.unwrap_or_default(),
            public_url: req.public_url.unwrap_or_default(),
            hub_url: req.hub_url.unwrap_or_default(),
            hub_public_key: req.hub_public_key.unwrap_or_default(),
            admin_token: req.admin_token.unwrap_or_default(),
            auto_start: req.auto_start.unwrap_or(false),
            auto_restart: req.auto_restart.unwrap_or(false),
            external_managed: req.external_managed.unwrap_or(false),
            systemd_unit: req
                .systemd_unit
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            extra_args: req.extra_args.unwrap_or_default(),
            extra_env: req.extra_env.unwrap_or_default(),
            build_command: validate_build_command(req.build_command.unwrap_or_default())?,
            build_triggers: validate_build_triggers(req.build_triggers.unwrap_or_default())?,
            external_storage: validate_external_storage(req.external_storage.unwrap_or_default())?,
            runtime_generated: validate_runtime_generated(req.runtime_generated.unwrap_or_default())?,
        };

        let mut test_merges = req.test_merges.unwrap_or_default();
        for tm in &mut test_merges {
            if tm.pr_number == 0 {
                bail!("test merge pr_number must be > 0");
            }
            if tm.last_status.is_empty() {
                tm.last_status = "pending".to_string();
            }
        }

        let mut record = InstanceRecord {
            config,
            test_merges,
            runtime: InstanceRuntime {
                git_branch: Some(branch),
                ..InstanceRuntime::default()
            },
        };

        let mut guard = self.state.write().unwrap();
        if guard.instances.contains_key(&id) {
            bail!("instance '{id}' already exists");
        }
        self.validate_checkout(&record.config, &guard)?;
        loop {
            if let Some(owner) = listener_owner(&guard, &record.config) {
                if req.http_port.is_some() {
                    bail!("HTTP listener already configured for instance '{owner}'");
                }
            } else if req.http_port.is_none()
                && record.config.ss14_port == Some(record.config.http_port)
            {
                // Skip past an explicit ss14_port when picking a default http_port.
            } else {
                break;
            }
            record.config.http_port = record.config.http_port.checked_add(1)
                .context("no default HTTP port available")?;
        }
        validate_ss14_ports(&record.config)?;
        if let Some(owner) = ss14_listener_owner(&guard, &record.config) {
            bail!("SS14 listener already configured for instance '{owner}'");
        }
        guard.instances.insert(id.clone(), record.clone());
        if let Err(error) = self.persist_locked(&guard) {
            guard.instances.remove(&id);
            return Err(error);
        }
        Ok(self.to_view(&record))
    }

    pub fn update(&self, id: &str, patch: UpdateInstanceRequest) -> anyhow::Result<InstanceView> {
        let mut guard = self.state.write().unwrap();
        // Validate the full patch on a copy. Failed edits cannot partially
        // change the configuration underneath an already prepared plan.
        let mut rec = guard.instances.get(id).cloned()
            .with_context(|| format!("instance '{id}' not found"))?;
        if let Some(name) = patch.name {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                bail!("instance name must not be empty");
            }
            rec.config.name = trimmed.to_string();
        }
        if let Some(repo_url) = patch.repo_url {
            rec.config.repo_url = repo_url.trim().to_string();
        }
        if let Some(branch) = patch.branch {
            let trimmed = branch.trim();
            if trimmed.is_empty() {
                bail!("branch must not be empty");
            }
            rec.config.branch = trimmed.to_string();
        }
        if let Some(dme_path) = patch.dme_path {
            let trimmed = dme_path.trim();
            if trimmed.is_empty() {
                bail!("dme_path must not be empty");
            }
            rec.config.dme_path = trimmed.to_string();
        }
        if let Some(worktree_dir) = patch.worktree_dir {
            let next = worktree_dir
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if next != rec.config.worktree_dir {
                rec.config.worktree_dir = next;
                rec.runtime.build_stamp = None;
                rec.runtime.build_commit = None;
            }
        }
        if let Some(mins) = patch.auto_pull_interval_mins {
            rec.config.auto_pull_interval_mins = mins;
        }
        if let Some(mode) = patch.auto_deploy_mode {
            validate_deploy_mode(&mode)?;
            rec.config.auto_deploy_mode = mode;
        }
        if let Some(secret) = patch.webhook_secret {
            let trimmed = secret.trim();
            if trimmed.is_empty() {
                rec.config.webhook_secret = generate_hex_token(16);
            } else {
                rec.config.webhook_secret = trimmed.to_string();
            }
        }
        if let Some(port) = patch.http_port {
            rec.config.http_port = port;
        }
        if let Some(bind) = patch.bind_addr {
            if !bind.trim().is_empty() {
                rec.config.bind_addr = bind.trim().to_string();
            }
        }
        if let Some(port) = patch.byond_native_port {
            rec.config.byond_native_port = port.filter(|&p| p > 0);
        }
        if let Some(port) = patch.byond_topic_port {
            rec.config.byond_topic_port = port.filter(|&p| p > 0);
        }
        if let Some(hub) = patch.byond_hub {
            rec.config.byond_hub = match hub {
                Some(raw) => validate_byond_hub_text("byond_hub", &raw)?,
                None => None,
            };
        }
        if let Some(vis) = patch.byond_hub_visibility {
            rec.config.byond_hub_visibility = match vis {
                Some(raw) => validate_byond_hub_visibility_opt(&raw)?,
                None => None,
            };
        }
        if patch.clear_byond_hub_password == Some(true) {
            rec.config.byond_hub_password = None;
        } else if let Some(pw) = patch.byond_hub_password {
            rec.config.byond_hub_password = match pw {
                Some(raw) => validate_byond_hub_password(&raw)?,
                None => None,
            };
        }
        if let Some(addr) = patch.byond_hub_address {
            rec.config.byond_hub_address = match addr {
                Some(raw) => validate_byond_hub_text("byond_hub_address", &raw)?,
                None => None,
            };
        }
        if let Some(port) = patch.ss14_port {
            rec.config.ss14_port = port.filter(|&p| p > 0);
        }
        if let Some(pack) = patch.ss14_client_pack {
            rec.config.ss14_client_pack = match pack {
                Some(raw) => validate_ss14_text("ss14_client_pack", &raw)?,
                None => None,
            };
        }
        if let Some(auth) = patch.ss14_auth {
            rec.config.ss14_auth = match auth {
                Some(raw) => validate_ss14_auth_opt(&raw)?,
                None => None,
            };
        }
        if let Some(addr) = patch.ss14_public_address {
            rec.config.ss14_public_address = match addr {
                Some(raw) => validate_ss14_text("ss14_public_address", &raw)?,
                None => None,
            };
        }
        if let Some(urls) = patch.ss14_hub_urls {
            rec.config.ss14_hub_urls = validate_ss14_list("ss14_hub_urls", urls)?;
        }
        if let Some(tags) = patch.ss14_tags {
            rec.config.ss14_tags = validate_ss14_list("ss14_tags", tags)?;
        }
        if let Some(desc) = patch.ss14_desc {
            rec.config.ss14_desc = match desc {
                Some(raw) => validate_ss14_text("ss14_desc", &raw)?,
                None => None,
            };
        }
        if let Some(v) = patch.lenient {
            rec.config.lenient = v;
        }
        if let Some(v) = patch.fast_init {
            rec.config.fast_init = v;
        }
        if let Some(v) = patch.no_cache {
            rec.config.no_cache = v;
        }
        if let Some(v) = patch.hot_reload {
            rec.config.hot_reload = v;
        }
        if let Some(v) = patch.hot_reload_watch {
            rec.config.hot_reload_watch = v;
        }
        if let Some(v) = patch.hot_reload_interval_ms {
            rec.config.hot_reload_interval_ms = v.clamp(250, 10_000);
        }
        if let Some(v) = patch.replay_enabled {
            rec.config.replay_enabled = v;
        }
        if let Some(v) = patch.replay_publish {
            rec.config.replay_publish = v;
        }
        if let Some(v) = patch.replay_include_chat {
            rec.config.replay_include_chat = v;
        }
        if let Some(v) = patch.replay_include_statpanel {
            rec.config.replay_include_statpanel = v;
        }
        if let Some(v) = patch.replay_include_inputs {
            rec.config.replay_include_inputs = v;
        }
        if let Some(v) = patch.replay_record_hz {
            rec.config.replay_record_hz = v.clamp(1, 100);
        }
        if let Some(v) = patch.replay_keyframe_secs {
            rec.config.replay_keyframe_secs = v.max(1);
        }
        if let Some(v) = patch.replay_max_disk_mib {
            rec.config.replay_max_disk_mib = v;
        }
        if let Some(v) = patch.replay_max_rounds {
            rec.config.replay_max_rounds = v;
        }
        if let Some(defines) = patch.defines {
            rec.config.defines = defines;
        }
        if let Some(auth_mode) = patch.auth_mode {
            validate_auth_mode(&auth_mode)?;
            rec.config.auth_mode = auth_mode;
        }
        if let Some(v) = patch.server_name {
            rec.config.server_name = v.trim().to_string();
        }
        if let Some(v) = patch.server_desc {
            rec.config.server_desc = v.trim().to_string();
        }
        if let Some(v) = patch.server_codebase {
            rec.config.server_codebase = v.trim().to_string();
        }
        if let Some(v) = patch.server_region {
            rec.config.server_region = v.trim().to_string();
        }
        if let Some(v) = patch.server_tags {
            rec.config.server_tags = v;
        }
        if let Some(v) = patch.public_url {
            rec.config.public_url = v;
        }
        if let Some(v) = patch.hub_url {
            rec.config.hub_url = v;
        }
        if let Some(v) = patch.hub_public_key {
            rec.config.hub_public_key = v;
        }
        if let Some(v) = patch.admin_token {
            rec.config.admin_token = v;
        }
        if let Some(v) = patch.auto_start {
            rec.config.auto_start = v;
        }
        if let Some(v) = patch.auto_restart {
            rec.config.auto_restart = v;
        }
        if let Some(v) = patch.external_managed {
            rec.config.external_managed = v;
        }
        if let Some(unit) = patch.systemd_unit {
            rec.config.systemd_unit = unit
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
        }
        if let Some(v) = patch.extra_args {
            rec.config.extra_args = v;
        }
        if let Some(v) = patch.extra_env {
            rec.config.extra_env = v;
        }
        if let Some(v) = patch.build_command {
            rec.config.build_command = validate_build_command(v)?;
        }
        if let Some(v) = patch.build_triggers {
            rec.config.build_triggers = validate_build_triggers(v)?;
        }
        if let Some(v) = patch.external_storage {
            rec.config.external_storage = validate_external_storage(v)?;
        }
        if let Some(v) = patch.runtime_generated {
            rec.config.runtime_generated = validate_runtime_generated(v)?;
        }

        rec.runtime.next_pull_at_ms = None;
        rec.runtime.pull_failures = 0;
        self.validate_checkout(&rec.config, &guard)?;
        let current = &guard.instances[id].config;
        if (current.http_port, &current.bind_addr) != (rec.config.http_port, &rec.config.bind_addr) {
            if let Some(owner) = listener_owner(&guard, &rec.config) {
                bail!("HTTP listener already configured for instance '{owner}'");
            }
        }
        if (
            current.ss14_port,
            current.http_port,
            current.byond_native_port,
            current.byond_topic_port,
        ) != (
            rec.config.ss14_port,
            rec.config.http_port,
            rec.config.byond_native_port,
            rec.config.byond_topic_port,
        ) {
            validate_ss14_ports(&rec.config)?;
        }
        if (current.ss14_port, &current.bind_addr) != (rec.config.ss14_port, &rec.config.bind_addr) {
            if let Some(owner) = ss14_listener_owner(&guard, &rec.config) {
                bail!("SS14 listener already configured for instance '{owner}'");
            }
        }
        let prior = guard.instances.insert(id.to_string(), rec.clone()).unwrap();
        if let Err(error) = self.persist_locked(&guard) {
            guard.instances.insert(id.to_string(), prior);
            return Err(error);
        }
        Ok(self.to_view(&rec))
    }

    pub fn delete(&self, id: &str) -> anyhow::Result<bool> {
        let mut guard = self.state.write().unwrap();
        let existed = guard.instances.remove(id).is_some();
        if existed {
            self.persist_locked(&guard)?;
        }
        Ok(existed)
    }

    /// Upsert a PR test-merge entry on an instance.
    pub fn upsert_test_merge(
        &self,
        id: &str,
        pr_number: u64,
        title: Option<String>,
        enabled: Option<bool>,
    ) -> anyhow::Result<Vec<TestMerge>> {
        if pr_number == 0 {
            bail!("pr_number must be > 0");
        }
        let mut guard = self.state.write().unwrap();
        let rec = guard
            .instances
            .get_mut(id)
            .with_context(|| format!("instance '{id}' not found"))?;
        if let Some(existing) = rec.test_merges.iter_mut().find(|tm| tm.pr_number == pr_number) {
            if let Some(t) = title {
                existing.title = t;
            }
            if let Some(en) = enabled {
                existing.enabled = en;
                if !en {
                    existing.last_status = "disabled".to_string();
                } else if existing.last_status == "disabled" {
                    existing.last_status = "pending".to_string();
                }
            }
        } else {
            let is_enabled = enabled.unwrap_or(true);
            rec.test_merges.push(TestMerge {
                pr_number,
                title: title.unwrap_or_else(|| format!("PR #{pr_number}")),
                enabled: is_enabled,
                commit_sha: None,
                last_status: if is_enabled {
                    "pending".to_string()
                } else {
                    "disabled".to_string()
                },
                last_message: String::new(),
            });
            rec.test_merges.sort_by_key(|tm| tm.pr_number);
        }
        let list = rec.test_merges.clone();
        self.persist_locked(&guard)?;
        Ok(list)
    }

    pub fn remove_test_merge(&self, id: &str, pr_number: u64) -> anyhow::Result<bool> {
        let mut guard = self.state.write().unwrap();
        let rec = guard
            .instances
            .get_mut(id)
            .with_context(|| format!("instance '{id}' not found"))?;
        let before = rec.test_merges.len();
        rec.test_merges.retain(|tm| tm.pr_number != pr_number);
        let removed = rec.test_merges.len() != before;
        if removed {
            self.persist_locked(&guard)?;
        }
        Ok(removed)
    }

    /// Mutate an instance's runtime (and optionally test-merges) and optionally persist.
    pub fn mutate_record<F, R>(&self, id: &str, persist: bool, f: F) -> anyhow::Result<R>
    where
        F: FnOnce(&mut InstanceRecord) -> R,
    {
        let mut guard = self.state.write().unwrap();
        let rec = guard
            .instances
            .get_mut(id)
            .with_context(|| format!("instance '{id}' not found"))?;
        let before = persist.then(|| rec.clone());
        let result = f(rec);
        if let Some(before) = before {
            if let Err(error) = self.persist_locked(&guard) {
                guard.instances.insert(id.to_string(), before);
                return Err(error);
            }
        }
        Ok(result)
    }
}

pub fn validate_instance_id(id: &str) -> anyhow::Result<()> {
    if id.is_empty() || id.len() > 64 {
        bail!("instance id must be 1..=64 characters");
    }
    if id.starts_with('-') || id.starts_with('.') {
        bail!("instance id must not start with '-' or '.'");
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        bail!("instance id may contain only ASCII letters, digits, '-' and '_'");
    }
    Ok(())
}

pub fn validate_deploy_mode(mode: &str) -> anyhow::Result<()> {
    if !VALID_DEPLOY_MODES.contains(&mode) {
        bail!(
            "invalid auto_deploy_mode '{mode}'; expected one of: {}",
            VALID_DEPLOY_MODES.join(", ")
        );
    }
    Ok(())
}

/// Validate a build command argument vector without dropping meaningful arguments.
/// Pass an empty array to disable the build hook.
pub fn validate_build_command(argv: Vec<String>) -> anyhow::Result<Vec<String>> {
    if argv.is_empty() {
        return Ok(argv);
    }
    if argv[0].trim().is_empty() {
        bail!("build_command program (argv[0]) must not be empty");
    }
    if argv.iter().any(|a| a.contains('\0')) {
        bail!("build_command must not contain NUL bytes");
    }
    Ok(argv)
}

/// Validate relative path prefixes or glob patterns used by `build_triggers`.
pub fn validate_build_triggers(patterns: Vec<String>) -> anyhow::Result<Vec<String>> {
    let mut out = Vec::new();
    for raw in patterns {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.contains('\0') {
            bail!("build_triggers must not contain NUL bytes");
        }
        let normalized = trimmed.replace('\\', "/");
        let normalized = normalized.strip_prefix("./").unwrap_or(&normalized);
        if normalized.is_empty() {
            continue;
        }
        let starts_with_drive = normalized.as_bytes().get(1) == Some(&b':')
            && normalized.as_bytes()[0].is_ascii_alphabetic();
        if normalized.starts_with('/') || starts_with_drive {
            bail!("build_triggers pattern '{trimmed}' must be relative to the checkout");
        }
        if normalized.split('/').any(|seg| seg == "..") {
            bail!("build_triggers pattern '{trimmed}' must not contain '..'");
        }
        if !out.iter().any(|existing| existing == normalized) {
            out.push(normalized.to_string());
        }
    }
    Ok(out)
}

fn rel_paths_overlap(a: &str, b: &str) -> bool {
    let a = a.to_ascii_lowercase();
    let b = b.to_ascii_lowercase();
    a == b
        || a.strip_prefix(&b).is_some_and(|r| r.starts_with('/'))
        || b.strip_prefix(&a).is_some_and(|r| r.starts_with('/'))
}

fn lexical_normalize_abs(path: &Path) -> anyhow::Result<PathBuf> {
    use std::path::Component;
    let abs = std::path::absolute(path)?;
    let abs = crate::strip_windows_verbatim_prefix(abs);
    let mut out = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    Ok(out)
}

fn paths_overlap_fs(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        let a_norm = a.to_string_lossy().to_ascii_lowercase().replace('\\', "/");
        let b_norm = b.to_string_lossy().to_ascii_lowercase().replace('\\', "/");
        let a_trim = a_norm.trim_end_matches('/');
        let b_trim = b_norm.trim_end_matches('/');
        a_trim == b_trim
            || a_trim.strip_prefix(b_trim).is_some_and(|r| r.starts_with('/'))
            || b_trim.strip_prefix(a_trim).is_some_and(|r| r.starts_with('/'))
    }
    #[cfg(not(windows))]
    {
        a.starts_with(b) || b.starts_with(a)
    }
}

fn has_git_component(path: &Path) -> bool {
    path.components().any(|c| {
        matches!(c, std::path::Component::Normal(s) if s.to_string_lossy().eq_ignore_ascii_case(".git"))
    })
}

/// Plain relative paths keep sparse patterns and pathspecs literal.
fn checkout_relative(raw: &str) -> anyhow::Result<String> {
    anyhow::ensure!(
        !raw.chars().any(char::is_control),
        "invalid checkout path '{raw}': control characters are not allowed"
    );
    let path = raw.trim().trim_end_matches('/').to_string();
    let plain = !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains(['*', '?', '[', ']', '!', '#', '\0', ':'])
        && path
            .split('/')
            .all(|c| !c.is_empty() && c != "." && c != ".." && !c.eq_ignore_ascii_case(".git"));
    anyhow::ensure!(plain, "invalid checkout path '{raw}': use a plain relative path");
    Ok(path)
}

pub fn validate_external_storage(
    paths: BTreeMap<String, String>,
) -> anyhow::Result<BTreeMap<String, String>> {
    use std::path::Component;
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for (raw_path, raw_target) in paths {
        let path = checkout_relative(&raw_path)?;
        anyhow::ensure!(
            !raw_target.chars().any(char::is_control),
            "external storage target for '{path}' must not contain control characters"
        );
        let target = raw_target.trim().to_string();
        if !target.is_empty() {
            let tp = Path::new(&target);
            anyhow::ensure!(
                tp.is_absolute(),
                "external storage target for '{path}' must be an absolute path"
            );
            anyhow::ensure!(
                !tp.components().any(|c| matches!(c, Component::ParentDir)),
                "external storage target for '{path}' must not contain '..' components"
            );
            anyhow::ensure!(
                tp.components().any(|c| matches!(c, Component::Normal(_))),
                "external storage target for '{path}' must not be a filesystem root"
            );
            anyhow::ensure!(
                !has_git_component(tp),
                "external storage target for '{path}' must not reference a .git directory"
            );
        }
        anyhow::ensure!(
            !out.keys().any(|existing| existing.eq_ignore_ascii_case(&path)),
            "duplicate or case-colliding external storage path: '{path}'"
        );
        anyhow::ensure!(
            out.keys().all(|existing| !rel_paths_overlap(existing, &path)),
            "external storage paths must not be nested: '{path}'"
        );
        out.insert(path, target);
    }
    Ok(out)
}

pub fn validate_runtime_generated(paths: Vec<String>) -> anyhow::Result<Vec<String>> {
    let mut out = Vec::new();
    for raw in &paths {
        anyhow::ensure!(
            !raw.chars().any(char::is_control),
            "invalid runtime_generated path '{raw}': control characters are not allowed"
        );
        if raw.trim().is_empty() {
            continue;
        }
        out.push(checkout_relative(raw)?);
    }
    out.sort();
    out.dedup();
    Ok(out)
}

fn validate_layout_disjoint(
    external: &BTreeMap<String, String>,
    generated: &[String],
) -> anyhow::Result<()> {
    for gen_path in generated {
        for ext_path in external.keys() {
            anyhow::ensure!(
                !rel_paths_overlap(ext_path, gen_path),
                "runtime_generated path '{gen_path}' overlaps external_storage path '{ext_path}'"
            );
        }
    }
    Ok(())
}

pub fn validate_auth_mode(mode: &str) -> anyhow::Result<()> {
    if !VALID_AUTH_MODES.contains(&mode) {
        bail!(
            "invalid auth_mode '{mode}'; expected one of: {}",
            VALID_AUTH_MODES.join(", ")
        );
    }
    Ok(())
}

pub fn validate_byond_hub_visibility(vis: &str) -> anyhow::Result<String> {
    let normalized = vis.trim().to_ascii_lowercase();
    if !VALID_BYOND_HUB_VISIBILITIES.contains(&normalized.as_str()) {
        bail!(
            "invalid byond_hub_visibility '{vis}'; expected one of: {}",
            VALID_BYOND_HUB_VISIBILITIES.join(", ")
        );
    }
    Ok(normalized)
}

fn validate_byond_hub_visibility_opt(raw: &str) -> anyhow::Result<Option<String>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    validate_byond_hub_visibility(trimmed).map(Some)
}

fn validate_byond_hub_text(field: &str, raw: &str) -> anyhow::Result<Option<String>> {
    if raw.chars().any(char::is_control) {
        bail!("{field} must not contain control characters");
    }
    let trimmed = raw.trim();
    Ok((!trimmed.is_empty()).then(|| trimmed.to_string()))
}

fn validate_byond_hub_password(raw: &str) -> anyhow::Result<Option<String>> {
    if raw.contains(['\0', '\r', '\n']) {
        bail!("byond_hub_password must not contain NUL or newline characters");
    }
    Ok((!raw.is_empty()).then(|| raw.to_string()))
}

pub fn validate_ss14_auth(auth: &str) -> anyhow::Result<String> {
    if auth.chars().any(char::is_control) {
        bail!("ss14_auth must not contain control characters");
    }
    let normalized = auth.trim().to_ascii_lowercase();
    if !VALID_SS14_AUTH_MODES.contains(&normalized.as_str()) {
        bail!(
            "invalid ss14_auth '{auth}'; expected one of: {}",
            VALID_SS14_AUTH_MODES.join(", ")
        );
    }
    Ok(normalized)
}

fn validate_ss14_auth_opt(raw: &str) -> anyhow::Result<Option<String>> {
    if raw.chars().any(char::is_control) {
        bail!("ss14_auth must not contain control characters");
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    validate_ss14_auth(trimmed).map(Some)
}

fn validate_ss14_text(field: &str, raw: &str) -> anyhow::Result<Option<String>> {
    if raw.chars().any(char::is_control) {
        bail!("{field} must not contain control characters");
    }
    let trimmed = raw.trim();
    Ok((!trimmed.is_empty()).then(|| trimmed.to_string()))
}

fn validate_ss14_list(field: &str, items: Vec<String>) -> anyhow::Result<Vec<String>> {
    let mut out = Vec::new();
    for raw in items {
        if raw.chars().any(char::is_control) {
            bail!("{field} entries must not contain control characters");
        }
        for part in raw.split(',') {
            let trimmed = part.trim();
            if !trimmed.is_empty() && !out.iter().any(|existing: &String| existing == trimmed) {
                out.push(trimmed.to_string());
            }
        }
    }
    Ok(out)
}

pub fn validate_ss14_ports(config: &InstanceConfig) -> anyhow::Result<()> {
    let Some(ss14_port) = config.ss14_port.filter(|&p| p > 0) else {
        return Ok(());
    };
    if ss14_port == config.http_port {
        bail!("ss14_port ({ss14_port}) conflicts with http_port");
    }
    if config.byond_native_port.filter(|&p| p > 0) == Some(ss14_port) {
        bail!("ss14_port ({ss14_port}) conflicts with byond_native_port");
    }
    if config.byond_topic_port.filter(|&p| p > 0) == Some(ss14_port) {
        bail!("ss14_port ({ss14_port}) conflicts with byond_topic_port");
    }
    Ok(())
}

fn slugify_id(name: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() >= 48 {
            break;
        }
    }
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        format!("inst-{}", &generate_hex_token(4))
    } else {
        slug
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_boot_cannot_reuse_a_superseded_launch_ticket() {
        use dmrun_core::deployment::join_world;
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let cfg = store.create(CreateInstanceRequest {
            id: Some("game".into()), name: "Game".into(), ..Default::default()
        }).unwrap().config;
        let old = "a".repeat(32);
        let new = "b".repeat(32);
        let path = store.reserve_world(&cfg, Some(&old)).unwrap();
        let parent = join_world(&path, &old).unwrap();
        let child = join_world(&path, &old).unwrap();
        assert!(store.reserve_world(&cfg, Some(&new)).is_err());
        drop(parent);
        drop(store);
        let store = Store::open(dir.path()).unwrap();
        assert_eq!(store.get("game").unwrap().runtime.state, "orphaned");
        assert!(store.reserve_world(&cfg,None).is_err());
        drop(child);
        drop(store);
        let store = Store::open(dir.path()).unwrap();
        let runtime = store.get("game").unwrap().runtime;
        assert_eq!(runtime.state,"stopped");
        assert_eq!(runtime.deployment.phase,"interrupted");
        store.reserve_world(&cfg,None).unwrap();
        assert!(join_world(&path,&old).is_err());
        store.reserve_world(&cfg,Some(&new)).unwrap();
        assert!(join_world(&path,&old).is_err());
        assert!(join_world(&path,&new).is_ok());
    }

    #[test]
    fn another_id_cannot_mutate_a_live_checkout_through_an_alias() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("control")).unwrap();
        let live = dir.path().join("worktree");
        let request = |id: &str, path: &Path| CreateInstanceRequest {
            id: Some(id.into()), name: id.into(), worktree_dir: Some(path.display().to_string()),
            ..Default::default()
        };
        store.create(request("main", &live)).unwrap();
        assert!(store.create(request("other", &live.join("nested"))).is_err());
        assert!(store.create(request("other", &dir.path().join("control/candidates/main"))).is_err());
        store.create(request("other", &dir.path().join("separate"))).unwrap();
        std::fs::create_dir(&live).unwrap();
        #[cfg(unix)]
        let live = {
            let alias = dir.path().join("alias");
            std::os::unix::fs::symlink(&live, &alias).unwrap();
            alias
        };
        assert!(store.update("other", UpdateInstanceRequest {
            worktree_dir: Some(Some(live.display().to_string())), ..Default::default()
        }).is_err());
    }

    #[test]
    fn store_crud_persists_atomically_and_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();

        let created = store
            .create(CreateInstanceRequest {
                id: Some("tg-main".into()),
                name: "TG Main Station".into(),
                repo_url: "https://github.com/tgstation/tgstation.git".into(),
                http_port: Some(8390),
                defines: Some(vec!["CBT".into()]),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(created.config.id, "tg-main");
        assert_eq!(created.config.http_port, 8390);
        assert_eq!(created.config.webhook_secret.len(), 32);
        assert_eq!(created.webhook_path, "/api/v1/webhooks/github/tg-main");

        let merges = store
            .upsert_test_merge("tg-main", 42, Some("Add fusion engine".into()), Some(true))
            .unwrap();
        assert_eq!(merges.len(), 1);
        assert_eq!(merges[0].pr_number, 42);

        store
            .update(
                "tg-main",
                UpdateInstanceRequest {
                    auto_deploy_mode: Some("round_end".into()),
                    auto_pull_interval_mins: Some(15),
                    ..Default::default()
                },
            )
            .unwrap();

        // Reopen from disk and verify persistence.
        assert!(Store::open(dir.path()).is_err());
        drop(store);
        let reopened = Store::open(dir.path()).unwrap();
        let loaded = reopened.get_view("tg-main").unwrap();
        assert_eq!(loaded.config.auto_deploy_mode, "round_end");
        assert_eq!(loaded.config.auto_pull_interval_mins, 15);
        assert_eq!(loaded.test_merges.len(), 1);
        assert_eq!(loaded.test_merges[0].title, "Add fusion engine");

        assert!(reopened.remove_test_merge("tg-main", 42).unwrap());
        assert!(reopened.delete("tg-main").unwrap());
        assert!(reopened.get("tg-main").is_none());
    }

    #[test]
    fn rejects_invalid_ids_and_modes() {
        assert!(validate_instance_id("../escape").is_err());
        assert!(validate_instance_id("-flag").is_err());
        assert!(validate_instance_id("bad/slash").is_err());
        assert!(validate_instance_id("good_inst-01").is_ok());
        assert!(validate_deploy_mode("bogus").is_err());
        assert!(validate_auth_mode("bogus").is_err());
    }

    #[test]
    fn build_command_validation_redaction_and_worktree_stamp_reset() {
        assert_eq!(validate_build_command(vec![]).unwrap(), Vec::<String>::new());
        assert!(validate_build_command(vec!["".into()]).is_err());
        assert!(validate_build_command(vec!["   ".into(), "--flag".into()]).is_err());
        assert!(validate_build_command(vec!["sh".into(), "a\0b".into()]).is_err());
        assert_eq!(
            validate_build_command(vec!["./build.sh".into(), "".into(), "--opt".into()]).unwrap(),
            vec!["./build.sh".to_string(), "".to_string(), "--opt".to_string()]
        );

        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("studio")).unwrap();
        let wt1 = dir.path().join("wt1");
        let wt2 = dir.path().join("wt2");
        let created = store
            .create(CreateInstanceRequest {
                id: Some("b".into()),
                name: "B".into(),
                worktree_dir: Some(wt1.display().to_string()),
                build_command: Some(vec!["./build.sh".into(), "--secret".into(), "hunter2".into()]),
                ..Default::default()
            })
            .unwrap();
        let op = crate::rbac::Principal {
            token_id: "tok".into(),
            label: "Op".into(),
            role: crate::rbac::Role::Operator,
            allowed_instances: vec![],
            is_root: false,
            permissions: crate::rbac::Role::Operator.permissions(),
        };
        let redacted = created.redact_for_principal(&op);
        assert_eq!(redacted.config.build_command, vec!["./build.sh", "<redacted>"]);

        store
            .mutate_record("b", true, |r| {
                r.runtime.build_stamp = Some("stamp1".into());
                r.runtime.build_commit = Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into());
            })
            .unwrap();
        store
            .update(
                "b",
                UpdateInstanceRequest {
                    worktree_dir: Some(Some(wt2.display().to_string())),
                    ..Default::default()
                },
            )
            .unwrap();
        let after = store.get("b").unwrap();
        assert_eq!(after.runtime.build_stamp, None);
        assert_eq!(after.runtime.build_commit, None);

        assert_eq!(
            validate_build_triggers(vec![
                " ./tgui/ ".into(),
                r"strings\i18n\*\tgui.json".into(),
                "".into(),
                "tgui/".into(),
            ])
            .unwrap(),
            vec!["tgui/".to_string(), "strings/i18n/*/tgui.json".to_string()]
        );
        assert!(validate_build_triggers(vec!["/etc/passwd".into()]).is_err());
        assert!(validate_build_triggers(vec!["C:\\tgui".into()]).is_err());
        assert!(validate_build_triggers(vec!["tgui/../secrets".into()]).is_err());
        assert!(validate_build_triggers(vec!["tgui/\0bad".into()]).is_err());
    }

    #[test]
    fn checkout_layout_paths_stay_plain_and_relative() {
        let shared_config = if cfg!(windows) {
            r"C:\srv\shared\config"
        } else {
            "/srv/shared/config"
        };
        let fs_root = if cfg!(windows) { r"C:\" } else { "/" };
        let parent_target = if cfg!(windows) {
            r"C:\srv\..\etc"
        } else {
            "/srv/../etc"
        };
        let git_target = if cfg!(windows) {
            r"C:\srv\.git\hooks"
        } else {
            "/srv/.git/hooks"
        };

        for bad in [
            "/abs",
            "../up",
            "a/../b",
            ".git",
            "x/*.dmi",
            "a\\b",
            ":(top)x",
            "data\n!/*",
            "data\r",
            "data\0x",
            "\n",
        ] {
            assert!(
                validate_runtime_generated(vec![bad.into(), "ok".into()]).is_err(),
                "expected rejection for {bad:?}"
            );
        }
        assert_eq!(
            validate_runtime_generated(vec!["icons/map/".into(), " ".into(), "icons/map".into()])
                .unwrap(),
            vec!["icons/map".to_string()]
        );

        let ok = BTreeMap::from([
            ("config/".to_string(), shared_config.to_string()),
            ("data".into(), "".into()),
        ]);
        assert_eq!(
            validate_external_storage(ok).unwrap().keys().collect::<Vec<_>>(),
            ["config", "data"]
        );

        // Reject relative targets, control chars, `..`, filesystem root, `.git`, duplicate/case-colliding, and nested keys.
        assert!(validate_external_storage(BTreeMap::from([("data".into(), "relative".into())])).is_err());
        assert!(validate_external_storage(BTreeMap::from([("data".into(), format!("{shared_config}\n"))])).is_err());
        assert!(validate_external_storage(BTreeMap::from([("data".into(), parent_target.into())])).is_err());
        assert!(validate_external_storage(BTreeMap::from([("data".into(), fs_root.into())])).is_err());
        assert!(validate_external_storage(BTreeMap::from([("data".into(), git_target.into())])).is_err());
        assert!(validate_external_storage(BTreeMap::from([
            ("data".into(), "".into()),
            ("data/".into(), "".into()),
        ])).is_err());
        assert!(validate_external_storage(BTreeMap::from([
            ("data".into(), "".into()),
            ("Data".into(), "".into()),
        ])).is_err());
        assert!(validate_external_storage(BTreeMap::from([
            ("data".into(), "".into()),
            ("data/x".into(), "".into()),
        ])).is_err());

        // Reject runtime_generated overlapping external_storage (equal, nested, or enclosing)
        // and reject external_storage targets overlapping live checkout or Studio data_dir/candidates.
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("studio");
        let live = dir.path().join("live");
        let safe_ext = dir.path().join("shared-data");
        std::fs::create_dir_all(&live).unwrap();
        std::fs::create_dir_all(&safe_ext).unwrap();
        let store = Store::open(&data_dir).unwrap();
        store
            .create(CreateInstanceRequest {
                id: Some("game".into()),
                name: "Game".into(),
                worktree_dir: Some(live.display().to_string()),
                external_storage: Some(BTreeMap::from([(
                    "data".into(),
                    safe_ext.display().to_string(),
                )])),
                ..Default::default()
            })
            .unwrap();
        // Equal, nested inside, and enclosing overlaps between runtime_generated and external_storage.
        for bad_gen in [vec!["data".into()], vec!["data/sub".into()], vec!["DATA/x".into()]] {
            assert!(
                store
                    .update(
                        "game",
                        UpdateInstanceRequest {
                            runtime_generated: Some(bad_gen.clone()),
                            ..Default::default()
                        }
                    )
                    .is_err(),
                "expected overlap rejection for {bad_gen:?}"
            );
        }
        assert!(
            store
                .update(
                    "game",
                    UpdateInstanceRequest {
                        external_storage: Some(BTreeMap::from([(
                            "data/saves".into(),
                            safe_ext.display().to_string(),
                        )])),
                        runtime_generated: Some(vec!["data".into()]),
                        ..Default::default()
                    }
                )
                .is_err(),
            "enclosing runtime_generated must be rejected"
        );
        // External targets overlapping live checkout, Studio data_dir, or candidates must be rejected.
        for bad_target in [
            live.clone(),
            live.join("sub"),
            dir.path().to_path_buf(),
            data_dir.clone(),
            data_dir.join("candidates/game"),
            data_dir.join("instances/game"),
        ] {
            assert!(
                store
                    .update(
                        "game",
                        UpdateInstanceRequest {
                            external_storage: Some(BTreeMap::from([(
                                "data".into(),
                                bad_target.display().to_string(),
                            )])),
                            ..Default::default()
                        }
                    )
                    .is_err(),
                "expected target overlap rejection for {}",
                bad_target.display()
            );
        }
    }

    #[test]
    fn byond_hub_settings_persist_private_mask_view_preserve_and_clear_password() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();

        let created = store
            .create(CreateInstanceRequest {
                id: Some("hub-test".into()),
                name: "Hub Test".into(),
                byond_hub: Some("  Exadv1.SpaceStation13  ".into()),
                byond_hub_visibility: Some("Visible".into()),
                byond_hub_password: Some("MyHubSecret123!".into()),
                byond_hub_address: Some(" play.example.org:8382 ".into()),
                ..Default::default()
            })
            .unwrap();

        // API view NEVER returns the password, while accurately setting byond_hub_password_configured.
        assert_eq!(created.config.byond_hub.as_deref(), Some("Exadv1.SpaceStation13"));
        assert_eq!(created.config.byond_hub_visibility.as_deref(), Some("visible"));
        assert_eq!(created.config.byond_hub_address.as_deref(), Some("play.example.org:8382"));
        assert_eq!(created.config.byond_hub_password, None);
        assert!(created.byond_hub_password_configured);
        let view_json = serde_json::to_string(&created).unwrap();
        assert!(!view_json.contains("MyHubSecret123!"));
        assert!(!view_json.contains("\"byond_hub_password\""));
        assert!(view_json.contains("\"byond_hub_password_configured\":true"));

        // Internal record persists password to studio-state.json with 0600 permissions.
        assert_eq!(
            store.get("hub-test").unwrap().config.byond_hub_password.as_deref(),
            Some("MyHubSecret123!")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(store.state_path()).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "studio-state.json must be owner-only (0600), got {mode:o}");
        }

        // Unrelated config update preserves existing stored password.
        let updated = store
            .update(
                "hub-test",
                UpdateInstanceRequest {
                    name: Some("Hub Test Renamed".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(updated.byond_hub_password_configured);
        assert_eq!(updated.config.byond_hub_password, None);
        assert_eq!(
            store.get("hub-test").unwrap().config.byond_hub_password.as_deref(),
            Some("MyHubSecret123!")
        );

        // Invalid visibility is rejected without mutating state.
        assert!(
            store
                .update(
                    "hub-test",
                    UpdateInstanceRequest {
                        byond_hub_visibility: Some(Some("public-ish".into())),
                        ..Default::default()
                    },
                )
                .is_err()
        );
        assert_eq!(
            store.get("hub-test").unwrap().config.byond_hub_visibility.as_deref(),
            Some("visible")
        );

        // Reload from disk preserves password & BYOND Hub fields.
        drop(store);
        let reopened = Store::open(dir.path()).unwrap();
        assert_eq!(
            reopened.get("hub-test").unwrap().config.byond_hub_password.as_deref(),
            Some("MyHubSecret123!")
        );
        let reloaded_view = reopened.get_view("hub-test").unwrap();
        assert!(reloaded_view.byond_hub_password_configured);
        assert_eq!(reloaded_view.config.byond_hub_password, None);

        // Explicit clear_byond_hub_password clears the password.
        let cleared = reopened
            .update(
                "hub-test",
                UpdateInstanceRequest {
                    clear_byond_hub_password: Some(true),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(!cleared.byond_hub_password_configured);
        assert_eq!(reopened.get("hub-test").unwrap().config.byond_hub_password, None);

        // Re-set password, then clear via explicit empty string JSON `{"byond_hub_password": ""}`.
        let set_patch: UpdateInstanceRequest =
            serde_json::from_str(r#"{"byond_hub_password":"SecondSecret"}"#).unwrap();
        let after_set = reopened.update("hub-test", set_patch).unwrap();
        assert!(after_set.byond_hub_password_configured);
        assert_eq!(
            reopened.get("hub-test").unwrap().config.byond_hub_password.as_deref(),
            Some("SecondSecret")
        );
        let empty_patch: UpdateInstanceRequest =
            serde_json::from_str(r#"{"byond_hub_password":"","byond_hub":""}"#).unwrap();
        let after_empty = reopened.update("hub-test", empty_patch).unwrap();
        assert!(!after_empty.byond_hub_password_configured);
        assert_eq!(after_empty.config.byond_hub, None);
        assert_eq!(reopened.get("hub-test").unwrap().config.byond_hub_password, None);
    }

    #[test]
    fn ss14_settings_validate_persist_patch_and_detect_port_conflicts() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();

        let created = store
            .create(CreateInstanceRequest {
                id: Some("ss14-test".into()),
                name: "SS14 Test".into(),
                http_port: Some(18510),
                byond_native_port: Some(18511),
                ss14_port: Some(12121),
                ss14_client_pack: Some("  data/ss14/Content.Client.zip  ".into()),
                ss14_auth: Some("  Required  ".into()),
                ss14_public_address: Some(" ss14://play.example.org:12121 ".into()),
                ss14_hub_urls: Some(vec![
                    " https://hub.spacestation14.com/ ".into(),
                    "".into(),
                    "https://hub.spacestation14.com/".into(),
                    "https://alt.hub.example/".into(),
                ]),
                ss14_tags: Some(vec![
                    " lang:zh, region:asia_e ".into(),
                    "rp:med".into(),
                    "".into(),
                    "lang:zh".into(),
                ]),
                ss14_desc: Some("  Classic SS13 on DMRun  ".into()),
                ..Default::default()
            })
            .unwrap();

        assert_eq!(created.config.ss14_port, Some(12121));
        assert_eq!(
            created.config.ss14_client_pack.as_deref(),
            Some("data/ss14/Content.Client.zip")
        );
        assert_eq!(created.config.ss14_auth.as_deref(), Some("required"));
        assert_eq!(
            created.config.ss14_public_address.as_deref(),
            Some("ss14://play.example.org:12121")
        );
        assert_eq!(
            created.config.ss14_hub_urls,
            vec![
                "https://hub.spacestation14.com/".to_string(),
                "https://alt.hub.example/".to_string(),
            ]
        );
        assert_eq!(
            created.config.ss14_tags,
            vec!["lang:zh".to_string(), "region:asia_e".to_string(), "rp:med".to_string()]
        );
        assert_eq!(
            created.config.ss14_desc.as_deref(),
            Some("Classic SS13 on DMRun")
        );

        // Invalid ss14_auth, control chars, and port collisions are rejected without mutating state.
        assert!(store
            .update(
                "ss14-test",
                UpdateInstanceRequest {
                    ss14_auth: Some(Some("strict".into())),
                    ..Default::default()
                },
            )
            .is_err());
        assert!(store
            .update(
                "ss14-test",
                UpdateInstanceRequest {
                    ss14_desc: Some(Some("line1\nline2".into())),
                    ..Default::default()
                },
            )
            .is_err());
        assert!(store
            .update(
                "ss14-test",
                UpdateInstanceRequest {
                    ss14_client_pack: Some(Some("bad\0path".into())),
                    ..Default::default()
                },
            )
            .is_err());
        assert!(store
            .update(
                "ss14-test",
                UpdateInstanceRequest {
                    ss14_port: Some(Some(18510)), // conflicts with http_port
                    ..Default::default()
                },
            )
            .is_err());
        assert!(store
            .update(
                "ss14-test",
                UpdateInstanceRequest {
                    ss14_port: Some(Some(18511)), // conflicts with byond_native_port
                    ..Default::default()
                },
            )
            .is_err());

        // Cross-instance SS14 port collision is rejected.
        assert!(store
            .create(CreateInstanceRequest {
                id: Some("ss14-clash".into()),
                name: "SS14 Clash".into(),
                http_port: Some(18520),
                ss14_port: Some(12121),
                ..Default::default()
            })
            .is_err());

        // Comma/newline-separated string deserialization works for ss14_hub_urls and ss14_tags.
        let string_patch: UpdateInstanceRequest = serde_json::from_str(
            r#"{
                "ss14_auth": "DISABLED",
                "ss14_hub_urls": "https://hub1.example/\nhttps://hub2.example/, https://hub1.example/",
                "ss14_tags": "lang:en, rp:low"
            }"#,
        )
        .unwrap();
        let patched = store.update("ss14-test", string_patch).unwrap();
        assert_eq!(patched.config.ss14_auth.as_deref(), Some("disabled"));
        assert_eq!(
            patched.config.ss14_hub_urls,
            vec!["https://hub1.example/", "https://hub2.example/"]
        );
        assert_eq!(patched.config.ss14_tags, vec!["lang:en", "rp:low"]);

        // Reopen from disk and verify persistence + legacy config deserialization without ss14_* fields.
        drop(store);
        let reopened = Store::open(dir.path()).unwrap();
        let reloaded = reopened.get_view("ss14-test").unwrap();
        assert_eq!(reloaded.config.ss14_port, Some(12121));
        assert_eq!(reloaded.config.ss14_auth.as_deref(), Some("disabled"));
        assert_eq!(
            reloaded.config.ss14_hub_urls,
            vec!["https://hub1.example/", "https://hub2.example/"]
        );
        assert_eq!(reloaded.config.ss14_tags, vec!["lang:en", "rp:low"]);

        // Clearing via port 0 / null / empty string works cleanly.
        let clear_patch: UpdateInstanceRequest = serde_json::from_str(
            r#"{
                "ss14_port": 0,
                "ss14_client_pack": "",
                "ss14_auth": null,
                "ss14_public_address": "   ",
                "ss14_hub_urls": [],
                "ss14_tags": "",
                "ss14_desc": null
            }"#,
        )
        .unwrap();
        let cleared = reopened.update("ss14-test", clear_patch).unwrap();
        assert_eq!(cleared.config.ss14_port, None);
        assert_eq!(cleared.config.ss14_client_pack, None);
        assert_eq!(cleared.config.ss14_auth, None);
        assert_eq!(cleared.config.ss14_public_address, None);
        assert!(cleared.config.ss14_hub_urls.is_empty());
        assert!(cleared.config.ss14_tags.is_empty());
        assert_eq!(cleared.config.ss14_desc, None);

        // Existing saved Studio configs without ss14_* fields deserialize cleanly with defaults.
        let legacy: InstanceConfig =
            serde_json::from_value(serde_json::json!({"id": "old", "name": "Old"})).unwrap();
        assert_eq!(legacy.ss14_port, None);
        assert_eq!(legacy.ss14_client_pack, None);
        assert_eq!(legacy.ss14_auth, None);
        assert_eq!(legacy.ss14_public_address, None);
        assert!(legacy.ss14_hub_urls.is_empty());
        assert!(legacy.ss14_tags.is_empty());
        assert_eq!(legacy.ss14_desc, None);
    }

    #[test]
    fn server_codebase_create_patch_reload_clear_and_legacy_compat() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();

        let created = store
            .create(CreateInstanceRequest {
                id: Some("cb-test".into()),
                name: "Codebase Station".into(),
                server_codebase: Some("  TianGuan13  ".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(created.config.server_codebase, "TianGuan13");

        let patched = store
            .update(
                "cb-test",
                UpdateInstanceRequest {
                    server_codebase: Some("  NovaSector  ".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(patched.config.server_codebase, "NovaSector");

        drop(store);
        let reopened = Store::open(dir.path()).unwrap();
        assert_eq!(
            reopened.get_view("cb-test").unwrap().config.server_codebase,
            "NovaSector"
        );

        let cleared = reopened
            .update(
                "cb-test",
                UpdateInstanceRequest {
                    server_codebase: Some("   ".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(cleared.config.server_codebase, "");
        drop(reopened);

        // Legacy studio-state.json without server_codebase loads cleanly with empty default.
        let legacy_dir = tempfile::tempdir().unwrap();
        let legacy_json = serde_json::json!({
            "schema_version": 1,
            "instances": {
                "legacy-1": {
                    "config": {
                        "id": "legacy-1",
                        "name": "Legacy Station",
                        "server_name": "Legacy",
                        "server_desc": "Old config without server_codebase"
                    }
                }
            }
        });
        std::fs::write(
            legacy_dir.path().join(STATE_FILE_NAME),
            serde_json::to_vec_pretty(&legacy_json).unwrap(),
        )
        .unwrap();
        let legacy_store = Store::open(legacy_dir.path()).unwrap();
        let loaded = legacy_store.get_view("legacy-1").unwrap();
        assert_eq!(loaded.config.server_name, "Legacy");
        assert_eq!(loaded.config.server_codebase, "");
    }
}
