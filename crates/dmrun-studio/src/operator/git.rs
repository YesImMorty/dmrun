//! Safe Git sync, PR test-merge, conflict auto-abort, and commit rollback engine.

use std::collections::HashSet;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context};
use serde::Serialize;

use super::store::TestMerge;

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
pub fn inspect_repo_status(worktree_dir: &Path) -> GitStatusInfo {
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
    let dirty = run_git_checked(
        Some(worktree_dir),
        &["status", "--porcelain", "--untracked-files=no"],
    )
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

/// Paths with tracked modifications, staged or not.
pub(super) fn tracked_changes(worktree: &Path) -> anyhow::Result<Vec<String>> {
    let (mut config, other) = inspect_tracked_dirty_paths(worktree)?;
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

fn inspect_tracked_dirty_paths(worktree: &Path) -> anyhow::Result<(Vec<String>, Vec<String>)> {
    let status_out = run_git_checked(
        Some(worktree),
        &["status", "--porcelain", "--untracked-files=no", "-z"],
    )?;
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

    let (dirty_config, dirty_other) = inspect_tracked_dirty_paths(worktree)?;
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
        .filter(|s| !s.is_empty())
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
    for path in additions.split('\0').filter(|p| !p.is_empty()) {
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
        let ft = entry.file_type()?;
        if ft.is_dir() {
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
) -> anyhow::Result<GitSyncResult> {
    sync_worktree_with_timeouts(
        worktree_dir,
        repo_url,
        branch,
        test_merges,
        known_previous_commit,
        isolated,
        seed_worktree,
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

        if let Err(err) = clone_res {
            if was_empty_before {
                cleanup_partial_clone(worktree_dir, existed_before);
            }
            return Err(err);
        }
        before_commit = known_previous_commit.map(str::to_string);
    } else {
        require_clean(worktree_dir)?;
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
            check_checkout(worktree_dir, before, target.trim(), isolated)?;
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
            check_checkout(worktree_dir, &base, target, isolated)?;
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

fn require_clean(dir: &Path) -> anyhow::Result<()> {
    let status = run_git_checked(Some(dir), &["status", "--porcelain", "--untracked-files=no"])?;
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
    let mut result = rollback_worktree(dir, target, true)?;
    result.changed_files = diff_name_only(live, &base, target);
    result.previous_commit = Some(base);
    result.message = format!("rollback staged @ {}", short_sha(target));
    Ok(result)
}

/// Initial deploy only. Clone the exact prepared checkout into a new
/// directory or an empty directory. Git refuses a non-empty destination.
pub(super) fn install_first(live: &Path, staged: &Path, target: &str, origin: &str) -> anyhow::Result<()> {
    validate_repo_url(origin)?;
    validate_commit_sha(target)?;
    require_clean(staged)?;
    anyhow::ensure!(rev_parse_head(staged).as_deref() == Some(target), "staged checkout changed");
    let source = staged.to_str().context("invalid candidate path")?;
    let dir = live.to_str().context("invalid live path")?;
    run_git_checked_with_timeout(
        None,
        &["clone", "--no-hardlinks", "--", source, dir],
        GIT_CLONE_TIMEOUT,
    )?;
    run_git_checked(Some(live), &["remote", "set-url", "origin", "--", origin])?;
    check_switch(live, target, target)
}

/// Import a fixed object into the active object database without changing its
/// index, refs or files. Only the process exit monitor may switch a live tree.
pub(super) fn prepare_switch(live: &Path, staged: &Path, target: &str) -> anyhow::Result<String> {
    validate_commit_sha(target)?;
    require_clean(live)?;
    require_clean(staged)?;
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
        check_switch(live, &base, target)?;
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

pub(super) fn check_switch(live: &Path, base: &str, target: &str) -> anyhow::Result<()> {
    check_checkout(live, base, target, false)
}

// A never-booted candidate can discard tracked inputs rejected by the
// live storage guard, so a corrected upstream revision can be retried.
// Dirty files, ignored additions and untracked collisions remain protected.
fn check_checkout(live: &Path, base: &str, target: &str, isolated: bool) -> anyhow::Result<()> {
    validate_commit_sha(base)?;
    validate_commit_sha(target)?;
    require_clean(live)?;
    if rev_parse_head(live).as_deref() != Some(base) {
        bail!("live checkout changed after candidate preparation");
    }
    if base == target { return Ok(()); }
    let paths = run_git_checked(Some(live), &["diff", "--no-renames", "--name-only", "-z", base, target, "--"])?;
    for name in paths.split('\0').filter(|name| !name.is_empty()) {
        if name.contains('\u{fffd}') || (!isolated && (storage_file(name) || name.split('/').any(storage_component)))
        {
            bail!("candidate touches runtime data; use an offline data migration");
        }
    }
    let additions = run_git_checked(Some(live), &["diff", "--no-renames", "--name-only",
        "--diff-filter=A", "-z", base, target, "--"])?;
    for path in additions.split('\0').filter(|name| !name.is_empty()) {
        if live.join(path).symlink_metadata().is_ok() {
            bail!("candidate would overwrite an untracked or ignored path");
        }
    }
    Ok(())
}

pub(super) fn switch(live: &Path, base: &str, target: &str) -> anyhow::Result<()> {
    check_switch(live, base, target)?;
    if base != target {
        run_git_checked(Some(live), &["checkout", "--no-overwrite-ignore", "--detach", target])?;
    }
    if rev_parse_head(live).as_deref() != Some(target) {
        bail!("activation did not select the staged commit");
    }
    require_clean(live)
}

/// Roll back an instance worktree to `target_commit`.
pub fn rollback_instance(
    worktree_dir: &Path,
    target_commit: &str,
) -> anyhow::Result<GitRollbackResult> {
    rollback_worktree(worktree_dir, target_commit, false)
}

fn rollback_worktree(
    worktree_dir: &Path,
    target_commit: &str,
    isolated: bool,
) -> anyhow::Result<GitRollbackResult> {
    if !worktree_dir.join(".git").exists() {
        bail!(
            "git worktree not initialized at {}",
            worktree_dir.display()
        );
    }
    let target_commit = target_commit.trim();
    validate_commit_sha(target_commit)?;

    require_clean(worktree_dir)?;
    let before_commit = rev_parse_head(worktree_dir);
    let verify_arg = format!("{target_commit}^{{commit}}");
    let resolved = run_git_checked(Some(worktree_dir), &["rev-parse", "--verify", &verify_arg])?
        .trim()
        .to_string();

    if let Some(before) = &before_commit { check_checkout(worktree_dir, before, &resolved, isolated)?; }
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
            let error = rollback_instance(repo, &before).unwrap_err();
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
        let status = inspect_repo_status(&worktree);
        assert!(status.initialized);
        assert!(!status.dirty, "repo must be clean after conflict auto-abort");

        // C. Roll back to c1!
        let rb = rollback_instance(&worktree, &c1).unwrap();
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
        assert!(fast_forward_live_worktree(&uninit, &bare_url, "master").is_err());

        // Clone live worktree at c1 and make a local production config edit.
        git_in(
            tmp.path(),
            &["clone", &bare_url, live.to_str().unwrap()],
        );
        fs::write(live.join("config/config.txt"), "SERVERNAME ProdLive\n").unwrap();

        // Already up to date when remote matches HEAD.
        let up_to_date = fast_forward_live_worktree(&live, &bare_url, "master").unwrap();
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

        let ff = fast_forward_live_worktree(&live, &bare_url, "master").unwrap();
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
        let err = fast_forward_live_worktree(&live, &bare_url, "master").unwrap_err();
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
        let err = fast_forward_live_worktree(&live, &bare_url, "master").unwrap_err();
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
        let ff4 = fast_forward_live_worktree(&live, &bare_url, "master").unwrap();
        assert_eq!(ff4.commit, c4);

        fs::write(live.join("config/local_override.txt"), "PROD_SECRET=1\n").unwrap();
        fs::write(seed.join("config/local_override.txt"), "TEMPLATE_OVERWRITE\n").unwrap();
        git_in(&seed, &["add", "-f", "config/local_override.txt"]);
        git_in(&seed, &["commit", "-m", "v5 force-add ignored config"]);
        git_in(&seed, &["push", "origin", "master"]);
        let err = fast_forward_live_worktree(&live, &bare_url, "master").unwrap_err();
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
        let err = fast_forward_live_worktree(&live, &bare_url, "master").unwrap_err();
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

        let res = sync_worktree(&cand, &bare_url, "master", &[], Some(&c2), true, Some(&live))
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
        sync_worktree(&existing, &bare_url, "master", &[], None, true, Some(&live)).unwrap();
        let err = sync_worktree_with_timeouts(
            &existing,
            &tarpit_url,
            "master",
            &[],
            Some(&c1),
            true,
            Some(&live),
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
        )
        .unwrap_err();
        assert!(err.to_string().contains("failed"), "{err:#}");
        assert!(cand.is_dir());
        assert!(
            is_dir_empty(&cand),
            "partial seeded clone must be wiped on fetch failure"
        );

        let retry = sync_worktree(&cand, &bare_url, "master", &[], None, true, Some(&live)).unwrap();
        assert_eq!(retry.commit, c1);

        // Simulate a half-cloned isolated candidate left behind by a hard crash (`.git` exists
        // without a valid HEAD commit) and verify Studio self-heals on the next sync.
        let broken = tmp.path().join("broken-cand");
        fs::create_dir_all(broken.join(".git/objects")).unwrap();
        fs::write(broken.join(".git/HEAD"), "ref: refs/heads/master\n").unwrap();
        fs::write(broken.join("stale.tmp"), "partial").unwrap();

        let healed =
            sync_worktree(&broken, &bare_url, "master", &[], None, true, Some(&live)).unwrap();
        assert_eq!(healed.commit, c1);
        assert!(!broken.join("stale.tmp").exists());
        assert_eq!(fs::read_to_string(broken.join("game.dm")).unwrap(), "// base\n");
    }
}
