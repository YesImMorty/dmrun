#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use dmrun_client::app::{CliCommand, DmrunApp, LaunchOptions, mark_process_start};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const MAX_CLIENT_LOG_BYTES: u64 = 5 * 1024 * 1024;

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn should_skip_parent_console_attach<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    args.into_iter().any(|arg| {
        let a = arg.as_ref();
        a == "--session-stdin" || a == "--game-window"
    })
}

#[cfg(target_os = "windows")]
fn attach_parent_console_if_present() {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{FILE_TYPE_UNKNOWN, GetFileType};
    use windows::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE,
        STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
    };

    // Never attach a parent console for spawned game windows or `--session-stdin` pipes:
    // `AttachConsole(ATTACH_PARENT_PROCESS)` can overwrite `STD_INPUT_HANDLE` with `CONIN$`
    // when launched via `cmd.exe` / batch scripts, causing `--session-stdin` to hang forever.
    if should_skip_parent_console_attach(std::env::args_os().skip(1)) {
        return;
    }

    fn valid_redirected_handle(kind: STD_HANDLE) -> Option<HANDLE> {
        let h = unsafe { GetStdHandle(kind) }.ok()?;
        if h.is_invalid() {
            return None;
        }
        if unsafe { GetFileType(h) } == FILE_TYPE_UNKNOWN {
            return None;
        }
        Some(h)
    }

    // Preserve already-redirected stdin/stdout/stderr pipes (e.g. PowerShell `>` or CI harnesses)
    // while attaching interactive parent consoles for `--help`/`--version`/CLI invocations.
    let saved_in = valid_redirected_handle(STD_INPUT_HANDLE);
    let saved_out = valid_redirected_handle(STD_OUTPUT_HANDLE);
    let saved_err = valid_redirected_handle(STD_ERROR_HANDLE);
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_ok() {
        if let Some(h) = saved_in {
            let _ = unsafe { SetStdHandle(STD_INPUT_HANDLE, h) };
        }
        if let Some(h) = saved_out {
            let _ = unsafe { SetStdHandle(STD_OUTPUT_HANDLE, h) };
        }
        if let Some(h) = saved_err {
            let _ = unsafe { SetStdHandle(STD_ERROR_HANDLE, h) };
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn attach_parent_console_if_present() {}

fn resolve_client_log_path() -> Option<PathBuf> {
    if let Ok(raw) = std::env::var("DMRUN_CLIENT_LOG") {
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || trimmed.eq_ignore_ascii_case("0")
            || trimmed.eq_ignore_ascii_case("off")
            || trimmed.eq_ignore_ascii_case("none")
        {
            return None;
        }
        return Some(PathBuf::from(trimmed));
    }
    #[cfg(target_os = "windows")]
    {
        return dirs::data_local_dir().map(|d| d.join("DMRun").join("logs").join("client.log"));
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

fn open_client_log_file() -> Option<Arc<Mutex<std::fs::File>>> {
    let path = resolve_client_log_path()?;
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        if std::fs::create_dir_all(parent).is_err() {
            return None;
        }
    }
    let truncate = std::fs::metadata(&path)
        .map(|m| m.len() > MAX_CLIENT_LOG_BYTES)
        .unwrap_or(false);
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true);
    if truncate {
        opts.truncate(true);
    } else {
        opts.append(true);
    }
    opts.open(&path).ok().map(|f| Arc::new(Mutex::new(f)))
}

#[derive(Clone)]
struct TeeLogMakeWriter {
    file: Option<Arc<Mutex<std::fs::File>>>,
}

struct TeeLogWriter {
    file: Option<Arc<Mutex<std::fs::File>>>,
}

impl Write for TeeLogWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = std::io::stderr().write_all(buf);
        if let Some(file) = self.file.as_ref() {
            if let Ok(mut guard) = file.lock() {
                let _ = guard.write_all(buf);
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        let _ = std::io::stderr().flush();
        if let Some(file) = self.file.as_ref() {
            if let Ok(mut guard) = file.lock() {
                let _ = guard.flush();
            }
        }
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for TeeLogMakeWriter {
    type Writer = TeeLogWriter;

    fn make_writer(&'a self) -> Self::Writer {
        TeeLogWriter {
            file: self.file.clone(),
        }
    }
}

fn main() {
    mark_process_start();
    attach_parent_console_if_present();

    let log_file = open_client_log_file();
    let has_log_file = log_file.is_some();
    let make_writer = TeeLogMakeWriter { file: log_file };
    tracing_subscriber::fmt()
        .with_writer(make_writer)
        .with_ansi(!has_log_file)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                tracing_subscriber::EnvFilter::new("info,wgpu_core=warn,wgpu_hal=error,naga=warn")
            }),
        )
        .init();

    let opts = match LaunchOptions::parse_args(std::env::args().skip(1)) {
        Ok(CliCommand::Help) => {
            print_help();
            return;
        }
        Ok(CliCommand::Version) => {
            println!("dmrun-client {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Ok(CliCommand::Run(opts)) => opts,
        Err(err) => {
            tracing::error!("CLI argument error: {err}");
            eprintln!("{err}\n");
            print_help();
            std::process::exit(2);
        }
    };

    if let Err(err) = DmrunApp::run(opts) {
        tracing::error!("DMRun Native Client error: {err}");
        eprintln!("DMRun Native Client error: {err}");
        std::process::exit(1);
    }
}

fn print_help() {
    println!(
        "DMRun Native Desktop Client v{}\n\
         Cross-platform Vulkan / DX12 / Metal 3A GPU client for DMRun / Space Station 13\n\n\
         USAGE:\n\
           dmrun-client [ADDRESS] [OPTIONS]\n\n\
         OPTIONS:\n\
           -c, --connect <URL>           Connect directly (https://, http://, ws://, wss://, dmrun://, dmrun://studio?tool=dmi|gags|dmm|dev)\n\
               --game-window             Launch directly in dedicated Game Window mode (spawned by Launcher)\n\
               --title <TITLE>           Override station display title for --game-window\n\
               --session-stdin           Read one JSON auth/session override line from stdin on startup\n\
           -k, --key <NAME>              Player name / ckey for legacy auth servers\n\
               --theme dark|light        Override the UI theme for this run\n\
               --headless-gpu            True headless offscreen GPU mode (ZERO OS/X11/Wayland windows)\n\
               --headless-fps <N>        Cap headless GPU render FPS (default: 30, 0 = uncapped; --benchmark-frames stays uncapped)\n\
               --require-discrete-gpu    Fail with error if wgpu does not select a hardware DiscreteGpu\n\
               --agent-api <PORT>        Start loopback HTTP/JSON agent control API on 127.0.0.1:<PORT> (zero OS windows)\n\
               --radiance-cascades       Enable real-time 2D Radiance Cascades GI (Ctrl+Alt+F8 toggles at runtime)\n\
               --benchmark-frames <N>    Render N GPU frames, print/save JSON telemetry, and exit 0\n\
               --report-json <PATH>      Write structured JSON telemetry report to PATH\n\
               --screenshot <PATH.png>   Capture final rendered GPU framebuffer to PNG\n\
               --synthetic-scene         Use high-density 2,000-sprite + GPU compute particle stress scene\n\
               --synthetic-sprites <N>   Sprite count for --synthetic-scene (default: 2000)\n\
               --synthetic-particles <N> GPU compute particle count for --synthetic-scene (default: 2048)\n\
               --viewport <WxH>          Explicit offscreen viewport resolution (default: 1280x800)\n\
               --wait-ms <MS>            Settle wait after first live view before measuring\n\
               --command <CMD>           Send verb/command once connected (repeatable)\n\
               --auto-observe            Auto-accept lobby observe=1 link/prompt for station testing\n\
               --legacy-winit            Use legacy winit/egui window host instead of Linux GTK WebView overlay\n\
               --register-protocol       Register OS dmrun:// & dmruns:// protocol handlers and exit\n\
           -h, --help                    Print this help message\n\
           -V, --version                 Print version\n",
        env!("CARGO_PKG_VERSION")
    );
}
