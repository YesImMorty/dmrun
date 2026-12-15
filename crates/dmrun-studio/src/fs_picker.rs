//! Zero-dependency cross-platform native OS file & folder picker.
//!
//! Spawns standard OS dialog utilities without pulling in any GUI/GTK/Win32
//! C/Rust crate dependencies:
//! - Windows: `powershell.exe` + `System.Windows.Forms` (env-var parameter passing, `CREATE_NO_WINDOW`)
//! - Linux: `zenity` -> `kdialog` -> `yad`
//! - macOS: `osascript` (`on run argv`, zero script interpolation)

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Kind of native OS file/folder dialog to present.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PickKind {
    #[default]
    File,
    SaveFile,
    Folder,
}

impl PickKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PickKind::File => "file",
            PickKind::SaveFile => "save_file",
            PickKind::Folder => "folder",
        }
    }

    fn default_title(self) -> &'static str {
        match self {
            PickKind::File => "Select File",
            PickKind::SaveFile => "Save File",
            PickKind::Folder => "Select Folder",
        }
    }
}

/// Parameters for a native OS path picker request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PickRequest {
    pub kind: PickKind,
    pub title: Option<String>,
    pub initial_dir: Option<String>,
    pub default_name: Option<String>,
    /// Pairs of `(label, extensions)` where extensions are bare suffixes like `"dmm"`.
    pub filters: Vec<(String, Vec<String>)>,
}

/// Outcome of invoking the native OS path picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickResult {
    Selected(PathBuf),
    Cancelled,
    Unavailable(String),
}

/// Serializable HTTP JSON payload returned by `POST /api/v1/system/pick-path`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickPathResponse {
    pub ok: bool,
    pub cancelled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relative_path: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_workspace: Option<bool>,
}

impl PickPathResponse {
    pub fn cancelled() -> Self {
        Self {
            ok: true,
            cancelled: true,
            path: None,
            relative_path: None,
            in_workspace: None,
        }
    }

    pub fn selected(path: String, relative_path: Option<String>, in_workspace: bool) -> Self {
        Self {
            ok: true,
            cancelled: false,
            path: Some(path),
            relative_path: Some(relative_path),
            in_workspace: Some(in_workspace),
        }
    }

    pub fn to_json_value(&self) -> Value {
        if self.cancelled {
            json!({
                "ok": self.ok,
                "cancelled": true,
            })
        } else {
            json!({
                "ok": self.ok,
                "cancelled": false,
                "path": self.path,
                "relative_path": self.relative_path.as_ref().and_then(|o| o.as_deref()),
                "in_workspace": self.in_workspace.unwrap_or(false),
            })
        }
    }
}

/// Sanitize a list of user-supplied file extensions into lowercase bare alphanumeric tokens.
pub fn sanitize_extensions(exts: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in exts {
        let trimmed = raw
            .trim()
            .trim_start_matches('*')
            .trim_start_matches('.')
            .trim();
        if trimmed.is_empty() || trimmed.len() > 32 {
            continue;
        }
        if !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if !out.contains(&lower) {
            out.push(lower);
        }
    }
    out
}

