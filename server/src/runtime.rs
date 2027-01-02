//! World startup, tick loop and ordered shutdown.
use super::*;

pub(crate) mod boot;
mod events;
mod idle_reboot;
mod listeners;
mod world_files;

// Before world/New completes there is no valid image to promote. In particular,
// do not pass a partially initialized heap to the snapshot serializer.
fn boot_or_restart(vm: &mut interp::Vm, maps: &[PathBuf]) -> anyhow::Result<()> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| vm.boot(maps))) {
        Ok(r) => r,
        Err(p) if p.is::<standby::WorldReboot>() => {
            vm.finish_world();
            vm.flush_savefiles_at_exit().map_err(|e| anyhow::anyhow!(e.msg))?;
            crate::reboot()
        }
        Err(p) => std::panic::resume_unwind(p),
    }
}

pub(super) fn run(settings: ResolvedRunSettings) -> anyhow::Result<()> {
    let _world_lease = rollout::acquire_world_lease()?;
    use metrics::{RoundPhase, RoundTick, Startup};
    let args: Vec<_> = std::env::args().collect();
    let warm_mode = standby::configure(&args, &settings.toml.config.warm_standby)?;
    let dme = settings.dme.as_path();
    let http_port = settings.http_port;
    let byond_native_port = settings.byond_native_port;
    if let Some(cfg_path) = settings.toml.path.as_deref() {
        eprintln!("[config] loaded {}", cfg_path.display());
    }
    // Snapshot DMRUN_HUB_URL before applying [sso] defaults so legacy Hub SSO URLs
    // never accidentally enable Hub directory heartbeats.
    let env_hub_url_snapshot = crate::settings::env_var("DMRUN_HUB_URL").ok();
    apply_sso_env_defaults(&settings.toml.config.sso);
    net::set_toml_server_branding(toml_server_branding(&settings.toml.config.server));
    let live_branding: net::LiveServerBranding = Arc::new(std::sync::RwLock::new(
        net::ServerBranding::from_env_and_cli(settings.server_name.as_deref()),
    ));

    let mut admission_args = args.clone();
    if settings.behind_proxy
        && !admission_args
            .iter()
            .any(|s| matches!(s.as_str(), "--behind-proxy" | "--no-localhost-trust"))
    {
        admission_args.push("--behind-proxy".into());
    }
    if let Some(max_p) = settings.max_players {
        if !admission_args.iter().any(|s| s == "--max-players") {
            admission_args.push("--max-players".into());
            admission_args.push(max_p.to_string());
        }
    }
    net::admission::configure(&admission_args)?;
    let asset_cdn = args
        .iter()
        .position(|arg| arg == "--asset-cdn-url")
        .map(|i| net::AssetCdn::parse(args.get(i + 1).context("--asset-cdn-url requires a URL")?))
        .transpose()?;
    let Some(world_files::WorldFiles {
        record_replay_path,
        save_snapshot_path,
        load_snapshot_path,
        replay_file,
        replay_verify,
        max_ticks,
        replay_checkpoint_interval,
        allow_snapshot_fallback,
    }) = world_files::parse(&args, _world_lease.is_some())?
    else {
        return Ok(());
    };
    let replay_cfg = replay_visual::configure(
        settings.toml.config.replay.clone(),
        &args,
        std::path::absolute(dme)?.parent().unwrap(),
    )?;
    if let Err(e) = replay_visual::recover_pending() {
        eprintln!("[replay] startup recovery: {e:#}");
    }
    let record_replay_path = record_replay_path.or_else(|| {
        (replay_file.is_none() && replay_cfg.enabled && replay_cfg.mode != "visual")
            .then(|| replay_cfg.dir.join(format!("{}.dmreplay", replay_visual::stem())))
    });
    world_files::validate_outputs(&record_replay_path, &load_snapshot_path, &save_snapshot_path)?;
    let outputs = (
        record_replay_path.clone(),
        load_snapshot_path.clone(),
        save_snapshot_path.clone(),
    );
    let check_world_outputs = move || world_files::validate_outputs(&outputs.0, &outputs.1, &outputs.2);

    shutdown::install().context("install shutdown signal handlers")?;
    net::probe().set_booting();
    let mut profile_out = profiler::init_from_env();
    let t0 = Instant::now();
    let round = &metrics::global().round;
    let effective_seed = if let Some(ref rf) = replay_file {
        replay::seed_rng(rf.boot_seed());
        Some(rf.header.random_seed)
    } else if let Some(raw) = crate::settings::env_var_os("DMRUN_RANDOM_SEED") {
        let n = raw
            .to_str()
            .and_then(|s| s.parse::<u64>().ok())
            .context("DMRUN_RANDOM_SEED must be an unsigned integer")?;
        replay::seed_rng(n);
        Some(n)
    } else if record_replay_path.is_some() {
        let n = replay::generate_seed();
        replay::seed_rng(n);
        Some(n)
    } else {
        None
    };
    let boot = std::time::SystemTime::now();
    let hot_reload_cfg = hot_reload::HotReloadConfig::from_args_and_env(&args, |k| {
        crate::settings::env_var(k).ok()
    })?;
    let auto_reboot_idle_secs = parse_auto_reboot_idle_secs(
        &args,
        crate::settings::env_var("DMRUN_AUTO_REBOOT_IDLE_SECS").ok().as_deref(),
    )?;
    // Keep the supplied DME's directory when the file itself is a symlink.
    // Resolving the file would send game writes to the target's directory.
    let parent = dme
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let dme_dir = parent.canonicalize()?;
    let cwd = std::env::current_dir()?;
    let cli_map_args = parse_cli_flag_list(&args, "--map")?;
    let cli_maps = resolve_cli_map_overrides(&cli_map_args, &cwd, &dme_dir)?;
    let config = compat::load_config(&dme_dir)?;
    let defines = build_predefines(&config.defines, &settings.extra_defines);
    let lenient = settings.lenient;

    let mut history = None;
    let mut declared_resources = Vec::new();
    eprintln!("[boot] compiling {} ...", dme.display());
    let (ctx, tree, outputs) = load_with_history(
        dme,
        &defines,
        args.iter().any(|arg| arg == "--allow-parse-errors"),
        lenient,
        Some(&mut declared_resources),
        Some(&mut history),
    )?;
    let sources = standby::Sources::new(dme, settings.toml.path.as_deref(), ctx);
    round.mark(Startup::Parsed, t0.elapsed());
    let headless = std::env::args().any(|a| a == "--headless") || replay_file.is_some();
    let mut flight =
        flight_recorder::Recorder::start(settings.toml.config.flight_recorder.clone(), &dme_dir, headless)?;
    let deployment = if headless { None } else { rollout::configure()? };
    let held_at_start = !headless && net::admission::verifying();
    if held_at_start {
        require_includes(&outputs)?;
    }
    let skins = outputs
        .skins
        .iter()
        .map(std::path::absolute)
        .collect::<std::io::Result<Vec<_>>>()?;
    let maps = if !cli_maps.is_empty() {
        eprintln!(
            "[boot] overriding startup maps with {} --map argument(s)",
            cli_maps.len()
        );
        cli_maps
    } else {
        outputs.maps
    };
    replay_visual::set_source(&maps, &args);
    let skin_source = if skins.is_empty() {
        None
    } else {
        skin::read_interfaces(&skins)
            .map_err(|e| eprintln!("[skin] {e:#}"))
            .ok()
    };
    host_ops::startup(&dme_dir, &args)?;
    let dme = dme_dir.join(dme.file_name().context("DME has no filename")?);
    let _ = START_DME.set(dme.to_string_lossy().into_owned());
    // BYOND runs with the .dmb's directory as the working directory.
    let gags_cache = compiled_cache::enabled()
        .then(|| compiled_cache::directory(&dme_dir))
        .and_then(|dir| std::path::absolute(dir.join("gags")).ok());
    std::env::set_current_dir(&dme_dir)?;
    eprintln!("[parse] {} in {:.2?}", dme.display(), t0.elapsed());
    let catalogs = i18n::load_dir(&dme_dir.join("i18n"));
    let skin_fonts = serde_json::json!(skin::fonts(&declared_resources));
    let skin_json = skin_source.as_deref().and_then(|text| {
        let mut skin = skin::parse(text).map_err(|e| eprintln!("[skin] {e}")).ok()?;
        skin["fonts"] = skin_fonts.clone();
        Some(skin)
    });
    anyhow::ensure!(
        !held_at_start || skins.is_empty() || skin_json.is_some(),
        "invalid startup interface"
    );
    let skin_source = skin_source.filter(|_| skin_json.is_some());
    let mut vm = Box::new(interp::Vm::new(ctx, tree, dme_dir.clone(), catalogs.clone()));
    let bind = if headless {
        None
    } else {
        parse_cli_flag_str(&args, "--bind")?.or_else(|| crate::settings::env_var("DMRUN_BIND").ok())
    };
    let bind_ip = game_bind_ip(bind.as_deref())?;
    let game_ready = if headless {
        None
    } else {
        readiness::Signal::configured(&vm)?
    };
    let mut awaiting_startup = game_ready.is_some() || held_at_start;
    if awaiting_startup {
        // Install before the first listener can reserve a slot, including the
        // legacy WebSocket port and native BYOND connections.
        net::admission::set_initializing(true);
    }
    let start_paused = args.iter().any(|a| a == "--start-paused");
    let need_fingerprint = record_replay_path.is_some()
        || replay_file.is_some()
        || save_snapshot_path.is_some()
        || load_snapshot_path.is_some();
    let mut world_fingerprint: Option<[u8; 32]> =
        need_fingerprint.then(|| replay::compute_world_fingerprint(&dme, ctx, tree, &defines, &maps));
    // Verification must fail before running world/New or any recorded input.
    if let Some(rf) = replay_file.as_ref() {
        let fp = world_fingerprint.unwrap();
        if rf.header.dme_fingerprint != fp {
            anyhow::ensure!(!replay_verify, "replay world fingerprint differs from recording");
            eprintln!(
                "[replay] warning: world fingerprint differs from recording (recorded={}.., current={}..)",
                &replay::hex32(&rf.header.dme_fingerprint)[..16],
                &replay::hex32(&fp)[..16],
            );
        }
        if replay_verify {
            rf.require_checkpoints(max_ticks)?;
        }
    }
    if standby::enabled() || save_snapshot_path.is_some() || load_snapshot_path.is_some() || start_paused || !headless {
        // Capture proc-static AST addresses before `vm.boot` prunes compiled proc bodies.
        snapshot::capture_proc_static_index(tree);
    }
    let shell = boot::VmShell {
        headless,
        gags_cache,
        config: &config,
        settings: &settings,
        skin: skin_json.as_ref(),
        capture_logs: record_replay_path.is_some() || replay_file.is_some(),
    };
    let mut resources = boot::Resources::default();
    shell.install(&mut vm, &declared_resources, Some(&mut resources))?;
    let auth_mode_fallback = settings
        .toml
        .config
        .server
        .auth_mode
        .clone()
        .or_else(|| config.auth_mode.clone());
    let auth_mode = auth::mode(&args, auth_mode_fallback)?;
    if !headless {
        auth::configure(&dme_dir.join("data"), &auth_mode, byond_native_port)?;
    }
    let dme_stem = dme.file_stem().and_then(|s| s.to_str()).unwrap_or("dmrun");
    let explicit_hub_cli = args.iter().any(|a| a == "--hub" || a.starts_with("--hub="));
    let mut hub_heartbeat_cfgs = if headless || (ops_guards::invisible_mode() && !explicit_hub_cli) {
        Vec::new()
    } else {
        let auth_cfg = auth::config(auth::http_service());
        net::HubHeartbeatConfig::from_args_env_and_toml_all(
            &args,
            http_port,
            &dme_dir,
            dme_stem,
            &auth_cfg,
            &settings.toml.config,
            env_hub_url_snapshot,
        )?
    };
    let mut reload = if headless {
        None
    } else {
        Some(hot_reload::Runtime::start(
            &dme,
            &vm,
            history.context("missing boot directive journal")?,
            &defines,
            skins,
            skin_json.as_ref(),
            hot_reload_cfg,
            boot,
        )?)
    };
    round.mark(Startup::VmPrepared, t0.elapsed());
    standby::BootReadTracker::begin();
    let mut loaded_from_snapshot = false;
    if let Some(snap_path) = load_snapshot_path.as_deref() {
        // A matching snapshot may have been made by an unmanaged world
        // that tolerated a malformed DMM. Restore bypasses Vm::boot.
        if held_at_start {
            world::check_startup_maps(&maps)?;
        }
        let fp = world_fingerprint.unwrap();
        match snapshot::load_and_restore(&mut vm, snap_path, &fp, &maps) {
            Ok(summary) => {
                loaded_from_snapshot = true;
                eprintln!(
                    "[snapshot] restored {} ({} objs, {} lists, {} bytes, {:.1} ms, hash={}..)",
                    summary.path.display(),
                    summary.live_objs,
                    summary.list_count,
                    summary.file_bytes,
                    summary.elapsed.as_secs_f64() * 1000.0,
                    &replay::hex32(&summary.state_hash)[..16],
                );
            }
            Err(err) if !allow_snapshot_fallback => {
                return Err(anyhow::Error::new(err))
                    .with_context(|| format!("snapshot restore failed for {}", snap_path.display()));
            }
            Err(err) => {
                eprintln!("[snapshot] {err}; falling back to normal boot by explicit request");
                let fresh_catalogs = i18n::load_dir(&dme_dir.join("i18n"));
                vm = Box::new(interp::Vm::new(ctx, tree, dme_dir.clone(), fresh_catalogs));
                shell.install(&mut vm, &declared_resources, None)?;
                eprintln!("[boot] initializing world ({} maps) ...", maps.len());
                boot_or_restart(&mut vm, &maps)?;
            }
        }
    } else {
        eprintln!("[boot] initializing world ({} maps) ...", maps.len());
        boot_or_restart(&mut vm, &maps)?;
    }

    let reads = standby::BootReadTracker::finish();
    round.mark(Startup::WorldBoot, t0.elapsed());
    if let Some(rf) = replay_file {
        let player = replay::ReplayPlayer::new(rf, replay_verify, true);
        let report = player.run(&mut vm, max_ticks)?;
        let check = if replay_verify {
            format!("{} checkpoints verified", report.checkpoints_verified)
        } else {
            format!(
                "{} checkpoints observed, verification disabled",
                report.checkpoint_hashes.len()
            )
        };
        eprintln!(
            "[replay] completed {} ticks ({} input events, {}, {:.2?}, final_hash={})",
            report.ticks_executed,
            report.input_events_replayed,
            check,
            report.elapsed,
            replay::hex32(&report.final_hash),
        );
        vm.flush_savefiles_at_exit().map_err(|e| anyhow::anyhow!(e.msg))?;
        return Ok(());
    }

    let recording = record_replay_path.as_ref().map(|rec_path| {
        let seed = effective_seed.unwrap_or_else(replay::generate_seed);
        let mut recorder = replay::ReplayRecorder::new(
            rec_path.clone(),
            dme.to_string_lossy().into_owned(),
            world_fingerprint.unwrap(),
            seed,
            vm.tick_lag(),
            defines.clone(),
            replay_checkpoint_interval,
            true,
        );
        // Record tick-0 checkpoint so replay verifies boot determinism as well.
        recorder.record_checkpoint(&vm);
        recorder
    });

    let check_finish = check_world_outputs.clone();
    let finish_recording = move |recorder: Option<replay::ReplayRecorder>, vm: &interp::Vm| -> anyhow::Result<()> {
        if let Some(recorder) = recorder {
            // Files and directories can also be created by the running world.
            check_finish()?;
            let summary = recorder.finish(vm)?;
            eprintln!(
                "[replay] saved {} ({} ticks, {} events, {} checkpoints, {} bytes, final_hash={})",
                summary.path.display(),
                summary.total_ticks,
                summary.total_events,
                summary.checkpoints,
                summary.bytes_written,
                replay::hex32(&summary.final_hash),
            );
        }
        Ok(())
    };

    // Immediate post-boot snapshot save (when --ticks is omitted or 0).
    let mut deferred_save_snapshot = save_snapshot_path.clone();
    if let Some(snap_path) = save_snapshot_path.as_deref() {
        if max_ticks.is_none_or(|m| m == 0) {
            check_world_outputs()?;
            let unchanged = match load_snapshot_path.as_deref() {
                Some(input) if loaded_from_snapshot => same_world_file(input, snap_path)?,
                _ => false,
            };
            if !unchanged {
                world_files::save(&mut vm, snap_path, &dme, world_fingerprint.unwrap(), &defines)?;
            }
            deferred_save_snapshot = None;
            if headless || max_ticks == Some(0) {
                vm.flush_savefiles_at_exit().map_err(|e| anyhow::anyhow!(e.msg))?;
                return finish_recording(recording, &vm);
            }
        }
    }

    if let Some(recorder) = recording {
        replay::install_recorder(recorder);
    }

    // --fast: no clients to serve, so ticks run back to back (tests).
    let fast = std::env::args().any(|a| a == "--fast");
    let fast_init_env = crate::settings::env_var("DMRUN_FAST_INIT").ok();
    let fast_init_max_env = crate::settings::env_var("DMRUN_FAST_INIT_MAX_SECS").ok();
    let has_pending_startup_maps = start_paused && vm.startup_maps.pending()?;
    let subsystems_initializing = world::mapping_mode::world_subsystems_initializing(&vm);
    let wait_for_start_paused_init =
        start_paused && (has_pending_startup_maps || awaiting_startup || subsystems_initializing);
    let fast_init_enabled = !headless
        && !fast
        && (wait_for_start_paused_init || !start_paused)
        && parse_fast_init_enabled(&args, fast_init_env.as_deref());
    let fast_init_max_duration = parse_fast_init_max_duration(fast_init_max_env.as_deref());
    let mut accounts = if headless || auth::get().is_some() {
        None
    } else {
        Some(accounts::Accounts::open(&dme_dir.join("data")).context("load account database")?)
    };
    let (tx, rx) = channel();
    let input = if headless { None } else { Some(InputQueue::receive(rx)?) };
    let status: net::ServerStatus = Default::default();
    let mut hub_heartbeat: Option<net::HubHeartbeatHandle> = None;
    let mut ss14_handle: Option<net::ss14::Ss14Handle> = None;
    if !headless && !shutdown::requested() {
        ss14_handle = listeners::start(
            &mut vm,
            &settings,
            bind_ip,
            &dme,
            &dme_dir,
            resources,
            &declared_resources,
            skin_json.clone(),
            skin_fonts,
            skin_source,
            asset_cdn,
            &status,
            &tx,
            reload.as_ref().map(|r| r.admin.clone()),
            live_branding.clone(),
        )?;
        SERVING.store(true, std::sync::atomic::Ordering::Relaxed);
        metrics::global().set_up(true);
        round.mark(Startup::Listening, t0.elapsed());
        if awaiting_startup {
            eprintln!(
                "[boot] waiting for gameplay readiness (signal={}, supervised={held_at_start})",
                game_ready.is_some()
            );
        } else {
            vm.ext.sf.io_flush_all();
            net::probe().set_ready(0, 0, f64::from(vm.tick_lag()) * 100.0);
        }
        if !awaiting_startup && !hub_heartbeat_cfgs.is_empty() && !net::admission::verifying() {
            let cfgs = std::mem::take(&mut hub_heartbeat_cfgs);
            hub_heartbeat = Some(net::spawn_world_heartbeats(
                cfgs,
                status.clone(),
                Some(live_branding.clone()),
            ));
        }
        let host = if bind_ip.is_unspecified() {
            "localhost".to_owned()
        } else if bind_ip.is_ipv6() {
            format!("[{bind_ip}]")
        } else {
            bind_ip.to_string()
        };
        eprintln!("[net] open http://{host}:{http_port}/");
    }
    #[cfg(unix)]
    byond_native::listener::handover::drop_unused();
    let shared = vm.compiled_resources.clone();
    let native = vm.ext.native_resources.clone();
    let cache = vm.ext.rsc_cache.clone();
    let root = dme_dir.clone();
    let gags_cache = shell.gags_cache.clone();
    let capture_logs = shell.capture_logs;
    let files = ctx.clone_file_list();
    let make = Arc::new(move || {
        // Context has thread-local RefCells. Share only the immutable object tree.
        let ctx = std::rc::Rc::new(dm::Context::default());
        files.for_each(|p| {
            ctx.register_file(p);
        });
        let mut vm = Box::new(interp::Vm::from_context(
            interp::VmContext::Generation(ctx),
            tree,
            root.clone(),
            catalogs.clone(),
        ));
        boot::VmShell {
            headless,
            gags_cache: gags_cache.clone(),
            config: &config,
            settings: &settings,
            skin: skin_json.as_ref(),
            capture_logs,
        }
        .install(&mut vm, &declared_resources, None)?;
        vm.compiled_resources = shared.clone();
        vm.ext.native_resources = native.clone();
        Ok(vm)
    });
    standby::serve(
        vm,
        warm_mode,
        maps.clone(),
        sources,
        reads,
        input.clone(),
        make,
        Box::new(move |mut vm, planner, promoted| {
            let t0 = promoted.unwrap_or(t0);
            if promoted.is_some() {
                if let Some(path) = &record_replay_path {
                    let dest = path.with_file_name(format!("{}.dmreplay", replay_visual::stem()));
                    let seed = replay::active_rng_seed().context("missing round RNG seed")?;
                    let mut recorder = replay::ReplayRecorder::new(
                        dest,
                        dme.to_string_lossy().into_owned(),
                        world_fingerprint.unwrap(),
                        seed,
                        vm.tick_lag(),
                        defines.clone(),
                        replay_checkpoint_interval,
                        true,
                    );
                    if let Some(boot_seed) = planner.boot_seed {
                        recorder.record_event(vm.tick_count, replay::ReplayEvent::WarmStart { boot_seed });
                    }
                    recorder.record_checkpoint(vm);
                    replay::install_recorder(recorder);
                }
                if let Some(r) = reload.as_mut() {
                    r.reset_round();
                }
                awaiting_startup = false;
                cache.lock().unwrap().clear();
                vm.ext.rsc_cache = cache.clone();
                *status.lock().unwrap() = vm.server_status().to_string();
            }
            if headless || !awaiting_startup {
                replay_visual::begin(vm)?;
            }
            if let Some(recorder) = &mut flight {
                recorder.reset();
            }
            let mut ticks = 0u64;
            let mut loop_iters = 0u64;
            let mut tick_pacer = TickPacer::default();
            const START_PAUSED_INIT_MAX_DURATION: Duration = Duration::from_secs(90);
            let mut mapping = world::mapping_mode::MappingState::default();
            let mut pause_after_init = false;
            let mut pause_init_started_at: Option<Instant> = None;
            if start_paused {
                if wait_for_start_paused_init {
                    pause_after_init = true;
                    pause_init_started_at = Some(Instant::now());
                    mapping.initializing = true;
                    eprintln!("[mapping] waiting for world initialization before pausing (--start-paused)");
                } else {
                    mapping.paused = true;
                    eprintln!("[mapping] started paused (--start-paused)");
                }
            } else {
                mapping.initializing = vm.startup_maps.pending()? || awaiting_startup || subsystems_initializing;
            }

            let mut pending = HashMap::default();
            let mut conns: HashMap<u64, value::ObjId> = HashMap::default();
            let mut fast_init = FastInitBurst::new(
                fast_init_enabled && promoted.is_none(),
                !conns.is_empty(),
                Instant::now(),
                fast_init_max_duration,
            );
            if fast_init.is_active() {
                vm.set_fast_init_tick_budget_scale(FAST_INIT_TICK_BUDGET_SCALE);
            }
            let mut normal_since = (!fast_init.is_active()).then(Instant::now);
            if normal_since.is_some() {
                round.mark(Startup::Normal, t0.elapsed());
            }
            let mut waiting_for_view = true;
            let mut tick_times = Vec::with_capacity(600);
            let mut overruns = 0u64;
            let mut stats_start = Instant::now();
            const STAGED_BIN_CHECK_INTERVAL: Duration = Duration::from_secs(10);
            let mut staged_bin_pending = if headless { false } else { staged_binary_pending() };
            let mut last_staged_bin_check = Instant::now();
            let mut idle_reboot = idle_reboot::IdleReboot::default();
            let mut drained = None;
            let trace_ticks = crate::settings::env_var_os("DMRUN_TRACE_TICKS").is_some();
            let trace_phases = crate::settings::env_var_os("DMRUN_TRACE_PHASES").is_some();
            let heap_stats = crate::settings::env_var_os("DMRUN_HEAP_STATS").is_some();
            if let Some(start) = promoted {
                standby::admit_promoted(vm, start);
            }
            while !shutdown::requested() {
                loop_iters += 1;
                let start = Instant::now();
                vm.tick_start = start;
                vm.gc_exhausted_tick = 0;
                if flight.is_some() {
                    flight_recorder::begin_tick();
                }
                let prof_active = profiler::is_active();
                let timing = !headless || flight.is_some();
                let steady = !fast_init.is_active() && !mapping.paused && !mapping.initializing;
                let reload_start = (prof_active || flight.is_some()).then(Instant::now);
                if let Some(reload) = reload.as_mut() {
                    reload.tick(&mut vm, &conns);
                }
                let reload_dur = reload_start.map_or(Duration::ZERO, |t| t.elapsed());
                if flight.is_some() && reload_dur >= flight_recorder::SLOW_SPAN_THRESHOLD {
                    flight_recorder::record_slow_span("phase:hot_reload", reload_dur);
                }
                let input_start = (timing || prof_active).then(Instant::now);
                #[cfg(any(windows, target_os = "linux"))]
                let usage_start = trace_ticks.then(thread_usage).flatten();
                let tick_budget = Duration::from_secs_f32(vm.tick_lag() / 10.0);
                let (mut slice, oldest_input) = {
                    let queue = input.as_ref().map(|queue| queue.lock().unwrap());
                    let turns = queue.as_ref().map_or(0, |queue| queue.ready.len());
                    let oldest = queue
                        .filter(|_| trace_phases)
                        .map_or(Duration::ZERO, |queue| queue.oldest_input(start));
                    (InputSlice::new(start, tick_budget, conns.len(), turns), oldest)
                };
                if let Some(queue) = &input {
                    let round_ctx = vm.ctx.clone();
                    events::dispatch(
                        queue,
                        &mut slice,
                        &mut vm,
                        &mut pending,
                        &mut conns,
                        &tx,
                        &mut accounts,
                        &mut reload,
                        &mut mapping,
                        |needs_fingerprint| {
                            let fp = if needs_fingerprint {
                                *world_fingerprint.get_or_insert_with(|| {
                                    replay::compute_world_fingerprint(&dme, &round_ctx, tree, &defines, &maps)
                                })
                            } else {
                                world_fingerprint.unwrap_or([0u8; 32])
                            };
                            world::mapping_mode::MappingContext {
                                dme_path: &dme,
                                dme_dir: &dme_dir,
                                maps: &maps,
                                defines: &defines,
                                world_fingerprint: fp,
                            }
                        },
                    );
                }
                if shutdown::requested() {
                    break;
                }
                if let Some(summary) = fast_init.on_clients_connected(Instant::now(), !conns.is_empty()) {
                    vm.set_fast_init_tick_budget_scale(1.0);
                    log_fast_init_complete(summary);
                    normal_since = Some(start);
                    round.mark(Startup::Normal, t0.elapsed());
                }
                let input_done = (timing || trace_ticks || trace_phases).then(Instant::now);
                if flight.is_some() {
                    let (input_gc, _) = flight_recorder::take_input_gc();
                    if input_gc >= flight_recorder::SLOW_SPAN_THRESHOLD {
                        flight_recorder::record_slow_span("phase:input_gc", input_gc);
                    }
                }
                if prof_active {
                    let input_dur = input_start.map_or(Duration::ZERO, |t| t.elapsed());
                    profiler::set_pending_host_phases(reload_dur, input_dur);
                }
                let paused_idle = mapping.is_paused();
                let views = if paused_idle {
                    vm.flush_views()
                } else {
                    if mapping.step_budget > 0 {
                        mapping.step_budget -= 1;
                    }
                    vm.tick()
                };
                let loading_maps = held_at_start && awaiting_startup && vm.startup_maps.pending()?;
                let tick_done = (timing || trace_phases).then(Instant::now);
                vm.flush_extension_audit();
                if !paused_idle {
                    ticks += 1;
                }
                let dm_needs_reboot = reload.as_ref().is_some_and(|r| r.needs_reboot_pending());
                if !headless && last_staged_bin_check.elapsed() >= STAGED_BIN_CHECK_INTERVAL {
                    staged_bin_pending = staged_binary_pending();
                    last_staged_bin_check = Instant::now();
                }
                if !headless
                    && (if paused_idle {
                        loop_iters % 20 == 1
                    } else {
                        ticks % 10 == 1
                    })
                {
                    let mut status_val = vm.server_status();
                    apply_pending_reboot_status(&mut status_val, staged_bin_pending, dm_needs_reboot);
                    if let Some(ss14) = &ss14_handle {
                        let name = status_val["name"].as_str().unwrap_or("");
                        let players = status_val["players"].as_u64().unwrap_or(0) as u32;
                        let map_name = world::mapping_mode::read_live_map_name(vm);
                        let (round_id, run_level) = net::ss14::read_live_ss14_meta(vm);
                        ss14.update_status(net::ss14::Ss14LiveStatus {
                            name,
                            players,
                            map: map_name.as_deref(),
                            round_id,
                            run_level,
                        });
                    }
                    *status.lock().unwrap() = status_val.to_string();
                }
                // Run visual replay sampling inside the tick window before finalizing
                // `work_done` and `flight_recorder` so any `replay.visual_tick` slow span
                // (>2ms) is captured in incident reports instead of cleared next tick.
                replay_visual::tick(vm);
                let work_done = (timing || trace_ticks || trace_phases).then(Instant::now);
                let phases = timing.then(|| {
                    let vm_work = tick_done.unwrap() - input_done.unwrap();
                    RoundTick {
                        work: work_done.unwrap() - start,
                        budget: tick_budget,
                        input: input_done.unwrap() - input_start.unwrap(),
                        vm: vm_work.saturating_sub(views),
                        views: views.min(vm_work),
                        max_input_wait: slice.max_input_wait,
                    }
                });
                if let Some(recorder) = &mut flight {
                    let p = phases.as_ref().unwrap();
                    if p.views >= flight_recorder::SLOW_SPAN_THRESHOLD {
                        flight_recorder::record_slow_span("phase:views", p.views);
                    }
                    let periodic = work_done.unwrap().saturating_duration_since(tick_done.unwrap());
                    if periodic >= flight_recorder::SLOW_SPAN_THRESHOLD {
                        flight_recorder::record_slow_span("phase:periodic", periodic);
                    }
                    recorder.sample(
                        vm,
                        work_done.unwrap(),
                        p,
                        steady && !paused_idle && !mapping.paused && !net::admission::swapping(),
                    );
                }
                // Run warm-standby polling inside the tick window (after simulation &
                // player views, before sleeping to `start + tick`) so it uses idle tick
                // slack instead of stretching tick cadence and causing time dilation.
                // Defer spawning a next-round candidate until initial world startup
                // finishes so standby does not contend with boot/MC initialization.
                if !awaiting_startup
                    && !loading_maps
                    && !world::mapping_mode::world_subsystems_initializing(vm)
                {
                    planner.poll_with_vm(vm);
                }
                if standby::take_swap_request() {
                    vm.flush_extension_audit();
                    if let Err(e) = vm.flush_savefiles_at_exit() {
                        eprintln!("[standby] savefile flush failed before swap: {}", e.msg);
                    }
                    standby::request_reboot();
                }
                match ops_guards::check_memlimit_tick(Instant::now()) {
                    ops_guards::MemlimitAction::Ok => {}
                    ops_guards::MemlimitAction::Soft {
                        rss_bytes,
                        limit_bytes,
                        soft_bytes,
                    } => {
                        eprintln!(
                            "[dmrun] memlimit soft threshold reached: rss={} soft={} limit={}; purging allocator",
                            ops_guards::format_bytes(rss_bytes),
                            ops_guards::format_bytes(soft_bytes),
                            ops_guards::format_bytes(limit_bytes),
                        );
                        if vm.has_runnable_gc() {
                            let _ = vm.collect_garbage_budgeted(Duration::from_millis(10));
                        }
                        let _ = crate::purge_allocator();
                    }
                    ops_guards::MemlimitAction::Hard {
                        rss_bytes,
                        limit_bytes,
                    } => {
                        eprintln!(
                            "[dmrun] memlimit exceeded: rss={} limit={}; flushing state and exiting cleanly",
                            ops_guards::format_bytes(rss_bytes),
                            ops_guards::format_bytes(limit_bytes),
                        );
                        metrics::global().inc_memlimit_breaches();
                        MEMLIMIT_EXCEEDED.store(true, std::sync::atomic::Ordering::Release);
                        break;
                    }
                }
                if trace_ticks {
                    let end = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default();
                    let work = work_done.unwrap() - start;
                    #[cfg(target_os = "linux")]
                    if work >= tick_budget {
                        if let Some((a, b)) = usage_start.zip(thread_usage()) {
                            let micros = |t: libc::timeval| t.tv_sec as i64 * 1_000_000 + t.tv_usec as i64;
                            eprintln!("[tick-resource] tick={} user_us={} system_us={} voluntary={} involuntary={} minor_faults={} major_faults={}",
                        ticks, micros(b.ru_utime) - micros(a.ru_utime), micros(b.ru_stime) - micros(a.ru_stime),
                        b.ru_nvcsw - a.ru_nvcsw, b.ru_nivcsw - a.ru_nivcsw, b.ru_minflt - a.ru_minflt, b.ru_majflt - a.ru_majflt);
                        }
                    }
                    #[cfg(windows)]
                    if work >= tick_budget {
                        if let Some((a, b)) = usage_start.zip(thread_usage()) {
                            eprintln!(
                                "[tick-resource] tick={} user_us={} system_us={}",
                                ticks,
                                b.0 - a.0,
                                b.1 - a.1
                            );
                        }
                    }
                    eprintln!(
                        "[tick-trace] end_us={} tick={} clients={} input_us={} work_us={}",
                        end.as_micros(),
                        ticks,
                        conns.len(),
                        (input_done.unwrap() - start).as_micros(),
                        work.as_micros()
                    );
                }
                if let Some(tick_done) = tick_done.filter(|_| trace_phases) {
                    let input_done = input_done.unwrap();
                    let tick_work = tick_done - input_done;
                    let views = views.min(tick_work);
                    let timers = &vm.caches.timer_sample;
                    eprintln!("[tick-phases] tick={} clients={} input_us={} tick_us={} views_us={} periodic_us={} oldest_input_ms={} input_events={} timers_pending={} timers_ready={} earliest_late_ds={} spawns_skipped={}",
                ticks, conns.len(), (input_done - start).as_micros(), (tick_work - views).as_micros(),
                views.as_micros(), (work_done.unwrap() - tick_done).as_micros(), oldest_input.as_millis(), slice.processed,
                vm.tasks.len() + vm.spawns.len(), timers.ready, timers.late_ds, timers.skipped);
                }
                if max_ticks.is_some_and(|m| ticks >= m) {
                    if std::env::args().any(|a| a == "--dump-tasks") {
                        vm.dump_parked();
                    }
                    if interp::native_stats_enabled() {
                        vm.dump_native_stats();
                    }
                    if interp::proc_stats_enabled() {
                        vm.dump_proc_stats();
                    }
                    if vm_code::vm_stats_enabled() {
                        vm.dump_vm_stats();
                    }
                    let recorded = finish_recording(replay::take_recorder(), &vm);
                    if let Some(snap_path) = deferred_save_snapshot.as_deref() {
                        world_files::save(&mut vm, snap_path, &dme, world_fingerprint.unwrap(), &defines)?;
                    }
                    profiler::finish_env_session(&mut profile_out, &mut vm);
                    vm.flush_savefiles_at_exit().map_err(|e| anyhow::anyhow!(e.msg))?;
                    replay_visual::finish(vm)?;
                    return recorded;
                }
                let mut fast_init_async_yield = false;
                if !headless {
                    let now = work_done.unwrap();
                    let tick_work = now - start;
                    let phase = RoundPhase::at(normal_since.map(|t| start.saturating_duration_since(t)));
                    if ticks == 1 {
                        round.mark(Startup::FirstTick, now - t0);
                    }
                    // A server-side snapshot is not an acknowledgement of receipt.
                    if waiting_for_view
                        && vm
                            .clients
                            .values()
                            .any(|c| c.last_snapshot.is_some() || c.native.as_ref().is_some_and(|v| v.has_view()))
                    {
                        waiting_for_view = false;
                        round.mark(Startup::FirstView, now - t0);
                    }
                    if !paused_idle {
                        round.record(phase, phases.unwrap());
                    }
                    let continuing = vm.continuing_pass();
                    let has_async_jobs = !vm.ext.jobs.is_empty();
                    let keep_fast_init_for_startup = loading_maps
                        || world::mapping_mode::world_subsystems_initializing(&vm)
                        || (awaiting_startup && game_ready.as_ref().is_some_and(|c| !c.satisfied(&vm)));
                    if !paused_idle {
                        if let Some(summary) = fast_init.on_tick(
                            now,
                            tick_work,
                            continuing || keep_fast_init_for_startup,
                            !conns.is_empty(),
                            !vm.tasks.is_empty() || !vm.spawns.is_empty(),
                            has_async_jobs,
                        ) {
                            vm.set_fast_init_tick_budget_scale(1.0);
                            log_fast_init_complete(summary);
                            normal_since = Some(now);
                            round.mark(Startup::Normal, now - t0);
                        }
                    }
                    fast_init_async_yield = !paused_idle
                        && fast_init.is_active()
                        && has_async_jobs
                        && !continuing
                        && tick_work < FAST_INIT_IDLE_WORK_THRESHOLD;
                    let player_busy = loading_maps
                        || mapping.paused
                        || !conns.is_empty()
                        || !pending.is_empty()
                        || !vm.clients.is_empty()
                        || fast_init.is_active();
                    let work_in_flight = continuing || has_async_jobs;
                    let busy = player_busy || work_in_flight;
                    // Latch once at a tick boundary. A later controller restart or
                    // stage change must never eject players or close an active round.
                    if awaiting_startup
                        && (!held_at_start || !busy)
                        && !shutdown::requested()
                        && game_ready.as_ref().is_none_or(|condition| condition.satisfied(&vm))
                    {
                        awaiting_startup = false;
                        vm.ext.sf.io_flush_all();
                        net::admission::set_initializing(false);
                        net::probe().set_ready(0, ticks, f64::from(vm.tick_lag()) * 100.0);
                        eprintln!("[boot] gameplay ready after {:.2?} ({ticks} ticks)", t0.elapsed());
                        if let Err(e) = replay_visual::begin(vm) {
                            eprintln!("[replay] {e:#}");
                        }
                    }
                    let queue_empty = || input.as_ref().is_none_or(|q| q.lock().unwrap().ready.is_empty());
                    if let Some(channel) = &deployment {
                        drained = channel.poll(ticks, busy, || {
                            queue_empty() && vm.flush_savefiles_at_exit().is_ok() && queue_empty()
                        });
                        if drained.is_some() {
                            break;
                        }
                    }
                    if !awaiting_startup
                        && !hub_heartbeat_cfgs.is_empty()
                        && !net::admission::verifying()
                        && !shutdown::requested()
                    {
                        let cfgs = std::mem::take(&mut hub_heartbeat_cfgs);
                        hub_heartbeat = Some(net::spawn_world_heartbeats(
                            cfgs,
                            status.clone(),
                            Some(live_branding.clone()),
                        ));
                    }
                    idle_reboot.poll(
                        &mut vm,
                        player_busy || awaiting_startup,
                        work_in_flight,
                        staged_bin_pending,
                        dm_needs_reboot,
                        auto_reboot_idle_secs,
                        queue_empty,
                    );
                    let native_sessions = vm.clients.values().filter(|c| c.out.is_native()).count() as u64;
                    if !paused_idle {
                        metrics::global().record_tick(tick_work, tick_budget);
                        tick_times.push(tick_work.as_secs_f64() * 1000.0);
                        overruns += u64::from(tick_work > tick_budget);
                    }
                    metrics::global().set_sessions(vm.clients.len() as u64, native_sessions);
                    net::probe().update_tick(vm.clients.len() as u64, ticks, f64::from(vm.tick_lag()) * 100.0);
                    if !tick_times.is_empty() && stats_start.elapsed() >= Duration::from_secs(60) {
                        tick_times.sort_unstable_by(|a, b| a.total_cmp(b));
                        let n = tick_times.len();
                        let mean = tick_times.iter().sum::<f64>() / n as f64;
                        eprintln!("[tick] samples={n} clients={} mean_ms={mean:.2} p95_ms={:.2} max_ms={:.2} overruns={overruns}",
                    conns.len(), tick_times[(n - 1) * 95 / 100], tick_times[n - 1]);
                        tick_times.clear();
                        overruns = 0;
                        if heap_stats {
                            perf_census::dump(&vm);
                        }
                        stats_start = Instant::now();
                    }
                }
                let startup_maps_pending = vm.startup_maps.pending()?;
                let subsystems_still_init = world::mapping_mode::world_subsystems_initializing(&vm);
                let still_initializing = startup_maps_pending || awaiting_startup || subsystems_still_init;
                if pause_after_init {
                    let timed_out = pause_init_started_at
                        .is_some_and(|started| started.elapsed() >= START_PAUSED_INIT_MAX_DURATION);
                    if !still_initializing || timed_out {
                        pause_after_init = false;
                        mapping.initializing = false;
                        mapping.paused = true;
                        mapping.step_budget = 0;
                        if fast_init.is_active() {
                            let now = Instant::now();
                            let reason = if timed_out {
                                FastInitExitReason::Timeout
                            } else {
                                FastInitExitReason::Idle
                            };
                            let summary = fast_init.finish(now, reason);
                            vm.set_fast_init_tick_budget_scale(1.0);
                            log_fast_init_complete(summary);
                            normal_since = Some(now);
                            round.mark(Startup::Normal, t0.elapsed());
                        }
                        if timed_out {
                            eprintln!(
                        "[mapping] world initialization safety cap ({}s) reached; entering paused mode (--start-paused)",
                        START_PAUSED_INIT_MAX_DURATION.as_secs()
                    );
                        } else {
                            eprintln!("[mapping] world initialization finished; entering paused mode (--start-paused)");
                        }
                    } else {
                        mapping.initializing = true;
                    }
                } else {
                    mapping.initializing = still_initializing;
                }
                let now_paused_idle = paused_idle || mapping.is_paused();
                if (fast || fast_init.is_active()) && conns.is_empty() && !now_paused_idle {
                    tick_pacer.reset();
                    if !fast && fast_init_async_yield {
                        shutdown::sleep_until(start + FAST_INIT_ASYNC_POLL_SLEEP);
                    }
                    continue;
                }
                // One tick every world.tick_lag (tg runs at 20 fps: 50 ms).
                // When paused in mapping mode, poll faster for low-latency live edits and VV.
                if now_paused_idle || fast || fast_init.is_active() {
                    tick_pacer.reset();
                    let tick = if now_paused_idle {
                        Duration::from_millis(16)
                    } else {
                        Duration::from_secs_f32(vm.tick_lag() / 10.0)
                    };
                    shutdown::sleep_until(start + tick);
                } else {
                    let tick = Duration::from_secs_f32(vm.tick_lag() / 10.0);
                    if let Some(deadline) = tick_pacer.next_sleep_deadline(start, Instant::now(), tick) {
                        shutdown::sleep_until(deadline);
                    }
                }
            }

            net::probe().set_shutting_down();
            if let Some(mut ss14) = ss14_handle.take() {
                ss14.shutdown();
            }
            if let Some(mut hb) = hub_heartbeat.take() {
                hb.shutdown();
            }
            SERVING.store(false, std::sync::atomic::Ordering::Relaxed);
            metrics::global().set_up(false);
            let recorded = finish_recording(replay::take_recorder(), &vm);
            if let Err(e) = replay_visual::finish(vm) {
                eprintln!("[replay] finalize failed on shutdown: {e:#}");
            }
            profiler::finish_env_session(&mut profile_out, &mut vm);
            net::admission::stop();
            if MEMLIMIT_EXCEEDED.load(std::sync::atomic::Ordering::Acquire) {
                eprintln!("[dmrun] stopping world after memlimit breach");
            } else if let Some(plan) = drained {
                eprintln!("[dmrun] stopping drained world for plan {plan}");
            } else {
                eprintln!("[dmrun] stopping world after shutdown signal");
            }
            for client in conns.into_values() {
                vm.disconnect(client);
            }
            vm.finish_world();
            vm.flush_extension_audit();
            vm.flush_savefiles_at_exit().map_err(|e| anyhow::anyhow!(e.msg))?;
            net::admission::drain(Duration::from_secs(1));
            recorded.context("save replay on shutdown")?;
            if drained.is_some() && !shutdown::requested() && metrics::global().binary_savefile_warnings() == 0 {
                // Only a successful final flush and teardown permit activation.
                DRAINED.store(true, std::sync::atomic::Ordering::Release);
            }
            Ok(())
        }),
    )
}

