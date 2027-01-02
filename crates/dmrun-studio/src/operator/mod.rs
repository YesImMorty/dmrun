//! Operator Native-TGS Control Plane: multi-instance persistence, Git sync & PR test-merges,
//! sandboxed visual config editing, live process supervision, and background schedulers.

pub mod config_files;
pub mod git;
pub mod store;
pub mod supervisor;

use std::path::{Path, PathBuf};
use dmrun_core::deployment::{WorkspaceLock, lock_workspace, lock_workspace_parent};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{bail, Context};
use serde::Serialize;

use crate::now_ms;

use self::git::{GitRollbackResult, GitStatusInfo, GitSyncResult};
use self::store::{InstanceConfig, InstanceView, Store};
use self::supervisor::{ArmUpgradeResult, BuildOutcome, BuildResult, PrewarmResult, Supervisor};

/// Result of attempting to live-sync community branding to a running game server via `POST /admin/branding`.
#[derive(Clone, Debug, Default, Serialize)]
pub struct BrandingSyncStatus {
    pub attempted: bool,
    pub applied: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Environment variable keys inside `extra_env` that map directly to live-syncable branding fields.
pub(crate) const BRANDING_ENV_KEYS: &[&str] = &[
    "DMRUN_SERVER_NAME",
    "DMRUN_SERVER_TAGLINE",
    "DMRUN_SERVER_DESC",
    "DMRUN_SERVER_CODEBASE",
    "DMRUN_SERVER_TAGS",
    "DMRUN_SERVER_LANGUAGE",
    "DMRUN_SERVER_BANNER_URL",
    "DMRUN_SERVER_BANNER_URLS",
    "DMRUN_SERVER_BANNER_ROTATE_SECS",
];

fn non_empty_trimmed(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn lookup_extra_env<'a>(cfg: &'a InstanceConfig, key: &str) -> Option<&'a str> {
    cfg.extra_env
        .get(key)
        .or_else(|| {
            cfg.extra_env
                .iter()
                .find(|(k, _)| k.trim() == key)
                .map(|(_, v)| v)
        })
        .map(String::as_str)
}