/// Build display-friendly `(label, extensions)` filter pairs from raw extension strings.
pub fn filters_from_extensions(exts: &[String]) -> Vec<(String, Vec<String>)> {
    let clean = sanitize_extensions(exts);
    if clean.is_empty() {
        return Vec::new();
    }
    let label = if clean.len() == 1 {
        match clean[0].as_str() {
            "dmm" => "DM Map Files (*.dmm)".to_string(),
            "dme" => "DM Project Files (*.dme)".to_string(),
            "dmi" => "DM Icon Files (*.dmi)".to_string(),
            "json" => "JSON Files (*.json)".to_string(),
            ext => format!("{} Files (*.{})", ext.to_ascii_uppercase(), ext),
        }
    } else {
        let pats = clean
            .iter()
            .map(|e| format!("*.{e}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("Supported Files ({pats})")
    };
    vec![(label, clean)]
}

/// Strip control characters and pipe separators from a filter label.
fn sanitize_filter_label(label: &str) -> String {
    let cleaned: String = label
        .chars()
        .filter(|&c| !c.is_control() && c != '|' && c != ';')
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Files".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Strip control characters (including CR/LF/NUL) from dialog titles.
pub fn sanitize_single_line(raw: &str) -> String {
    raw.chars()
        .filter(|&c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string()
}

/// Sanitize a suggested default filename (single path segment, no separators or control chars).
pub fn sanitize_default_name(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|&c| !c.is_control() && c != '/' && c != '\\' && c != ':')
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Format WinForms `FileDialog.Filter` string, e.g. `"DM Map Files (*.dmm)|*.dmm|All files (*.*)|*.*"`.
pub fn format_windows_filter(filters: &[(String, Vec<String>)]) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (label, exts) in filters {
        let clean = sanitize_extensions(exts);
        if clean.is_empty() {
            continue;
        }
        let pats = clean
            .iter()
            .map(|e| format!("*.{e}"))
            .collect::<Vec<_>>()
            .join(";");
        parts.push(format!("{}|{}", sanitize_filter_label(label), pats));
    }
    parts.push("All files (*.*)|*.*".to_string());
    parts.join("|")
}

/// Format `--file-filter` values for `zenity` and `yad`.
pub fn format_zenity_filters(filters: &[(String, Vec<String>)]) -> Vec<String> {
    let mut out = Vec::new();
    for (label, exts) in filters {
        let clean = sanitize_extensions(exts);
        if clean.is_empty() {
            continue;
        }
        let mut globs = Vec::new();
        for ext in &clean {
            globs.push(format!("*.{ext}"));
            let upper = ext.to_ascii_uppercase();
            if upper != *ext {
                globs.push(format!("*.{upper}"));
            }
        }
        out.push(format!(
            "{} | {}",
            sanitize_filter_label(label),
            globs.join(" ")
        ));
    }
    if !out.is_empty() {
        out.push("All files | *".to_string());
    }
    out
}

/// Format filter string for `kdialog` (`--getopenfilename` / `--getsavefilename`).
pub fn format_kdialog_filter(filters: &[(String, Vec<String>)]) -> Option<String> {
    let mut groups = Vec::new();
    for (label, exts) in filters {
        let clean = sanitize_extensions(exts);
        if clean.is_empty() {
            continue;
        }
        let mut globs = Vec::new();
        for ext in &clean {
            globs.push(format!("*.{ext}"));
            let upper = ext.to_ascii_uppercase();
            if upper != *ext {
                globs.push(format!("*.{upper}"));
            }
        }
        let base_label = sanitize_filter_label(label);
        let title = base_label
            .split('(')
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Files");
        groups.push(format!("{title} ({})", globs.join(" ")));
    }
    if groups.is_empty() {
        None
    } else {
        groups.push("All files (*)".to_string());
        Some(groups.join(";;"))
    }
}

/// Resolve an optional `initial_dir` string to an existing directory on disk.
pub fn resolve_existing_initial_dir(initial_dir: Option<&str>) -> Option<PathBuf> {
    let raw = initial_dir?.trim();
    if raw.is_empty() || raw.contains('\0') {
        return None;
    }
    let p = PathBuf::from(raw);
    if p.is_dir() {
        return Some(std::fs::canonicalize(&p).unwrap_or(p));
    }
    if let Some(parent) = p.parent() {
        if parent.is_dir() {
            return Some(std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf()));
        }
    }
    None
}

/// Strip Windows verbatim path prefixes (`\\?\` / `\\?\UNC\`) for clean human/API display.
pub fn display_clean_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.into_owned()
    }
}

/// Canonicalize an existing path, or canonicalize its existing parent directory
/// and re-join the file name (useful for `SaveFile` targets that do not exist yet).
pub fn canonicalize_existing_or_parent(path: &Path) -> PathBuf {
    if let Ok(c) = std::fs::canonicalize(path) {
        return c;
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
        if let Ok(cp) = std::fs::canonicalize(parent) {
            return cp.join(name);
        }
    }
    path.to_path_buf()
}

/// Convert a relative `Path` to forward-slash notation (`a/b/c.dmm`).
pub fn path_to_forward_slashes(path: &Path) -> String {
    let mut parts = Vec::new();
    for comp in path.components() {
        if let Component::Normal(seg) = comp {
            parts.push(seg.to_string_lossy().into_owned());
        }
    }
    parts.join("/")
}