/// Fixed-phase tick deadline tracker for steady-state server ticks.
///
/// Advances each target deadline by `tick` from the previous scheduled deadline
/// instead of from each tick's measured `start`, absorbing sub-millisecond OS
/// sleep wakeup overshoots on the very next tick rather than accumulating drift
/// into `REALTIMEOFDAY - world.time`.
///
/// Automatically drops stale phase whenever `tick_lag` changes or execution
/// falls behind by a full tick or more (`now >= target + tick`) so a real lag
/// spike never triggers catch-up tick bursts.
#[derive(Default, Debug)]
struct TickPacer {
    next_deadline: Option<Instant>,
    tick_duration: Option<Duration>,
}

impl TickPacer {
    fn reset(&mut self) {
        self.next_deadline = None;
        self.tick_duration = None;
    }

    fn next_sleep_deadline(
        &mut self,
        start: Instant,
        now: Instant,
        tick: Duration,
    ) -> Option<Instant> {
        if tick.is_zero() {
            self.reset();
            return None;
        }
        if self.tick_duration != Some(tick) {
            self.next_deadline = None;
            self.tick_duration = Some(tick);
        }
        let target = match self.next_deadline {
            Some(prev) => prev + tick,
            None => start + tick,
        };
        if now.saturating_duration_since(target) >= tick {
            // Fell behind by a full tick or more; re-anchor phase on the next tick
            // without sleeping extra or bursting catch-up ticks.
            self.next_deadline = None;
            return None;
        }
        self.next_deadline = Some(target);
        (now < target).then_some(target)
    }
}

