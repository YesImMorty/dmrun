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
use self::store::{InstanceView, Store};
use self::supervisor::{ArmUpgradeResult, PrewarmResult, Supervisor};

/// Combined result returned by `deploy_instance` (`sync -> prewarm -> arm/restart`).
#[derive(Clone, Debug, Serialize)]
pub struct DeployResult {
    pub ok: bool,
    pub mode: String,
    pub sync: Option<GitSyncResult>,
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

    pub fn managed_child_count(&self) -> usize {
        self.supervisor.managed_child_count()
    }

    pub fn managed_children_busy(&self) -> bool {
        self.supervisor.managed_children_busy()
    }

    pub fn has_active_deployment_job(&self) -> bool {
        self.supervisor.has_active_deployment_lock()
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
                || rec.runtime.pending_deploy
                || automatic_runtime_sync_blocker(&rec.runtime).is_some()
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
            if latest.runtime.pending_deploy
                || automatic_runtime_sync_blocker(&latest.runtime).is_some()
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
                    if changed && rec.config.auto_deploy_mode != "manual" {
                        if let Err(e) = self.deploy_after_sync(&id, &rec.config.auto_deploy_mode, Some(sync_res)) {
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
        let live_hot_reload_sync = rec.config.external_managed
            || (rec.config.auto_deploy_mode == "hot_reload"
                && rec.config.hot_reload
                && self.supervisor.is_running(instance_id)
                && rec.test_merges.iter().all(|m| !m.enabled));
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
            let sync = lock_res.and_then(|_checkout| {
                git::fast_forward_live_worktree(
                    &live,
                    &rec.config.repo_url,
                    &rec.config.branch,
                    &git::Layout::of(&rec.config),
                )
            });
            let now = now_ms();
            let res = match sync {
                Ok(r) => r,
                Err(e) => {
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
                runtime.deployment.candidate_commit = None;
                runtime.deployment.base_commit = None;
                runtime.deployment.candidate_sha256 = None;
                runtime.deployment.transition("synced", None);
            })?;
            self.supervisor
                .push_studio_log(instance_id, res.message.clone());

            if !res.changed_files.is_empty() && rec.config.hot_reload {
                let body = serde_json::json!({});
                let hr = self.proxy_round(instance_id, "POST", "/admin/hot-reload", Some(&body));
                let raw_body = String::from_utf8_lossy(&hr.body);
                let snippet: String = raw_body.trim().chars().take(240).collect();
                if (200..300).contains(&hr.status) {
                    self.supervisor.push_studio_log(
                        instance_id,
                        format!(
                            "live hot-reload triggered for {} changed file(s) (HTTP {}): {}",
                            res.changed_files.len(),
                            hr.status,
                            snippet
                        ),
                    );
                } else {
                    self.supervisor.push_studio_log(
                        instance_id,
                        format!(
                            "live hot-reload trigger skipped/failed (non-fatal, HTTP {}): {}",
                            hr.status,
                            snippet
                        ),
                    );
                }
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
        // if it targets the same commit, or does not use Git at all.
        self.supervisor.cancel_pending(instance_id)?;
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
            if rec.config.external_managed
                || (mode == "hot_reload"
                    && rec.config.hot_reload
                    && self.supervisor.is_running(instance_id)
                    && rec.test_merges.iter().all(|m| !m.enabled))
            {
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
                    (None, _) => {
                        "instance has no repo_url configured".to_string()
                    }
                };
                return Ok(DeployResult {
                    ok: true,
                    mode: mode.to_string(),
                    sync: sync_res,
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
            if current.runtime.pending_deploy
                || automatic_runtime_sync_blocker(&current.runtime).is_some()
            {
                continue;
            }
            let Some(running_sha) = self.supervisor.running_binary_sha256(&id) else {
                continue;
            };
            let Ok(staged) = self.supervisor.resolve_binary() else {
                continue;
            };
            if staged.sha256 == running_sha {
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
                if sync.previous_commit.as_ref() == Some(&sync.commit) || current.runtime.pending_deploy {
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
}
