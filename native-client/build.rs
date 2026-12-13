//! Build script for `dmrun-client`.
//!
//! When targeting Windows (`CARGO_CFG_TARGET_OS == "windows"`), compiles a
//! minimal Win32 resource script referencing
//! `../tools/installers/windows/dmrun-client.ico` and links the resulting
//! resource object directly into `dmrun-client.exe` (and helper binaries) so
//! Windows Explorer, Taskbar, Alt+Tab, Task Manager, and shortcuts all display
//! the warm amber/copper orbital DMRun icon.
//!
//! Gracefully no-ops on Linux/macOS targets, when `DMRUN_SKIP_WIN_ICON=1`,
//! when the `.ico` file is absent, or if no resource compiler (`windres`,
//! `x86_64-w64-mingw32-windres`, `llvm-windres`, `rc.exe`, `llvm-rc`) is
//! installed on the build host.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const ICO_REL_PATH: &str = "../tools/installers/windows/dmrun-client.ico";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICO_REL_PATH}");
    println!("cargo:rerun-if-env-changed=WINDRES");
    println!("cargo:rerun-if-env-changed=DMRUN_SKIP_WIN_ICON");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if env::var("DMRUN_SKIP_WIN_ICON").ok().as_deref() == Some("1") {
        return;
    }

    let Some(manifest_dir) = env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from) else {
        return;
    };
    let Some(out_dir) = env::var_os("OUT_DIR").map(PathBuf::from) else {
        return;
    };

    let ico_path = manifest_dir.join(ICO_REL_PATH);
    if !ico_path.is_file() {
        println!(
            "cargo:warning=dmrun-client: Windows icon not found at {}, skipping PE icon embed",
            ico_path.display()
        );
        return;
    }

    // Stage both `.ico` and `.rc` inside OUT_DIR and run the resource compiler
    // with `current_dir(&out_dir)` so the `.rc` file uses a plain relative
    // filename (avoiding Windows backslash escaping and path-with-spaces bugs).
    let staged_ico = out_dir.join("dmrun-client.ico");
    if let Err(err) = fs::copy(&ico_path, &staged_ico) {
        println!(
            "cargo:warning=dmrun-client: failed to stage {}: {err}",
            ico_path.display()
        );
        return;
    }

    let rc_path = out_dir.join("dmrun-client.rc");
    if let Err(err) = fs::write(&rc_path, "1 ICON \"dmrun-client.ico\"\n") {
        println!(
            "cargo:warning=dmrun-client: failed to write {}: {err}",
            rc_path.display()
        );
        return;
    }

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();

    let artifact = if target_env == "msvc" {
        compile_msvc_res(&out_dir, &target_arch)
    } else {
        compile_gnu_coff(&out_dir, &target_arch)
    };

    match artifact {
        Some(path) => {
            // Link the COFF `.o` / `.res` directly into binary targets (never
            // inside a static `.a` archive, which GNU ld discards when `.rsrc`
            // has no code symbol references).
            println!("cargo:rustc-link-arg-bins={}", path.display());
        }
        None => {
            println!(
                "cargo:warning=dmrun-client: no Windows resource compiler (windres/rc) succeeded; building without embedded PE icon"
            );
        }
    }
}

fn windres_candidates(target_arch: &str) -> Vec<PathBuf> {
    let mut list = Vec::new();
    if let Some(explicit) = env::var_os("WINDRES") {
        if !explicit.is_empty() {
            list.push(PathBuf::from(explicit));
        }
    }

    let prefixed = match target_arch {
        "x86_64" => Some("x86_64-w64-mingw32-windres"),
        "x86" => Some("i686-w64-mingw32-windres"),
        "aarch64" => Some("aarch64-w64-mingw32-windres"),
        _ => None,
    };

    if cfg!(windows) {
        // Native Windows builds (e.g. Scoop MinGW gcc 16.2) expose `windres` directly.
        list.push(PathBuf::from("windres"));
        if let Some(p) = prefixed {
            list.push(PathBuf::from(p));
        }
        list.push(PathBuf::from("llvm-windres"));

        if let Some(home) = env::var_os("USERPROFILE").map(PathBuf::from) {
            for rel in [
                "scoop/shims/windres.exe",
                "scoop/apps/mingw/current/bin/windres.exe",
                "scoop/apps/gcc/current/bin/windres.exe",
            ] {
                let candidate = home.join(rel);
                if candidate.is_file() {
                    list.push(candidate);
                }
            }
        }
    } else {
        // Cross-compiling from Linux/macOS: prefer target-prefixed MinGW windres.
        if let Some(p) = prefixed {
            list.push(PathBuf::from(p));
        }
        list.push(PathBuf::from("llvm-windres"));
        list.push(PathBuf::from("windres"));
    }

    list
}