#[cfg(test)]
mod tests {
    use super::TickPacer;
    use std::time::{Duration, Instant};

    #[test]
    fn tick_pacer_absorbs_sleep_overshoots_without_cumulative_drift() {
        let mut pacer = TickPacer::default();
        let tick = Duration::from_millis(50);
        let t0 = Instant::now();
        let mut start = t0;

        for i in 1..=200u32 {
            let work = Duration::from_millis(2);
            let now = start + work;
            let deadline = pacer
                .next_sleep_deadline(start, now, tick)
                .expect("steady tick must return a sleep deadline");
            assert_eq!(
                deadline,
                t0 + tick * i,
                "tick {i} deadline must remain phase-locked to t0 + i * tick"
            );
            // Simulate Linux sleep wakeup overshoot (150-350 us every tick).
            let overshoot = Duration::from_micros(150 + u64::from((i * 37) % 200));
            start = deadline + overshoot;
        }

        // A small single-tick overrun (< 1 full tick past target) skips sleeping on
        // the overrun tick and seamlessly restores phase on the very next tick.
        let overrun_now = start + Duration::from_millis(60);
        assert_eq!(pacer.next_sleep_deadline(start, overrun_now, tick), None);
        let next_start = overrun_now;
        let next_deadline = pacer
            .next_sleep_deadline(next_start, next_start + Duration::from_millis(2), tick)
            .expect("phase recovers cleanly on the tick after a mild overrun");
        assert_eq!(next_deadline, t0 + tick * 202);
    }