/// Open the native OS file or folder dialog synchronously and return the user's selection.
pub fn pick_path(req: &PickRequest) -> PickResult {
    #[cfg(windows)]
    {
        pick_windows(req)
    }
    #[cfg(target_os = "linux")]
    {
        pick_linux(req)
    }
    #[cfg(target_os = "macos")]
    {
        pick_macos(req)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = req;
        PickResult::Unavailable("native file picker is not supported on this platform".to_string())
    }
}

#[cfg(windows)]
fn pick_windows(req: &PickRequest) -> PickResult {
    use std::io::ErrorKind;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    const SCRIPT_OPEN_FILE: &str = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
[void][System.Reflection.Assembly]::LoadWithPartialName('System.Windows.Forms')
[System.Windows.Forms.Application]::EnableVisualStyles()
$dlg = New-Object System.Windows.Forms.OpenFileDialog
if ($env:DMRUN_PICK_TITLE) { $dlg.Title = $env:DMRUN_PICK_TITLE }
if ($env:DMRUN_PICK_DIR -and (Test-Path -LiteralPath $env:DMRUN_PICK_DIR)) { $dlg.InitialDirectory = $env:DMRUN_PICK_DIR }
if ($env:DMRUN_PICK_FILTER) { $dlg.Filter = $env:DMRUN_PICK_FILTER }
if ($env:DMRUN_PICK_DEFAULT) { $dlg.FileName = $env:DMRUN_PICK_DEFAULT }
$dlg.CheckFileExists = $true
$dlg.Multiselect = $false
$owner = New-Object System.Windows.Forms.Form
$owner.TopMost = $true
try {
    if ($dlg.ShowDialog($owner) -eq [System.Windows.Forms.DialogResult]::OK) {
        [Console]::WriteLine($dlg.FileName)
        exit 0
    }
    exit 1
} finally {
    $dlg.Dispose()
    $owner.Dispose()
}
"#;

    const SCRIPT_SAVE_FILE: &str = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
[void][System.Reflection.Assembly]::LoadWithPartialName('System.Windows.Forms')
[System.Windows.Forms.Application]::EnableVisualStyles()
$dlg = New-Object System.Windows.Forms.SaveFileDialog
if ($env:DMRUN_PICK_TITLE) { $dlg.Title = $env:DMRUN_PICK_TITLE }
if ($env:DMRUN_PICK_DIR -and (Test-Path -LiteralPath $env:DMRUN_PICK_DIR)) { $dlg.InitialDirectory = $env:DMRUN_PICK_DIR }
if ($env:DMRUN_PICK_FILTER) { $dlg.Filter = $env:DMRUN_PICK_FILTER }
if ($env:DMRUN_PICK_DEFAULT) { $dlg.FileName = $env:DMRUN_PICK_DEFAULT }
$dlg.OverwritePrompt = $true
$dlg.AddExtension = $true
$owner = New-Object System.Windows.Forms.Form
$owner.TopMost = $true
try {
    if ($dlg.ShowDialog($owner) -eq [System.Windows.Forms.DialogResult]::OK) {
        [Console]::WriteLine($dlg.FileName)
        exit 0
    }
    exit 1
} finally {
    $dlg.Dispose()
    $owner.Dispose()
}
"#;

    const SCRIPT_FOLDER: &str = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
[void][System.Reflection.Assembly]::LoadWithPartialName('System.Windows.Forms')
[System.Windows.Forms.Application]::EnableVisualStyles()
$dlg = New-Object System.Windows.Forms.FolderBrowserDialog
if ($dlg.PSObject.Properties['AutoUpgradeEnabled']) { $dlg.AutoUpgradeEnabled = $true }
if ($dlg.PSObject.Properties['UseDescriptionForTitle']) { $dlg.UseDescriptionForTitle = $true }
$dlg.ShowNewFolderButton = $true
if ($env:DMRUN_PICK_TITLE) { $dlg.Description = $env:DMRUN_PICK_TITLE }
if ($env:DMRUN_PICK_DIR -and (Test-Path -LiteralPath $env:DMRUN_PICK_DIR)) {
    $dlg.SelectedPath = $env:DMRUN_PICK_DIR
    if ($dlg.PSObject.Properties['InitialDirectory']) { $dlg.InitialDirectory = $env:DMRUN_PICK_DIR }
}
$owner = New-Object System.Windows.Forms.Form
$owner.TopMost = $true
try {
    if ($dlg.ShowDialog($owner) -eq [System.Windows.Forms.DialogResult]::OK) {
        [Console]::WriteLine($dlg.SelectedPath)
        exit 0
    }
    exit 1
} finally {
    $dlg.Dispose()
    $owner.Dispose()
}
"#;

    let script = match req.kind {
        PickKind::File => SCRIPT_OPEN_FILE,
        PickKind::SaveFile => SCRIPT_SAVE_FILE,
        PickKind::Folder => SCRIPT_FOLDER,
    };

    let title = req
        .title
        .as_deref()
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| req.kind.default_title().to_string());
    let initial_dir =
        resolve_existing_initial_dir(req.initial_dir.as_deref()).map(|p| display_clean_path(&p));
    let default_name = req.default_name.as_deref().and_then(sanitize_default_name);
    let filter = if req.kind == PickKind::Folder {
        None
    } else {
        Some(format_windows_filter(&req.filters))
    };

    for shell in ["powershell.exe", "pwsh.exe"] {
        let mut cmd = Command::new(shell);
        cmd.creation_flags(CREATE_NO_WINDOW)
            .arg("-NoProfile")
            .arg("-NonInteractive")
            .arg("-STA")
            .arg("-Command")
            .arg(script)
            .stdin(Stdio::null())
            .env_remove("DMRUN_PICK_TITLE")
            .env_remove("DMRUN_PICK_DIR")
            .env_remove("DMRUN_PICK_FILTER")
            .env_remove("DMRUN_PICK_DEFAULT")
            .env("DMRUN_PICK_TITLE", &title);
        if let Some(ref d) = initial_dir {
            cmd.env("DMRUN_PICK_DIR", d);
        }
        if let Some(ref f) = filter {
            cmd.env("DMRUN_PICK_FILTER", f);
        }
        if let Some(ref n) = default_name {
            cmd.env("DMRUN_PICK_DEFAULT", n);
        }

        match cmd.output() {
            Ok(out) => {
                if out.status.success() {
                    let raw = String::from_utf8_lossy(&out.stdout);
                    let trimmed = raw
                        .trim_start_matches('\u{feff}')
                        .trim_end_matches(['\r', '\n']);
                    if trimmed.is_empty() {
                        return PickResult::Cancelled;
                    }
                    return PickResult::Selected(PathBuf::from(trimmed));
                }
                if out.status.code() == Some(1) {
                    return PickResult::Cancelled;
                }
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return PickResult::Unavailable(if err.is_empty() {
                    format!("{shell} exited with status {:?}", out.status.code())
                } else {
                    err
                });
            }
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => {
                return PickResult::Unavailable(format!("failed to spawn {shell}: {e}"));
            }
        }
    }

    PickResult::Unavailable("powershell.exe not found".to_string())
}

