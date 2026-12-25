//! Safe Git sync, PR test-merge, conflict auto-abort, and commit rollback engine.

use std::collections::HashSet;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};

use super::store::{InstanceConfig, TestMerge};

const GIT_FETCH_TIMEOUT: Duration = Duration::from_secs(120);
const GIT_CLONE_TIMEOUT: Duration = Duration::from_secs(300);

/// Result of attempting to apply one PR test-merge during a sync.
#[derive(Clone, Debug, Serialize)]
pub struct TestMergeResult {
    pub pr_number: u64,
    pub title: String,
    pub enabled: bool,
    pub status: String,
    pub commit_sha: Option<String>,
    pub message: String,
}

/// Summary returned by [`sync_instance`].
#[derive(Clone, Debug, Serialize)]
pub struct GitSyncResult {
    pub ok: bool,
    pub commit: String,
    pub previous_commit: Option<String>,
    pub branch: String,
    pub changed_files: Vec<String>,
    pub merge_results: Vec<TestMergeResult>,
    pub has_conflicts: bool,
    pub message: String,
}

/// Summary returned by [`rollback_instance`].
#[derive(Clone, Debug, Serialize)]
pub struct GitRollbackResult {
    pub ok: bool,
    pub commit: String,
    pub previous_commit: Option<String>,
    pub changed_files: Vec<String>,
    pub message: String,
}

/// Read-only inspection of a checked-out git repository.
#[derive(Clone, Debug, Serialize)]
pub struct GitStatusInfo {
    pub initialized: bool,
    pub commit: Option<String>,
    pub branch: Option<String>,
    pub dirty: bool,
    pub worktree_dir: String,
}

/// Live checkout paths whose contents belong to outside storage or to the running world.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    /// Relative path -> outside directory it links to. An empty target is provided by the operator.
    pub external: Vec<(String, String)>,
    /// Tracked files the world rewrites at runtime. Studio restores them before changing revision.
    pub generated: Vec<String>,
}

impl Layout {
    pub fn of(config: &InstanceConfig) -> Self {
        Self {
            external: config.external_storage.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            generated: config.runtime_generated.clone(),
        }
    }

    pub(super) fn is_external(&self, path: &str) -> bool {
        self.external.iter().any(|(p, _)| {
            #[cfg(windows)]
            {
                path.eq_ignore_ascii_case(p)
                    || (path.len() > p.len()
                        && path.is_char_boundary(p.len())
                        && path[..p.len()].eq_ignore_ascii_case(p)
                        && path.as_bytes()[p.len()] == b'/')
            }
            #[cfg(not(windows))]
            {
                path == p
                    || path
                        .strip_prefix(p.as_str())
                        .is_some_and(|r| r.starts_with('/'))
            }
        })
    }

    fn pathspec(&self) -> Vec<String> {
        let excluded: Vec<String> = self.external.iter().map(|(p, _)| p).chain(&self.generated)
            .map(|p| format!(":(exclude,literal){p}")).collect();
        if excluded.is_empty() { excluded } else { std::iter::once(".".to_string()).chain(excluded).collect() }
    }
}

/// Validate a git repository URL or local path against option/flag injection.
pub fn validate_repo_url(url: &str) -> anyhow::Result<()> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        bail!("repo_url must not be empty");
    }
    if trimmed.starts_with('-') {
        bail!("repo_url must not start with '-'");
    }
    if trimmed
        .chars()
        .any(|c| c == '\0' || c == '\n' || c == '\r')
    {
        bail!("repo_url contains illegal control characters");
    }
    Ok(())
}

/// Validate a git branch name strictly against flag injection and invalid ref syntax.
pub fn validate_branch_name(branch: &str) -> anyhow::Result<()> {
    let trimmed = branch.trim();
    if trimmed.is_empty() || trimmed.len() > 200 {
        bail!("branch must be 1..=200 characters");
    }
    if trimmed.starts_with('-')
        || trimmed.starts_with('/')
        || trimmed.ends_with('/')
        || trimmed.ends_with('.')
        || trimmed.contains("..")
        || trimmed.contains("@{")
        || trimmed.contains("//")
    {
        bail!("invalid git branch name '{trimmed}'");
    }
    if trimmed.chars().any(|c| {
        c.is_control()
            || c.is_whitespace()
            || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\')
    }) {
        bail!("invalid character in git branch name '{trimmed}'");
    }
    Ok(())
}

/// Validate a git commit hash (4..=64 ASCII hex digits).
pub fn validate_commit_sha(commit: &str) -> anyhow::Result<()> {
    let trimmed = commit.trim();
    if trimmed.len() < 4 || trimmed.len() > 64 {
        bail!("commit hash must be 4..=64 hex characters");
    }
    if !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("commit hash must contain only hexadecimal characters");
    }
    Ok(())
}

struct GitOutput {
    status: i32,
    stdout: String,
    stderr: String,
}

fn run_git(cwd: Option<&Path>, args: &[&str]) -> anyhow::Result<GitOutput> {
    run_dated_git_with_timeout(cwd, args, None, None)
}

fn run_git_with_timeout(
    cwd: Option<&Path>,
    args: &[&str],
    timeout: Duration,
) -> anyhow::Result<GitOutput> {
    run_dated_git_with_timeout(cwd, args, None, Some(timeout))
}

fn run_dated_git(cwd: Option<&Path>, args: &[&str], date: Option<&str>) -> anyhow::Result<GitOutput> {
    run_dated_git_with_timeout(cwd, args, date, None)
}