    #[test]
    fn tick_pacer_resets_cleanly_after_multi_tick_overrun_or_mode_change() {
        let mut pacer = TickPacer::default();
        let tick = Duration::from_millis(50);
        let t0 = Instant::now();

        // Warm steady phase for 3 ticks.
        let mut start = t0;
        for i in 1..=3u32 {
            let d = pacer
                .next_sleep_deadline(start, start + Duration::from_millis(1), tick)
                .unwrap();
            assert_eq!(d, t0 + tick * i);
            start = d + Duration::from_micros(200);
        }

        // Multi-tick lag spike (230ms work): must drop stale phase and not sleep extra.
        let spike_end = start + Duration::from_millis(230);
        assert_eq!(pacer.next_sleep_deadline(start, spike_end, tick), None);

        // Immediately following tick must re-anchor at resume_start + tick (no catch-up burst).
        let resume_start = spike_end;
        let d1 = pacer
            .next_sleep_deadline(resume_start, resume_start + Duration::from_millis(2), tick)
            .expect("post-spike tick must sleep a full tick instead of bursting");
        assert_eq!(d1, resume_start + tick);
        let d2 = pacer
            .next_sleep_deadline(d1 + Duration::from_micros(250), d1 + Duration::from_millis(2), tick)
            .unwrap();
        assert_eq!(d2, resume_start + tick * 2);

        // Explicit reset (e.g. pause or fast_init) re-anchors on next steady tick.
        pacer.reset();
        let after_pause = d2 + Duration::from_secs(3);
        assert_eq!(
            pacer.next_sleep_deadline(after_pause, after_pause + Duration::from_millis(1), tick),
            Some(after_pause + tick)
        );

        // Changing tick_lag re-anchors cleanly without drifting against the old interval.
        let new_tick = Duration::from_millis(100);
        let lag_change_start = after_pause + tick + Duration::from_micros(300);
        assert_eq!(
            pacer.next_sleep_deadline(
                lag_change_start,
                lag_change_start + Duration::from_millis(2),
                new_tick,
            ),
            Some(lag_change_start + new_tick)
        );
    }
}