fn trimmed_non_empty_tags(tags: &[String]) -> Vec<String> {
    tags.iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn parse_csv_tags(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn parse_banner_url_list(raw: &str) -> Vec<String> {
    raw.split([',', '\n', '\r'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Extract the effective `--server-name` value from `extra_args`, if present.
pub(crate) fn extract_cli_server_name(extra_args: &[String]) -> Option<String> {
    let mut result: Option<String> = None;
    let mut i = 0;
    while i < extra_args.len() {
        let arg = extra_args[i].trim();
        if let Some(val) = arg.strip_prefix("--server-name=") {
            result = non_empty_trimmed(val).map(str::to_string);
        } else if arg == "--server-name" {
            if let Some(next) = extra_args.get(i + 1) {
                result = non_empty_trimmed(next).map(str::to_string);
                i += 1;
            }
        }
        i += 1;
    }
    result
}

/// Compute the effective live branding payload for `POST /admin/branding`.
pub fn effective_branding_payload(cfg: &InstanceConfig) -> serde_json::Value {
    effective_branding_payload_for_update(None, cfg)
}

/// Compute the effective live branding payload for `POST /admin/branding`, including
/// optional `extra_env` extras (`language`, `banner_url`, `banner_urls`, `banner_rotate_secs`)
/// whenever present in `after.extra_env` OR changed relative to `before`.
pub(crate) fn effective_branding_payload_for_update(
    before: Option<&InstanceConfig>,
    after: &InstanceConfig,
) -> serde_json::Value {
    let cli_server_name = extract_cli_server_name(&after.extra_args);
    let name = cli_server_name
        .or_else(|| non_empty_trimmed(&after.server_name).map(str::to_string))
        .or_else(|| {
            lookup_extra_env(after, "DMRUN_SERVER_NAME")
                .and_then(non_empty_trimmed)
                .map(str::to_string)
        })
        .unwrap_or_default();
    let tagline = non_empty_trimmed(&after.server_desc)
        .or_else(|| lookup_extra_env(after, "DMRUN_SERVER_TAGLINE").and_then(non_empty_trimmed))
        .unwrap_or("")
        .to_string();
    let codebase = non_empty_trimmed(&after.server_codebase)
        .or_else(|| lookup_extra_env(after, "DMRUN_SERVER_CODEBASE").and_then(non_empty_trimmed))
        .unwrap_or("")
        .to_string();
    let structured_tags = trimmed_non_empty_tags(&after.server_tags);
    let tags = if !structured_tags.is_empty() {
        structured_tags
    } else if let Some(raw) = lookup_extra_env(after, "DMRUN_SERVER_TAGS") {
        parse_csv_tags(raw)
    } else {
        Vec::new()
    };

    let mut map = serde_json::Map::new();
    map.insert("name".into(), serde_json::Value::String(name));
    map.insert("tagline".into(), serde_json::Value::String(tagline));
    map.insert("codebase".into(), serde_json::Value::String(codebase));
    map.insert("tags".into(), serde_json::json!(tags));

    let env_changed = |key: &str| {
        before.is_some_and(|b| {
            lookup_extra_env(b, key).map(str::trim) != lookup_extra_env(after, key).map(str::trim)
        })
    };

    if let Some(val) = lookup_extra_env(after, "DMRUN_SERVER_LANGUAGE") {
        map.insert(
            "language".into(),
            serde_json::Value::String(val.trim().to_string()),
        );
    } else if env_changed("DMRUN_SERVER_LANGUAGE") {
        map.insert("language".into(), serde_json::Value::String(String::new()));
    }

    if let Some(val) = lookup_extra_env(after, "DMRUN_SERVER_BANNER_URL") {
        map.insert(
            "banner_url".into(),
            serde_json::Value::String(val.trim().to_string()),
        );
    } else if env_changed("DMRUN_SERVER_BANNER_URL") {
        map.insert("banner_url".into(), serde_json::Value::String(String::new()));
    }

    if let Some(val) = lookup_extra_env(after, "DMRUN_SERVER_BANNER_URLS") {
        map.insert(
            "banner_urls".into(),
            serde_json::json!(parse_banner_url_list(val)),
        );
    } else if env_changed("DMRUN_SERVER_BANNER_URLS") {
        map.insert("banner_urls".into(), serde_json::json!(Vec::<String>::new()));
    }

    if let Some(val) = lookup_extra_env(after, "DMRUN_SERVER_BANNER_ROTATE_SECS") {
        let secs = val
            .trim()
            .parse::<u64>()
            .ok()
            .filter(|&n| n > 0)
            .unwrap_or(0);
        map.insert("banner_rotate_secs".into(), serde_json::json!(secs));
    } else if env_changed("DMRUN_SERVER_BANNER_ROTATE_SECS") {
        map.insert("banner_rotate_secs".into(), serde_json::json!(0u64));
    }

    serde_json::Value::Object(map)
}

/// True when any branding field, CLI `--server-name`, or `DMRUN_SERVER_*` branding env key changed.
pub(crate) fn branding_changed(before: &InstanceConfig, after: &InstanceConfig) -> bool {
    before.server_name.trim() != after.server_name.trim()
        || before.server_desc.trim() != after.server_desc.trim()
        || before.server_codebase.trim() != after.server_codebase.trim()
        || trimmed_non_empty_tags(&before.server_tags) != trimmed_non_empty_tags(&after.server_tags)
        || extract_cli_server_name(&before.extra_args) != extract_cli_server_name(&after.extra_args)
        || BRANDING_ENV_KEYS.iter().any(|k| {
            lookup_extra_env(before, k).map(str::trim) != lookup_extra_env(after, k).map(str::trim)
        })
}

fn non_branding_extra_env(cfg: &InstanceConfig) -> std::collections::BTreeMap<&str, &str> {
    cfg.extra_env
        .iter()
        .filter_map(|(k, v)| {
            let kt = k.trim();
            if kt.is_empty() || BRANDING_ENV_KEYS.contains(&kt) {
                None
            } else {
                Some((kt, v.as_str()))
            }
        })
        .collect()
}

/// True when any field that CANNOT be applied live (requiring a game restart/next round) changed.
pub(crate) fn restart_only_changed(before: &InstanceConfig, after: &InstanceConfig) -> bool {
    // Destructure exhaustively so any future InstanceConfig field must be explicitly classified.
    let InstanceConfig {
        id: _,
        name: _,
        repo_url: _,
        branch: _,
        dme_path: b_dme_path,
        worktree_dir: b_worktree_dir,
        auto_pull_interval_mins: _,
        auto_deploy_mode: _,
        webhook_secret: _,
        http_port: b_http_port,
        bind_addr: b_bind_addr,
        byond_native_port: b_byond_native_port,
        byond_topic_port: b_byond_topic_port,
        byond_hub: b_byond_hub,
        byond_hub_visibility: b_byond_hub_visibility,
        byond_hub_password: b_byond_hub_password,
        byond_hub_address: b_byond_hub_address,
        ss14_port: b_ss14_port,
        ss14_client_pack: b_ss14_client_pack,
        ss14_auth: b_ss14_auth,
        ss14_public_address: b_ss14_public_address,
        ss14_hub_urls: b_ss14_hub_urls,
        ss14_tags: b_ss14_tags,
        ss14_desc: b_ss14_desc,
        lenient: b_lenient,
        fast_init: b_fast_init,
        no_cache: b_no_cache,
        hot_reload: _,
        hot_reload_watch: _,
        hot_reload_interval_ms: _,
        replay_enabled: _,
        replay_publish: _,
        replay_include_chat: _,
        replay_include_statpanel: _,
        replay_include_inputs: _,
        replay_record_hz: _,
        replay_keyframe_secs: _,
        replay_max_disk_mib: _,
        replay_max_rounds: _,
        defines: b_defines,
        auth_mode: b_auth_mode,
        server_name: _,
        server_desc: _,
        server_codebase: _,
        server_region: b_server_region,
        server_tags: _,
        public_url: b_public_url,
        hub_url: b_hub_url,
        hub_public_key: b_hub_public_key,
        admin_token: b_admin_token,
        auto_start: _,
        auto_restart: _,
        external_managed: b_external_managed,
        systemd_unit: b_systemd_unit,
        extra_args: b_extra_args,
        extra_env: _,
        build_command: _,
        build_triggers: _,
        external_storage: b_external_storage,
        runtime_generated: b_runtime_generated,
    } = before;

    b_dme_path != &after.dme_path
        || b_worktree_dir != &after.worktree_dir
        || b_http_port != &after.http_port
        || b_bind_addr != &after.bind_addr
        || b_byond_native_port != &after.byond_native_port
        || b_byond_topic_port != &after.byond_topic_port
        || b_byond_hub != &after.byond_hub
        || b_byond_hub_visibility != &after.byond_hub_visibility
        || b_byond_hub_password != &after.byond_hub_password
        || b_byond_hub_address != &after.byond_hub_address
        || b_ss14_port != &after.ss14_port
        || b_ss14_client_pack != &after.ss14_client_pack
        || b_ss14_auth != &after.ss14_auth
        || b_ss14_public_address != &after.ss14_public_address
        || b_ss14_hub_urls != &after.ss14_hub_urls
        || b_ss14_tags != &after.ss14_tags
        || b_ss14_desc != &after.ss14_desc
        || b_lenient != &after.lenient
        || b_fast_init != &after.fast_init
        || b_no_cache != &after.no_cache
        || b_defines != &after.defines
        || b_auth_mode != &after.auth_mode
        || b_server_region != &after.server_region
        || b_public_url != &after.public_url
        || b_hub_url != &after.hub_url
        || b_hub_public_key != &after.hub_public_key
        || b_admin_token != &after.admin_token
        || b_external_managed != &after.external_managed
        || b_systemd_unit != &after.systemd_unit
        || b_extra_args != &after.extra_args
        || b_external_storage != &after.external_storage
        || b_runtime_generated != &after.runtime_generated
        || non_branding_extra_env(before) != non_branding_extra_env(after)
}

/// Combined result returned by `deploy_instance` (`sync -> build -> prewarm -> arm/restart`).
#[derive(Clone, Debug, Serialize)]
pub struct DeployResult {
    pub ok: bool,
    pub mode: String,
    pub sync: Option<GitSyncResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build: Option<BuildResult>,
    pub prewarm: Option<PrewarmResult>,
    pub arm_upgrade: Option<ArmUpgradeResult>,
    pub restarted_pid: Option<u32>,
    pub message: String,
}

/// Take the directory lock before any checkout mutation. Missing clone
/// destinations get a shared lock on the nearest existing parent first,
/// allowing sibling instances but never nesting work in an active world.
fn lock_checkout(path: &Path, create: bool) -> anyhow::Result<Arc<WorkspaceLock>> {
    let _parent = if create && !path.try_exists()? {
        let absolute = std::path::absolute(path)?;
        let mut parent = absolute.parent().context("missing checkout parent")?;
        while !parent.try_exists()? {
            parent = parent.parent().context("missing checkout parent")?;
        }
        let lock = lock_workspace_parent(parent).context("check managed checkout parent")?;
        std::fs::create_dir_all(path)?;
        Some(lock)
    } else { None };
    Ok(Arc::new(lock_workspace(path).context("lock managed working directory")?))
}

fn retry_delay_ms(failures: u32, random: u32) -> u64 {
    let base = 30_000u64 << failures.saturating_sub(1).min(6);
    base + u64::from(random) % (base / 4)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SyncIntent {
    Manual,
    Deploy,
    Automatic,
}

/// Recheck under the instance lock. A restoring child may still be
/// serving even when rollback confirmation failed, so its presence does
/// not permit automatic sync to overwrite the outstanding review.
fn automatic_sync_blocker(d: &store::DeploymentStatus) -> Option<&'static str> {
    match d.blocked.as_deref() {
        Some("rollback_blocked") => return Some("rollback awaiting operator"),
        Some("restart_limit") => return Some("crash restart limit awaiting operator"),
        _ => {}
    }
    match d.phase.as_str() {
        "prepared_offline" => Some("offline candidate awaiting operator"),
        "interrupted" | "recovering" => Some("deployment recovery pending"),
        _ => None,
    }
}

fn automatic_runtime_sync_blocker(rt: &store::InstanceRuntime) -> Option<&'static str> {
    // Once an operator manually recovers a crash-limited instance and it is
    // running again, a stale `restart_limit` marker must not keep auto-pull wedged.
    if rt.deployment.blocked.as_deref() == Some("restart_limit")
        && matches!(rt.state.as_str(), "starting" | "running")
        && rt.pid.is_some()
    {
        return None;
    }
    if let Some(reason) = automatic_sync_blocker(&rt.deployment) {
        return Some(reason);
    }
    if rt.state == "crashed" {
        return Some("instance crashed; awaiting operator");
    }
    None
}

/// True when the instance has a queued engine-binary upgrade (`candidate_sha256`)
/// with no staged git checkout (`candidate_commit.is_none()`). Live hot-reload
/// sync only updates the running worktree and must preserve this upgrade state.
fn has_pending_binary_only_deploy(rt: &store::InstanceRuntime) -> bool {
    rt.pending_deploy
        && rt.deployment.candidate_commit.is_none()
        && rt.deployment.candidate_sha256.is_some()
}

/// True while a queued binary-only upgrade is still waiting for idle/round-end
/// (not actively draining/switching), so live hot-reload auto-pull can keep
/// syncing game code in the meantime.
fn has_waiting_binary_only_deploy(rt: &store::InstanceRuntime) -> bool {
    has_pending_binary_only_deploy(rt) && rt.deployment.phase == "waiting"
}

/// Send an HTTP request directly to a loopback DMRun listener, explicitly
/// bypassing `HTTP_PROXY`/`HTTPS_PROXY` environment variables that may be
/// configured on Studio for upstream Git remotes.
fn loopback_proxy_request(
    base: &str,
    method: &str,
    path: &str,
    json_body: Option<&serde_json::Value>,
    token: Option<&str>,
) -> crate::StudioResponse {
    use std::io::Read;
    let url = format!("{base}{path}");
    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout(Duration::from_secs(10))
        .build();
    let mut req = agent.request(method, &url);
    if let Some(tok) = token {
        req = req.set("Authorization", &format!("Bearer {tok}"));
    }
    let result = if let Some(body) = json_body {
        req.set("Content-Type", "application/json")
            .send_string(&body.to_string())
    } else {
        req.call()
    };
    match result {
        Ok(resp) | Err(ureq::Error::Status(_, resp)) => {
            let status = resp.status();
            let ctype = resp
                .header("Content-Type")
                .unwrap_or("application/json; charset=utf-8")
                .to_string();
            let mut bytes = Vec::new();
            let limit = if method == "GET" && path.starts_with("/admin/incidents/") {
                36 << 20
            } else {
                16 << 20
            };
            if resp.into_reader().take(limit + 1).read_to_end(&mut bytes).is_err()
                || bytes.len() as u64 > limit
            {
                return crate::StudioResponse::error(502, "incomplete or oversized dmrun response");
            }
            crate::StudioResponse::bytes(status, ctype, bytes)
        }
        Err(e) => crate::StudioResponse::error(502, format!("failed to reach target {url}: {e}")),
    }
}

/// High-level Operator coordinator wiring Store + Git + ConfigFiles + Supervisor + background loops.
pub struct OperatorManager {
    pub store: Arc<Store>,
    pub supervisor: Arc<Supervisor>,
    shutdown: Arc<AtomicBool>,
    scheduler_thread: Mutex<Option<JoinHandle<()>>>,
}

impl OperatorManager {
    pub(crate) fn live_mapping_targets(
        &self,
        principal: &crate::rbac::Principal,
    ) -> Vec<crate::live_mapping::StudioLiveTarget> {
        use crate::rbac::Permission;
        if !principal.has(Permission::OperateInstance) || !principal.has(Permission::EditVv) {
            return Vec::new();
        }
        self.store
            .list()
            .into_iter()
            .filter(|rec| principal.can_access_instance(&rec.config.id))
            .filter_map(|rec| {
                let base_url = supervisor::round_http_base(&rec.config)?;
                let public_url = (!rec.config.public_url.trim().is_empty())
                    .then(|| rec.config.public_url.trim().to_string());
                let admin_token = (!rec.config.admin_token.trim().is_empty())
                    .then(|| rec.config.admin_token.trim().to_string());
                Some(crate::live_mapping::StudioLiveTarget {
                    id: rec.config.id,
                    name: rec.config.name,
                    base_url,
                    public_url,
                    admin_token,
                    external_managed: rec.config.external_managed,
                })
            })
            .collect()
    }

    pub(crate) fn proxy_round(
        &self,
        id: &str,
        method: &str,
        endpoint: &str,
        body: Option<&serde_json::Value>,
    ) -> crate::StudioResponse {
        use crate::StudioResponse;
        let Some(rec) = self.store.get(id) else {
            return StudioResponse::error(404, "instance not found");
        };
        let Some(base) = supervisor::round_http_base(&rec.config) else {
            return StudioResponse::error(400, "round controls require a loopback listener");
        };
        let token = rec.config.admin_token.trim();
        let mut response = loopback_proxy_request(
            &base, method, endpoint, body, (!token.is_empty()).then_some(token),
        );
        match response.status {
            404 if endpoint == "/api/replays" => StudioResponse::json(404, serde_json::json!({
                "ok": false, "unsupported": true,
                "error": "Replay publishing is disabled or unavailable on this dmrun server. Check replay.publish_after_round_end and the server version."
            })),
            404 => StudioResponse::json(404, serde_json::json!({
                "ok": false, "unsupported": true,
                "error": format!("This dmrun server does not support {endpoint}. Upgrade the instance to use this feature.")
            })),
            // A server credential failure must not lock the Studio session.
            401 => StudioResponse::error(403, "dmrun rejected the instance admin token"),
            300..=399 => StudioResponse::error(502, "unexpected redirect from dmrun"),
            _ => {
                if !response.content_type.starts_with("application/octet-stream")
                    && !response.content_type.starts_with("text/plain")
                {
                    response.content_type = "application/json; charset=utf-8".into();
                }
                response
            }
        }
    }

    pub(crate) fn sync_live_branding(
        &self,
        id: &str,
        before: Option<&InstanceConfig>,
        after: &InstanceConfig,
    ) -> BrandingSyncStatus {
        let payload = effective_branding_payload_for_update(before, after);
        let resp = self.proxy_round(id, "POST", "/admin/branding", Some(&payload));
        if resp.status == 200 {
            self.supervisor.push_studio_log(
                id,
                "live branding synced to running server via POST /admin/branding",
            );
            BrandingSyncStatus {
                attempted: true,
                applied: true,
                error: None,
            }
        } else {
            let err_msg = serde_json::from_slice::<serde_json::Value>(&resp.body)
                .ok()
                .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
                .unwrap_or_else(|| {
                    let raw = String::from_utf8_lossy(&resp.body);
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        format!("HTTP {}", resp.status)
                    } else {
                        format!(
                            "HTTP {}: {}",
                            resp.status,
                            trimmed.chars().take(200).collect::<String>()
                        )
                    }
                });
            self.supervisor.push_studio_log(
                id,
                format!("live branding sync failed (HTTP {}): {}", resp.status, err_msg),
            );
            BrandingSyncStatus {
                attempted: true,
                applied: false,
                error: Some(err_msg),
            }
        }
    }

    pub fn new(
        data_dir: PathBuf,
        dmrun_bin: Option<PathBuf>,
        shutdown: Arc<AtomicBool>,
        enable_background_loops: bool,
    ) -> anyhow::Result<Arc<Self>> {
        let store = Arc::new(Store::open(&data_dir)?);
        let supervisor = Arc::new(Supervisor::new(
            Arc::clone(&store),
            dmrun_bin,
            Arc::clone(&shutdown),
        ));
        let mgr = Arc::new(Self {
            store,
            supervisor,
            shutdown,
            scheduler_thread: Mutex::new(None),
        });

        if enable_background_loops {
            mgr.start_background_loops()?;
        }

        Ok(mgr)
    }

    /// Start the background telemetry & auto-pull scheduler thread if not already running.
    pub fn start_background_loops(self: &Arc<Self>) -> anyhow::Result<()> {
        let mut slot = self.scheduler_thread.lock().unwrap();
        if slot.is_some() {
            return Ok(());
        }
        let mgr_bg = Arc::clone(self);
        let handle = thread::Builder::new()
            .name("studio-operator-bg".to_string())
            .spawn(move || mgr_bg.background_loop())?;
        *slot = Some(handle);
        Ok(())
    }

    pub fn set_lkg_hook(&self, hook: Arc<dyn supervisor::EngineLkgHook>) {
        self.supervisor.set_lkg_hook(hook);
    }

    fn instance_has_dme_on_disk(&self, config: &store::InstanceConfig) -> bool {
        let worktree = self.store.resolve_worktree_dir(config);
        if !worktree.is_dir() {
            return false;
        }
        supervisor::resolve_dme_arg(&worktree, &config.dme_path).is_file()
    }

    /// Pre-flip engine compile gate: validates `staged_bin` via `dmrun prewarm` against every
    /// managed (non-`external_managed`) instance whose worktree + DME exist on disk and which is
    /// currently running or configured with `auto_start: true`.
    ///
    /// Does not mutate any live worktree or disturb any running world. Only marks `staged_bin`
    /// verified if ALL eligible managed instances pass.
    pub fn validate_engine_binary_pre_flip(
        &self,
        staged_bin: &Path,
        release_id: &str,
    ) -> anyhow::Result<Vec<String>> {
        let staged_sha = Supervisor::pin_binary_sha256(staged_bin)?;
        let mut checked = Vec::new();
        for rec in self.store.list_records() {
            let id = rec.config.id.clone();
            if rec.config.external_managed {
                continue;
            }
            if !rec.config.auto_start && !self.supervisor.is_running(&id) {
                continue;
            }
            if !self.instance_has_dme_on_disk(&rec.config) {
                continue;
            }
            let lock = self.supervisor.deployment_lock(&id);
            let _guard = lock.lock().unwrap();
            let Some(current) = self.store.get(&id) else {
                continue;
            };
            if current.config.external_managed
                || (!current.config.auto_start && !self.supervisor.is_running(&id))
                || !self.instance_has_dme_on_disk(&current.config)
            {
                continue;
            }
            self.supervisor.validate_engine_binary_for_instance_locked(
                &id,
                staged_bin,
                release_id,
                None,
            )?;
            checked.push(id);
        }
        self.supervisor.record_verified_engine_binary(&staged_sha);
        Ok(checked)
    }

    /// Defense-in-depth check used by `SelfUpdater::busy_reasons()`:
    /// blocks automatic Studio self-replacement when a staged Studio/Game engine binary has not
    /// been verified against managed instances or when any managed instance failed prewarm
    /// against the staged binary.
    pub fn has_unverified_staged_engine(
        &self,
        staged_studio_sha: Option<&str>,
        game_bin_sha: Option<&str>,
    ) -> bool {
        let managed: Vec<_> = self
            .store
            .list_records()
            .into_iter()
            .filter(|r| !r.config.external_managed)
            .collect();
        if managed.is_empty() {
            return false;
        }

        // 1. Explicit `prewarm_failed` on any managed instance matching the staged binary.
        for rec in &managed {
            let d = &rec.runtime.deployment;
            let blocked_prewarm = d.blocked.as_deref() == Some("prewarm_failed");
            let last_prewarm = d.last_failure.as_deref() == Some("prewarm_failed");
            if !blocked_prewarm && !last_prewarm {
                continue;
            }
            if let Some(failed_sha) = d.failed_prewarm_sha256.as_deref() {
                if staged_studio_sha.is_some_and(|s| s.eq_ignore_ascii_case(failed_sha))
                    || game_bin_sha.is_some_and(|g| g.eq_ignore_ascii_case(failed_sha))
                {
                    return true;
                }
            }
            if let Some(s) = staged_studio_sha {
                if !self.supervisor.is_engine_binary_verified_for_instance(rec, s) {
                    return true;
                }
            }
            if let Some(g) = game_bin_sha {
                if blocked_prewarm
                    && !self.supervisor.is_engine_binary_verified_for_instance(rec, g)
                {
                    return true;
                }
                if last_prewarm
                    && d.failed_prewarm_sha256.is_none()
                    && d.phase == "failed"
                    && !self.supervisor.is_engine_binary_verified_for_instance(rec, g)
                {
                    return true;
                }
            }
            if staged_studio_sha.is_none()
                && game_bin_sha.is_none()
                && (blocked_prewarm || (last_prewarm && d.phase == "failed"))
            {
                return true;
            }
        }

        // 2. Manually flipped `studio_active_link` without compile-gate/prewarm verification.
        let protected_instances: Vec<_> = managed
            .iter()
            .filter(|rec| {
                self.supervisor.is_running(&rec.config.id)
                    || (rec.config.auto_start && self.instance_has_dme_on_disk(&rec.config))
            })
            .collect();
        if let Some(staged_sha) = staged_studio_sha {
            if !protected_instances.is_empty()
                && !self.supervisor.is_engine_binary_verified_globally(staged_sha)
            {
                let all_verified = protected_instances.iter().all(|rec| {
                    self.supervisor
                        .is_engine_binary_verified_for_instance(rec, staged_sha)
                });
                if !all_verified {
                    return true;
                }
            }
        }

        // 3. Manually flipped `game_active_link` relative to a running managed child.
        if let Some(game_sha) = game_bin_sha {
            for rec in &managed {
                if let Some(running_sha) = self.supervisor.running_binary_sha256(&rec.config.id) {
                    if !running_sha.eq_ignore_ascii_case(game_sha)
                        && !self
                            .supervisor
                            .is_engine_binary_verified_for_instance(rec, game_sha)
                    {
                        return true;
                    }
                }
            }
        }

        false
    }

    pub fn shutdown_and_join(&self) {
        self.shutdown.store(true, Ordering::Relaxed);
        self.supervisor.stop_all();
        if let Some(handle) = self.scheduler_thread.lock().unwrap().take() {
            let _ = handle.join();
        }
    }

    /// Preserve all handoff-ready managed children across a zero-downtime Studio
    /// self-replacement, stopping only any children that cannot be handed off.
    pub fn handoff_and_join(&self) -> usize {
        self.shutdown.store(true, Ordering::Relaxed);
        let handed_off = self.supervisor.handoff_all_for_restart();
        if let Some(handle) = self.scheduler_thread.lock().unwrap().take() {
            let _ = handle.join();
        }
        handed_off
    }

    pub fn all_managed_children_handoff_ready(&self) -> bool {
        self.supervisor.all_managed_children_handoff_ready()
    }

    pub fn all_managed_children_handoff_ready_for_private_tmp(&self, private_tmp: bool) -> bool {
        self.supervisor
            .all_managed_children_handoff_ready_for_private_tmp(private_tmp)
    }

    pub fn verify_managed_children_handoff_ready(&self) -> Result<(), String> {
        self.supervisor.verify_managed_children_handoff_ready()
    }

    pub fn verify_managed_children_handoff_ready_for_private_tmp(
        &self,
        private_tmp: bool,
    ) -> Result<(), String> {
        self.supervisor
            .verify_managed_children_handoff_ready_for_private_tmp(private_tmp)
    }

    pub fn set_handoff_hook(&self, hook: Arc<dyn supervisor::RoundSwapHandoffHook>) {
        self.supervisor.set_handoff_hook(hook);
    }

    pub fn is_running(&self, instance_id: &str) -> bool {
        self.supervisor.is_running(instance_id)
    }

    pub fn managed_child_count(&self) -> usize {
        self.supervisor.managed_child_count()
    }

    pub fn managed_children_busy(&self) -> bool {
        self.supervisor.managed_children_busy()
    }

    pub fn has_active_deployment_job(&self) -> bool {
        self.supervisor.has_active_deployment_lock()
    }

    pub fn has_other_active_deployment_job(&self, exclude_id: &str) -> bool {
        self.supervisor.has_other_active_deployment_lock(exclude_id)
    }

    /// Return `(instance_id, boot_epoch_ms)` for every instance with live `/status` telemetry.
    pub fn instance_boot_epochs(&self) -> Vec<(String, u64)> {
        self.store
            .list_records()
            .into_iter()
            .filter_map(|rec| {
                let boot = rec
                    .runtime
                    .telemetry
                    .as_ref()
                    .and_then(|t| t.raw_status.as_ref())
                    .and_then(|raw| raw.get("boot"))
                    .and_then(|v| v.as_u64())?;
                Some((rec.config.id, boot))
            })
            .collect()
    }

    /// Background loop:
    /// - Polls live telemetry every ~3 seconds for running instances
    /// - Checks due auto-pull schedules every ~30 seconds
    fn background_loop(self: Arc<Self>) {
        self.supervisor.start_auto_start_instances();
        let mut last_telemetry = Instant::now() - Duration::from_secs(10);
        let mut last_autopull_check = Instant::now();
        while !self.shutdown.load(Ordering::Relaxed) {
            if last_telemetry.elapsed() >= Duration::from_secs(3) {
                self.supervisor.poll_telemetry_tick();
                last_telemetry = Instant::now();
            }
            if last_autopull_check.elapsed() >= Duration::from_secs(30) {
                self.run_due_auto_pulls();
                last_autopull_check = Instant::now();
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    fn can_live_hot_reload_sync_for_mode(&self, rec: &store::InstanceRecord, mode: &str) -> bool {
        rec.config.external_managed
            || (mode == "hot_reload"
                && rec.config.hot_reload
                && self.supervisor.is_running(&rec.config.id)
                && rec.test_merges.iter().all(|m| !m.enabled))
    }

    fn can_live_hot_reload_sync(&self, rec: &store::InstanceRecord) -> bool {
        self.can_live_hot_reload_sync_for_mode(rec, &rec.config.auto_deploy_mode)
    }

    fn blocks_auto_pull(&self, rec: &store::InstanceRecord) -> bool {
        automatic_runtime_sync_blocker(&rec.runtime).is_some()
            || (rec.runtime.pending_deploy
                && !(self.can_live_hot_reload_sync(rec)
                    && has_waiting_binary_only_deploy(&rec.runtime)))
    }

    fn run_due_auto_pulls(&self) {
        let now = now_ms();
        let records = self.store.list_records();
        for rec in records {
            if self.shutdown.load(Ordering::Relaxed) {
                break;
            }
            if rec.config.auto_pull_interval_mins == 0 || rec.config.repo_url.trim().is_empty() {
                continue;
            }
            let interval_ms = u64::from(rec.config.auto_pull_interval_mins) * 60_000;
            let last = rec.runtime.last_pull_at_ms.unwrap_or(0);
            if rec.runtime.next_pull_at_ms.map_or(now.saturating_sub(last) < interval_ms, |at| now < at)
                || self.blocks_auto_pull(&rec)
            {
                continue;
            }
            let id = rec.config.id.clone();
            let deployment = self.supervisor.deployment_lock(&id);
            let Ok(_guard) = deployment.try_lock() else {
                continue;
            };
            // A manual action since list_records() may have changed mode,
            // scheduled a deployment or pinned an offline candidate.
            let Some(latest) = self.store.get(&id) else { continue };
            if self.blocks_auto_pull(&latest)
                || latest.runtime.last_pull_at_ms != rec.runtime.last_pull_at_ms
                || latest.runtime.next_pull_at_ms != rec.runtime.next_pull_at_ms
                || latest.config.auto_pull_interval_mins != rec.config.auto_pull_interval_mins
                || latest.config.auto_deploy_mode != rec.config.auto_deploy_mode
            {
                continue;
            }
            self.supervisor
                .push_studio_log(&id, "auto-pull timer triggered; syncing git repository...");
            match self.sync_git_locked(&id, SyncIntent::Automatic) {
                Ok(sync_res) => {
                    let changed = sync_res
                        .previous_commit
                        .as_deref()
                        .is_none_or(|prev| prev != sync_res.commit);
                    if changed && latest.config.auto_deploy_mode != "manual" {
                        if let Err(e) = self.deploy_after_sync(&id, &latest.config.auto_deploy_mode, Some(sync_res)) {
                            self.supervisor.push_studio_log(&id, format!("automatic deployment failed: {e:#}"));
                        }
                    }
                }
                Err(e) => {
                    self.supervisor
                        .push_studio_log(&id, format!("auto-pull failed: {e:#}"));
                }
            }
        }
    }

    /// Inspect live git worktree status for `instance_id` and sync cached runtime metadata.
    pub fn git_status(&self, instance_id: &str) -> anyhow::Result<GitStatusInfo> {
        let lock = self.supervisor.deployment_lock(instance_id);
        let _guard = lock.try_lock().map_err(|_| anyhow::anyhow!("deployment in progress"))?;
        let rec = self
            .store
            .get(instance_id)
            .with_context(|| format!("instance '{instance_id}' not found"))?;
        let worktree = self.store.resolve_worktree_dir(&rec.config);
        let status = git::inspect_repo_status(&worktree, &git::Layout::of(&rec.config));
        let _ = self.store.mutate_record(instance_id, false, |r| {
            if status.initialized {
                r.runtime.git_commit = status.commit.clone();
                r.runtime.git_branch = status.branch.clone();
                r.runtime.git_dirty = status.dirty;
            }
        });
        Ok(status)
    }

    fn trigger_live_hot_reload(&self, instance_id: &str, detail: &str) {
        let body = serde_json::json!({});
        let hr = self.proxy_round(instance_id, "POST", "/admin/hot-reload", Some(&body));
        let raw_body = String::from_utf8_lossy(&hr.body);
        let snippet: String = raw_body.trim().chars().take(240).collect();
        if (200..300).contains(&hr.status) {
            self.supervisor.push_studio_log(
                instance_id,
                format!(
                    "live hot-reload triggered for {detail} (HTTP {}): {}",
                    hr.status, snippet
                ),
            );
        } else {
            self.supervisor.push_studio_log(
                instance_id,
                format!(
                    "live hot-reload trigger skipped/failed (non-fatal, HTTP {}): {}",
                    hr.status, snippet
                ),
            );
        }
    }

    /// Manually run the configured `build_command` in the instance's live checkout.
    /// When `force` is true, bypasses `build_stamp` and `build_triggers`.
    pub fn build_instance(&self, instance_id: &str, force: bool) -> anyhow::Result<BuildResult> {
        let deployment = self.supervisor.deployment_lock(instance_id);
        let _guard = deployment.lock().unwrap();
        self.supervisor.require_mutable(instance_id)?;
        let rec = self
            .store
            .get(instance_id)
            .with_context(|| format!("instance '{instance_id}' not found"))?;
        let live = self.store.resolve_worktree_dir(&rec.config);
        if !live.exists() {
            bail!(
                "worktree directory does not exist: {} (sync git first or set worktree_dir)",
                live.display()
            );
        }
        let _checkout = if rec.config.external_managed {
            lock_checkout(&live, false)?
        } else {
            self.supervisor.live_workspace(&rec.config)?
        };
        if live.join(".git").exists() {
            git::prepare_layout(&live, &git::Layout::of(&rec.config), false)
                .context("prepare checkout layout before build")?;
        }
        let result = self
            .supervisor
            .build_live_with_options(&rec.config, &live, force, None);
        match result {
            Ok(build_res) => {
                if build_res.outcome == BuildOutcome::Ran
                    && rec.config.hot_reload
                    && (rec.config.external_managed || self.supervisor.is_running(instance_id))
                {
                    self.trigger_live_hot_reload(instance_id, "build outputs");
                }
                Ok(build_res)
            }
            Err(err) => {
                self.supervisor
                    .push_studio_log(instance_id, format!("live build failed: {err:#}"));
                let _ = self.store.mutate_record(instance_id, true, |r| {
                    if !has_pending_binary_only_deploy(&r.runtime) {
                        r.runtime.deployment.transition("failed", Some("build_failed"));
                    }
                });
                Err(err)
            }
        }
    }

    /// Sync git branch & enabled PR test-merges, persisting updated commits & merge statuses.
    pub fn sync_git(&self, instance_id: &str) -> anyhow::Result<GitSyncResult> {
        let deployment = self.supervisor.deployment_lock(instance_id);
        let _guard = deployment.lock().unwrap();
        self.sync_git_locked(instance_id, SyncIntent::Manual)
    }

    // Only a manual sync on a stopped world intentionally updates its
    // checkout directly (including the partial PR merge report). Deploys
    // and background pulls always prepare a separate checkout.
    fn sync_git_locked(&self, instance_id: &str, intent: SyncIntent) -> anyhow::Result<GitSyncResult> {
        self.supervisor.require_mutable(instance_id)?;
        let rec = self.store.get(instance_id).context("instance missing")?;
        if rec.runtime.deployment.phase == "interrupted" {
            bail!("review the interrupted deployment before synchronizing");
        }
        if rec.config.repo_url.trim().is_empty() {
            bail!("instance '{instance_id}' has no repo_url configured");
        }
        let live = self.store.resolve_worktree_dir(&rec.config);
        let live_hot_reload_sync = self.can_live_hot_reload_sync(&rec);
        if live_hot_reload_sync {
            let kind = if rec.config.external_managed {
                "externally managed"
            } else {
                "hot-reload"
            };
            self.supervisor.push_studio_log(
                instance_id,
                format!(
                    "syncing {kind} live worktree {} (branch={})",
                    live.display(),
                    rec.config.branch
                ),
            );
            let lock_res = if rec.config.external_managed {
                lock_checkout(&live, true)
            } else {
                self.supervisor.live_workspace(&rec.config)
            };
            let checkout_guard = match lock_res {
                Ok(g) => g,
                Err(e) => {
                    let now = now_ms();
                    let failures = rec.runtime.pull_failures.saturating_add(1);
                    let retry = retry_delay_ms(failures, rand::random());
                    self.store.mutate_record(instance_id, true, |r| {
                        r.runtime.pull_failures = failures;
                        r.runtime.next_pull_at_ms = Some(now.saturating_add(retry));
                        if !has_pending_binary_only_deploy(&r.runtime) {
                            r.runtime.deployment.candidate_commit = None;
                            r.runtime.deployment.candidate_sha256 = None;
                            r.runtime.deployment.base_commit = None;
                            r.runtime.deployment.transition("failed", Some("sync_failed"));
                        }
                    })?;
                    return Err(e);
                }
            };
            let sync = git::fast_forward_live_worktree(
                &live,
                &rec.config.repo_url,
                &rec.config.branch,
                &git::Layout::of(&rec.config),
            );
            let now = now_ms();
            let res = match sync {
                Ok(r) => r,
                Err(e) => {
                    let failures = rec.runtime.pull_failures.saturating_add(1);
                    let retry = retry_delay_ms(failures, rand::random());
                    self.store.mutate_record(instance_id, true, |r| {
                        r.runtime.pull_failures = failures;
                        r.runtime.next_pull_at_ms = Some(now.saturating_add(retry));
                        if !has_pending_binary_only_deploy(&r.runtime) {
                            r.runtime.deployment.candidate_commit = None;
                            r.runtime.deployment.candidate_sha256 = None;
                            r.runtime.deployment.base_commit = None;
                            r.runtime.deployment.transition("failed", Some("sync_failed"));
                        }
                    })?;
                    return Err(e);
                }
            };
            self.store.mutate_record(instance_id, true, |r| {
                let runtime = &mut r.runtime;
                if let Some(ref prev) = res.previous_commit {
                    if prev != &res.commit {
                        runtime.previous_commit = Some(prev.clone());
                    }
                }
                runtime.git_commit = Some(res.commit.clone());
                runtime.git_branch = Some(res.branch.clone());
                runtime.git_dirty = false;
                runtime.last_pull_at_ms = Some(now);
                runtime.next_pull_at_ms = None;
                runtime.pull_failures = 0;
                if !has_pending_binary_only_deploy(runtime) {
                    runtime.deployment.candidate_commit = None;
                    runtime.deployment.base_commit = None;
                    runtime.deployment.candidate_sha256 = None;
                    runtime.deployment.transition("synced", None);
                }
            })?;
            self.supervisor
                .push_studio_log(instance_id, res.message.clone());

            let build_res = if !rec.config.build_command.is_empty() {
                match self.supervisor.build_live_with_options(
                    &rec.config,
                    &live,
                    false,
                    Some(&res.changed_files),
                ) {
                    Ok(br) => Some(br),
                    Err(build_err) => {
                        drop(checkout_guard);
                        self.supervisor
                            .push_studio_log(instance_id, format!("live build failed: {build_err:#}"));
                        let failures = rec.runtime.pull_failures.saturating_add(1);
                        let retry = retry_delay_ms(failures, rand::random());
                        let _ = self.store.mutate_record(instance_id, true, |r| {
                            r.runtime.pull_failures = failures;
                            r.runtime.next_pull_at_ms = Some(now_ms().saturating_add(retry));
                            if !has_pending_binary_only_deploy(&r.runtime) {
                                r.runtime.deployment.transition("failed", Some("build_failed"));
                            }
                        });
                        if !res.changed_files.is_empty() && rec.config.hot_reload {
                            self.trigger_live_hot_reload(
                                instance_id,
                                &format!("{} changed file(s)", res.changed_files.len()),
                            );
                        }
                        return Err(build_err);
                    }
                }
            } else {
                None
            };
            drop(checkout_guard);

            let build_ran = build_res
                .as_ref()
                .is_some_and(|b| b.outcome == BuildOutcome::Ran);
            if (!res.changed_files.is_empty() || build_ran) && rec.config.hot_reload {
                let detail = if !res.changed_files.is_empty() && build_ran {
                    format!("{} changed file(s) and build outputs", res.changed_files.len())
                } else if build_ran {
                    "build outputs".to_string()
                } else {
                    format!("{} changed file(s)", res.changed_files.len())
                };
                self.trigger_live_hot_reload(instance_id, &detail);
            }
            return Ok(res);
        }

        let staged = intent != SyncIntent::Manual || self.supervisor.is_running(instance_id);
        let target = if staged { self.store.candidate_dir(&rec.config)? } else { live.clone() };
        let seed_worktree = (staged && live.join(".git").exists()).then_some(live.as_path());
        self.supervisor.push_studio_log(instance_id, format!(
            "syncing {} ({} enabled test merges, isolated={staged})",
            rec.config.branch, rec.test_merges.iter().filter(|t| t.enabled).count()
        ));

        let _checkout = lock_checkout(&target, true)?;
        let sync = git::sync_worktree(
            &target, &rec.config.repo_url, &rec.config.branch, &rec.test_merges,
            rec.runtime.git_commit.as_deref(), staged, seed_worktree, &git::Layout::of(&rec.config),
        ).and_then(|mut result| {
            if result.commit.is_empty() || (staged && result.merge_results.iter().any(|m| m.enabled && m.status != "merged")) {
                bail!("candidate revision or enabled test merge unavailable");
            }
            if staged {
                if live.join(".git").exists() {
                    // This only imports objects, never checking out candidate
                    // code. Fail before reporting success on a data conflict.
                    let _live = self.supervisor.live_workspace(&rec.config)?;
                    let base = git::prepare_switch(&live, &target, &result.commit, &git::Layout::of(&rec.config))?;
                    result.changed_files = git::diff_name_only(&live, &base, &result.commit);
                    result.previous_commit = Some(base);
                } else {
                    if self.supervisor.is_running(instance_id)
                        || (live.try_exists()? && std::fs::read_dir(&live)?.next().is_some()) {
                        bail!("refusing to install over an unversioned instance");
                    }
                    result.previous_commit = None;
                }
                result.message = format!("isolated candidate: {}", result.message);
            }
            Ok(result)
        });
        let now = now_ms();
        let res = match sync {
            Ok(r) => r,
            Err(e) => {
                self.supervisor.cancel_pending(instance_id)?;
                let failures = rec.runtime.pull_failures.saturating_add(1);
                let retry = retry_delay_ms(failures, rand::random());
                self.store.mutate_record(instance_id, true, |r| {
                    r.runtime.pull_failures = failures;
                    r.runtime.next_pull_at_ms = Some(now.saturating_add(retry));
                    r.runtime.deployment.candidate_commit = None;
                    r.runtime.deployment.candidate_sha256 = None;
                    r.runtime.deployment.base_commit = None;
                    r.runtime.deployment.transition("failed", Some("sync_failed"));
                })?;
                return Err(e);
            }
        };
        let unchanged = staged && rec.runtime.deployment.candidate_commit.as_ref() == Some(&res.commit)
            && res.previous_commit == rec.runtime.deployment.base_commit;
        if !unchanged {
            self.supervisor.cancel_pending(instance_id)?;
        }
        self.store.mutate_record(instance_id, true, |r| {
            let runtime = &mut r.runtime;
            if staged {
                runtime.git_commit.clone_from(&res.previous_commit);
                let already_live = intent == SyncIntent::Automatic
                    && res.previous_commit.as_ref() == Some(&res.commit)
                    && runtime.deployment.candidate_commit.is_none();
                if !already_live && (!unchanged || !runtime.pending_deploy) {
                    runtime.deployment.candidate_commit = Some(res.commit.clone());
                    runtime.deployment.base_commit.clone_from(&res.previous_commit);
                    runtime.deployment.candidate_sha256 = None;
                    runtime.deployment.transition("staged", None);
                }
            } else {
                if let Some(ref prev) = res.previous_commit {
                    if prev != &res.commit { runtime.previous_commit = Some(prev.clone()); }
                }
                runtime.git_commit = Some(res.commit.clone());
                runtime.deployment.candidate_commit = None;
                runtime.deployment.base_commit = None;
                runtime.deployment.transition("synced", None);
            }
            runtime.git_branch = Some(res.branch.clone());
            runtime.git_dirty = false;
            runtime.last_pull_at_ms = Some(now);
            runtime.next_pull_at_ms = None;
            runtime.pull_failures = 0;
            for mr in &res.merge_results {
                if let Some(tm) = r.test_merges.iter_mut().find(|t| t.pr_number == mr.pr_number) {
                    tm.commit_sha.clone_from(&mr.commit_sha);
                    tm.last_status.clone_from(&mr.status);
                    tm.last_message.clone_from(&mr.message);
                }
            }
        })?;
        self.supervisor.push_studio_log(instance_id, res.message.clone());
        Ok(res)
    }

    /// Roll back an instance worktree to `target_commit` (or its recorded `previous_commit`).
    pub fn rollback_git(
        &self,
        instance_id: &str,
        target_commit: Option<&str>,
    ) -> anyhow::Result<GitRollbackResult> {
        let deployment = self.supervisor.deployment_lock(instance_id);
        let _guard = deployment.lock().unwrap();
        let rec = self
            .store
            .get(instance_id)
            .with_context(|| format!("instance '{instance_id}' not found"))?;
        let commit = target_commit
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| rec.runtime.previous_commit.clone())
            .context("no target commit provided and no previous_commit recorded")?;

        let worktree = self.store.resolve_worktree_dir(&rec.config);
        self.supervisor.cancel_pending(instance_id)?;
        let _live = self.supervisor.live_workspace(&rec.config)?;
        if self.supervisor.is_running(instance_id) {
            let staged = self.store.candidate_dir(&rec.config)?;
            let res = {
                let _candidate = lock_checkout(&staged, false)?;
                git::stage_rollback(&worktree, &staged, &commit)?
            };
            self.store.mutate_record(instance_id, true, |r| {
                let d = &mut r.runtime.deployment;
                d.base_commit.clone_from(&res.previous_commit);
                d.candidate_commit = Some(res.commit.clone());
                d.candidate_sha256 = None;
                d.transition("staged", None);
            })?;
            self.supervisor.prewarm_checked(instance_id)?;
            self.supervisor.arm_upgrade_locked(instance_id)?;
            return Ok(res);
        }
        let res = git::rollback_instance(&worktree, &commit, &git::Layout::of(&rec.config))?;

        let _ = self.store.mutate_record(instance_id, true, |r| {
            r.runtime.previous_commit = res.previous_commit.clone();
            r.runtime.git_commit = Some(res.commit.clone());
            r.runtime.git_dirty = false;
        });
        self.supervisor
            .push_studio_log(instance_id, res.message.clone());
        Ok(res)
    }

    /// Execute full deploy pipeline: git sync (when repo_url configured) -> prewarm ->
    /// immediate restart OR round-end arm-upgrade / deferred swap.
    pub fn deploy_instance(
        &self,
        instance_id: &str,
        mode_override: Option<&str>,
    ) -> anyhow::Result<DeployResult> {
        let deployment = self.supervisor.deployment_lock(instance_id);
        let _guard = deployment.lock().unwrap();
        let rec = self
            .store
            .get(instance_id)
            .with_context(|| format!("instance '{instance_id}' not found"))?;
        let mode = mode_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(rec.config.auto_deploy_mode.as_str())
            .to_string();
        store::validate_deploy_mode(&mode)?;

        // A new explicit deployment supersedes the previous local plan even
        // if it targets the same commit, or does not use Git at all—except when
        // executing a pure live hot-reload sync alongside an armed engine-binary
        // round-end upgrade, which should stay queued.
        if !(self.can_live_hot_reload_sync(&rec)
            && self.can_live_hot_reload_sync_for_mode(&rec, &mode)
            && has_pending_binary_only_deploy(&rec.runtime))
        {
            self.supervisor.cancel_pending(instance_id)?;
        }
        let sync_res = if !rec.config.repo_url.trim().is_empty() {
            Some(self.sync_git_locked(instance_id, SyncIntent::Deploy)?)
        } else {
            None
        };
        self.deploy_after_sync(instance_id, &mode, sync_res)
    }

    fn deploy_after_sync(
        &self,
        instance_id: &str,
        mode: &str,
        sync_res: Option<GitSyncResult>,
    ) -> anyhow::Result<DeployResult> {
        if sync_res.as_ref().is_some_and(|s| s.merge_results.iter().any(|m| m.enabled && m.status != "merged")) {
            bail!("deployment cancelled because an enabled test merge failed");
        }
        if let Some(rec) = self.store.get(instance_id) {
            if self.can_live_hot_reload_sync_for_mode(&rec, mode) {
                let mut build = None;
                if sync_res.is_none() && !rec.config.build_command.is_empty() {
                    let live = self.store.resolve_worktree_dir(&rec.config);
                    if live.exists() {
                        let _checkout = if rec.config.external_managed {
                            lock_checkout(&live, false)?
                        } else {
                            self.supervisor.live_workspace(&rec.config)?
                        };
                        let br = self
                            .supervisor
                            .build_live_with_options(&rec.config, &live, false, None)?;
                        if br.outcome == BuildOutcome::Ran && rec.config.hot_reload {
                            self.trigger_live_hot_reload(instance_id, "build outputs");
                        }
                        build = Some(br);
                    }
                }
                let prefix = if rec.config.external_managed {
                    "externally managed deploy complete"
                } else {
                    "hot-reload deploy complete"
                };
                let message = match (&sync_res, rec.config.hot_reload) {
                    (Some(s), true) if !s.changed_files.is_empty() => format!(
                        "{prefix}: {} (live hot-reload triggered)",
                        s.message
                    ),
                    (Some(s), false) if !s.changed_files.is_empty() => format!(
                        "{prefix}: {} (hot-reload disabled)",
                        s.message
                    ),
                    (Some(s), _) => format!("{prefix}: {}", s.message),
                    (None, _) if build.is_some() => format!(
                        "{prefix}: {}",
                        build.as_ref().unwrap().message
                    ),
                    (None, _) => {
                        "instance has no repo_url configured".to_string()
                    }
                };
                return Ok(DeployResult {
                    ok: true,
                    mode: mode.to_string(),
                    sync: sync_res,
                    build,
                    prewarm: None,
                    arm_upgrade: None,
                    restarted_pid: None,
                    message,
                });
            }
        }
        let prewarm = self.supervisor.prewarm_checked(instance_id)?;
        let running = self.supervisor.is_running(instance_id);
        if !running {
            self.store.mutate_record(instance_id, true, |r| {
                r.runtime.deployment.transition("prepared_offline", None);
            })?;
        }
        // Never turn an automatic "immediate" pull into a mid-session kill.
        // An explicit Stop/Restart is still available to the operator.
        match mode {
            "immediate" if !running => {
                let pid = Some(self.supervisor.start_prepared(instance_id)?);
                Ok(DeployResult {
                    ok: true,
                    mode: mode.to_string(),
                    sync: sync_res,
                    build: None,
                    prewarm,
                    arm_upgrade: None,
                    restarted_pid: pid,
                    message: format!(
                        "immediate deploy complete (pid={})",
                        pid.map(|p| p.to_string()).unwrap_or_else(|| "none".into())
                    ),
                })
            }
            "round_end" | "immediate" | "hot_reload" => {
                if running {
                    let arm = self.supervisor.arm_upgrade_locked(instance_id)?;
                    Ok(DeployResult {
                        ok: true,
                        mode: mode.to_string(),
                        sync: sync_res,
                        build: None,
                        prewarm,
                        message: arm.message.clone(),
                        arm_upgrade: Some(arm),
                        restarted_pid: None,
                    })
                } else {
                    Ok(DeployResult {
                        ok: true,
                        mode: mode.to_string(),
                        sync: sync_res,
                        build: None,
                        prewarm,
                        arm_upgrade: None,
                        restarted_pid: None,
                        message: "deploy prepared (instance is stopped)".to_string(),
                    })
                }
            }
            _ => Ok(DeployResult {
                ok: true,
                mode: mode.to_string(),
                sync: sync_res,
                build: None,
                prewarm,
                arm_upgrade: None,
                restarted_pid: None,
                message: if running { "manual deploy prepared (arm upgrade to activate on a running instance)" }
                    else { "manual deploy prepared (start to verify and activate)" }.to_string(),
            }),
        }
    }

    /// Point managed instance spawns & upgrades at a stable symlink (e.g. `game_active_link/dmrun`).
    pub fn set_dmrun_bin(&self, bin: PathBuf) {
        self.supervisor.set_dmrun_bin(bin);
    }

    pub fn dmrun_bin(&self) -> Option<PathBuf> {
        self.supervisor.dmrun_bin()
    }

    /// Arm a zero-disruption engine upgrade for every running Studio-managed instance
    /// whose live binary differs from the newly staged `dmrun` binary (e.g. after
    /// `PlatformUpdater` flips `/opt/dmrun/active/game`). Never disrupts connected players
    /// mid-round: `try_drain()` drains immediately if 0 players are online, or arms
    /// `Operation::RoundEndDrain` so the next natural `world.Reboot()` hands off cleanly.
    pub fn arm_staged_engine_upgrades(&self) -> Vec<String> {
        let mut armed = Vec::new();
        for rec in self.store.list_records() {
            let id = rec.config.id.clone();
            if rec.config.external_managed || !self.supervisor.is_running(&id) {
                continue;
            }
            if !matches!(
                rec.config.auto_deploy_mode.as_str(),
                "round_end" | "hot_reload" | "immediate"
            ) {
                continue;
            }
            let lock = self.supervisor.deployment_lock(&id);
            let _guard = lock.lock().unwrap();
            let Some(current) = self.store.get(&id) else {
                continue;
            };
            if automatic_runtime_sync_blocker(&current.runtime).is_some() {
                continue;
            }
            let Some(running_sha) = self.supervisor.running_binary_sha256(&id) else {
                continue;
            };
            let Ok(staged) = self.supervisor.resolve_binary() else {
                continue;
            };
            if staged.sha256 == running_sha {
                if current.runtime.pending_deploy
                    && self.supervisor.is_pending_engine_only_idle_plan(&id)
                {
                    if self.supervisor.cancel_pending(&id).is_ok() {
                        self.supervisor.push_studio_log(
                            &id,
                            "cancelled queued round-end engine upgrade after rollback to running binary",
                        );
                    }
                }
                continue;
            }
            if current.runtime.pending_deploy {
                match self
                    .supervisor
                    .refresh_pending_engine_binary_locked(&id, staged)
                {
                    Ok(true) => armed.push(id),
                    Ok(false) => {}
                    Err(err) => {
                        self.supervisor.push_studio_log(
                            &id,
                            format!("refresh staged engine target skipped: {err:#}"),
                        );
                    }
                }
                continue;
            }
            // Engine-only upgrade: keep the live checkout untouched (`candidate_commit = None`).
            if self
                .store
                .mutate_record(&id, true, |r| {
                    r.runtime.deployment.candidate_commit = None;
                    r.runtime.deployment.base_commit = None;
                })
                .is_err()
            {
                continue;
            }
            match self
                .supervisor
                .prewarm_checked(&id)
                .and_then(|_| self.supervisor.arm_upgrade_locked(&id))
            {
                Ok(res) => {
                    self.supervisor.push_studio_log(
                        &id,
                        format!("staged engine auto-armed for round-end swap: {}", res.message),
                    );
                    armed.push(id);
                }
                Err(err) => {
                    self.supervisor.push_studio_log(
                        &id,
                        format!("auto-arm staged engine skipped: {err:#}"),
                    );
                }
            }
        }
        armed
    }

    pub fn delete_instance(&self, instance_id: &str) -> anyhow::Result<bool> {
        let deployment = self.supervisor.deployment_lock(instance_id);
        let _guard = deployment.lock().unwrap();
        self.supervisor.require_mutable(instance_id)?;
        let _ = self.supervisor.stop_locked(instance_id)?;
        self.store.delete(instance_id)
    }

    pub fn get_view(&self, instance_id: &str) -> Option<InstanceView> {
        self.store.get_view(instance_id)
    }

    /// Handle a verified GitHub webhook event for `instance_id`.
    pub fn handle_github_webhook_event(
        &self,
        instance_id: &str,
        event_name: &str,
        payload: &serde_json::Value,
    ) -> anyhow::Result<serde_json::Value> {
        let rec = self
            .store
            .get(instance_id)
            .with_context(|| format!("instance '{instance_id}' not found"))?;
        match event_name {
            "ping" => Ok(serde_json::json!({
                "ok": true,
                "event": "ping",
                "instance_id": instance_id,
                "action": "pong",
            })),
            "push" => {
                let expected_ref = format!("refs/heads/{}", rec.config.branch);
                let got_ref = payload.get("ref").and_then(|v| v.as_str()).unwrap_or("");
                if !got_ref.is_empty() && got_ref != expected_ref {
                    return Ok(serde_json::json!({
                        "ok": true,
                        "event": "push",
                        "instance_id": instance_id,
                        "action": "ignored",
                        "reason": format!("ref '{got_ref}' does not match branch '{expected_ref}'"),
                    }));
                }
                if rec.config.repo_url.trim().is_empty() {
                    return Ok(serde_json::json!({
                        "ok": true,
                        "event": "push",
                        "instance_id": instance_id,
                        "action": "ignored",
                        "reason": "instance has no repo_url configured",
                    }));
                }
                let lock = self.supervisor.deployment_lock(instance_id);
                let _guard = lock.lock().unwrap();
                let latest = self.store.get(instance_id).context("missing instance")?;
                if let Some(reason) = automatic_runtime_sync_blocker(&latest.runtime) {
                    return Ok(serde_json::json!({"ok":true, "event":"push", "action":"ignored",
                        "instance_id":instance_id, "reason":reason}));
                }
                let sync = self.sync_git_locked(instance_id, SyncIntent::Automatic)?;
                let current = self.store.get(instance_id).context("missing instance")?;
                if sync.previous_commit.as_ref() == Some(&sync.commit)
                    || (current.runtime.pending_deploy
                        && !(self.can_live_hot_reload_sync(&current)
                            && has_pending_binary_only_deploy(&current.runtime)))
                {
                    return Ok(serde_json::json!({
                        "ok": true, "event": "push", "instance_id": instance_id,
                        "action": "unchanged", "sync": sync,
                    }));
                }
                let deploy = self.deploy_after_sync(instance_id, &current.config.auto_deploy_mode, Some(sync))?;
                Ok(serde_json::json!({
                    "ok": true,
                    "event": "push",
                    "instance_id": instance_id,
                    "action": "deployed",
                    "deploy": deploy,
                }))
            }
            "pull_request" => {
                let pr_num = payload
                    .get("number")
                    .and_then(|v| v.as_u64())
                    .or_else(|| {
                        payload
                            .get("pull_request")
                            .and_then(|pr| pr.get("number"))
                            .and_then(|v| v.as_u64())
                    });
                let matched = pr_num.is_some_and(|n| {
                    rec.test_merges
                        .iter()
                        .any(|tm| tm.enabled && tm.pr_number == n)
                });
                if !matched {
                    return Ok(serde_json::json!({
                        "ok": true,
                        "event": "pull_request",
                        "instance_id": instance_id,
                        "action": "ignored",
                        "reason": "PR is not an enabled test-merge on this instance",
                    }));
                }
                let lock = self.supervisor.deployment_lock(instance_id);
                let _guard = lock.lock().unwrap();
                let latest = self.store.get(instance_id).context("missing instance")?;
                if let Some(reason) = automatic_runtime_sync_blocker(&latest.runtime) {
                    return Ok(serde_json::json!({"ok":true, "event":"pull_request", "action":"ignored",
                        "instance_id":instance_id, "reason":reason}));
                }
                let sync = self.sync_git_locked(instance_id, SyncIntent::Automatic)?;
                Ok(serde_json::json!({
                    "ok": true,
                    "event": "pull_request",
                    "instance_id": instance_id,
                    "action": "synced",
                    "sync": sync,
                }))
            }
            other => Ok(serde_json::json!({
                "ok": true,
                "event": other,
                "instance_id": instance_id,
                "action": "ignored",
            })),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn automation_cannot_replace_a_recovery_or_review_marker() {
        let dir = tempfile::tempdir().unwrap();
        let mgr = OperatorManager::new(dir.path().join("studio"), None,
            Arc::new(AtomicBool::new(false)), false).unwrap();
        let id = "review";
        mgr.store.create(serde_json::from_value(json!({
            "id":id, "name":"Review", "branch":"main",
            "repo_url":dir.path().join("unused-local-source"),
            "auto_pull_interval_mins":1, "auto_deploy_mode":"immediate",
            "test_merges":[{"pr_number":7, "enabled":true}]
        })).unwrap()).unwrap();
        for (phase, reason) in [
            ("prepared_offline", None),
            ("recovering", None),
            ("interrupted", Some("opening_unknown")),
            ("failed", Some("rollback_blocked")),
            ("failed", Some("restart_limit")),
        ] {
            mgr.store.mutate_record(id, false, |rec| {
                rec.runtime.state = "stopped".into();
                rec.runtime.pid = None;
                rec.runtime.deployment.transition(phase, reason);
                rec.runtime.deployment.candidate_commit = Some("retained".into());
            }).unwrap();
            mgr.run_due_auto_pulls();
            for (event, payload) in [
                ("push", json!({"ref":"refs/heads/main"})),
                ("pull_request", json!({"number":7})),
            ] {
                let reply = mgr.handle_github_webhook_event(id, event, &payload).unwrap();
                assert_eq!(reply["action"], "ignored", "{phase} {event}: {reply}");
            }
            let rt = mgr.store.get(id).unwrap().runtime;
            assert_eq!(rt.deployment.phase, phase);
            assert_eq!(rt.deployment.blocked.as_deref(), reason);
            assert_eq!(rt.deployment.candidate_commit.as_deref(), Some("retained"));
            assert_eq!(rt.pull_failures, 0);
            assert!(rt.last_pull_at_ms.is_none() && !rt.pending_deploy);
        }

        // Crashed state alone must also block background auto-pull & webhooks so
        // manual start/restart cannot be wedged by an unexpected isolated clone.
        mgr.store.mutate_record(id, false, |rec| {
            rec.runtime.state = "crashed".into();
            rec.runtime.pid = None;
            rec.runtime.deployment.transition("active", None);
            rec.runtime.deployment.candidate_commit = Some("retained".into());
        }).unwrap();
        mgr.run_due_auto_pulls();
        for (event, payload) in [
            ("push", json!({"ref":"refs/heads/main"})),
            ("pull_request", json!({"number":7})),
        ] {
            let reply = mgr.handle_github_webhook_event(id, event, &payload).unwrap();
            assert_eq!(reply["action"], "ignored", "crashed {event}: {reply}");
        }
        let crashed_rt = mgr.store.get(id).unwrap().runtime;
        assert_eq!(crashed_rt.pull_failures, 0);
        assert!(crashed_rt.last_pull_at_ms.is_none() && !crashed_rt.pending_deploy);

        // Direct DeploymentStatus blocker checks.
        let mut d = store::DeploymentStatus::default();
        d.transition("failed", Some("restart_limit"));
        assert!(automatic_sync_blocker(&d).is_some());
        for (phase, reason) in [("active", None), ("failed", Some("sync_failed"))] {
            d.transition(phase, reason);
            assert_eq!(automatic_sync_blocker(&d), None);
        }

        // Once an operator starts a crash-limited instance back up, a stale
        // `restart_limit` marker must not keep auto-pull blocked, whereas
        // `rollback_blocked` continues to require explicit operator review.
        let mut recovered = store::InstanceRuntime {
            state: "running".into(),
            pid: Some(4242),
            ..Default::default()
        };
        recovered.deployment.transition("failed", Some("restart_limit"));
        assert_eq!(automatic_runtime_sync_blocker(&recovered), None);

        recovered.deployment.transition("failed", Some("rollback_blocked"));
        assert!(automatic_runtime_sync_blocker(&recovered).is_some());
    }

    #[test]
    fn external_managed_auto_pull_fast_forwards_and_triggers_hot_reload() {
        use std::process::Command;
        use std::sync::atomic::AtomicUsize;

        fn git_in(dir: &Path, args: &[&str]) -> String {
            let out = Command::new("git")
                .args([
                    "-c", "user.name=Test",
                    "-c", "user.email=test@example.com",
                    "-c", "commit.gpgSign=false",
                    "-c", "init.defaultBranch=master",
                ])
                .args(args)
                .current_dir(dir)
                .env("GIT_TERMINAL_PROMPT", "0")
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        }

        let dir = tempfile::tempdir().unwrap();
        let bare = dir.path().join("origin.git");
        let seed = dir.path().join("seed");
        let live = dir.path().join("live");
        std::fs::create_dir_all(&bare).unwrap();
        std::fs::create_dir_all(&seed).unwrap();

        git_in(&bare, &["init", "--bare"]);
        git_in(&seed, &["init"]);
        std::fs::create_dir_all(seed.join("config")).unwrap();
        std::fs::write(seed.join("config/config.txt"), "SERVERNAME Default\n").unwrap();
        std::fs::write(seed.join("game.dm"), "// v1\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v1"]);
        let c1 = git_in(&seed, &["rev-parse", "HEAD"]);
        let bare_url = format!("file://{}", bare.display());
        git_in(&seed, &["remote", "add", "origin", &bare_url]);
        git_in(&seed, &["push", "origin", "master"]);
        git_in(dir.path(), &["clone", &bare_url, live.to_str().unwrap()]);
        std::fs::write(live.join("config/config.txt"), "SERVERNAME Prod\n").unwrap();

        let mock = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = mock.server_addr().to_ip().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_bg = Arc::clone(&hits);
        let worker = thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                let Ok(Some(req)) = mock.recv_timeout(Duration::from_millis(50)) else {
                    continue;
                };
                if req.method().as_str() == "POST" && req.url() == "/admin/hot-reload" {
                    let ok_auth = req.headers().iter().any(|h| {
                        h.field.equiv("Authorization") && h.value.as_str() == "Bearer ext-adm"
                    });
                    assert!(ok_auth, "expected Bearer ext-adm");
                    hits_bg.fetch_add(1, Ordering::SeqCst);
                    let _ = req.respond(
                        tiny_http::Response::from_string(r#"{"ok":true,"reloaded":1}"#)
                            .with_status_code(200),
                    );
                } else {
                    let _ = req.respond(tiny_http::Response::empty(404));
                }
            }
        });

        let mgr = OperatorManager::new(
            dir.path().join("studio"),
            None,
            Arc::new(AtomicBool::new(false)),
            false,
        )
        .unwrap();
        let id = "ext-prod";
        mgr.store
            .create(
                serde_json::from_value(json!({
                    "id": id,
                    "name": "External Prod",
                    "repo_url": bare_url,
                    "branch": "master",
                    "worktree_dir": live.to_string_lossy(),
                    "http_port": port,
                    "bind_addr": "127.0.0.1",
                    "admin_token": "ext-adm",
                    "external_managed": true,
                    "hot_reload": true,
                    "auto_pull_interval_mins": 1,
                    "auto_deploy_mode": "round_end"
                }))
                .unwrap(),
            )
            .unwrap();

        // Push v2 and run due auto-pulls!
        std::fs::write(seed.join("game.dm"), "// v2\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v2"]);
        let c2 = git_in(&seed, &["rev-parse", "HEAD"]);
        git_in(&seed, &["push", "origin", "master"]);

        mgr.run_due_auto_pulls();

        let rec = mgr.store.get(id).unwrap();
        assert_eq!(rec.runtime.git_commit.as_deref(), Some(c2.as_str()));
        assert_eq!(rec.runtime.previous_commit.as_deref(), Some(c1.as_str()));
        assert_eq!(rec.runtime.git_branch.as_deref(), Some("master"));
        assert!(!rec.runtime.git_dirty);
        assert!(rec.runtime.last_pull_at_ms.is_some());
        assert_eq!(rec.runtime.pull_failures, 0);
        assert_eq!(rec.runtime.deployment.phase, "synced");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(
            std::fs::read_to_string(live.join("config/config.txt")).unwrap(),
            "SERVERNAME Prod\n"
        );

        // Shut down mock server, push v3, and confirm deploy_instance still succeeds cleanly
        // (hot-reload unreachable is non-fatal, logged to Studio log hub).
        stop.store(true, Ordering::Relaxed);
        worker.join().unwrap();

        std::fs::write(seed.join("game.dm"), "// v3\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v3"]);
        let c3 = git_in(&seed, &["rev-parse", "HEAD"]);
        git_in(&seed, &["push", "origin", "master"]);

        let deploy = mgr.deploy_instance(id, Some("immediate")).unwrap();
        assert!(deploy.ok);
        assert!(deploy.prewarm.is_none());
        assert!(deploy.arm_upgrade.is_none());
        assert!(deploy.restarted_pid.is_none());
        assert_eq!(deploy.sync.as_ref().unwrap().commit, c3);
        let logs = mgr.supervisor.log_hub(id).snapshot(50, 0);
        assert!(
            logs.iter().any(|l| l.text.contains("non-fatal")),
            "expected non-fatal hot-reload warning in studio logs: {logs:?}"
        );
    }

    #[test]
    fn hot_reload_auto_pull_runs_and_preserves_waiting_binary_only_upgrade() {
        use std::process::Command;
        use std::sync::atomic::AtomicUsize;

        fn git_in(dir: &Path, args: &[&str]) -> String {
            let out = Command::new("git")
                .args([
                    "-c", "user.name=Test",
                    "-c", "user.email=test@example.com",
                    "-c", "commit.gpgSign=false",
                    "-c", "init.defaultBranch=main",
                ])
                .args(args)
                .current_dir(dir)
                .env("GIT_TERMINAL_PROMPT", "0")
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        }

        let dir = tempfile::tempdir().unwrap();
        let bare = dir.path().join("remote.git");
        let seed = dir.path().join("seed");
        let live = dir.path().join("live");
        std::fs::create_dir_all(&bare).unwrap();
        std::fs::create_dir_all(seed.join("config")).unwrap();
        git_in(&bare, &["init", "--bare"]);
        git_in(&seed, &["init"]);
        std::fs::write(seed.join("config/config.txt"), "SERVERNAME Default\n").unwrap();
        std::fs::write(seed.join("game.dm"), "// v1\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v1"]);
        let c1 = git_in(&seed, &["rev-parse", "HEAD"]);
        let bare_url = format!("file://{}", bare.display());
        git_in(&seed, &["remote", "add", "origin", &bare_url]);
        git_in(&seed, &["push", "origin", "main"]);
        git_in(dir.path(), &["clone", &bare_url, live.to_str().unwrap()]);
        std::fs::write(live.join("config/config.txt"), "SERVERNAME Prod\n").unwrap();

        let mock = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = mock.server_addr().to_ip().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_bg = Arc::clone(&hits);
        let worker = thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                let Ok(Some(req)) = mock.recv_timeout(Duration::from_millis(50)) else {
                    continue;
                };
                if req.method().as_str() == "POST" && req.url() == "/admin/hot-reload" {
                    hits_bg.fetch_add(1, Ordering::SeqCst);
                    let _ = req.respond(
                        tiny_http::Response::from_string(r#"{"ok":true,"reloaded":1}"#)
                            .with_status_code(200),
                    );
                } else {
                    let _ = req.respond(tiny_http::Response::empty(404));
                }
            }
        });

        let mgr = OperatorManager::new(
            dir.path().join("studio"),
            None,
            Arc::new(AtomicBool::new(false)),
            false,
        )
        .unwrap();
        let id = "managed-hr";
        mgr.store
            .create(
                serde_json::from_value(json!({
                    "id": id,
                    "name": "Managed Hot Reload",
                    "repo_url": bare_url,
                    "branch": "main",
                    "worktree_dir": live.to_string_lossy(),
                    "http_port": port,
                    "bind_addr": "127.0.0.1",
                    "admin_token": "hr-adm",
                    "external_managed": false,
                    "hot_reload": true,
                    "auto_pull_interval_mins": 1,
                    "auto_deploy_mode": "hot_reload"
                }))
                .unwrap(),
            )
            .unwrap();
        mgr.supervisor.register_test_running(id, &live);

        // Arm a pure engine-binary upgrade waiting on live players.
        let staged_sha = "d57d0de818f1520e81ddba19ba17dea46555575d7533cfb59e6676b77e7a08e2";
        mgr.store
            .mutate_record(id, false, |rec| {
                rec.runtime.state = "running".into();
                rec.runtime.pid = Some(4242);
                rec.runtime.git_commit = Some(c1.clone());
                rec.runtime.pending_deploy = true;
                rec.runtime.deployment.plan = Some(77);
                rec.runtime.deployment.candidate_commit = None;
                rec.runtime.deployment.base_commit = None;
                rec.runtime.deployment.candidate_sha256 = Some(staged_sha.into());
                rec.runtime.deployment.transition("waiting", Some("players"));
            })
            .unwrap();

        let assert_binary_upgrade_preserved = |label: &str| {
            let rt = mgr.store.get(id).unwrap().runtime;
            assert!(rt.pending_deploy, "{label}: pending_deploy cleared");
            assert_eq!(rt.deployment.phase, "waiting", "{label}: phase clobbered");
            assert_eq!(rt.deployment.blocked.as_deref(), Some("players"), "{label}: blocked clobbered");
            assert_eq!(rt.deployment.plan, Some(77), "{label}: plan clobbered");
            assert_eq!(rt.deployment.candidate_commit, None, "{label}: candidate_commit set");
            assert_eq!(
                rt.deployment.candidate_sha256.as_deref(),
                Some(staged_sha),
                "{label}: candidate_sha256 clobbered"
            );
        };

        // 1. Scheduled auto-pull runs despite pending binary upgrade and triggers hot-reload.
        std::fs::write(seed.join("game.dm"), "// v2\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v2"]);
        let c2 = git_in(&seed, &["rev-parse", "HEAD"]);
        git_in(&seed, &["push", "origin", "main"]);

        mgr.run_due_auto_pulls();
        assert_eq!(mgr.store.get(id).unwrap().runtime.git_commit.as_deref(), Some(c2.as_str()));
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_binary_upgrade_preserved("after auto-pull");

        // 2. Manual sync_git preserves the queued binary upgrade too.
        std::fs::write(seed.join("game.dm"), "// v3\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v3"]);
        let c3 = git_in(&seed, &["rev-parse", "HEAD"]);
        git_in(&seed, &["push", "origin", "main"]);

        let manual = mgr.sync_git(id).unwrap();
        assert_eq!(manual.commit, c3);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert_binary_upgrade_preserved("after manual sync_git");

        // 3. A transient sync error records retry backoff without wiping the pending binary upgrade.
        mgr.store
            .mutate_record(id, false, |rec| {
                rec.config.repo_url = dir.path().join("missing-remote.git").to_string_lossy().into();
            })
            .unwrap();
        assert!(mgr.sync_git(id).is_err());
        let failed_rt = mgr.store.get(id).unwrap().runtime;
        assert_eq!(failed_rt.pull_failures, 1);
        assert!(failed_rt.next_pull_at_ms.is_some());
        assert_binary_upgrade_preserved("after failed sync_git");

        // Restore remote URL and verify GitHub push webhook also hot-reloads without clobbering.
        mgr.store
            .mutate_record(id, false, |rec| {
                rec.config.repo_url = bare_url.clone();
                rec.runtime.pull_failures = 0;
                rec.runtime.next_pull_at_ms = None;
            })
            .unwrap();
        std::fs::write(seed.join("game.dm"), "// v4\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v4"]);
        let c4 = git_in(&seed, &["rev-parse", "HEAD"]);
        git_in(&seed, &["push", "origin", "main"]);

        let wh = mgr
            .handle_github_webhook_event(id, "push", &json!({"ref": "refs/heads/main"}))
            .unwrap();
        assert_eq!(wh["action"], "deployed");
        assert_eq!(mgr.store.get(id).unwrap().runtime.git_commit.as_deref(), Some(c4.as_str()));
        assert_eq!(hits.load(Ordering::SeqCst), 3);
        assert_binary_upgrade_preserved("after push webhook");

        // 4. Auto-pull must STILL stay paused while draining, when a git commit is staged,
        //    or when auto_deploy_mode is not hot_reload.
        std::fs::write(seed.join("game.dm"), "// v5\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v5"]);
        git_in(&seed, &["push", "origin", "main"]);

        for (label, mutate) in [
            (
                "draining binary upgrade",
                Box::new(|rec: &mut store::InstanceRecord| {
                    rec.config.auto_deploy_mode = "hot_reload".into();
                    rec.runtime.last_pull_at_ms = None;
                    rec.runtime.deployment.candidate_commit = None;
                    rec.runtime.deployment.transition("draining", None);
                }) as Box<dyn Fn(&mut store::InstanceRecord)>,
            ),
            (
                "staged git commit deploy",
                Box::new(|rec: &mut store::InstanceRecord| {
                    rec.config.auto_deploy_mode = "hot_reload".into();
                    rec.runtime.last_pull_at_ms = None;
                    rec.runtime.deployment.candidate_commit = Some("deadbeef".into());
                    rec.runtime.deployment.transition("waiting", Some("players"));
                }),
            ),
            (
                "round_end mode with binary upgrade",
                Box::new(|rec: &mut store::InstanceRecord| {
                    rec.config.auto_deploy_mode = "round_end".into();
                    rec.runtime.last_pull_at_ms = None;
                    rec.runtime.deployment.candidate_commit = None;
                    rec.runtime.deployment.transition("waiting", Some("players"));
                }),
            ),
        ] {
            mgr.store.mutate_record(id, false, mutate).unwrap();
            mgr.run_due_auto_pulls();
            assert_eq!(
                mgr.store.get(id).unwrap().runtime.git_commit.as_deref(),
                Some(c4.as_str()),
                "{label} must block auto-pull"
            );
            assert_eq!(hits.load(Ordering::SeqCst), 3, "{label} must not trigger hot-reload");
        }

        stop.store(true, Ordering::Relaxed);
        worker.join().unwrap();
    }

    #[test]
    fn branding_payload_change_detection_and_restart_classification() {
        let base: InstanceConfig = serde_json::from_value(serde_json::json!({
            "id": "b1",
            "name": "Station 1",
            "server_name": "Alpha",
            "server_desc": "Welcome",
            "server_codebase": "TianGuan13",
            "server_region": "CN",
            "server_tags": ["MRP", "zh"],
            "extra_args": ["--behind-proxy"],
            "extra_env": {
                "DMRUN_SERVER_NAME": "StaleEnvName",
                "DMRUN_SERVER_BANNER_URL": "https://cdn.example/banner.png",
                "DMRUN_SERVER_LANGUAGE": "zh-CN",
                "CUSTOM_KEY": "1"
            }
        }))
        .unwrap();

        // Effective payload prefers structured fields over stale extra_env, and carries optional extras.
        let p = effective_branding_payload(&base);
        assert_eq!(p["name"], "Alpha");
        assert_eq!(p["tagline"], "Welcome");
        assert_eq!(p["codebase"], "TianGuan13");
        assert_eq!(p["tags"], serde_json::json!(["MRP", "zh"]));
        assert_eq!(p["banner_url"], "https://cdn.example/banner.png");
        assert_eq!(p["language"], "zh-CN");
        assert!(p.get("banner_urls").is_none());
        assert!(p.get("banner_rotate_secs").is_none());

        // CLI --server-name overrides server_name.
        let mut with_cli = base.clone();
        with_cli.extra_args.push("--server-name=CLI Override".into());
        assert_eq!(effective_branding_payload(&with_cli)["name"], "CLI Override");
        assert!(branding_changed(&base, &with_cli));
        assert!(restart_only_changed(&base, &with_cli));

        // Changing only live/community fields does NOT trigger restart_only_changed.
        let mut live_edit = base.clone();
        live_edit.server_name = "Beta".into();
        live_edit.server_desc = "Updated tagline".into();
        live_edit.server_codebase = "NovaSector".into();
        live_edit.server_tags = vec!["HRP".into()];
        live_edit.branch = "dev".into();
        live_edit.extra_env.remove("DMRUN_SERVER_BANNER_URL");
        assert!(branding_changed(&base, &live_edit));
        assert!(!restart_only_changed(&base, &live_edit));
        // Removing DMRUN_SERVER_BANNER_URL emits banner_url: "" to clear live.
        let diff_payload = effective_branding_payload_for_update(Some(&base), &live_edit);
        assert_eq!(diff_payload["banner_url"], "");
        assert_eq!(diff_payload["name"], "Beta");
        assert_eq!(diff_payload["codebase"], "NovaSector");

        // Changing non-branding extra_env or defines or server_region DOES require restart.
        let mut env_edit = base.clone();
        env_edit.extra_env.insert("CUSTOM_KEY".into(), "2".into());
        assert!(!branding_changed(&base, &env_edit));
        assert!(restart_only_changed(&base, &env_edit));

        let mut region_edit = base.clone();
        region_edit.server_region = "JP".into();
        assert!(!branding_changed(&base, &region_edit));
        assert!(restart_only_changed(&base, &region_edit));

        let mut defines_edit = base.clone();
        defines_edit.defines.push("CBT".into());
        assert!(!branding_changed(&base, &defines_edit));
        assert!(restart_only_changed(&base, &defines_edit));
    }
}
