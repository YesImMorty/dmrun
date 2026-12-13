//! Safe Git sync, PR test-merge, conflict auto-abort, and commit rollback engine.

use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{bail, Context};
use serde::Serialize;

use super::store::TestMerge;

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
    let mut cmd = Command::new("git");
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C");
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let out = cmd
        .output()
        .with_context(|| format!("failed to spawn git {:?}", args))?;
    Ok(GitOutput {
        status: out.status.code().unwrap_or(1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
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

fn rev_parse_head(worktree: &Path) -> Option<String> {
    run_git_checked(Some(worktree), &["rev-parse", "HEAD"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn diff_name_only(worktree: &Path, from: &str, to: &str) -> Vec<String> {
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
    .unwrap_or(false);
    GitStatusInfo {
        initialized: true,
        commit,
        branch,
        dirty,
        worktree_dir: worktree_dir.to_string_lossy().into_owned(),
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
    let repo_url = repo_url.trim();
    let branch = branch.trim();
    validate_repo_url(repo_url)?;
    validate_branch_name(branch)?;

    let before_commit: Option<String>;
    if !worktree_dir.join(".git").exists() {
        if let Some(parent) = worktree_dir.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create parent dir {}", parent.display()))?;
        }
        let dir_str = worktree_dir.to_string_lossy().into_owned();
        run_git_checked(
            None,
            &["clone", "--branch", branch, "--", repo_url, &dir_str],
        )?;
        before_commit = known_previous_commit.map(str::to_string);
    } else {
        // Clear any leftover partial merge state before inspecting or fetching.
        let _ = run_git(Some(worktree_dir), &["merge", "--abort"]);
        before_commit = rev_parse_head(worktree_dir)
            .or_else(|| known_previous_commit.map(str::to_string));

        // Keep origin URL synchronized if user updated repo_url in config.
        let current_origin = run_git_checked(Some(worktree_dir), &["remote", "get-url", "origin"])
            .ok()
            .map(|s| s.trim().to_string());
        if current_origin.as_deref() != Some(repo_url) {
            let _ = run_git_checked(
                Some(worktree_dir),
                &["remote", "set-url", "origin", "--", repo_url],
            );
        }

        run_git_checked(Some(worktree_dir), &["fetch", "origin", "--", branch])?;
        run_git_checked(Some(worktree_dir), &["checkout", "-B", branch, "FETCH_HEAD"])?;
        run_git_checked(Some(worktree_dir), &["reset", "--hard", "FETCH_HEAD"])?;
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
        let fetch_out = run_git(Some(worktree_dir), &["fetch", "origin", &pr_ref])?;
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
        let merge_out = run_git(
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

/// Roll back an instance worktree to `target_commit`.
pub fn rollback_instance(
    worktree_dir: &Path,
    target_commit: &str,
) -> anyhow::Result<GitRollbackResult> {
    if !worktree_dir.join(".git").exists() {
        bail!(
            "git worktree not initialized at {}",
            worktree_dir.display()
        );
    }
    let target_commit = target_commit.trim();
    validate_commit_sha(target_commit)?;

    let _ = run_git(Some(worktree_dir), &["merge", "--abort"]);
    let before_commit = rev_parse_head(worktree_dir);
    let verify_arg = format!("{target_commit}^{{commit}}");
    let resolved = run_git_checked(Some(worktree_dir), &["rev-parse", "--verify", &verify_arg])?
        .trim()
        .to_string();

    run_git_checked(Some(worktree_dir), &["reset", "--hard", &resolved])?;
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
}
