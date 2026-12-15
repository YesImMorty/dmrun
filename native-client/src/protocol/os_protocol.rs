use std::path::{Path, PathBuf};

/// Render a Freedesktop `.desktop` file registering `dmrun://` and `dmruns://`
/// URL scheme handlers for the DMRun Native Client on Linux.
pub fn render_linux_desktop_entry(exec_cmd: &str) -> String {
    let formatted_exec = format_desktop_exec_arg(exec_cmd.trim());
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=DMRun Native Client\n\
         Comment=Cross-platform native GPU client for DMRun / Space Station 13\n\
         Exec={formatted_exec} %u\n\
         Icon=dmrun-client\n\
         Terminal=false\n\
         Categories=Game;Network;\n\
         MimeType=x-scheme-handler/dmrun;x-scheme-handler/dmruns;\n\
         NoDisplay=false\n\
         StartupNotify=true\n"
    )
}

/// Format an executable path according to the Freedesktop Desktop Entry `Exec` escaping rules.
fn format_desktop_exec_arg(exec_cmd: &str) -> String {
    let needs_quote = exec_cmd.is_empty()
        || exec_cmd.chars().any(|c| {
            c.is_whitespace()
                || matches!(
                    c,
                    '"' | '`'
                        | '$'
                        | '\\'
                        | '\''
                        | '>'
                        | '<'
                        | '~'
                        | '|'
                        | '&'
                        | ';'
                        | '*'
                        | '?'
                        | '#'
                        | '('
                        | ')'
                )
        });
    if !needs_quote {
        return exec_cmd.to_string();
    }
    let mut escaped = String::with_capacity(exec_cmd.len() + 4);
    escaped.push('"');
    for ch in exec_cmd.chars() {
        match ch {
            '"' | '`' | '$' | '\\' => {
                escaped.push('\\');
                escaped.push(ch);
            }
            _ => escaped.push(ch),
        }
    }
    escaped.push('"');
    escaped
}

