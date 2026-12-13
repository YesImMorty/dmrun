#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use dmrun_client::app::{CliCommand, DmrunApp, LaunchOptions};

#[cfg(all(target_os = "windows", feature = "webview"))]
fn attach_parent_console_if_present() {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{FILE_TYPE_UNKNOWN, GetFileType};
    use windows::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE,
        STD_OUTPUT_HANDLE, SetStdHandle,
    };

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

    // Preserve already-redirected stdout/stderr pipes (e.g. PowerShell `>` or CI harnesses)
    // while attaching interactive parent consoles for `--help`/`--version`/CLI invocations.
    let saved_out = valid_redirected_handle(STD_OUTPUT_HANDLE);
    let saved_err = valid_redirected_handle(STD_ERROR_HANDLE);
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_ok() {
        if let Some(h) = saved_out {
            let _ = unsafe { SetStdHandle(STD_OUTPUT_HANDLE, h) };
        }
        if let Some(h) = saved_err {
            let _ = unsafe { SetStdHandle(STD_ERROR_HANDLE, h) };
        }
    }
}

#[cfg(not(all(target_os = "windows", feature = "webview")))]
fn attach_parent_console_if_present() {}

fn main() {
    attach_parent_console_if_present();

    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                tracing_subscriber::EnvFilter::new("info,wgpu_core=warn,wgpu_hal=warn,naga=warn")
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
            eprintln!("{err}\n");
            print_help();
            std::process::exit(2);
        }
    };

    if let Err(err) = DmrunApp::run(opts) {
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