fn run_dated_git_with_timeout(
    cwd: Option<&Path>,
    args: &[&str],
    date: Option<&str>,
    timeout: Option<Duration>,
) -> anyhow::Result<GitOutput> {
    let mut cmd = Command::new("git");
    if let Some(date) = date {
        cmd.env("GIT_AUTHOR_DATE", date).env("GIT_COMMITTER_DATE", date);
    }
    // Preserve process proxy environment variables (HTTP_PROXY/HTTPS_PROXY/
    // http_proxy/https_proxy/ALL_PROXY/NO_PROXY) by inheriting parent env.
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("GIT_TERMINAL_PROMPT", "0")
        // Keep read-only inspection from refreshing an index in use by
        // an externally managed world.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C");
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let Some(limit) = timeout else {
        let out = cmd
            .output()
            .with_context(|| format!("failed to spawn git {:?}", args))?;
        return Ok(GitOutput {
            status: out.status.code().unwrap_or(1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        });
    };

    #[cfg(unix)]
    unsafe {
        // Place timed git invocations into their own process group so timeout
        // cleanup kills helper subprocesses (`git-remote-https`, `git-upload-pack`,
        // `git-index-pack`, etc.) immediately and cannot leave writers behind.
        cmd.pre_exec(|| {
            if libc::setpgid(0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let mut child = cmd
        .spawn()
        .with_context(|| format!("failed to spawn git {:?}", args))?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let out_reader = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stdout_pipe {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });
    let err_reader = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stderr_pipe {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });

    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait()? {
            Some(st) => break st,
            None if Instant::now() >= deadline => {
                #[cfg(unix)]
                {
                    let pid = child.id() as libc::pid_t;
                    if pid > 0 {
                        // SAFETY: child called `setpgid(0, 0)` in `pre_exec`, so `-pid`
                        // targets only this git invocation's dedicated process group.
                        unsafe {
                            let _ = libc::kill(-pid, libc::SIGKILL);
                        }
                    }
                }
                let _ = child.kill();
                let _ = child.wait();
                // Detach reader threads so a lingering helper holding pipe fds cannot stall timeout exit.
                drop(out_reader);
                drop(err_reader);
                let limit_label = if limit.as_secs() > 0 {
                    format!("{}s", limit.as_secs())
                } else {
                    format!("{}ms", limit.as_millis())
                };
                bail!("git {} timed out after {limit_label}", args.join(" "));
            }
            None => thread::sleep(Duration::from_millis(25)),
        }
    };
    let stdout = out_reader.join().unwrap_or_default();
    let stderr = err_reader.join().unwrap_or_default();
    Ok(GitOutput {
        status: status.code().unwrap_or(1),
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    })
}

fn run_git_checked(cwd: Option<&Path>, args: &[&str]) -> anyhow::Result<String> {
    let out = run_git(cwd, args)?;
    if out.status != 0 {
        let detail = if !out.stderr.trim().is_empty() {
            out.stderr.trim().to_string()
        } else {
            out.stdout.trim().to_string()
        };
        bail!("git {} failed (exit {}): {detail}", args.join(" "), out.status);
    }
    Ok(out.stdout)
}

fn run_git_checked_with_timeout(
    cwd: Option<&Path>,
    args: &[&str],
    timeout: Duration,
) -> anyhow::Result<String> {
    let out = run_git_with_timeout(cwd, args, timeout)?;
    if out.status != 0 {
        let detail = if !out.stderr.trim().is_empty() {
            out.stderr.trim().to_string()
        } else {
            out.stdout.trim().to_string()
        };
        bail!("git {} failed (exit {}): {detail}", args.join(" "), out.status);
    }
    Ok(out.stdout)
}

fn rev_parse_head(worktree: &Path) -> Option<String> {
    run_git_checked(Some(worktree), &["rev-parse", "HEAD"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub(super) fn diff_name_only(worktree: &Path, from: &str, to: &str) -> Vec<String> {
    if from == to {
        return Vec::new();
    }
    run_git_checked(Some(worktree), &["diff", "--name-only", from, to])
        .map(|s| {
            s.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Inspect current commit, branch, and tracked dirty status for `worktree_dir`.
pub fn inspect_repo_status(worktree_dir: &Path, layout: &Layout) -> GitStatusInfo {
    let initialized = worktree_dir.join(".git").exists();
    if !initialized {
        return GitStatusInfo {
            initialized: false,
            commit: None,
            branch: None,
            dirty: false,
            worktree_dir: worktree_dir.to_string_lossy().into_owned(),
        };
    }
    let commit = rev_parse_head(worktree_dir);
    let branch = run_git_checked(Some(worktree_dir), &["rev-parse", "--abbrev-ref", "HEAD"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    // Tracked modifications only (SS13 servers keep untracked logs/config inside data/).
    let dirty = tracked_status(worktree_dir, layout)
        .map(|s| !s.trim().is_empty())
        .unwrap_or(true);
    GitStatusInfo {
        initialized: true,
        commit,
        branch,
        dirty,
        worktree_dir: worktree_dir.to_string_lossy().into_owned(),
    }
}

/// Paths with tracked modifications, staged or not, excluding declared external/generated paths.
pub(super) fn tracked_changes(worktree: &Path, layout: &Layout) -> anyhow::Result<Vec<String>> {
    let (mut config, other) = inspect_tracked_dirty_paths(worktree, layout)?;
    config.extend(other);
    Ok(config)
}

/// Split pathspecs into bounded argv batches to stay well below Windows CreateProcess limits.
pub(super) fn chunk_pathspecs(paths: &[String]) -> Vec<&[String]> {
    const MAX_PATHS_PER_BATCH: usize = 100;
    const MAX_BYTES_PER_BATCH: usize = 16 * 1024;
    let mut batches = Vec::new();
    let mut start = 0;
    while start < paths.len() {
        let mut end = start;
        let mut bytes = 0usize;
        while end < paths.len() && (end - start) < MAX_PATHS_PER_BATCH {
            let next_bytes = bytes.saturating_add(paths[end].len()).saturating_add(1);
            if end > start && next_bytes > MAX_BYTES_PER_BATCH {
                break;
            }
            bytes = next_bytes;
            end += 1;
        }
        batches.push(&paths[start..end]);
        start = end;
    }
    batches
}

/// Revert only the specified tracked paths back to HEAD without touching untracked files.
pub(super) fn revert_tracked_paths(worktree: &Path, paths: &[String]) -> anyhow::Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    for batch in chunk_pathspecs(paths) {
        let mut args = vec!["checkout", "HEAD", "--"];
        args.extend(batch.iter().map(String::as_str));
        run_git_checked(Some(worktree), &args)?;
    }
    Ok(())
}

fn is_protected_config_path(path: &str) -> bool {
    path.starts_with("config/")
}

fn inspect_tracked_dirty_paths(
    worktree: &Path,
    layout: &Layout,
) -> anyhow::Result<(Vec<String>, Vec<String>)> {
    let pathspec = layout.pathspec();
    let mut args = vec!["status", "--porcelain", "--untracked-files=no", "-z"];
    if !pathspec.is_empty() {
        args.push("--");
        args.extend(pathspec.iter().map(String::as_str));
    }
    let status_out = run_git_checked(Some(worktree), &args)?;
    let mut dirty_config = Vec::new();
    let mut dirty_other = Vec::new();
    let mut parts = status_out.split('\0');
    while let Some(entry) = parts.next() {
        if entry.is_empty() {
            continue;
        }
        if entry.len() < 4 {
            dirty_other.push(entry.to_string());
            continue;
        }
        let bytes = entry.as_bytes();
        let x = bytes[0];
        let y = bytes[1];
        let path = &entry[3..];
        if is_protected_config_path(path) {
            dirty_config.push(path.to_string());
        } else {
            dirty_other.push(path.to_string());
        }
        // Renames/copies in porcelain -z emit an additional NUL-terminated original path.
        if matches!(x, b'R' | b'C') || matches!(y, b'R' | b'C') {
            if let Some(orig) = parts.next() {
                if !orig.is_empty() {
                    if is_protected_config_path(orig) {
                        dirty_config.push(orig.to_string());
                    } else {
                        dirty_other.push(orig.to_string());
                    }
                }
            }
        }
    }
    dirty_config.sort();
    dirty_config.dedup();
    dirty_other.sort();
    dirty_other.dedup();
    Ok((dirty_config, dirty_other))
}

/// Safely fast-forward an externally managed live worktree in place for live hot-reload sync.
///
/// Permits tracked modifications strictly under `config/` as long as the incoming commit range
/// does not touch those paths. Refuses dirty files outside `config/`, unfinished merges, and
/// diverged histories without clobbering local edits.
pub fn fast_forward_live_worktree(
    worktree: &Path,
    repo_url: &str,
    branch: &str,
    layout: &Layout,
) -> anyhow::Result<GitSyncResult> {
    let repo_url = repo_url.trim();
    let branch = branch.trim();
    validate_repo_url(repo_url)?;
    validate_branch_name(branch)?;

    if !worktree.join(".git").exists() {
        bail!("git worktree not initialized at {}", worktree.display());
    }
    if run_git(Some(worktree), &["rev-parse", "--verify", "MERGE_HEAD"])?.status == 0 {
        bail!("refusing to fast-forward live worktree during an unfinished merge");
    }

    prepare_layout(worktree, layout, false)?;
    let (dirty_config, dirty_other) = inspect_tracked_dirty_paths(worktree, layout)?;
    if !dirty_other.is_empty() {
        bail!(
            "refusing to fast-forward dirty live worktree outside config/: {}",
            dirty_other.join(", ")
        );
    }

    let prev_commit = rev_parse_head(worktree)
        .with_context(|| format!("failed to resolve HEAD in {}", worktree.display()))?;

    run_git_checked_with_timeout(
        Some(worktree),
        &["fetch", "--no-tags", "--", repo_url, branch],
        GIT_FETCH_TIMEOUT,
    )?;

    let target_commit = run_git_checked(Some(worktree), &["rev-parse", "FETCH_HEAD"])?
        .trim()
        .to_string();
    validate_commit_sha(&target_commit)?;

    if prev_commit == target_commit {
        return Ok(GitSyncResult {
            ok: true,
            commit: prev_commit.clone(),
            previous_commit: Some(prev_commit),
            branch: branch.to_string(),
            changed_files: Vec::new(),
            merge_results: Vec::new(),
            has_conflicts: false,
            message: "already up to date".to_string(),
        });
    }

    let ff_check = run_git(
        Some(worktree),
        &["merge-base", "--is-ancestor", &prev_commit, "FETCH_HEAD"],
    )?;
    if ff_check.status != 0 {
        let detail = ff_check.stderr.trim();
        if detail.is_empty() {
            bail!(
                "cannot fast-forward {branch}: local HEAD {} has diverged from remote {}",
                short_sha(&prev_commit),
                short_sha(&target_commit)
            );
        } else {
            bail!(
                "cannot fast-forward {branch}: local HEAD {} is not an ancestor of {}: {detail}",
                short_sha(&prev_commit),
                short_sha(&target_commit)
            );
        }
    }

    let diff_raw = run_git_checked(
        Some(worktree),
        &[
            "diff",
            "--no-renames",
            "--name-only",
            "-z",
            &prev_commit,
            "FETCH_HEAD",
            "--",
        ],
    )?;
    let changed_files: Vec<String> = diff_raw
        .split('\0')
        .filter(|s| !s.is_empty() && !layout.is_external(s))
        .map(str::to_string)
        .collect();

    if !dirty_config.is_empty() {
        let dirty_set: HashSet<&str> = dirty_config.iter().map(String::as_str).collect();
        let conflicts: Vec<&str> = changed_files
            .iter()
            .map(String::as_str)
            .filter(|path| dirty_set.contains(path))
            .collect();
        if !conflicts.is_empty() {
            bail!(
                "refusing to fast-forward because incoming changes conflict with locally modified config path(s): {}",
                conflicts.join(", ")
            );
        }
    }

    // `git merge --ff-only` overwrites gitignored files by default; reject any
    // incoming file addition that collides with an existing local untracked or
    // ignored path (e.g. ignored `config/` overrides or local data).
    let additions = run_git_checked(
        Some(worktree),
        &[
            "diff",
            "--no-renames",
            "--name-only",
            "--diff-filter=A",
            "-z",
            &prev_commit,
            "FETCH_HEAD",
            "--",
        ],
    )?;
    for path in additions
        .split('\0')
        .filter(|p| !p.is_empty() && !layout.is_external(p))
    {
        if worktree.join(path).symlink_metadata().is_ok() {
            bail!(
                "refusing to fast-forward because incoming addition would overwrite existing local path: {path}"
            );
        }
    }

    run_git_checked(Some(worktree), &["merge", "--ff-only", "FETCH_HEAD"])?;
    let final_commit = rev_parse_head(worktree).unwrap_or(target_commit);
    let message = format!(
        "fast-forwarded {branch} {} -> {} ({} file(s) changed)",
        short_sha(&prev_commit),
        short_sha(&final_commit),
        changed_files.len()
    );

    Ok(GitSyncResult {
        ok: true,
        commit: final_commit,
        previous_commit: Some(prev_commit),
        branch: branch.to_string(),
        changed_files,
        merge_results: Vec::new(),
        has_conflicts: false,
        message,
    })
}

fn is_valid_seed_repo(seed: &Path) -> bool {
    seed.join(".git").exists() && rev_parse_head(seed).is_some()
}

fn is_dir_empty(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .map(|mut entries| entries.next().is_none())
        .unwrap_or(false)
}

fn clear_directory_contents(dir: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)?;
        if is_dir_link(&meta) {
            remove_dir_link(&path)?;
        } else if meta.is_dir() {
            std::fs::remove_dir_all(&path)?;
        } else {
            std::fs::remove_file(&path)?;
        }
    }
    Ok(())
}

/// Clean up a partial clone on failure/timeout. Preserves the target directory
/// inode when `existed_before` is true so an active `WorkspaceLock` remains valid.
fn cleanup_partial_clone(worktree_dir: &Path, existed_before: bool) {
    if existed_before {
        let _ = clear_directory_contents(worktree_dir);
    } else {
        let _ = std::fs::remove_dir_all(worktree_dir);
    }
}

/// Clone (if missing) or fetch+reset `worktree_dir` to `origin/<branch>`,
/// then apply all enabled PR test-merges cleanly (auto-aborting conflicts).
pub fn sync_instance(
    worktree_dir: &Path,
    repo_url: &str,
    branch: &str,
    test_merges: &[TestMerge],
    known_previous_commit: Option<&str>,
) -> anyhow::Result<GitSyncResult> {
    sync_worktree(
        worktree_dir,
        repo_url,
        branch,
        test_merges,
        known_previous_commit,
        false,
        None,
        &Layout::default(),
    )
}

pub(super) fn sync_worktree(
    worktree_dir: &Path,
    repo_url: &str,
    branch: &str,
    test_merges: &[TestMerge],
    known_previous_commit: Option<&str>,
    isolated: bool,
    seed_worktree: Option<&Path>,
    layout: &Layout,
) -> anyhow::Result<GitSyncResult> {
    sync_worktree_with_timeouts(
        worktree_dir,
        repo_url,
        branch,
        test_merges,
        known_previous_commit,
        isolated,
        seed_worktree,
        layout,
        GIT_CLONE_TIMEOUT,
        GIT_FETCH_TIMEOUT,
    )
}

#[allow(clippy::too_many_arguments)]
fn sync_worktree_with_timeouts(
    worktree_dir: &Path,
    repo_url: &str,
    branch: &str,
    test_merges: &[TestMerge],
    known_previous_commit: Option<&str>,
    isolated: bool,
    seed_worktree: Option<&Path>,
    layout: &Layout,
    clone_timeout: Duration,
    fetch_timeout: Duration,
) -> anyhow::Result<GitSyncResult> {
    let repo_url = repo_url.trim();
    let branch = branch.trim();
    validate_repo_url(repo_url)?;
    validate_branch_name(branch)?;

    let has_git = worktree_dir.join(".git").exists();
    // Self-heal an isolated Studio candidate left half-cloned (no valid HEAD) by a
    // previous crash or kill, keeping the candidate directory inode intact for locks.
    let broken_isolated_clone = isolated && has_git && rev_parse_head(worktree_dir).is_none();
    if broken_isolated_clone {
        clear_directory_contents(worktree_dir)
            .with_context(|| format!("clean incomplete candidate dir {}", worktree_dir.display()))?;
    }

    let before_commit: Option<String>;
    if !has_git || broken_isolated_clone {
        let existed_before = worktree_dir.exists();
        let was_empty_before = !existed_before || is_dir_empty(worktree_dir);
        if !existed_before {
            if let Some(parent) = worktree_dir.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("create parent dir {}", parent.display()))?;
            }
        }
        let dir_str = worktree_dir.to_string_lossy().into_owned();
        let valid_seed = seed_worktree
            .filter(|seed| *seed != worktree_dir && is_valid_seed_repo(seed));

        let clone_res = (|| -> anyhow::Result<()> {
            let mut seeded = false;
            if let Some(seed) = valid_seed {
                let seed_canon = seed.canonicalize().unwrap_or_else(|_| seed.to_path_buf());
                let seed_str = seed_canon.to_string_lossy().into_owned();
                // Copy objects locally with `--no-hardlinks --no-checkout` (zero
                // alternates fragility, works with detached HEAD / any branch), then
                // repoint `origin` and fetch only the tiny delta over the network.
                match run_git_checked_with_timeout(
                    None,
                    &[
                        "clone",
                        "--no-hardlinks",
                        "--no-checkout",
                        "--",
                        &seed_str,
                        &dir_str,
                    ],
                    clone_timeout,
                ) {
                    Ok(_) => seeded = true,
                    Err(_) if was_empty_before => {
                        cleanup_partial_clone(worktree_dir, existed_before);
                        if !existed_before {
                            if let Some(parent) = worktree_dir.parent() {
                                let _ = std::fs::create_dir_all(parent);
                            }
                        }
                    }
                    Err(e) => return Err(e),
                }
            }

            if seeded {
                run_git_checked(
                    Some(worktree_dir),
                    &["remote", "set-url", "origin", "--", repo_url],
                )?;
                run_git_checked_with_timeout(
                    Some(worktree_dir),
                    &["fetch", "--no-tags", "origin", "--", branch],
                    fetch_timeout,
                )?;
                run_git_checked(
                    Some(worktree_dir),
                    &[
                        "checkout",
                        "--no-overwrite-ignore",
                        "-B",
                        branch,
                        "FETCH_HEAD",
                    ],
                )?;
            } else {
                run_git_checked_with_timeout(
                    None,
                    &[
                        "clone",
                        "--no-hardlinks",
                        "--branch",
                        branch,
                        "--",
                        repo_url,
                        &dir_str,
                    ],
                    clone_timeout,
                )?;
            }
            Ok(())
        })();

        let clone_res = clone_res.and_then(|()| {
            if isolated { Ok(()) } else { prepare_layout(worktree_dir, layout, true) }
        });
        if let Err(err) = clone_res {
            if was_empty_before {
                cleanup_partial_clone(worktree_dir, existed_before);
            }
            return Err(err);
        }
        before_commit = known_previous_commit.map(str::to_string);
    } else {
        if !isolated {
            prepare_layout(worktree_dir, layout, false)?;
        }
        require_clean(worktree_dir, layout)?;
        before_commit = rev_parse_head(worktree_dir)
            .or_else(|| known_previous_commit.map(str::to_string));

        // Keep origin URL synchronized if user updated repo_url in config.
        let current_origin = run_git_checked(Some(worktree_dir), &["remote", "get-url", "origin"])
            .ok()
            .map(|s| s.trim().to_string());
        match current_origin.as_deref() {
            None => {
                run_git_checked(Some(worktree_dir), &["remote", "add", "origin", "--", repo_url])?;
            }
            Some(existing) if existing != repo_url => {
                run_git_checked(
                    Some(worktree_dir),
                    &["remote", "set-url", "origin", "--", repo_url],
                )?;
            }
            _ => {}
        }

        run_git_checked_with_timeout(
            Some(worktree_dir),
            &["fetch", "--no-tags", "origin", "--", branch],
            fetch_timeout,
        )?;
        if let Some(before) = &before_commit {
            let target = run_git_checked(Some(worktree_dir), &["rev-parse", "FETCH_HEAD"])?;
            check_checkout(worktree_dir, before, target.trim(), isolated, layout)?;
        }
        run_git_checked(
            Some(worktree_dir),
            &["checkout", "--no-overwrite-ignore", "-B", branch, "FETCH_HEAD"],
        )?;
    }

    let mut merge_results = Vec::with_capacity(test_merges.len());
    let mut has_conflicts = false;

    for tm in test_merges {
        if !tm.enabled {
            merge_results.push(TestMergeResult {
                pr_number: tm.pr_number,
                title: tm.title.clone(),
                enabled: false,
                status: "disabled".to_string(),
                commit_sha: tm.commit_sha.clone(),
                message: "disabled".to_string(),
            });
            continue;
        }
        if tm.pr_number == 0 {
            merge_results.push(TestMergeResult {
                pr_number: 0,
                title: tm.title.clone(),
                enabled: true,
                status: "error".to_string(),
                commit_sha: None,
                message: "invalid PR number 0".to_string(),
            });
            continue;
        }
        let pr_ref = format!("refs/pull/{}/head", tm.pr_number);
        let fetch_out = run_git_with_timeout(
            Some(worktree_dir),
            &["fetch", "--no-tags", "origin", &pr_ref],
            fetch_timeout,
        )?;
        if fetch_out.status != 0 {
            let msg = if !fetch_out.stderr.trim().is_empty() {
                fetch_out.stderr.trim().to_string()
            } else {
                format!("failed to fetch {pr_ref}")
            };
            merge_results.push(TestMergeResult {
                pr_number: tm.pr_number,
                title: tm.title.clone(),
                enabled: true,
                status: "error".to_string(),
                commit_sha: None,
                message: msg,
            });
            continue;
        }
        let pr_sha = run_git_checked(Some(worktree_dir), &["rev-parse", "FETCH_HEAD"])
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let commit_msg = format!("DMRun Studio test-merge PR #{}", tm.pr_number);
        if let (Some(base), Some(target)) = (rev_parse_head(worktree_dir), &pr_sha) {
            check_checkout(worktree_dir, &base, target, isolated, layout)?;
        }
        // Generated merge commits represent fixed inputs. Using wall time
        // here would generate a new revision at every poll and re-arm idle
        // worlds even when neither the branch nor any PR changed.
        let dates = run_git_checked(Some(worktree_dir),
            &["show", "--no-patch", "--format=%ct", "HEAD", "FETCH_HEAD"])?;
        let newest = dates.lines().map(str::parse::<u64>).collect::<Result<Vec<_>, _>>()?
            .into_iter().max().context("missing merge parent date")?;
        let date = format!("@{newest} +0000");
        let merge_out = run_dated_git(
            Some(worktree_dir),
            &[
                "-c",
                "user.name=DMRun Studio",
                "-c",
                "user.email=studio@dmrun.local",
                "merge",
                "--no-edit",
                "--no-ff",
                "-m",
                &commit_msg,
                "FETCH_HEAD",
            ],
            Some(&date),
        )?;

        if merge_out.status == 0 {
            merge_results.push(TestMergeResult {
                pr_number: tm.pr_number,
                title: tm.title.clone(),
                enabled: true,
                status: "merged".to_string(),
                commit_sha: pr_sha,
                message: "merged cleanly".to_string(),
            });
        } else {
            // Abort conflict immediately so repo stays completely clean!
            let abort_out = run_git(Some(worktree_dir), &["merge", "--abort"])?;
            if abort_out.status != 0 {
                let _ = run_git(Some(worktree_dir), &["reset", "--merge"]);
            }
            let combined = format!("{}\n{}", merge_out.stdout.trim(), merge_out.stderr.trim());
            let is_conflict = combined.contains("CONFLICT")
                || combined.contains("Automatic merge failed")
                || combined.contains("fix conflicts");
            if is_conflict {
                has_conflicts = true;
            }
            let detail = combined.trim().lines().take(6).collect::<Vec<_>>().join(" | ");
            merge_results.push(TestMergeResult {
                pr_number: tm.pr_number,
                title: tm.title.clone(),
                enabled: true,
                status: if is_conflict {
                    "conflict".to_string()
                } else {
                    "error".to_string()
                },
                commit_sha: pr_sha,
                message: if detail.is_empty() {
                    "merge failed and was aborted".to_string()
                } else {
                    detail
                },
            });
        }
    }

    let final_commit = rev_parse_head(worktree_dir).unwrap_or_default();
    let changed_files = match before_commit.as_deref() {
        Some(prev) if !final_commit.is_empty() => diff_name_only(worktree_dir, prev, &final_commit),
        _ => Vec::new(),
    };
    let merged_count = merge_results
        .iter()
        .filter(|r| r.status == "merged")
        .count();
    let conflict_count = merge_results
        .iter()
        .filter(|r| r.status == "conflict")
        .count();
    let message = if conflict_count > 0 {
        format!(
            "synced {branch} @ {} ({merged_count} PR merged, {conflict_count} conflict aborted)",
            short_sha(&final_commit)
        )
    } else if merged_count > 0 {
        format!(
            "synced {branch} @ {} ({merged_count} PR merged)",
            short_sha(&final_commit)
        )
    } else {
        format!("synced {branch} @ {}", short_sha(&final_commit))
    };

    Ok(GitSyncResult {
        ok: true,
        commit: final_commit,
        previous_commit: before_commit,
        branch: branch.to_string(),
        changed_files,
        merge_results,
        has_conflicts,
        message,
    })
}

fn tracked_status(dir: &Path, layout: &Layout) -> anyhow::Result<String> {
    let mut args = vec!["status".to_string(), "--porcelain".into(), "--untracked-files=no".into(), "--".into()];
    args.extend(layout.pathspec());
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    run_git_checked(Some(dir), &args)
}

fn require_clean(dir: &Path, layout: &Layout) -> anyhow::Result<()> {
    let status = tracked_status(dir, layout)?;
    if !status.trim().is_empty() || run_git(Some(dir), &["rev-parse", "--verify", "MERGE_HEAD"])?.status == 0 {
        bail!("refusing to replace a modified checkout or unfinished merge");
    }
    Ok(())
}

/// Prepare a prior commit from the active object database, including revisions
/// no longer present on the configured remote. The running tree is untouched.
pub(super) fn stage_rollback(live: &Path, dir: &Path, target: &str) -> anyhow::Result<GitRollbackResult> {
    validate_commit_sha(target)?;
    let base = rev_parse_head(live).context("missing live git revision")?;
    let target = run_git_checked(Some(live), &["rev-parse", "--verify", &format!("{target}^{{commit}}")])?;
    let target = target.trim();
    validate_commit_sha(target)?;
    let source = live.canonicalize()?;
    let source = source.to_str().context("invalid working directory")?;
    if !dir.join(".git").exists() {
        let existed = dir.exists();
        let empty = !existed || is_dir_empty(dir);
        if let Err(err) = run_git_checked_with_timeout(
            None,
            &[
                "clone",
                "--no-hardlinks",
                "--",
                source,
                dir.to_str().context("invalid candidate path")?,
            ],
            GIT_CLONE_TIMEOUT,
        ) {
            if empty {
                cleanup_partial_clone(dir, existed);
            }
            return Err(err);
        }
    }
    run_git_checked_with_timeout(
        Some(dir),
        &["fetch", "--no-tags", "--", source, target],
        GIT_FETCH_TIMEOUT,
    )?;
    let mut result = rollback_worktree(dir, target, true, &Layout::default())?;
    result.changed_files = diff_name_only(live, &base, target);
    result.previous_commit = Some(base);
    result.message = format!("rollback staged @ {}", short_sha(target));
    Ok(result)
}

/// Initial deploy only. Clone the exact prepared checkout into a new
/// directory or an empty directory. Git refuses a non-empty destination.
pub(super) fn install_first(live: &Path, staged: &Path, target: &str, origin: &str, layout: &Layout) -> anyhow::Result<()> {
    validate_repo_url(origin)?;
    validate_commit_sha(target)?;
    require_clean(staged, &Layout::default())?;
    anyhow::ensure!(rev_parse_head(staged).as_deref() == Some(target), "staged checkout changed");
    let source = staged.to_str().context("invalid candidate path")?;
    let dir = live.to_str().context("invalid live path")?;
    run_git_checked_with_timeout(
        None,
        &["clone", "--no-hardlinks", "--", source, dir],
        GIT_CLONE_TIMEOUT,
    )?;
    run_git_checked(Some(live), &["remote", "set-url", "origin", "--", origin])?;
    prepare_layout(live, layout, true)?;
    check_switch(live, target, target, layout)
}

/// Import a fixed object into the active object database without changing its
/// index, refs or files. Only the process exit monitor may switch a live tree.
pub(super) fn prepare_switch(live: &Path, staged: &Path, target: &str, layout: &Layout) -> anyhow::Result<String> {
    validate_commit_sha(target)?;
    require_clean(live, layout)?;
    require_clean(staged, &Layout::default())?;
    let base = rev_parse_head(live).context("missing live git revision")?;
    if rev_parse_head(staged).as_deref() != Some(target) {
        bail!("staged checkout changed since sync");
    }
    if base != target {
        let source = staged.canonicalize()?;
        let source = source.to_str().context("invalid candidate path")?;
        run_git_checked_with_timeout(
            Some(live),
            &[
                "fetch",
                "--no-tags",
                "--no-recurse-submodules",
                "--no-write-fetch-head",
                "--",
                source,
                target,
            ],
            GIT_FETCH_TIMEOUT,
        )?;
        check_switch(live, &base, target, layout)?;
    }
    Ok(base)
}

pub(super) fn storage_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let file = name.rsplit('/').next().unwrap_or_default();
    if file == "preferences.json" || file.starts_with("preferences.json.") {
        return true;
    }
    name.contains(".sav.") || [".sav", ".dmrun-sidecar", ".sqlite", ".sqlite3", ".db", ".db3",
        "-wal", "-shm", "-journal"].iter().any(|ext| name.ends_with(ext))
}

pub(super) fn storage_component(name: &str) -> bool {
    matches!(name.to_ascii_lowercase().as_str(), "data" | "saves" | "savefiles" | ".env")
}

pub(super) fn check_switch(live: &Path, base: &str, target: &str, layout: &Layout) -> anyhow::Result<()> {
    check_checkout(live, base, target, false, layout)
}

// A never-booted candidate can discard tracked inputs rejected by the
// live storage guard, so a corrected upstream revision can be retried.
// Dirty files, ignored additions and untracked collisions remain protected.
fn check_checkout(live: &Path, base: &str, target: &str, isolated: bool, layout: &Layout) -> anyhow::Result<()> {
    validate_commit_sha(base)?;
    validate_commit_sha(target)?;
    require_clean(live, layout)?;
    if rev_parse_head(live).as_deref() != Some(base) {
        bail!("live checkout changed after candidate preparation");
    }
    if base == target { return Ok(()); }
    let paths = run_git_checked(Some(live), &["diff", "--no-renames", "--name-only", "-z", base, target, "--"])?;
    // Sparse patterns keep Git out of external storage, so upstream files there are never written.
    for name in paths.split('\0').filter(|name| !name.is_empty() && !layout.is_external(name)) {
        if name.contains('\u{fffd}') || (!isolated && (storage_file(name) || name.split('/').any(storage_component)))
        {
            bail!("candidate touches runtime data; use an offline data migration");
        }
    }
    let additions = run_git_checked(Some(live), &["diff", "--no-renames", "--name-only",
        "--diff-filter=A", "-z", base, target, "--"])?;
    for path in additions.split('\0').filter(|name| !name.is_empty() && !layout.is_external(name)) {
        if live.join(path).symlink_metadata().is_ok() {
            bail!("candidate would overwrite an untracked or ignored path");
        }
    }
    Ok(())
}

/// Only call while no world runs from `live`: it restores files the world rewrites.
pub(super) fn switch(live: &Path, base: &str, target: &str, layout: &Layout) -> anyhow::Result<()> {
    check_switch(live, base, target, layout)?;
    prepare_layout(live, layout, false)?;
    if base != target {
        run_git_checked(Some(live), &["checkout", "--no-overwrite-ignore", "--detach", target])?;
    }
    if rev_parse_head(live).as_deref() != Some(target) {
        bail!("activation did not select the staged commit");
    }
    require_clean(live, layout)
}

const EXTERNAL_LINKS_JOURNAL: &str = "dmrun-external-links.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SavedExternalLink {
    path: String,
    target: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ExternalLinksJournal {
    links: Vec<SavedExternalLink>,
}

/// True when `meta` (from `symlink_metadata`) represents a directory symlink or Windows NTFS junction.
#[cfg(windows)]
pub(super) fn is_dir_link(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::{FileTypeExt, MetadataExt};
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0010;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    if meta.file_type().is_symlink_dir() {
        return true;
    }
    let attrs = meta.file_attributes();
    (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0 && (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0
}

#[cfg(not(windows))]
pub(super) fn is_dir_link(meta: &std::fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// True when `meta` (from `symlink_metadata`) is any symlink or Windows directory reparse point/junction.
pub(super) fn is_any_link(meta: &std::fs::Metadata) -> bool {
    meta.file_type().is_symlink() || is_dir_link(meta)
}

#[cfg(unix)]
pub(super) fn remove_dir_link(path: &Path) -> std::io::Result<()> {
    std::fs::remove_file(path)
}

#[cfg(windows)]
pub(super) fn remove_dir_link(path: &Path) -> std::io::Result<()> {
    std::fs::remove_dir(path)
}

#[cfg(unix)]
fn create_dir_link(target: &Path, link: &Path) -> anyhow::Result<()> {
    std::os::unix::fs::symlink(target, link)
        .with_context(|| format!("link {} to {}", link.display(), target.display()))
}

#[cfg(windows)]
fn create_dir_link(target: &Path, link: &Path) -> anyhow::Result<()> {
    use std::os::windows::process::CommandExt;
    const ERROR_PRIVILEGE_NOT_HELD: i32 = 1314;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let clean_target = crate::strip_windows_verbatim_prefix(
        target.canonicalize().unwrap_or_else(|_| target.to_path_buf()),
    );
    let clean_link = PathBuf::from(link.to_string_lossy().replace('/', "\\"));
    match std::os::windows::fs::symlink_dir(&clean_target, &clean_link) {
        Ok(()) => Ok(()),
        Err(err) if err.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD) => {
            let link_str = clean_link
                .to_str()
                .context("non-UTF8 junction link path on Windows")?
                .replace('/', "\\");
            let target_str = clean_target
                .to_str()
                .context("non-UTF8 junction target path on Windows")?
                .replace('/', "\\");
            anyhow::ensure!(
                !link_str.contains(['"', '%'])
                    && !target_str.contains(['"', '%'])
                    && !link_str.chars().any(char::is_control)
                    && !target_str.chars().any(char::is_control),
                "cannot create NTFS junction fallback with unsafe path characters"
            );
            let mut cmd = Command::new("cmd.exe");
            cmd.args(["/D", "/Q", "/V:OFF", "/C"])
                .raw_arg(format!(r#"mklink /J "{link_str}" "{target_str}""#))
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let out = cmd.output().context("spawn cmd.exe mklink /J fallback")?;
            if !out.status.success() {
                bail!(
                    "mklink /J fallback failed (exit {:?}): {}",
                    out.status.code(),
                    String::from_utf8_lossy(&out.stderr).trim()
                );
            }
            let meta = std::fs::symlink_metadata(&clean_link)
                .with_context(|| format!("verify junction at {}", clean_link.display()))?;
            anyhow::ensure!(
                is_dir_link(&meta),
                "mklink /J did not produce a directory junction at {}",
                clean_link.display()
            );
            let actual = crate::strip_windows_verbatim_prefix(std::fs::read_link(&clean_link)?);
            anyhow::ensure!(
                same_link_target(&actual, &clean_target),
                "junction target mismatch at {}: got {}, expected {}",
                clean_link.display(),
                actual.display(),
                clean_target.display()
            );
            Ok(())
        }
        Err(err) => Err(err)
            .with_context(|| format!("link {} to {}", clean_link.display(), clean_target.display())),
    }
}

fn same_link_target(actual: &Path, expected: &Path) -> bool {
    let a_clean = crate::strip_windows_verbatim_prefix(actual.to_path_buf());
    let e_clean = crate::strip_windows_verbatim_prefix(expected.to_path_buf());
    let a = a_clean
        .canonicalize()
        .map(crate::strip_windows_verbatim_prefix)
        .unwrap_or(a_clean);
    let e = e_clean
        .canonicalize()
        .map(crate::strip_windows_verbatim_prefix)
        .unwrap_or(e_clean);
    #[cfg(windows)]
    {
        a.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .eq_ignore_ascii_case(e.to_string_lossy().trim_end_matches(['\\', '/']))
    }
    #[cfg(not(windows))]
    {
        a == e
    }
}

fn git_dir_path(live: &Path) -> anyhow::Result<PathBuf> {
    if let Ok(out) = run_git_checked(Some(live), &["rev-parse", "--git-dir"]) {
        let trimmed = out.trim();
        if !trimmed.is_empty() {
            let p = Path::new(trimmed);
            return Ok(if p.is_absolute() {
                p.to_path_buf()
            } else {
                live.join(p)
            });
        }
    }
    Ok(live.join(".git"))
}

fn journal_file_path(live: &Path) -> anyhow::Result<PathBuf> {
    Ok(git_dir_path(live)?.join(EXTERNAL_LINKS_JOURNAL))
}

fn verify_safe_parent_dirs(live: &Path, rel_path: &str) -> anyhow::Result<()> {
    let canon_live = crate::strip_windows_verbatim_prefix(
        live.canonicalize().context("resolve live checkout directory")?,
    );
    let parts: Vec<&str> = rel_path.split('/').filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        bail!("empty checkout relative path");
    }
    let mut cursor = canon_live.clone();
    for comp in &parts[..parts.len() - 1] {
        if *comp == "." || *comp == ".." || comp.eq_ignore_ascii_case(".git") {
            bail!("invalid path component '{comp}' in '{rel_path}'");
        }
        cursor.push(comp);
        match std::fs::symlink_metadata(&cursor) {
            Ok(meta) => {
                if is_any_link(&meta) {
                    bail!(
                        "refusing to traverse symlink parent '{}' for external storage path '{rel_path}'",
                        cursor.display()
                    );
                }
                if !meta.is_dir() {
                    bail!(
                        "parent component '{}' for external storage path '{rel_path}' is not a directory",
                        cursor.display()
                    );
                }
                let canon_cursor = crate::strip_windows_verbatim_prefix(cursor.canonicalize()?);
                if !canon_cursor.starts_with(&canon_live) {
                    bail!(
                        "parent component '{}' escapes live checkout for '{rel_path}'",
                        cursor.display()
                    );
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
            Err(err) => return Err(err.into()),
        }
    }
    Ok(())
}

fn ensure_safe_parent_dirs(live: &Path, rel_path: &str) -> anyhow::Result<()> {
    verify_safe_parent_dirs(live, rel_path)?;
    let at = live.join(rel_path);
    if let Some(parent) = at.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("create parent directory for '{rel_path}'"))?;
    }
    verify_safe_parent_dirs(live, rel_path)
}

fn replay_external_links_journal(live: &Path) -> anyhow::Result<()> {
    let jpath = journal_file_path(live)?;
    if !jpath.is_file() {
        return Ok(());
    }
    let raw = std::fs::read_to_string(&jpath)
        .with_context(|| format!("read external links recovery journal {}", jpath.display()))?;
    let journal: ExternalLinksJournal = serde_json::from_str(&raw)
        .with_context(|| format!("parse external links recovery journal {}", jpath.display()))?;
    restore_links(live, &journal.links)?;
    std::fs::remove_file(&jpath)
        .with_context(|| format!("remove replayed recovery journal {}", jpath.display()))?;
    Ok(())
}

fn extract_sparse_excluded_paths(list_output: &str) -> Vec<String> {
    list_output
        .lines()
        .map(str::trim)
        .filter_map(|line| line.strip_prefix("!/"))
        .map(|s| s.trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// `fresh` allows removing tracked files at an external path in a checkout Studio just cloned.
pub(super) fn prepare_layout(live: &Path, layout: &Layout, fresh: bool) -> anyhow::Result<()> {
    // 1. Recover any operator-provided links detached before an interrupted sparse-checkout.
    replay_external_links_journal(live)?;

    // 2. Establish or cleanly disable sparse-checkout BEFORE restoring runtime-generated files.
    let sparse =
        run_git(Some(live), &["config", "--bool", "core.sparseCheckout"])?.stdout.trim() == "true";
    if layout.external.is_empty() {
        if sparse {
            let current = run_git_checked(Some(live), &["sparse-checkout", "list"])?;
            for excluded in extract_sparse_excluded_paths(&current) {
                if let Ok(meta) = live.join(&excluded).symlink_metadata() {
                    if is_any_link(&meta) {
                        bail!(
                            "cannot disable sparse-checkout while external link '{excluded}' still exists; remove or redeclare it first"
                        );
                    }
                }
            }
            run_git_checked(Some(live), &["sparse-checkout", "disable"])?;
            let _ = run_git(
                Some(live),
                &["config", "--unset", "sparse.expectFilesOutsideOfPatterns"],
            );
        }
    } else {
        for (path, _) in &layout.external {
            verify_safe_parent_dirs(live, path)?;
        }
        let mut patterns = vec!["/*".to_string()];
        patterns.extend(layout.external.iter().map(|(p, _)| format!("!/{p}/")));
        let current = if sparse {
            run_git_checked(Some(live), &["sparse-checkout", "list"])?
        } else {
            String::new()
        };
        if current.lines().map(str::trim).ne(patterns.iter().map(String::as_str)) {
            if sparse {
                for prev_excl in extract_sparse_excluded_paths(&current) {
                    if !layout.is_external(&prev_excl) {
                        if let Ok(meta) = live.join(&prev_excl).symlink_metadata() {
                            if is_any_link(&meta) {
                                bail!(
                                    "cannot drop '{prev_excl}' from external_storage while external link still exists; remove or redeclare it first"
                                );
                            }
                        }
                    }
                }
            }

            let mut moved = Vec::new();
            for (path, _) in &layout.external {
                let at = live.join(path);
                match at.symlink_metadata() {
                    Ok(meta) if is_dir_link(&meta) => {
                        let target = crate::strip_windows_verbatim_prefix(std::fs::read_link(&at)?);
                        moved.push(SavedExternalLink {
                            path: path.clone(),
                            target: target.to_string_lossy().into_owned(),
                        });
                    }
                    Ok(meta) if meta.is_dir() && !fresh => {
                        bail!("external storage path {path} is a directory inside the checkout; replace it with a link");
                    }
                    Ok(_) if !fresh => {
                        bail!("external storage path {path} exists and is not a link");
                    }
                    _ => {}
                }
            }

            let jpath = journal_file_path(live)?;
            if !moved.is_empty() {
                let journal_bytes = serde_json::to_vec_pretty(&ExternalLinksJournal {
                    links: moved.clone(),
                })
                .context("serialize external links recovery journal")?;
                dmrun_core::persistence::replace(&jpath, &journal_bytes)
                    .with_context(|| format!("persist recovery journal {}", jpath.display()))?;
                for entry in &moved {
                    remove_dir_link(&live.join(&entry.path))
                        .with_context(|| format!("detach external link '{}'", entry.path))?;
                }
            }

            // Git would otherwise read tracked names through the links and clear their skip-worktree bits.
            let set = (|| -> anyhow::Result<()> {
                run_git_checked(
                    Some(live),
                    &["config", "sparse.expectFilesOutsideOfPatterns", "true"],
                )?;
                let mut args = vec!["sparse-checkout", "set", "--no-cone"];
                args.extend(patterns.iter().map(String::as_str));
                run_git_checked(Some(live), &args)?;
                Ok(())
            })();

            let restore_res = restore_links(live, &moved);
            if restore_res.is_ok() && !moved.is_empty() && jpath.is_file() {
                std::fs::remove_file(&jpath)
                    .with_context(|| format!("remove completed recovery journal {}", jpath.display()))?;
            }
            if let Err(restore_err) = restore_res {
                if let Err(set_err) = set {
                    bail!(
                        "sparse-checkout failed ({set_err:#}) and restoring external links also failed ({restore_err:#}); recovery journal kept at {}",
                        jpath.display()
                    );
                }
                return Err(restore_err);
            }
            set?;
        }
        for (path, target) in &layout.external {
            link_external(live, path, target)?;
        }
    }

    // 3. Restore declared runtime-generated files after sparse-checkout is active.
    restore_generated(live, layout)?;
    Ok(())
}

fn restore_links(live: &Path, moved: &[SavedExternalLink]) -> anyhow::Result<()> {
    for entry in moved {
        ensure_safe_parent_dirs(live, &entry.path)?;
        let at = live.join(&entry.path);
        match at.symlink_metadata() {
            Ok(meta) if is_dir_link(&meta) => {
                let actual = crate::strip_windows_verbatim_prefix(std::fs::read_link(&at)?);
                anyhow::ensure!(
                    same_link_target(&actual, Path::new(&entry.target)),
                    "external link '{}' points to '{}' instead of expected '{}'",
                    entry.path,
                    actual.display(),
                    entry.target
                );
            }
            Ok(_) => {
                bail!(
                    "cannot restore external link '{}' because a non-link path now exists there",
                    entry.path
                );
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                create_dir_link(Path::new(&entry.target), &at)
                    .with_context(|| format!("restore external link '{}'", entry.path))?;
            }
            Err(err) => return Err(err.into()),
        }
    }
    Ok(())
}

fn link_external(live: &Path, path: &str, target: &str) -> anyhow::Result<()> {
    verify_safe_parent_dirs(live, path)?;
    if target.is_empty() {
        return Ok(());
    }
    let at = live.join(path);
    match at.symlink_metadata() {
        Ok(meta) if is_dir_link(&meta) => {
            let actual = crate::strip_windows_verbatim_prefix(std::fs::read_link(&at)?);
            anyhow::ensure!(
                same_link_target(&actual, Path::new(target)),
                "external storage path {path} links somewhere other than {target}"
            );
        }
        Ok(_) => bail!("external storage path {path} exists and is not a link to {target}"),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            anyhow::ensure!(
                Path::new(target).is_dir(),
                "external storage target {target} is not a directory"
            );
            ensure_safe_parent_dirs(live, path)?;
            create_dir_link(Path::new(target), &at)
                .with_context(|| format!("link {path} to {target}"))?;
        }
        Err(err) => return Err(err.into()),
    }
    Ok(())
}

fn restore_generated(live: &Path, layout: &Layout) -> anyhow::Result<()> {
    if layout.generated.is_empty() {
        return Ok(());
    }
    let specs: Vec<String> = layout
        .generated
        .iter()
        .map(|p| format!(":(literal){p}"))
        .collect();
    let mut changed: Vec<String> = Vec::new();
    for batch in chunk_pathspecs(&specs) {
        let mut args = vec!["diff", "--no-renames", "--name-only", "-z", "HEAD", "--"];
        args.extend(batch.iter().map(String::as_str));
        let out = run_git_checked(Some(live), &args)?;
        for p in out.split('\0').filter(|p| !p.is_empty()) {
            changed.push(format!(":(literal){p}"));
        }
    }
    changed.sort();
    changed.dedup();
    for batch in chunk_pathspecs(&changed) {
        let mut restore = vec!["checkout", "HEAD", "--"];
        restore.extend(batch.iter().map(String::as_str));
        run_git_checked(Some(live), &restore)?;
    }
    Ok(())
}

/// Roll back an instance worktree to `target_commit`.
pub fn rollback_instance(
    worktree_dir: &Path,
    target_commit: &str,
    layout: &Layout,
) -> anyhow::Result<GitRollbackResult> {
    rollback_worktree(worktree_dir, target_commit, false, layout)
}

fn rollback_worktree(
    worktree_dir: &Path,
    target_commit: &str,
    isolated: bool,
    layout: &Layout,
) -> anyhow::Result<GitRollbackResult> {
    if !worktree_dir.join(".git").exists() {
        bail!(
            "git worktree not initialized at {}",
            worktree_dir.display()
        );
    }
    let target_commit = target_commit.trim();
    validate_commit_sha(target_commit)?;

    if !isolated {
        prepare_layout(worktree_dir, layout, false)?;
    }
    require_clean(worktree_dir, layout)?;
    let before_commit = rev_parse_head(worktree_dir);
    let verify_arg = format!("{target_commit}^{{commit}}");
    let resolved = run_git_checked(Some(worktree_dir), &["rev-parse", "--verify", &verify_arg])?
        .trim()
        .to_string();

    if let Some(before) = &before_commit { check_checkout(worktree_dir, before, &resolved, isolated, layout)?; }
    run_git_checked(Some(worktree_dir), &["checkout", "--no-overwrite-ignore", "--detach", &resolved])?;
    let changed_files = match before_commit.as_deref() {
        Some(prev) => diff_name_only(worktree_dir, prev, &resolved),
        None => Vec::new(),
    };
    Ok(GitRollbackResult {
        ok: true,
        commit: resolved.clone(),
        previous_commit: before_commit,
        changed_files,
        message: format!("rolled back to {}", short_sha(&resolved)),
    })
}

fn short_sha(sha: &str) -> &str {
    if sha.len() > 8 {
        &sha[..8]
    } else {
        sha
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn git_in(dir: &Path, args: &[&str]) -> String {
        let mut cmd = Command::new("git");
        cmd.args([
            "-c",
            "user.name=Test Author",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "init.defaultBranch=master",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0");
        let out = cmd.output().expect("spawn git");
        assert!(
            out.status.success(),
            "git {:?} failed: stdout={} stderr={}",
            args,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[cfg(unix)]
    #[test]
    fn external_storage_stays_out_of_git_and_generated_files_never_block_a_switch() {
        let tmp = tempfile::tempdir().unwrap();
        let (bare, seed, live, cand) = (tmp.path().join("origin.git"), tmp.path().join("seed"),
            tmp.path().join("live"), tmp.path().join("cand"));
        let (config, data) = (tmp.path().join("shared-config"), tmp.path().join("shared-data"));
        for dir in [&bare, &seed, &config, &data] {
            fs::create_dir_all(dir).unwrap();
        }
        git_in(&bare, &["init", "--bare"]);
        git_in(&seed, &["init"]);
        fs::create_dir_all(seed.join("config")).unwrap();
        fs::create_dir_all(seed.join("icons/map")).unwrap();
        fs::write(seed.join("config/game.txt"), "REPO DEFAULT\n").unwrap();
        fs::write(seed.join("icons/map/a.dmi"), "tracked icon\n").unwrap();
        fs::write(seed.join("game.dm"), "// v1\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v1"]);
        let url = format!("file://{}", bare.display());
        git_in(&seed, &["remote", "add", "origin", &url]);
        git_in(&seed, &["push", "origin", "master"]);
        fs::write(config.join("game.txt"), "SERVER VALUE\n").unwrap();
        fs::create_dir_all(data.join("player_saves")).unwrap();
        fs::write(data.join("player_saves/preferences.json"), "{}").unwrap();
        let layout = Layout {
            external: vec![("config".into(), config.to_string_lossy().into()), ("data".into(), data.to_string_lossy().into())],
            generated: vec!["icons/map".into()],
        };

        // A fresh direct sync clones, excludes the tracked config directory and links both stores.
        let c1 = sync_worktree(&live, &url, "master", &[], None, false, None, &layout).unwrap().commit;
        assert_eq!(fs::read_link(live.join("config")).unwrap(), config);
        assert_eq!(fs::read_link(live.join("data")).unwrap(), data);
        assert_eq!(git_in(&live, &["ls-files", "-t", "config"]), "S config/game.txt");
        assert_eq!(fs::read_to_string(config.join("game.txt")).unwrap(), "SERVER VALUE\n");

        // The world rewrites a tracked icon at init. Only the declared layout ignores it.
        fs::write(live.join("icons/map/a.dmi"), "rewritten at runtime\n").unwrap();
        assert!(!inspect_repo_status(&live, &layout).dirty);
        assert!(inspect_repo_status(&live, &Layout::default()).dirty);

        // Upstream edits and adds files under config and data, which Git must never write through the links.
        fs::write(seed.join("config/game.txt"), "NEW DEFAULT\n").unwrap();
        fs::write(seed.join("config/added.txt"), "new\n").unwrap();
        fs::create_dir_all(seed.join("data")).unwrap();
        fs::write(seed.join("data/seed.json"), "{}").unwrap();
        fs::write(seed.join("game.dm"), "// v2\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v2"]);
        git_in(&seed, &["push", "origin", "master"]);
        let c2 = sync_worktree(&cand, &url, "master", &[], None, true, Some(&live), &layout).unwrap().commit;
        assert_eq!(prepare_switch(&live, &cand, &c2, &layout).unwrap(), c1);
        assert!(prepare_switch(&live, &cand, &c2, &Layout::default()).is_err());
        switch(&live, &c1, &c2, &layout).unwrap();
        assert_eq!(fs::read_to_string(live.join("game.dm")).unwrap(), "// v2\n");
        assert_eq!(fs::read_to_string(live.join("icons/map/a.dmi")).unwrap(), "tracked icon\n");
        assert_eq!(fs::read_to_string(config.join("game.txt")).unwrap(), "SERVER VALUE\n");
        assert!(!config.join("added.txt").exists() && !data.join("seed.json").exists());
        assert!(!inspect_repo_status(&live, &layout).dirty);

        // A rollback also restores rewritten files, and a link moved elsewhere stops the switch.
        fs::write(live.join("icons/map/a.dmi"), "rewritten again\n").unwrap();
        rollback_instance(&live, &c1, &layout).unwrap();
        assert_eq!(fs::read_to_string(live.join("game.dm")).unwrap(), "// v1\n");
        fs::remove_file(live.join("data")).unwrap();
        std::os::unix::fs::symlink(tmp.path(), live.join("data")).unwrap();
        let err = switch(&live, &c1, &c2, &layout).unwrap_err();
        assert!(err.to_string().contains("links somewhere other"), "{err:#}");
    }

    #[cfg(unix)]
    #[test]
    fn existing_checkout_adopts_an_operator_link_but_never_a_real_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, shared) = (tmp.path().join("repo"), tmp.path().join("shared"));
        fs::create_dir_all(repo.join("config")).unwrap();
        fs::create_dir_all(&shared).unwrap();
        git_in(&repo, &["init"]);
        fs::write(repo.join("config/game.txt"), "REPO DEFAULT\n").unwrap();
        git_in(&repo, &["add", "."]);
        git_in(&repo, &["commit", "-m", "v1"]);
        let layout = Layout { external: vec![("config".into(), String::new())], generated: Vec::new() };
        let err = prepare_layout(&repo, &layout, false).unwrap_err();
        assert!(err.to_string().contains("is a directory inside the checkout"), "{err:#}");
        assert_eq!(fs::read_to_string(repo.join("config/game.txt")).unwrap(), "REPO DEFAULT\n");

        fs::write(shared.join("game.txt"), "REPO DEFAULT\n").unwrap();
        fs::remove_dir_all(repo.join("config")).unwrap();
        std::os::unix::fs::symlink(&shared, repo.join("config")).unwrap();
        prepare_layout(&repo, &layout, false).unwrap();
        assert_eq!(fs::read_link(repo.join("config")).unwrap(), shared);
        assert_eq!(fs::read_to_string(shared.join("game.txt")).unwrap(), "REPO DEFAULT\n");
        assert!(!inspect_repo_status(&repo, &layout).dirty);
        assert_eq!(git_in(&repo, &["ls-files", "-t", "config"]), "S config/game.txt");
        prepare_layout(&repo, &layout, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn journal_recovers_operator_links_after_crash_and_sparse_disables_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, shared) = (tmp.path().join("repo"), tmp.path().join("shared"));
        fs::create_dir_all(repo.join("a/b")).unwrap();
        fs::create_dir_all(&shared).unwrap();
        git_in(&repo, &["init"]);
        fs::write(repo.join("a/b/file.txt"), "tracked\n").unwrap();
        fs::write(repo.join("game.dm"), "// v1\n").unwrap();
        git_in(&repo, &["add", "."]);
        git_in(&repo, &["commit", "-m", "v1"]);

        fs::remove_dir_all(repo.join("a/b")).unwrap();
        std::os::unix::fs::symlink(&shared, repo.join("a/b")).unwrap();
        let layout = Layout {
            external: vec![("a/b".into(), String::new())],
            generated: Vec::new(),
        };
        prepare_layout(&repo, &layout, false).unwrap();
        assert_eq!(fs::read_link(repo.join("a/b")).unwrap(), shared);
        assert!(!journal_file_path(&repo).unwrap().exists());

        // Simulate SIGKILL mid-sparse-checkout: journal exists on disk, link AND its parent dir are gone.
        let journal = ExternalLinksJournal {
            links: vec![SavedExternalLink {
                path: "a/b".into(),
                target: shared.to_string_lossy().into_owned(),
            }],
        };
        fs::remove_dir_all(repo.join("a")).unwrap();
        dmrun_core::persistence::replace(
            &journal_file_path(&repo).unwrap(),
            &serde_json::to_vec_pretty(&journal).unwrap(),
        )
        .unwrap();
        prepare_layout(&repo, &layout, false).unwrap();
        assert_eq!(fs::read_link(repo.join("a/b")).unwrap(), shared);
        assert!(!journal_file_path(&repo).unwrap().exists());

        // Disabling external storage while stale symlink still exists must refuse.
        let err = prepare_layout(&repo, &Layout::default(), false).unwrap_err();
        assert!(err.to_string().contains("cannot disable sparse-checkout"), "{err:#}");

        // Once the stale symlink is removed, sparse-checkout disables cleanly.
        remove_dir_link(&repo.join("a/b")).unwrap();
        prepare_layout(&repo, &Layout::default(), false).unwrap();
        assert_ne!(
            run_git(Some(&repo), &["config", "--bool", "core.sparseCheckout"])
                .unwrap()
                .stdout
                .trim(),
            "true"
        );
        assert_eq!(fs::read_to_string(repo.join("a/b/file.txt")).unwrap(), "tracked\n");
    }

    #[cfg(unix)]
    #[test]
    fn prepare_layout_rejects_symlink_parent_escape() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, outside, target) = (
            tmp.path().join("repo"),
            tmp.path().join("outside"),
            tmp.path().join("target"),
        );
        for d in [&repo, &outside, &target] {
            fs::create_dir_all(d).unwrap();
        }
        git_in(&repo, &["init"]);
        fs::write(repo.join("game.dm"), "// v1\n").unwrap();
        git_in(&repo, &["add", "."]);
        git_in(&repo, &["commit", "-m", "v1"]);

        // Plant a symlink parent `a -> outside` inside checkout.
        std::os::unix::fs::symlink(&outside, repo.join("a")).unwrap();
        let layout = Layout {
            external: vec![("a/b".into(), target.to_string_lossy().into_owned())],
            generated: Vec::new(),
        };
        let err = prepare_layout(&repo, &layout, false).unwrap_err();
        assert!(err.to_string().contains("symlink parent"), "{err:#}");
        assert!(!outside.join("b").exists());
    }

    #[cfg(unix)]
    #[test]
    fn fast_forward_live_worktree_respects_external_storage_and_runtime_generated() {
        let tmp = tempfile::tempdir().unwrap();
        let (bare, seed, live, shared_cfg) = (
            tmp.path().join("origin.git"),
            tmp.path().join("seed"),
            tmp.path().join("live"),
            tmp.path().join("shared-cfg"),
        );
        for d in [&bare, &seed, &shared_cfg] {
            fs::create_dir_all(d).unwrap();
        }
        git_in(&bare, &["init", "--bare"]);
        git_in(&seed, &["init"]);
        fs::create_dir_all(seed.join("config")).unwrap();
        fs::create_dir_all(seed.join("icons")).unwrap();
        fs::write(seed.join("config/game.txt"), "DEFAULT\n").unwrap();
        fs::write(seed.join("icons/gen.dmi"), "v1-icon\n").unwrap();
        fs::write(seed.join("code.dm"), "// v1\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v1"]);
        let url = format!("file://{}", bare.display());
        git_in(&seed, &["remote", "add", "origin", &url]);
        git_in(&seed, &["push", "origin", "master"]);
        fs::write(shared_cfg.join("game.txt"), "PROD\n").unwrap();

        let layout = Layout {
            external: vec![("config".into(), shared_cfg.to_string_lossy().into_owned())],
            generated: vec!["icons/gen.dmi".into()],
        };
        sync_worktree(&live, &url, "master", &[], None, false, None, &layout).unwrap();
        // World rewrites runtime-generated icon at runtime.
        fs::write(live.join("icons/gen.dmi"), "runtime-modified\n").unwrap();

        // Upstream modifies config/game.txt, icons/gen.dmi, and code.dm.
        fs::write(seed.join("config/game.txt"), "UPSTREAM_V2\n").unwrap();
        fs::write(seed.join("icons/gen.dmi"), "v2-icon\n").unwrap();
        fs::write(seed.join("code.dm"), "// v2\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v2"]);
        let c2 = git_in(&seed, &["rev-parse", "HEAD"]);
        git_in(&seed, &["push", "origin", "master"]);

        let ff = fast_forward_live_worktree(&live, &url, "master", &layout).unwrap();
        assert_eq!(ff.commit, c2);
        assert_eq!(fs::read_to_string(live.join("code.dm")).unwrap(), "// v2\n");
        assert_eq!(fs::read_to_string(live.join("icons/gen.dmi")).unwrap(), "v2-icon\n");
        assert_eq!(fs::read_to_string(shared_cfg.join("game.txt")).unwrap(), "PROD\n");
    }

    #[test]
    fn restore_generated_chunks_large_pathspec_lists() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        fs::create_dir_all(repo.join("gen")).unwrap();
        git_in(&repo, &["init"]);
        let mut generated = Vec::new();
        for i in 0..125 {
            let rel = format!("gen/file_{i:03}.txt");
            fs::write(repo.join(&rel), format!("orig-{i}\n")).unwrap();
            generated.push(rel);
        }
        git_in(&repo, &["add", "."]);
        git_in(&repo, &["commit", "-m", "init"]);
        for (i, rel) in generated.iter().enumerate() {
            fs::write(repo.join(rel), format!("dirty-{i}\n")).unwrap();
        }
        let layout = Layout {
            external: Vec::new(),
            generated: generated.clone(),
        };
        restore_generated(&repo, &layout).unwrap();
        for (i, rel) in generated.iter().enumerate() {
            assert_eq!(fs::read_to_string(repo.join(rel)).unwrap(), format!("orig-{i}\n"));
        }
    }

    #[test]
    fn manual_rollback_cannot_remove_persistent_files() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path();
        git_in(repo, &["init"]);
        git_in(repo, &["commit", "--allow-empty", "-m", "initial"]);
        for name in ["character.SAV", "game.SQLITE3", "test.db-wal", "slot.dmrun-sidecar"] {
            let before = git_in(repo, &["rev-parse", "HEAD"]);
            fs::write(repo.join(name), b"progress").unwrap();
            git_in(repo, &["add", "-f", "--", name]);
            git_in(repo, &["commit", "-m", "synthetic tracked storage"]);
            let current = git_in(repo, &["rev-parse", "HEAD"]);
            let error = rollback_instance(repo, &before, &Layout::default()).unwrap_err();
            assert!(error.to_string().contains("runtime data"), "{error:#}");
            assert_eq!(fs::read(repo.join(name)).unwrap(), b"progress");
            assert_eq!(git_in(repo, &["rev-parse", "HEAD"]), current);
        }
    }

    #[test]
    fn rejects_flag_injection_in_url_branch_and_commit() {
        assert!(validate_repo_url("--upload-pack=evil").is_err());
        assert!(validate_repo_url("").is_err());
        assert!(validate_branch_name("--force").is_err());
        assert!(validate_branch_name("a..b").is_err());
        assert!(validate_branch_name("feat;rm -rf /").is_err());
        assert!(validate_branch_name("feat rm").is_err());
        assert!(validate_branch_name("release/2026-12").is_ok());
        assert!(validate_branch_name("master").is_ok());
        assert!(validate_commit_sha("--hard").is_err());
        assert!(validate_commit_sha("abc").is_err());
        assert!(validate_commit_sha("deadbeef").is_ok());
    }

    #[test]
    fn clone_sync_pr_test_merge_success_conflict_abort_and_rollback() {
        let tmp = tempfile::tempdir().unwrap();
        let bare = tmp.path().join("origin.git");
        let seed = tmp.path().join("seed");
        let worktree = tmp.path().join("instance-repo");
        fs::create_dir_all(&bare).unwrap();
        fs::create_dir_all(&seed).unwrap();

        // 1. Initialize bare upstream repo.
        git_in(&bare, &["init", "--bare"]);

        // 2. Seed initial commit on master.
        git_in(&seed, &["init"]);
        fs::write(seed.join("tgstation.dme"), "// base world\n").unwrap();
        fs::write(seed.join("shared.txt"), "line1=base\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "initial commit"]);
        let c1 = git_in(&seed, &["rev-parse", "HEAD"]);
        let bare_url = format!("file://{}", bare.display());
        git_in(&seed, &["remote", "add", "origin", &bare_url]);
        git_in(&seed, &["push", "origin", "master"]);

        // 3. Create PR #42 (clean additive feature) -> push to refs/pull/42/head.
        git_in(&seed, &["checkout", "-b", "pr-42", &c1]);
        fs::write(seed.join("feature_pr42.dm"), "// PR 42 feature\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "PR 42 clean feature"]);
        let pr42_sha = git_in(&seed, &["rev-parse", "HEAD"]);
        git_in(&seed, &["push", "origin", "HEAD:refs/pull/42/head"]);

        // 4. Create PR #99 (conflicting change on shared.txt) -> push to refs/pull/99/head.
        git_in(&seed, &["checkout", "-b", "pr-99", &c1]);
        fs::write(seed.join("shared.txt"), "line1=pr99_conflict\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "PR 99 conflicting edit"]);
        git_in(&seed, &["push", "origin", "HEAD:refs/pull/99/head"]);

        // 5. Advance master with a second commit editing shared.txt so PR #99 conflicts!
        git_in(&seed, &["checkout", "master"]);
        fs::write(seed.join("shared.txt"), "line1=master_v2\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "master v2"]);
        let c2 = git_in(&seed, &["rev-parse", "HEAD"]);
        git_in(&seed, &["push", "origin", "master"]);

        // A. Initial clone + sync with NO test-merges -> lands on c2.
        let res1 = sync_instance(&worktree, &bare_url, "master", &[], None).unwrap();
        assert!(res1.ok);
        assert_eq!(res1.commit, c2);
        assert!(!res1.has_conflicts);
        // Test merges in this temporary clone must not invoke the user's signing agent.
        git_in(&worktree, &["config", "--local", "commit.gpgSign", "false"]);

        // Place an untracked runtime config file to ensure sync/rollback never wipes it.
        fs::create_dir_all(worktree.join("config")).unwrap();
        fs::write(worktree.join("config/motd.txt"), "Welcome!\n").unwrap();

        // B. Sync with PR #42 (clean) AND PR #99 (conflict) enabled!
        let tms = vec![
            TestMerge {
                pr_number: 42,
                title: "Clean PR".into(),
                enabled: true,
                commit_sha: None,
                last_status: "pending".into(),
                last_message: String::new(),
            },
            TestMerge {
                pr_number: 99,
                title: "Conflicting PR".into(),
                enabled: true,
                commit_sha: None,
                last_status: "pending".into(),
                last_message: String::new(),
            },
        ];
        let res2 =
            sync_instance(&worktree, &bare_url, "master", &tms, Some(&res1.commit)).unwrap();
        assert!(res2.ok);
        assert!(res2.has_conflicts);
        assert_eq!(res2.previous_commit.as_deref(), Some(c2.as_str()));
        assert_eq!(res2.merge_results.len(), 2);
        assert_eq!(res2.merge_results[0].status, "merged");
        assert_eq!(
            res2.merge_results[0].commit_sha.as_deref(),
            Some(pr42_sha.as_str())
        );
        assert_eq!(res2.merge_results[1].status, "conflict");
        // Feature file from PR #42 exists, repo is completely clean (conflict aborted!),
        // and untracked config/motd.txt is preserved!
        assert!(worktree.join("feature_pr42.dm").is_file());
        assert_eq!(
            fs::read_to_string(worktree.join("shared.txt")).unwrap(),
            "line1=master_v2\n"
        );
        assert_eq!(
            fs::read_to_string(worktree.join("config/motd.txt")).unwrap(),
            "Welcome!\n"
        );
        let status = inspect_repo_status(&worktree, &Layout::default());
        assert!(status.initialized);
        assert!(!status.dirty, "repo must be clean after conflict auto-abort");

        // C. Roll back to c1!
        let rb = rollback_instance(&worktree, &c1, &Layout::default()).unwrap();
        assert!(rb.ok);
        assert_eq!(rb.commit, c1);
        assert_eq!(
            fs::read_to_string(worktree.join("shared.txt")).unwrap(),
            "line1=base\n"
        );
        assert!(!worktree.join("feature_pr42.dm").exists());
        assert_eq!(
            fs::read_to_string(worktree.join("config/motd.txt")).unwrap(),
            "Welcome!\n"
        );
    }

    #[test]
    fn fast_forward_live_worktree_preserves_config_and_guards_dirty_or_diverged() {
        let tmp = tempfile::tempdir().unwrap();
        let bare = tmp.path().join("origin.git");
        let seed = tmp.path().join("seed");
        let live = tmp.path().join("live");
        fs::create_dir_all(&bare).unwrap();
        fs::create_dir_all(&seed).unwrap();

        git_in(&bare, &["init", "--bare"]);
        git_in(&seed, &["init"]);
        fs::create_dir_all(seed.join("config")).unwrap();
        fs::create_dir_all(seed.join("code")).unwrap();
        fs::write(seed.join("config/config.txt"), "SERVERNAME Default\n").unwrap();
        fs::write(seed.join("code/game.dm"), "// v1\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v1"]);
        let c1 = git_in(&seed, &["rev-parse", "HEAD"]);
        let bare_url = format!("file://{}", bare.display());
        git_in(&seed, &["remote", "add", "origin", &bare_url]);
        git_in(&seed, &["push", "origin", "master"]);

        // Uninitialized worktree fails cleanly.
        let uninit = tmp.path().join("not-a-repo");
        fs::create_dir_all(&uninit).unwrap();
        assert!(fast_forward_live_worktree(&uninit, &bare_url, "master", &Layout::default()).is_err());

        // Clone live worktree at c1 and make a local production config edit.
        git_in(
            tmp.path(),
            &["clone", &bare_url, live.to_str().unwrap()],
        );
        fs::write(live.join("config/config.txt"), "SERVERNAME ProdLive\n").unwrap();

        // Already up to date when remote matches HEAD.
        let up_to_date =
            fast_forward_live_worktree(&live, &bare_url, "master", &Layout::default()).unwrap();
        assert!(up_to_date.ok);
        assert_eq!(up_to_date.commit, c1);
        assert_eq!(up_to_date.previous_commit.as_deref(), Some(c1.as_str()));
        assert!(up_to_date.changed_files.is_empty());
        assert_eq!(up_to_date.message, "already up to date");

        // Push c2 touching code/game.dm -> fast-forwards cleanly and keeps config/config.txt!
        fs::write(seed.join("code/game.dm"), "// v2\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v2"]);
        let c2 = git_in(&seed, &["rev-parse", "HEAD"]);
        git_in(&seed, &["push", "origin", "master"]);

        let ff =
            fast_forward_live_worktree(&live, &bare_url, "master", &Layout::default()).unwrap();
        assert!(ff.ok);
        assert_eq!(ff.commit, c2);
        assert_eq!(ff.previous_commit.as_deref(), Some(c1.as_str()));
        assert_eq!(ff.changed_files, vec!["code/game.dm".to_string()]);
        assert_eq!(fs::read_to_string(live.join("code/game.dm")).unwrap(), "// v2\n");
        assert_eq!(
            fs::read_to_string(live.join("config/config.txt")).unwrap(),
            "SERVERNAME ProdLive\n"
        );

        // Dirty file outside config/ refuses cleanly with exact dirty path list.
        fs::write(live.join("code/game.dm"), "// local hotfix\n").unwrap();
        let err =
            fast_forward_live_worktree(&live, &bare_url, "master", &Layout::default()).unwrap_err();
        assert!(err.to_string().contains("code/game.dm"), "{err:#}");
        assert_eq!(
            fs::read_to_string(live.join("code/game.dm")).unwrap(),
            "// local hotfix\n"
        );
        git_in(&live, &["checkout", "--", "code/game.dm"]);

        // Upstream edit conflicting with locally modified config/config.txt refuses cleanly.
        fs::write(seed.join("config/config.txt"), "SERVERNAME UpstreamV3\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v3 config"]);
        git_in(&seed, &["push", "origin", "master"]);
        let err =
            fast_forward_live_worktree(&live, &bare_url, "master", &Layout::default()).unwrap_err();
        assert!(err.to_string().contains("config/config.txt"), "{err:#}");
        assert_eq!(git_in(&live, &["rev-parse", "HEAD"]), c2);
        assert_eq!(
            fs::read_to_string(live.join("config/config.txt")).unwrap(),
            "SERVERNAME ProdLive\n"
        );

        // Gitignored local config file cannot be silently overwritten by `git merge --ff-only`
        // if upstream force-adds the same path.
        git_in(&live, &["checkout", "--", "config/config.txt"]);
        fs::write(seed.join(".gitignore"), "config/local_override.txt\n").unwrap();
        git_in(&seed, &["add", ".gitignore"]);
        git_in(&seed, &["commit", "-m", "v4 ignore local override"]);
        let c4 = git_in(&seed, &["rev-parse", "HEAD"]);
        git_in(&seed, &["push", "origin", "master"]);
        let ff4 =
            fast_forward_live_worktree(&live, &bare_url, "master", &Layout::default()).unwrap();
        assert_eq!(ff4.commit, c4);

        fs::write(live.join("config/local_override.txt"), "PROD_SECRET=1\n").unwrap();
        fs::write(seed.join("config/local_override.txt"), "TEMPLATE_OVERWRITE\n").unwrap();
        git_in(&seed, &["add", "-f", "config/local_override.txt"]);
        git_in(&seed, &["commit", "-m", "v5 force-add ignored config"]);
        git_in(&seed, &["push", "origin", "master"]);
        let err =
            fast_forward_live_worktree(&live, &bare_url, "master", &Layout::default()).unwrap_err();
        assert!(err.to_string().contains("config/local_override.txt"), "{err:#}");
        assert_eq!(git_in(&live, &["rev-parse", "HEAD"]), c4);
        assert_eq!(
            fs::read_to_string(live.join("config/local_override.txt")).unwrap(),
            "PROD_SECRET=1\n"
        );
        fs::remove_file(live.join("config/local_override.txt")).unwrap();

        // Diverged local commit refuses cleanly.
        fs::write(live.join("code/local_only.dm"), "// local commit\n").unwrap();
        git_in(&live, &["add", "code/local_only.dm"]);
        git_in(&live, &["commit", "-m", "local diverge"]);
        let diverged_head = git_in(&live, &["rev-parse", "HEAD"]);
        let err =
            fast_forward_live_worktree(&live, &bare_url, "master", &Layout::default()).unwrap_err();
        assert!(
            err.to_string().contains("diverged") || err.to_string().contains("ancestor"),
            "{err:#}"
        );
        assert_eq!(git_in(&live, &["rev-parse", "HEAD"]), diverged_head);
    }

    #[test]
    fn seeded_candidate_clone_reuses_live_objects_without_alternates_and_fetches_delta() {
        let tmp = tempfile::tempdir().unwrap();
        let bare = tmp.path().join("origin.git");
        let seed = tmp.path().join("seed");
        let live = tmp.path().join("live");
        let cand = tmp.path().join("cand");
        fs::create_dir_all(&bare).unwrap();
        fs::create_dir_all(&seed).unwrap();
        fs::create_dir_all(&cand).unwrap();

        git_in(&bare, &["init", "--bare"]);
        git_in(&seed, &["init"]);
        fs::write(seed.join("game.dm"), "// v1\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v1"]);
        let c1 = git_in(&seed, &["rev-parse", "HEAD"]);
        let bare_url = format!("file://{}", bare.display());
        git_in(&seed, &["remote", "add", "origin", &bare_url]);
        git_in(&seed, &["push", "origin", "master"]);

        // Clone live at c1, then advance to detached HEAD at c2 (matching Studio's switch())
        // and leave a local dirty file to verify seeding tolerates dirty live trees.
        git_in(tmp.path(), &["clone", &bare_url, live.to_str().unwrap()]);
        fs::write(seed.join("game.dm"), "// v2\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v2"]);
        let c2 = git_in(&seed, &["rev-parse", "HEAD"]);
        git_in(&seed, &["push", "origin", "master"]);
        git_in(&live, &["fetch", "--no-tags", "origin", &c2]);
        git_in(&live, &["checkout", "--detach", &c2]);
        fs::write(live.join("game.dm"), "// dirty local edit\n").unwrap();

        // Push a new upstream commit c3 that only exists in origin.
        fs::write(seed.join("game.dm"), "// v3\n").unwrap();
        fs::write(seed.join("delta.dm"), "// delta\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v3"]);
        let c3 = git_in(&seed, &["rev-parse", "HEAD"]);
        git_in(&seed, &["push", "origin", "master"]);

        #[cfg(unix)]
        let cand_ino_before = {
            use std::os::unix::fs::MetadataExt;
            fs::metadata(&cand).unwrap().ino()
        };

        let res = sync_worktree(&cand, &bare_url, "master", &[], Some(&c2), true, Some(&live), &Layout::default())
            .unwrap();
        assert!(res.ok);
        assert_eq!(res.commit, c3);
        assert_eq!(res.previous_commit.as_deref(), Some(c2.as_str()));
        assert_eq!(
            git_in(&cand, &["remote", "get-url", "origin"]),
            bare_url,
            "seeded clone must repoint origin to upstream repo_url"
        );
        assert_eq!(git_in(&cand, &["rev-parse", "--abbrev-ref", "HEAD"]), "master");
        assert_eq!(fs::read_to_string(cand.join("game.dm")).unwrap(), "// v3\n");
        assert!(cand.join("delta.dm").is_file());
        assert!(
            !cand.join(".git/objects/info/alternates").exists(),
            "seeded clone must not rely on fragile objects/info/alternates"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(
                fs::metadata(&cand).unwrap().ino(),
                cand_ino_before,
                "candidate directory inode must stay intact for active workspace locks"
            );
        }

        // Removing the live seed repository completely must leave the candidate 100% self-contained.
        fs::remove_dir_all(&live).unwrap();
        git_in(&cand, &["fsck", "--full"]);
        assert_eq!(git_in(&cand, &["cat-file", "-t", &c1]), "commit");
        assert_eq!(git_in(&cand, &["cat-file", "-t", &c2]), "commit");
        assert_eq!(git_in(&cand, &["cat-file", "-t", &c3]), "commit");
    }

    #[test]
    fn clone_and_fetch_enforce_timeouts_and_cleanup_partial_candidate() {
        use std::net::TcpListener;
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };

        // Raw TCP tarpit speaking `git://` bypasses any HTTP_PROXY/HTTPS_PROXY env vars.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let tarpit = thread::spawn(move || {
            let mut held = Vec::new();
            while !stop_bg.load(Ordering::Relaxed) {
                if let Ok((stream, _)) = listener.accept() {
                    held.push(stream);
                }
                thread::sleep(Duration::from_millis(10));
            }
            drop(held);
        });
        let tarpit_url = format!("git://127.0.0.1:{port}/hung-repo.git");

        let tmp = tempfile::tempdir().unwrap();
        let bare = tmp.path().join("origin.git");
        let seed = tmp.path().join("seed");
        let live = tmp.path().join("live");
        fs::create_dir_all(&bare).unwrap();
        fs::create_dir_all(&seed).unwrap();
        git_in(&bare, &["init", "--bare"]);
        git_in(&seed, &["init"]);
        fs::write(seed.join("game.dm"), "// base\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v1"]);
        let c1 = git_in(&seed, &["rev-parse", "HEAD"]);
        let bare_url = format!("file://{}", bare.display());
        git_in(&seed, &["remote", "add", "origin", &bare_url]);
        git_in(&seed, &["push", "origin", "master"]);
        git_in(tmp.path(), &["clone", &bare_url, live.to_str().unwrap()]);

        let short_timeout = Duration::from_millis(250);

        // 1. Direct clone into a non-existent dir times out quickly and removes any partial dir.
        let fresh_cand = tmp.path().join("fresh-cand");
        let start = Instant::now();
        let err = sync_worktree_with_timeouts(
            &fresh_cand,
            &tarpit_url,
            "master",
            &[],
            None,
            true,
            None,
            &Layout::default(),
            short_timeout,
            short_timeout,
        )
        .unwrap_err();
        assert!(err.to_string().contains("timed out"), "{err:#}");
        assert!(start.elapsed() < Duration::from_secs(10));
        assert!(
            !fresh_cand.exists(),
            "partial directory created during timed-out clone must be removed"
        );

        // 2. Seeded clone into a pre-existing empty candidate dir populates `.git` locally
        //    then times out on network `fetch`; cleanup must empty the dir while keeping its inode.
        let seeded_cand = tmp.path().join("seeded-cand");
        fs::create_dir_all(&seeded_cand).unwrap();
        #[cfg(unix)]
        let seeded_ino = {
            use std::os::unix::fs::MetadataExt;
            fs::metadata(&seeded_cand).unwrap().ino()
        };
        let err = sync_worktree_with_timeouts(
            &seeded_cand,
            &tarpit_url,
            "master",
            &[],
            None,
            true,
            Some(&live),
            &Layout::default(),
            Duration::from_secs(10),
            short_timeout,
        )
        .unwrap_err();
        assert!(err.to_string().contains("timed out"), "{err:#}");
        assert!(seeded_cand.is_dir());
        assert!(
            is_dir_empty(&seeded_cand),
            "pre-existing candidate dir must be emptied after fetch timeout"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(fs::metadata(&seeded_cand).unwrap().ino(), seeded_ino);
        }

        // 3. Existing initialized repo enforces `fetch_timeout` without deleting the repo.
        let existing = tmp.path().join("existing-cand");
        sync_worktree(&existing, &bare_url, "master", &[], None, true, Some(&live), &Layout::default()).unwrap();
        let err = sync_worktree_with_timeouts(
            &existing,
            &tarpit_url,
            "master",
            &[],
            Some(&c1),
            true,
            Some(&live),
            &Layout::default(),
            Duration::from_secs(10),
            short_timeout,
        )
        .unwrap_err();
        assert!(err.to_string().contains("timed out"), "{err:#}");
        assert_eq!(rev_parse_head(&existing).as_deref(), Some(c1.as_str()));

        stop.store(true, Ordering::Relaxed);
        let _ = tarpit.join();
    }

    #[test]
    fn failed_clone_cleans_partial_dir_and_self_heals_broken_isolated_candidate() {
        let tmp = tempfile::tempdir().unwrap();
        let bare = tmp.path().join("origin.git");
        let seed = tmp.path().join("seed");
        let live = tmp.path().join("live");
        let cand = tmp.path().join("cand");
        fs::create_dir_all(&bare).unwrap();
        fs::create_dir_all(&seed).unwrap();
        fs::create_dir_all(&cand).unwrap();

        git_in(&bare, &["init", "--bare"]);
        git_in(&seed, &["init"]);
        fs::write(seed.join("game.dm"), "// base\n").unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-m", "v1"]);
        let c1 = git_in(&seed, &["rev-parse", "HEAD"]);
        let bare_url = format!("file://{}", bare.display());
        git_in(&seed, &["remote", "add", "origin", &bare_url]);
        git_in(&seed, &["push", "origin", "master"]);
        git_in(tmp.path(), &["clone", &bare_url, live.to_str().unwrap()]);

        // A seeded clone targeting a missing branch fails during fetch and cleans `.git`
        // so the next retry succeeds cleanly.
        let err = sync_worktree(
            &cand,
            &bare_url,
            "nonexistent-branch",
            &[],
            None,
            true,
            Some(&live),
            &Layout::default(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("failed"), "{err:#}");
        assert!(cand.is_dir());
        assert!(
            is_dir_empty(&cand),
            "partial seeded clone must be wiped on fetch failure"
        );

        let retry = sync_worktree(&cand, &bare_url, "master", &[], None, true, Some(&live), &Layout::default()).unwrap();
        assert_eq!(retry.commit, c1);

        // Simulate a half-cloned isolated candidate left behind by a hard crash (`.git` exists
        // without a valid HEAD commit) and verify Studio self-heals on the next sync.
        let broken = tmp.path().join("broken-cand");
        fs::create_dir_all(broken.join(".git/objects")).unwrap();
        fs::write(broken.join(".git/HEAD"), "ref: refs/heads/master\n").unwrap();
        fs::write(broken.join("stale.tmp"), "partial").unwrap();

        let healed =
            sync_worktree(&broken, &bare_url, "master", &[], None, true, Some(&live), &Layout::default()).unwrap();
        assert_eq!(healed.commit, c1);
        assert!(!broken.join("stale.tmp").exists());
        assert_eq!(fs::read_to_string(broken.join("game.dm")).unwrap(), "// base\n");
    }
}