/// Build the exact `reg.exe` argument vectors used on Windows to register
/// `dmrun://` and `dmruns://` under `HKCU\Software\Classes` (no admin required).
pub fn windows_reg_commands(exe_path: &str) -> Vec<Vec<String>> {
    let clean;
    let exe_path = if let Some(unc) = exe_path.strip_prefix(r"\\?\UNC\") {
        clean = format!(r"\\{unc}");
        &clean
    } else {
        exe_path.strip_prefix(r"\\?\").unwrap_or(exe_path)
    };
    let mut cmds = Vec::with_capacity(8);
    let quoted_exe = format!("\"{exe_path}\"");
    let open_cmd = format!("{quoted_exe} \"%1\"");
    let default_icon = format!("{quoted_exe},0");

    for scheme in ["dmrun", "dmruns"] {
        let base = format!(r"HKCU\Software\Classes\{scheme}");
        cmds.push(vec![
            "add".to_string(),
            base.clone(),
            "/ve".to_string(),
            "/d".to_string(),
            "URL:DMRun Station Protocol".to_string(),
            "/f".to_string(),
        ]);
        cmds.push(vec![
            "add".to_string(),
            base.clone(),
            "/v".to_string(),
            "URL Protocol".to_string(),
            "/d".to_string(),
            String::new(),
            "/f".to_string(),
        ]);
        cmds.push(vec![
            "add".to_string(),
            format!(r"{base}\DefaultIcon"),
            "/ve".to_string(),
            "/d".to_string(),
            default_icon.clone(),
            "/f".to_string(),
        ]);
        cmds.push(vec![
            "add".to_string(),
            format!(r"{base}\shell\open\command"),
            "/ve".to_string(),
            "/d".to_string(),
            open_cmd.clone(),
            "/f".to_string(),
        ]);
    }
    cmds
}

/// Resolve the preferred launcher command for an executable path.
///
/// On Linux portable archives (`<root>/bin/dmrun-client`), automatically prefers
/// the sibling `<root>/run-dmrun-client.sh` wrapper (which configures NVIDIA Prime Vulkan).
pub fn resolve_launcher_exec_path(exe_path: &Path) -> PathBuf {
    let canonical = std::fs::canonicalize(exe_path).unwrap_or_else(|_| exe_path.to_path_buf());
    #[cfg(target_os = "linux")]
    {
        if let Some(bin_dir) = canonical.parent() {
            if let Some(root_dir) = bin_dir.parent() {
                let portable_wrapper = root_dir.join("run-dmrun-client.sh");
                if portable_wrapper.is_file() {
                    return portable_wrapper;
                }
            }
        }
    }
    canonical
}

/// Register the OS-level `dmrun://` and `dmruns://` protocol handlers for the current user.
///
/// - **Linux**: writes `~/.local/share/applications/dmrun-client.desktop`, invokes
///   `xdg-mime default dmrun-client.desktop x-scheme-handler/dmrun x-scheme-handler/dmruns`,
///   and runs `update-desktop-database` (best-effort if installed).
/// - **Windows**: writes `HKCU\Software\Classes\dmrun` and `dmruns` via `reg add`.
pub fn register_os_protocol_handler(exe_path: &Path) -> Result<String, String> {
    let resolved = resolve_launcher_exec_path(exe_path);
    let exec_str = resolved.to_string_lossy().to_string();

    #[cfg(target_os = "linux")]
    {
        register_linux(&exec_str)
    }

    #[cfg(target_os = "windows")]
    {
        register_windows(&exec_str)
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = exec_str;
        Err(
            "On macOS, dmrun:// and dmruns:// handlers are registered automatically via CFBundleURLTypes in the .app bundle's Info.plist."
                .to_string(),
        )
    }
}

#[cfg(target_os = "linux")]
fn register_linux(exec_str: &str) -> Result<String, String> {
    use std::process::Command;

    let data_dir = dirs::data_local_dir()
        .ok_or_else(|| "Unable to resolve XDG local data directory (~/.local/share)".to_string())?;
    let apps_dir = data_dir.join("applications");
    std::fs::create_dir_all(&apps_dir).map_err(|e| {
        format!(
            "Failed to create applications directory {}: {e}",
            apps_dir.display()
        )
    })?;

    let desktop_path = apps_dir.join("dmrun-client.desktop");
    let content = render_linux_desktop_entry(exec_str);
    std::fs::write(&desktop_path, content).map_err(|e| {
        format!(
            "Failed to write desktop entry {}: {e}",
            desktop_path.display()
        )
    })?;

    let xdg_note = match Command::new("xdg-mime")
        .args([
            "default",
            "dmrun-client.desktop",
            "x-scheme-handler/dmrun",
            "x-scheme-handler/dmruns",
        ])
        .output()
    {
        Ok(out) if out.status.success() => "xdg-mime registered dmrun:// & dmruns://".to_string(),
        Ok(out) => format!(
            "xdg-mime exited with status {} ({})",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        Err(e) => format!("xdg-mime unavailable ({e}); desktop entry still written"),
    };

    // Best-effort refresh of the desktop MIME cache if `update-desktop-database` is installed.
    let _ = Command::new("update-desktop-database")
        .arg(&apps_dir)
        .output();

    Ok(format!("{} ({xdg_note})", desktop_path.display()))
}

#[cfg(target_os = "windows")]
fn register_windows(exec_str: &str) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    for args in windows_reg_commands(exec_str) {
        let out = Command::new("reg")
            .args(&args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed to invoke reg.exe: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "reg {} failed: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
    }

    Ok(format!(
        "Registered HKCU\\Software\\Classes\\dmrun & dmruns -> {exec_str}"
    ))
}

#[test]
fn registry_paths_strip_verbatim_prefixes() {
    for (verbatim, normal) in [
        (r"\\?\C:\Game Files\DM.exe", r"C:\Game Files\DM.exe"),
        (r"\\?\UNC\host\share\DM.exe", r"\\host\share\DM.exe"),
    ] {
        assert_eq!(windows_reg_commands(verbatim), windows_reg_commands(normal));
    }
}
