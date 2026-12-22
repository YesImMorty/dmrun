use super::*;

/// Default headless GPU frame-rate cap (FPS) when `--headless-gpu` / `--agent-api` is active
/// without `--benchmark-frames` so headless AI clients never saturate the host GPU at 600+ FPS.
pub const DEFAULT_HEADLESS_FPS: u32 = 30;

/// Resolve the effective headless GPU frame-rate cap in FPS (`0` = uncapped).
///
/// - Benchmark mode (`is_benchmark == true`, i.e., `--benchmark-frames` specified) always stays
///   uncapped (`0`) so benchmark frame timings are never distorted by sleep pacing.
/// - Otherwise, `None` defaults to [`DEFAULT_HEADLESS_FPS`] (`30` FPS), `Some(0)` stays uncapped,
///   and positive values are clamped to `1..=1000`.
#[inline]
pub fn resolve_headless_fps(explicit: Option<u32>, is_benchmark: bool) -> u32 {
    if is_benchmark {
        return 0;
    }
    match explicit {
        None => DEFAULT_HEADLESS_FPS,
        Some(0) => 0,
        Some(fps) => fps.clamp(1, 1000),
    }
}

/// Compute the per-frame pacing budget (`Duration`) for headless GPU rendering.
///
/// Returns `None` when uncapped (`0` FPS or benchmark mode), or `Some(1.0 / fps)` otherwise.
#[inline]
pub fn compute_headless_frame_interval(
    explicit: Option<u32>,
    is_benchmark: bool,
) -> Option<Duration> {
    let fps = resolve_headless_fps(explicit, is_benchmark);
    if fps == 0 {
        None
    } else {
        Some(Duration::from_secs_f64(1.0 / f64::from(fps)))
    }
}