#[cfg(target_os = "linux")]
fn pick_linux(req: &PickRequest) -> PickResult {
    use std::io::ErrorKind;
    use std::process::{Command, Stdio};

    let has_display = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty())
        || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    if !has_display {
        return PickResult::Unavailable(
            "no graphical display available (DISPLAY/WAYLAND_DISPLAY unset)".to_string(),
        );
    }

    let title = req
        .title
        .as_deref()
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| req.kind.default_title().to_string());
    let initial_dir = resolve_existing_initial_dir(req.initial_dir.as_deref());
    let default_name = req.default_name.as_deref().and_then(sanitize_default_name);

    let zenity_filename: Option<String> = match (initial_dir.as_ref(), default_name.as_deref()) {
        (Some(dir), Some(name)) if req.kind != PickKind::Folder => {
            Some(dir.join(name).to_string_lossy().into_owned())
        }
        (Some(dir), _) => {
            let mut s = dir.to_string_lossy().into_owned();
            if !s.ends_with('/') {
                s.push('/');
            }
            Some(s)
        }
        (None, Some(name)) if req.kind != PickKind::Folder => Some(name.to_string()),
        _ => None,
    };

    let looks_like_display_error = |stderr: &str| {
        let lower = stderr.to_ascii_lowercase();
        lower.contains("cannot open display")
            || lower.contains("could not connect to display")
            || lower.contains("failed to open display")
            || lower.contains("no protocol specified")
    };

    let mut last_err: Option<String>;

    // 0. XDG Desktop Portal (native Wayland / X11 / GNOME / KDE / niri / Hyprland file chooser;
    // zero external CLI dependencies like zenity/kdialog/yad required).
    {
        use crate::xdg_portal::{PortalPickKind, PortalPickOutcome, pick_via_xdg_portal};
        let portal_kind = match req.kind {
            PickKind::File => PortalPickKind::OpenFile,
            PickKind::SaveFile => PortalPickKind::SaveFile,
            PickKind::Folder => PortalPickKind::OpenFolder,
        };
        match pick_via_xdg_portal(
            portal_kind,
            &title,
            initial_dir.as_deref(),
            default_name.as_deref(),
            &req.filters,
        ) {
            PortalPickOutcome::Selected(p) => return PickResult::Selected(p),
            PortalPickOutcome::Cancelled => return PickResult::Cancelled,
            PortalPickOutcome::Unavailable(err) => {
                last_err = Some(format!("xdg-desktop-portal unavailable: {err}"));
            }
        }
    }

    // 1. zenity
    {
        let mut args = vec!["--file-selection".to_string(), format!("--title={title}")];
        match req.kind {
            PickKind::Folder => args.push("--directory".to_string()),
            PickKind::SaveFile => {
                args.push("--save".to_string());
                args.push("--confirm-overwrite".to_string());
            }
            PickKind::File => {}
        }
        if let Some(ref f) = zenity_filename {
            args.push(format!("--filename={f}"));
        }
        if req.kind != PickKind::Folder {
            for flt in format_zenity_filters(&req.filters) {
                args.push(format!("--file-filter={flt}"));
            }
        }
        match Command::new("zenity").args(&args).stdin(Stdio::null()).output() {
            Ok(out) => {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout);
                    let trimmed = s.trim_end_matches(['\r', '\n']);
                    return if trimmed.is_empty() {
                        PickResult::Cancelled
                    } else {
                        PickResult::Selected(PathBuf::from(trimmed))
                    };
                }
                let stderr = String::from_utf8_lossy(&out.stderr);
                if out.status.code() == Some(1) && !looks_like_display_error(&stderr) {
                    return PickResult::Cancelled;
                }
                last_err = Some(format!("zenity failed: {}", stderr.trim()));
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => last_err = Some(format!("zenity spawn error: {e}")),
        }
    }

    // 2. kdialog
    {
        let mut args = vec!["--title".to_string(), title.clone()];
        let start = zenity_filename.clone().unwrap_or_else(|| ".".to_string());
        match req.kind {
            PickKind::Folder => {
                args.push("--getexistingdirectory".to_string());
                args.push(start);
            }
            PickKind::File => {
                args.push("--getopenfilename".to_string());
                args.push(start);
                if let Some(flt) = format_kdialog_filter(&req.filters) {
                    args.push(flt);
                }
            }
            PickKind::SaveFile => {
                args.push("--getsavefilename".to_string());
                args.push(start);
                if let Some(flt) = format_kdialog_filter(&req.filters) {
                    args.push(flt);
                }
            }
        }
        match Command::new("kdialog").args(&args).stdin(Stdio::null()).output() {
            Ok(out) => {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout);
                    let trimmed = s.trim_end_matches(['\r', '\n']);
                    return if trimmed.is_empty() {
                        PickResult::Cancelled
                    } else {
                        PickResult::Selected(PathBuf::from(trimmed))
                    };
                }
                let stderr = String::from_utf8_lossy(&out.stderr);
                if out.status.code() == Some(1) && !looks_like_display_error(&stderr) {
                    return PickResult::Cancelled;
                }
                last_err = Some(format!("kdialog failed: {}", stderr.trim()));
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => last_err = Some(format!("kdialog spawn error: {e}")),
        }
    }

    // 3. yad
    {
        let mut args = vec!["--file".to_string(), format!("--title={title}")];
        match req.kind {
            PickKind::Folder => args.push("--directory".to_string()),
            PickKind::SaveFile => {
                args.push("--save".to_string());
                args.push("--confirm-overwrite".to_string());
            }
            PickKind::File => {}
        }
        if let Some(ref f) = zenity_filename {
            args.push(format!("--filename={f}"));
        }
        if req.kind != PickKind::Folder {
            for flt in format_zenity_filters(&req.filters) {
                args.push(format!("--file-filter={flt}"));
            }
        }
        match Command::new("yad").args(&args).stdin(Stdio::null()).output() {
            Ok(out) => {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout);
                    let trimmed = s.trim_end_matches(['\r', '\n']);
                    return if trimmed.is_empty() {
                        PickResult::Cancelled
                    } else {
                        PickResult::Selected(PathBuf::from(trimmed))
                    };
                }
                let stderr = String::from_utf8_lossy(&out.stderr);
                if matches!(out.status.code(), Some(1 | 252)) && !looks_like_display_error(&stderr)
                {
                    return PickResult::Cancelled;
                }
                last_err = Some(format!("yad failed: {}", stderr.trim()));
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => last_err = Some(format!("yad spawn error: {e}")),
        }
    }

    PickResult::Unavailable(last_err.unwrap_or_else(|| {
        "no native file picker available on Linux (enable xdg-desktop-portal or install zenity, kdialog, or yad)".to_string()
    }))
}

