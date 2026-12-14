//! Optional Linux parser prewarm for a *different* Git checkout.
//!
//! Both the canonical include root and the spelling of __FILE__ are part
//! of the cache key. Present the candidate at the absolute path it would
//! have after activation, without mounting the serving checkout at all.

use super::{build_prewarm_command, cache_enabled, InstanceConfig, Store};
use anyhow::{ensure, Context, Result};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

const BWRAP: &str = "DMRUN_STUDIO_PREWARM_BWRAP";
const TOOL: &str = "/dmrun-parser/dmrun";
const CACHE: &str = "/dmrun-parser/cache";

pub(super) fn enabled(config: &InstanceConfig) -> bool {
    cache_enabled(config)
        && std::env::var_os(BWRAP).is_some_and(|v| !v.is_empty())
        && std::env::var_os("DMRUN_CACHE_DIR").is_none()
        && !config
            .extra_env
            .keys()
            .any(|k| k.trim() == "DMRUN_CACHE_DIR")
}

fn supported_root(live: &Path) -> bool {
    live.is_absolute()
        && live.parent().is_some()
        && !live.components().any(|c| matches!(c, Component::ParentDir))
        && ![
            "/usr",
            "/lib",
            "/lib64",
            "/etc",
            "/nix",
            "/dev",
            "/proc",
            "/dmrun-parser",
        ]
        .iter()
        .any(|reserved| live.starts_with(reserved))
}

pub(super) fn project(
    store: &Store,
    config: &InstanceConfig,
    binary: &Path,
    candidate: &Path,
) -> Result<Command> {
    // The helper is selected by the Studio process owner only. Instance
    // environment overrides must not be able to select another program.
    let tool = PathBuf::from(std::env::var_os(BWRAP).context("missing parser sandbox")?);
    ensure!(
        tool.is_absolute() && tool.is_file(),
        "{BWRAP} must be an absolute executable path"
    );
    let live = store.resolve_worktree_dir(config);
    ensure!(
        supported_root(&live) && (!live.try_exists()? || live.canonicalize()? == live),
        "private prewarm requires a separate absolute, non-redirected checkout"
    );
    let dme = Path::new(&config.dme_path);
    ensure!(
        dme.is_relative() && !dme.components().any(|c| matches!(c, Component::ParentDir)),
        "private prewarm requires a DME relative to the checkout"
    );
    let cache = store.prepared_cache_dir(config, true)?;
    let parser = build_prewarm_command(binary, &live, config)?;
    let mut cmd = Command::new(tool);
    cmd.env_clear().args([
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
    ]);
    for root in ["/usr", "/lib", "/lib64", "/etc/ld.so.cache", "/nix/store"] {
        cmd.args(["--ro-bind-try", root, root]);
    }
    cmd.arg("--ro-bind")
        .arg(binary)
        .arg(TOOL)
        .arg("--ro-bind")
        .arg(candidate)
        .arg(&live)
        .arg("--bind")
        .arg(cache)
        .arg(CACHE)
        .arg("--chdir")
        .arg(live)
        .args([
            "--setenv",
            "DMRUN_CACHE_DIR",
            CACHE,
            "--setenv",
            "HOME",
            "/tmp",
        ])
        .arg(TOOL)
        .args(parser.get_args());

    // Keep exactly the parser inputs from build_prewarm_command, including
    // process-level defaults that a normal prewarm would inherit.
    for key in ["DMRUN_CACHE", "DMRUN_LENIENT", "DMRUN_READY_WHEN"] {
        let value = parser
            .get_envs()
            .find(|(k, _)| *k == key)
            .and_then(|(_, v)| v.map(|s| s.to_owned()))
            .or_else(|| std::env::var_os(key));
        if let Some(v) = value {
            cmd.env(key, v);
        }
    }
    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_cannot_overlay_tool_or_runtime_mounts() {
        for bad in [
            "/",
            "../world",
            "/tmp/../lib/game",
            "/proc/game",
            "/usr/src",
            "/nix/store",
            "/dmrun-parser/cache",
        ] {
            assert!(!supported_root(Path::new(bad)), "{bad}");
        }
        for good in [
            "/var/lib/test/world",
            "/home/test/path with spaces",
            "/tmp/game",
            "/usr2/world",
        ] {
            assert!(supported_root(Path::new(good)), "{good}");
        }
    }
}