/// Advance the phase-locked headless render deadline without drift or burst catch-up.
///
/// - Normal fast frames (`elapsed < budget`) stay phase-locked on `prev_due + budget` so average
///   pacing matches the requested FPS without accumulating timer slack.
/// - If a frame ran longer than `budget` or woke late after a blocking HTTP command, returns
///   `(frame_start + budget).max(now_after)` so remaining wait is `budget.saturating_sub(elapsed)`
///   with zero catch-up burst.
#[inline]
pub fn advance_headless_frame_deadline(
    prev_due: Instant,
    frame_start: Instant,
    now_after: Instant,
    budget: Duration,
) -> Instant {
    let grid_next = prev_due + budget;
    if grid_next > now_after {
        grid_next
    } else {
        let from_start = frame_start + budget;
        if from_start > now_after {
            from_start
        } else {
            now_after
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliCommand {
    Help,
    Version,
    Run(LaunchOptions),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchOptions {
    pub theme: Option<ThemeMode>,
    pub initial_address: Option<String>,
    /// Launch directly into a dedicated replay player Game Window for a `.dmrec` file or URL.
    pub initial_replay: Option<String>,
    /// Optional asset server base URL override paired with `--replay`.
    pub initial_replay_assets: Option<String>,
    /// Optional Studio persona requested via `dmrun://studio?tool=...` or `dmrun://studio/<tool>`.
    pub initial_studio_persona: Option<String>,
    pub initial_player: Option<String>,
    /// Launch directly in dedicated Game Window mode (spawned by Launcher on Connect).
    pub game_window: bool,
    /// Optional explicit station display title for `--game-window`.
    pub initial_title: Option<String>,
    /// Read one JSON line with ephemeral `{session_token, player_name, title}` from stdin at startup.
    pub session_stdin: bool,
    /// True offscreen headless GPU mode: skips `winit::EventLoop` and creates ZERO OS windows.
    pub headless_gpu: bool,
    /// Optional frame-rate cap (FPS) for headless GPU mode (`--headless-fps <N>`).
    /// `None` defaults to `30` FPS in non-benchmark headless GPU / Agent API mode;
    /// `Some(0)` runs uncapped. `--benchmark-frames` always stays uncapped.
    pub headless_fps: Option<u32>,
    /// Fail immediately with an explicit error if the selected wgpu adapter is not a hardware `DiscreteGpu`.
    pub require_discrete_gpu: bool,
    /// Enable optional 2D Radiance Cascades Global Illumination at startup (`F8` toggles at runtime).
    pub radiance_cascades: bool,
    /// Run `N` real GPU-rendered frames, write telemetry JSON / optional PNG screenshot, and exit 0.
    pub benchmark_frames: Option<u32>,
    /// Output path for structured benchmark JSON telemetry report.
    pub report_json: Option<PathBuf>,
    /// Output path for GPU framebuffer PNG capture on the final benchmark frame.
    pub screenshot_path: Option<PathBuf>,
    /// Populate a high-density synthetic SS13 station scene (default 2,000 sprites + GPU particles + GI).
    pub synthetic_scene: bool,
    /// Sprite count for `--synthetic-scene` (default 2000).
    pub synthetic_sprites: Option<usize>,
    /// Active GPU compute particle slots for `--synthetic-scene` (default 2048).
    pub synthetic_particles: Option<u32>,
    /// Optional explicit offscreen viewport size `[width, height]` in headless/benchmark mode.
    pub viewport_size: Option<[u32; 2]>,
    /// Optional settle wait in milliseconds after receiving the first live view before measuring.
    pub live_settle_ms: Option<u64>,
    /// Optional verb/command strings sent once after connecting in automated headless/benchmark runs.
    pub startup_commands: Vec<String>,
    /// Automatically click any `observe=1` lobby link and confirm observe prompts (for headless SS13 station testing).
    pub auto_observe: bool,
    /// Render the AAA Launcher UI offscreen via `--headless-gpu` and save PNG to this path (zero OS windows).
    pub launcher_screenshot: Option<PathBuf>,
    /// Render the redesigned In-Game Workspace UI offscreen via `--headless-gpu` and save PNG to this path (zero OS windows).
    pub workspace_screenshot: Option<PathBuf>,
    /// Open the Account Sign-In modal automatically when rendering `--launcher-screenshot`.
    pub open_auth_preview: bool,
    /// Start the loopback HTTP/JSON Agent Control API (`127.0.0.1:<port>`) in headless GPU mode.
    pub agent_api_port: Option<u16>,
    /// Register OS `dmrun://` & `dmruns://` protocol handlers for the current user and exit 0.
    pub register_protocol: bool,
    /// Force legacy `winit` + `egui` interactive window host on Linux instead of `LinuxGtkOverlayHost`.
    pub legacy_winit: bool,
}

/// Parse a `dmrun://studio` or `dmruns://studio` URI into a Studio persona string
/// (`"atelier"`, `"atelier-dmi"`, `"atelier-gags"`, `"atelier-dmm"`, `"atelier-world"`, `"developer"`, `"operator"`,
/// or `"overview"`). Returns `None` for normal server URLs (including `dmrun://studio:8380` or
/// `dmrun://studio.example.com`).
pub fn parse_studio_deep_link(input: &str) -> Option<String> {
    let raw = input.trim();
    if raw.len() < "dmrun://studio".len() {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    if !(lower.starts_with("dmrun://") || lower.starts_with("dmruns://")) {
        return None;
    }
    let parsed = url::Url::parse(raw).ok()?;
    let host = parsed.host_str()?;
    if !host.eq_ignore_ascii_case("studio") || parsed.port().is_some() {
        return None;
    }

    let query_tool = parsed.query_pairs().find_map(|(k, v)| {
        let key = k.trim();
        if key.eq_ignore_ascii_case("tool") || key.eq_ignore_ascii_case("persona") {
            let val = v.trim();
            (!val.is_empty()).then(|| val.to_string())
        } else {
            None
        }
    });
    let path_tool = parsed
        .path_segments()
        .and_then(|mut segs| segs.find(|s| !s.trim().is_empty()))
        .map(|s| s.trim().to_string());

    let raw_tool = query_tool.or(path_tool).unwrap_or_default();
    Some(normalize_studio_deep_link_persona(&raw_tool).to_string())
}

fn normalize_studio_deep_link_persona(raw: &str) -> &'static str {
    match raw
        .trim()
        .trim_start_matches('#')
        .to_ascii_lowercase()
        .as_str()
    {
        "dmi" | "atelier-dmi" | "sprite" | "sprites" => "atelier-dmi",
        "gags" | "atelier-gags" | "palette" => "atelier-gags",
        "world" | "atelier-world" => "atelier-world",
        "dmm" | "atelier-dmm" | "map" | "maps" => "atelier-dmm",
        "dev" | "developer" | "code" => "developer",
        "operator" | "tgs" | "fleet" | "server" => "operator",
        "overview" | "home" => "overview",
        "atelier" | "" => "atelier",
        _ => "atelier",
    }
}

impl LaunchOptions {
    /// Returns true when this process should boot directly into a dedicated Game Window
    /// rather than the standalone Launcher window.
    pub fn is_game_window_mode(&self) -> bool {
        self.game_window
            || self.initial_address.is_some()
            || self.initial_replay.is_some()
            || self.synthetic_scene
    }

    /// Resolve effective headless GPU FPS cap (`0` = uncapped; defaults to `30` when not benchmarking).
    #[inline]
    pub fn effective_headless_fps(&self) -> u32 {
        resolve_headless_fps(self.headless_fps, self.benchmark_frames.is_some())
    }

    /// Compute the headless GPU frame pacing interval (`None` = uncapped).
    #[inline]
    pub fn headless_frame_interval(&self) -> Option<Duration> {
        compute_headless_frame_interval(self.headless_fps, self.benchmark_frames.is_some())
    }

    pub fn parse_args<I, S>(args: I) -> Result<CliCommand, String>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut iter = args.into_iter().map(Into::into);
        let mut opts = LaunchOptions::default();

        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "-h" | "--help" => return Ok(CliCommand::Help),
                "-V" | "--version" => return Ok(CliCommand::Version),
                "--connect" | "-c" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "Missing value for --connect".to_string())?;
                    if let Some(persona) = parse_studio_deep_link(&val) {
                        opts.initial_studio_persona = Some(persona);
                    } else {
                        opts.initial_address = Some(val);
                    }
                }
                "--game-window" => {
                    opts.game_window = true;
                }
                "--replay" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "Missing value for --replay".to_string())?;
                    opts.initial_replay = Some(val);
                }
                "--replay-assets" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "Missing value for --replay-assets".to_string())?;
                    opts.initial_replay_assets = Some(val);
                }
                "--title" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "Missing value for --title".to_string())?;
                    opts.initial_title = Some(val);
                }
                "--session-stdin" => {
                    opts.session_stdin = true;
                }
                "--key" | "--name" | "-k" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "Missing value for --key".to_string())?;
                    opts.initial_player = Some(val);
                }
                "--theme" => {
                    opts.theme = Some(match iter.next().as_deref() {
                        Some("dark") => ThemeMode::Dark,
                        Some("light") => ThemeMode::Light,
                        _ => return Err("--theme requires dark or light".into()),
                    });
                }
                "--headless-gpu" => {
                    opts.headless_gpu = true;
                }
                "--headless-fps" => {
                    let raw = iter.next().unwrap_or_default();
                    match raw.parse::<u32>() {
                        Ok(fps) => opts.headless_fps = Some(fps),
                        Err(_) => {
                            return Err(format!(
                                "Invalid value for --headless-fps: '{raw}' (expected non-negative integer, 0 = uncapped)"
                            ));
                        }
                    }
                }
                s if s.starts_with("--headless-fps=") => {
                    let raw = &s["--headless-fps=".len()..];
                    match raw.parse::<u32>() {
                        Ok(fps) => opts.headless_fps = Some(fps),
                        Err(_) => {
                            return Err(format!(
                                "Invalid value for --headless-fps: '{raw}' (expected non-negative integer, 0 = uncapped)"
                            ));
                        }
                    }
                }
                "--require-discrete-gpu" => {
                    opts.require_discrete_gpu = true;
                }
                "--radiance-cascades" => {
                    opts.radiance_cascades = true;
                }
                "--synthetic-scene" => {
                    opts.synthetic_scene = true;
                }
                "--benchmark-frames" => {
                    let raw = iter.next().unwrap_or_default();
                    match raw.parse::<u32>() {
                        Ok(n) if n > 0 => opts.benchmark_frames = Some(n),
                        _ => {
                            return Err(format!(
                                "Invalid value for --benchmark-frames: '{raw}' (expected positive integer)"
                            ));
                        }
                    }
                }
                "--synthetic-sprites" => {
                    let raw = iter.next().unwrap_or_default();
                    match raw.parse::<usize>() {
                        Ok(n) if n > 0 => opts.synthetic_sprites = Some(n),
                        _ => {
                            return Err(format!("Invalid value for --synthetic-sprites: '{raw}'"));
                        }
                    }
                }
                "--synthetic-particles" => {
                    let raw = iter.next().unwrap_or_default();
                    match raw.parse::<u32>() {
                        Ok(n) => opts.synthetic_particles = Some(n),
                        _ => {
                            return Err(format!(
                                "Invalid value for --synthetic-particles: '{raw}'"
                            ));
                        }
                    }
                }
                "--report-json" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "Missing value for --report-json".to_string())?;
                    opts.report_json = Some(PathBuf::from(val));
                }
                "--screenshot" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "Missing value for --screenshot".to_string())?;
                    opts.screenshot_path = Some(PathBuf::from(val));
                }
                "--viewport" => {
                    let raw = iter.next().unwrap_or_default();
                    if let Some((w, h)) = raw.split_once('x').or_else(|| raw.split_once('X')) {
                        if let (Ok(wi), Ok(hi)) = (w.parse::<u32>(), h.parse::<u32>()) {
                            if wi >= 64 && hi >= 64 {
                                opts.viewport_size = Some([wi, hi]);
                                continue;
                            }
                        }
                    }
                    return Err(format!(
                        "Invalid value for --viewport: '{raw}' (expected WxH, e.g. 1280x800)"
                    ));
                }
                "--wait-ms" => {
                    let raw = iter.next().unwrap_or_default();
                    match raw.parse::<u64>() {
                        Ok(ms) => opts.live_settle_ms = Some(ms),
                        Err(_) => {
                            return Err(format!("Invalid value for --wait-ms: '{raw}'"));
                        }
                    }
                }
                "--command" => {
                    let cmd = iter
                        .next()
                        .ok_or_else(|| "Missing value for --command".to_string())?;
                    opts.startup_commands.push(cmd);
                }
                "--auto-observe" => {
                    opts.auto_observe = true;
                }
                "--launcher-screenshot" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "Missing value for --launcher-screenshot".to_string())?;
                    opts.launcher_screenshot = Some(PathBuf::from(val));
                }
                "--workspace-screenshot" => {
                    let val = iter
                        .next()
                        .ok_or_else(|| "Missing value for --workspace-screenshot".to_string())?;
                    opts.workspace_screenshot = Some(PathBuf::from(val));
                }
                "--open-auth-preview" => {
                    opts.open_auth_preview = true;
                }
                "--agent-api" => {
                    let raw = iter.next().unwrap_or_default();
                    match raw.parse::<u16>() {
                        Ok(port) => opts.agent_api_port = Some(port),
                        Err(_) => {
                            return Err(format!(
                                "Invalid value for --agent-api: '{raw}' (expected TCP port 0..=65535)"
                            ));
                        }
                    }
                }
                "--register-protocol" => {
                    opts.register_protocol = true;
                }
                "--legacy-winit" => {
                    opts.legacy_winit = true;
                }
                other
                    if !other.starts_with('-')
                        && opts.initial_address.is_none()
                        && opts.initial_replay.is_none()
                        && opts.initial_studio_persona.is_none() =>
                {
                    if let Some(persona) = parse_studio_deep_link(other) {
                        opts.initial_studio_persona = Some(persona);
                    } else if other.to_ascii_lowercase().ends_with(".dmrec") {
                        opts.initial_replay = Some(other.to_string());
                    } else {
                        opts.initial_address = Some(other.to_string());
                    }
                }
                other => {
                    return Err(format!("Unknown argument: {other}"));
                }
            }
        }

        Ok(CliCommand::Run(opts))
    }
}