#[cfg(target_os = "macos")]
fn pick_macos(req: &PickRequest) -> PickResult {
    use std::io::ErrorKind;
    use std::process::{Command, Stdio};

    const SCRIPT: &str = r#"
on run argv
    set pickKind to item 1 of argv
    set pickTitle to item 2 of argv
    set pickDir to item 3 of argv
    set pickDef to item 4 of argv
    set pickExts to item 5 of argv
    if pickKind is "folder" then
        if pickDir is not "" then
            set chosen to choose folder with prompt pickTitle default location (POSIX file pickDir)
        else
            set chosen to choose folder with prompt pickTitle
        end if
    else if pickKind is "save_file" then
        if pickDir is not "" and pickDef is not "" then
            set chosen to choose file name with prompt pickTitle default location (POSIX file pickDir) default name pickDef
        else if pickDir is not "" then
            set chosen to choose file name with prompt pickTitle default location (POSIX file pickDir)
        else if pickDef is not "" then
            set chosen to choose file name with prompt pickTitle default name pickDef
        else
            set chosen to choose file name with prompt pickTitle
        end if
    else
        set extList to {}
        if pickExts is not "" then
            set AppleScript's text item delimiters to ","
            set extList to text items of pickExts
            set AppleScript's text item delimiters to ""
        end if
        if (count of extList) > 0 then
            if pickDir is not "" then
                set chosen to choose file with prompt pickTitle of type extList default location (POSIX file pickDir)
            else
                set chosen to choose file with prompt pickTitle of type extList
            end if
        else
            if pickDir is not "" then
                set chosen to choose file with prompt pickTitle default location (POSIX file pickDir)
            else
                set chosen to choose file with prompt pickTitle
            end if
        end if
    end if
    return POSIX path of chosen
end run
"#;

    let title = req
        .title
        .as_deref()
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| req.kind.default_title().to_string());
    let initial_dir = resolve_existing_initial_dir(req.initial_dir.as_deref())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let default_name = req
        .default_name
        .as_deref()
        .and_then(sanitize_default_name)
        .unwrap_or_default();
    let exts_csv = if req.kind == PickKind::File {
        let mut all = Vec::new();
        for (_, exts) in &req.filters {
            for ext in sanitize_extensions(exts) {
                if !all.contains(&ext) {
                    all.push(ext);
                }
            }
        }
        all.join(",")
    } else {
        String::new()
    };

    match Command::new("osascript")
        .arg("-e")
        .arg(SCRIPT)
        .arg("--")
        .arg(req.kind.as_str())
        .arg(&title)
        .arg(&initial_dir)
        .arg(&default_name)
        .arg(&exts_csv)
        .stdin(Stdio::null())
        .output()
    {
        Ok(out) => {
            if out.status.success() {
                let raw = String::from_utf8_lossy(&out.stdout);
                let mut trimmed = raw.trim_end_matches(['\r', '\n']);
                if req.kind == PickKind::Folder && trimmed.len() > 1 {
                    trimmed = trimmed.trim_end_matches('/');
                }
                if trimmed.is_empty() {
                    return PickResult::Cancelled;
                }
                return PickResult::Selected(PathBuf::from(trimmed));
            }
            let stderr = String::from_utf8_lossy(&out.stderr);
            let lower = stderr.to_ascii_lowercase();
            if lower.contains("-128") || lower.contains("user canceled") {
                PickResult::Cancelled
            } else {
                PickResult::Unavailable(format!("osascript failed: {}", stderr.trim()))
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {
            PickResult::Unavailable("osascript not found".to_string())
        }
        Err(e) => PickResult::Unavailable(format!("osascript spawn error: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_extensions_and_builds_filters() {
        let clean = sanitize_extensions(&[
            ".DMM".into(),
            "*.dme".into(),
            "dmm".into(),
            "bad|ext".into(),
            "../etc".into(),
            "".into(),
            "json".into(),
        ]);
        assert_eq!(clean, vec!["dmm", "dme", "json"]);

        let single = filters_from_extensions(&[".dmm".into()]);
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].0, "DM Map Files (*.dmm)");
        assert_eq!(single[0].1, vec!["dmm"]);

        let multi = filters_from_extensions(&["dmm".into(), "dme".into()]);
        assert_eq!(multi[0].0, "Supported Files (*.dmm, *.dme)");
    }

    #[test]
    fn formats_windows_zenity_and_kdialog_filters_safely() {
        let filters = vec![("Maps|Injected;Name".to_string(), vec![".dmm".into(), "dme".into()])];

        let win = format_windows_filter(&filters);
        assert_eq!(win, "MapsInjectedName|*.dmm;*.dme|All files (*.*)|*.*");

        let empty_win = format_windows_filter(&[]);
        assert_eq!(empty_win, "All files (*.*)|*.*");

        let zen = format_zenity_filters(&filters);
        assert_eq!(
            zen,
            vec![
                "MapsInjectedName | *.dmm *.DMM *.dme *.DME".to_string(),
                "All files | *".to_string(),
            ]
        );
        assert!(format_zenity_filters(&[]).is_empty());

        let kd = format_kdialog_filter(&filters).unwrap();
        assert_eq!(kd, "MapsInjectedName (*.dmm *.DMM *.dme *.DME);;All files (*)");
        assert!(format_kdialog_filter(&[]).is_none());
    }

    #[test]
    fn sanitizes_titles_default_names_and_paths() {
        assert_eq!(sanitize_single_line("Open\r\nMap\0"), "OpenMap");
        assert_eq!(sanitize_default_name("custom_station.dmm"), Some("custom_station.dmm".into()));
        assert_eq!(sanitize_default_name("../evil/a.dmm"), Some("..evila.dmm".into()));
        assert_eq!(sanitize_default_name(".."), None);
        assert_eq!(
            display_clean_path(Path::new(r"\\?\C:\Games\station.dmm")),
            r"C:\Games\station.dmm"
        );
        assert_eq!(
            display_clean_path(Path::new(r"\\?\UNC\server\share\map.dmm")),
            r"\\server\share\map.dmm"
        );
        assert_eq!(
            path_to_forward_slashes(Path::new("maps").join("station.dmm").as_path()),
            "maps/station.dmm"
        );
    }

    #[test]
    fn serializes_pick_kind_and_responses() {
        let kind: PickKind = serde_json::from_str("\"save_file\"").unwrap();
        assert_eq!(kind, PickKind::SaveFile);
        assert_eq!(serde_json::to_string(&PickKind::Folder).unwrap(), "\"folder\"");

        let cancelled = PickPathResponse::cancelled().to_json_value();
        assert_eq!(cancelled, json!({ "ok": true, "cancelled": true }));

        let in_ws = PickPathResponse::selected(
            "/repo/maps/box.dmm".into(),
            Some("maps/box.dmm".into()),
            true,
        )
        .to_json_value();
        assert_eq!(
            in_ws,
            json!({
                "ok": true,
                "cancelled": false,
                "path": "/repo/maps/box.dmm",
                "relative_path": "maps/box.dmm",
                "in_workspace": true,
            })
        );

        let outside_ws =
            PickPathResponse::selected("/other/map.dmm".into(), None, false).to_json_value();
        assert_eq!(
            outside_ws,
            json!({
                "ok": true,
                "cancelled": false,
                "path": "/other/map.dmm",
                "relative_path": null,
                "in_workspace": false,
            })
        );
    }
}