fn bfd_target_for_arch(target_arch: &str) -> Option<&'static str> {
    match target_arch {
        "x86_64" => Some("pe-x86-64"),
        "x86" => Some("pe-i386"),
        _ => None,
    }
}

fn prepare_command(tool: &Path, out_dir: &Path) -> Command {
    let mut cmd = Command::new(tool);
    cmd.current_dir(out_dir);
    // If `tool` is an explicit path (e.g. Scoop MinGW bin/windres.exe), prepend
    // its directory to PATH so windres always finds its sibling `gcc` preprocessor.
    if let Some(parent) = tool.parent() {
        if !parent.as_os_str().is_empty() {
            let mut paths = vec![parent.to_path_buf()];
            if let Some(existing) = env::var_os("PATH") {
                paths.extend(env::split_paths(&existing));
            }
            if let Ok(joined) = env::join_paths(paths) {
                cmd.env("PATH", joined);
            }
        }
    }
    cmd
}

enum ToolRun {
    Ok,
    NotFound,
    Failed,
}

fn run_windres(tool: &Path, out_dir: &Path, args: &[&str], expected_out: &Path) -> ToolRun {
    let _ = fs::remove_file(expected_out);
    match prepare_command(tool, out_dir).args(args).output() {
        Ok(out) if out.status.success() => {
            if fs::metadata(expected_out).map(|m| m.len() > 0).unwrap_or(false) {
                ToolRun::Ok
            } else {
                ToolRun::Failed
            }
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let msg = stderr.trim();
            if !msg.is_empty() {
                println!(
                    "cargo:warning=dmrun-client: {} failed (status {}): {}",
                    tool.display(),
                    out.status,
                    msg.lines().next().unwrap_or(msg)
                );
            }
            ToolRun::Failed
        }
        Err(_) => ToolRun::NotFound,
    }
}

fn compile_gnu_coff(out_dir: &Path, target_arch: &str) -> Option<PathBuf> {
    let obj_name = "dmrun-client-res.o";
    let obj_path = out_dir.join(obj_name);
    let bfd_target = bfd_target_for_arch(target_arch);

    for tool in windres_candidates(target_arch) {
        let mut args = vec!["-i", "dmrun-client.rc", "-o", obj_name, "-O", "coff"];
        if let Some(fmt) = bfd_target {
            args.extend(["-F", fmt]);
        }
        match run_windres(&tool, out_dir, &args, &obj_path) {
            ToolRun::Ok => return Some(obj_path),
            ToolRun::NotFound => continue,
            ToolRun::Failed => {}
        }
        // Retry GNU windres with `--use-temp-file` in case Win32 pipe popen to
        // `gcc -E` is blocked in a restricted shell.
        let is_llvm = tool
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.to_ascii_lowercase().contains("llvm"));
        if !is_llvm {
            args.push("--use-temp-file");
            if matches!(run_windres(&tool, out_dir, &args, &obj_path), ToolRun::Ok) {
                return Some(obj_path);
            }
        }
    }
    None
}

fn compile_msvc_res(out_dir: &Path, target_arch: &str) -> Option<PathBuf> {
    let res_name = "dmrun-client.res";
    let res_path = out_dir.join(res_name);

    for rc_tool in ["rc.exe", "rc", "llvm-rc"] {
        let tool = Path::new(rc_tool);
        let args = ["/nologo", "/fo", res_name, "dmrun-client.rc"];
        if matches!(run_windres(tool, out_dir, &args, &res_path), ToolRun::Ok) {
            return Some(res_path);
        }
    }

    // Fallback: GNU/LLVM windres can also emit binary `.res` files accepted by MSVC link.exe.
    for tool in windres_candidates(target_arch) {
        let args = ["-i", "dmrun-client.rc", "-o", res_name, "-O", "res"];
        if matches!(run_windres(&tool, out_dir, &args, &res_path), ToolRun::Ok) {
            return Some(res_path);
        }
    }

    None
}
