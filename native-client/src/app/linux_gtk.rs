use super::*;
impl DmrunApp {
    pub(super) fn run_linux_gtk_overlay(launch_opts: LaunchOptions) -> Result<(), String> {
        use crate::native_webview::StageViewportRect;
        use crate::native_webview::linux_gtk::{LinuxGtkOverlayHost, LinuxTickControl};

        let mut app = Self::new(launch_opts.clone())?;
        app.frameless_active = true;
        app.cached_webview_backend = "linux-gtk-webkit".to_string();
        let initial_mode = if launch_opts.is_game_window_mode() {
            NativeMode::InGame
        } else {
            NativeMode::Launcher
        };
        let bridge_url = app.start_ui_bridge_if_needed()?.url_for_mode(initial_mode);
        if !launch_opts.is_game_window_mode() {
            app.init_web_launcher_if_needed();
        }

        let mut gpu_and_comp = if launch_opts.is_game_window_mode() {
            let gpu = GpuContext::initialize_headless_with_preference(
                gpu_name(app.config.render.gpu_preference),
            )?;
            if launch_opts.require_discrete_gpu {
                gpu.require_discrete_gpu()?;
            }
            app.assets.set_ram_budget_bytes(if gpu.info.is_low_vram() {
                LOW_VRAM_ASSET_RAM_BYTES
            } else {
                DEFAULT_ASSET_RAM_BYTES
            });
            if !app.is_automated_run()
                && app.config.auto_tune_for_low_vram_v5(gpu.info.memory_tier())
            {
                app.camera.smooth_camera = app.config.render.smooth_camera;
                let _ = app.config.save_default();
            }
            let comp = WgpuCompositor::new_for_gpu(&gpu, 480, 480);
            app.cached_gpu_info = gpu.info.clone();
            Some((gpu, comp))
        } else {
            // Launcher mode renders strictly via WebKitGTK; skip eager 3A WGSL shader compilation at startup.
            None
        };

        let init_w = launch_opts
            .viewport_size
            .map_or(app.config.window_size[0] as u32, |s| s[0])
            .max(640);
        let init_h = launch_opts
            .viewport_size
            .map_or(app.config.window_size[1] as u32, |s| s[1])
            .max(480);

        let window_title = if launch_opts.is_game_window_mode() {
            let t = app.workspace.server_title.trim();
            if t.is_empty() {
                "DMRun — Game Window".to_string()
            } else {
                format!("{t} — DMRun")
            }
        } else {
            let brand = app.config.preset_brand.name.trim();
            if brand.is_empty() || brand.eq_ignore_ascii_case("DMRun") {
                "DMRun Launcher".to_string()
            } else {
                format!("{brand} — DMRun")
            }
        };

        let profile_subdir = if launch_opts.is_game_window_mode() {
            "game"
        } else {
            "launcher"
        };
        let user_data_dir = default_user_data_dir("webkit").join(profile_subdir);

        let is_game_window = launch_opts.is_game_window_mode();
        let host = LinuxGtkOverlayHost::new(
            &window_title,
            NativeWebViewConfig {
                initial_url: Some(bridge_url),
                initial_visible: true,
                width: init_w,
                height: init_h,
                scale_factor: 1.0,
                user_data_dir: Some(user_data_dir),
                transparent: is_game_window,
                ..Default::default()
            },
        )?;

        let bgra = gpu_and_comp.as_ref().is_some_and(|(gpu, _)| {
            cfg!(target_endian = "little")
                && gpu
                    .adapter
                    .get_texture_format_features(wgpu::TextureFormat::Bgra8Unorm)
                    .allowed_usages
                    .contains(
                        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                    )
        });
        let gpu_info = app.cached_gpu_info.clone();
        tracing::info!(
            "Linux GTK Frameless Overlay + WebKitGTK 4.1 active (mode={}, gpu={} [{} / {}])",
            if launch_opts.is_game_window_mode() {
                "game-window"
            } else {
                "launcher"
            },
            gpu_info.adapter_name,
            gpu_info.backend,
            gpu_info.device_type
        );

        let mut last_stage: Option<StageViewportRect> = None;
        let mut stage_changed_since_present = true;
        let mut presented_size: Option<(u32, u32)> = None;
        let mut last_render = Instant::now() - Duration::from_millis(20);
        let mut last_fps_sample = Instant::now();
        let mut next_present_at: Option<Instant> = None;

        host.run_with_frame_timing(
            is_game_window,
            Duration::from_millis(16),
            move |gtk_handle, timing| {
                let from_vsync = timing.is_some();
                let now = Instant::now();
                let dt = (now - app.last_frame).as_secs_f32().clamp(0.0005, 0.1);
                app.last_frame = now;
                let now_s = (now - app.start_instant).as_secs_f64();
                let now_ms = now_s * 1000.0;
                let time_ds = app.current_time_ds(now_ms, now_s);

                // Drain any finished non-blocking GPU->CPU readback slot first (zero GTK stall!).
                let mut presented_async = false;
                if let Some((gpu, compositor)) = gpu_and_comp.as_mut() {
                    presented_async = compositor.poll_async_readback_with(
                        &gpu.device,
                        |w, h, padded_bpr, rgba| {
                            gtk_handle.present_mapped(w, h, padded_bpr, rgba, bgra);
                        },
                    );
                }
                if presented_async {
                    let sample_ms = (now - last_fps_sample).as_secs_f32() * 1000.0;
                    last_fps_sample = now;
                    if sample_ms > 0.25 {
                        app.record_frame_sample(sample_ms);
                    }
                }

                for ev in gtk_handle.poll_events() {
                    match ev {
                        NativeWebViewEvent::WindowStateChanged {
                            maximized,
                            fullscreen,
                            focused,
                        } => {
                            app.window_maximized = maximized;
                            app.window_fullscreen = fullscreen;
                            app.window_focused = focused;
                            app.audio.set_window_focused(focused, &app.config.audio);
                            app.push_window_state();
                        }
                        NativeWebViewEvent::Error(err) => {
                            tracing::warn!("Linux WebKitGTK event error: {err}");
                        }
                        _ => {}
                    }
                }

                app.toasts.step(dt);
                let (pw, ph, scale) = gtk_handle.window_size();
                let width = (pw as f64 / scale) as u32;
                let height = (ph as f64 / scale) as u32;
                if !app.window_maximized && !app.window_fullscreen && width >= 320 && height >= 240
                {
                    app.config.window_size = [width as f32, height as f32];
                }
                if gtk_handle.take_close_request() {
                    if app.should_confirm_window_exit() {
                        app.exit_confirm_pending = true;
                        if let Some(bridge) = app.ui_bridge.as_ref() {
                            bridge.send_json(&serde_json::json!({"t":"confirm_exit"}));
                        }
                    } else {
                        app.pending_quit = true;
                    }
                }
                if let Some(ws) = app.ws.as_ref() {
                    let (mw, mh) = app.stage_rect.map_or((width, height), |sr| {
                        (sr.w.max(64.) as u32, sr.h.max(64.) as u32)
                    });
                    ws.update_viewport(ViewportMetrics {
                        map_width: mw,
                        map_height: mh,
                        window_width: width,
                        window_height: height,
                    });
                }
                app.drain_network_events(now_ms);
                app.poll_web_launcher_bg();
                app.drain_ui_bridge_events(
                    gpu_and_comp.as_mut().map(|(_, c)| c),
                    now_ms,
                    now_s,
                    time_ds,
                );
                app.poll_audio();
                if app.current_view.is_some() {
                    if let Some(rtt) = app.workspace.rtt_ms {
                        app.workspace.prediction.set_rtt_ms(rtt);
                    }
                    app.workspace.prediction.tick_smoothing(dt);
                    app.camera.prediction_px=app.workspace.prediction_offset_px();
                }
                if let Some((_, compositor)) = gpu_and_comp.as_mut() {
                    app.flush_pending_animations(compositor, dt as f64, now_s);
                    app.flush_compositor_updates(compositor, now_s, time_ds);
                }
                app.push_status_telemetry(&gpu_info, dt);
                app.push_telemetry_if_enabled(
                    &gpu_info,
                    gpu_and_comp.as_ref().map(|(_, c)| &c.telemetry),
                );

                if app.pending_window_drag {
                    app.pending_window_drag = false;
                    gtk_handle.begin_drag();
                }
                if let Some(edge) = app.pending_window_resize.take() {
                    gtk_handle.begin_resize(edge);
                }
                if app.pending_window_minimize {
                    app.pending_window_minimize = false;
                    gtk_handle.minimize();
                }
                if app.pending_window_toggle_maximize {
                    app.pending_window_toggle_maximize = false;
                    gtk_handle.toggle_maximize();
                }
                if app.pending_fullscreen_toggle {
                    app.pending_fullscreen_toggle = false;
                    gtk_handle.set_fullscreen(!gtk_handle.is_fullscreen());
                }
                if app.pending_open_launcher {
                    app.pending_open_launcher = false;
                    // Keep active Game Window connected and open Launcher in its own process!
                    app.spawn_launcher_window();
                }
                if app.pending_quit {
                    app.pending_quit = false;
                    if !app.is_automated_run() {
                        let _ = app.config.save_window_layout_default();
                    }
                    app.studio_bridge.lock().stop();
                    app.disconnect_inner(false);
                    if let Some(bridge) = app.ui_bridge.take() {
                        bridge.shutdown();
                    }
                    app.rt.shutdown_bounded();
                    return LinuxTickControl {
                        keep_running: false,
                        wants_high_rate_poll: false,
                    };
                }

                if let Some((gpu, compositor)) = gpu_and_comp.as_mut() {
                    if let Some(sr) = app.stage_rect {
                        let logical = app.camera.logical_view_size();
                        let cfg = compositor.viewport_config();
                        let [px, py, pw, ph] = compute_stage_present_rect(
                            [
                                sr.phys_x.max(0) as u32,
                                sr.phys_y.max(0) as u32,
                                sr.phys_w.max(1),
                                sr.phys_h.max(1),
                            ],
                            [logical.x.get().max(1.0), logical.y.get().max(1.0)],
                            &cfg,
                        );
                        let rect = StageViewportRect::from_physical_dpr_and_viewport(
                            px as i32, py as i32, pw, ph, sr.dpr, sr.vw, sr.vh,
                        );
                        if last_stage != Some(rect) {
                            last_stage = Some(rect);
                            stage_changed_since_present = true;
                            gtk_handle.set_stage_rect(Some(rect));
                        }
                    }

                    // Phase-locked pacing aligned to Wayland/X11 VSync frame clock + user `max_fps`.
                    let memory_tier = gpu.info.memory_tier();
                    let is_low_vram = gpu.info.is_low_vram();
                    let effective_vsync = effective_swapchain_vsync(
                        app.config.render.vsync,
                        app.config.render.max_fps,
                    );
                    let target_interval = compute_target_frame_interval(
                        app.config.render.max_fps,
                        effective_vsync,
                        is_low_vram,
                        app.window_focused,
                    );
                    // GDK owns the cadence even with an explicit cap. Timer callbacks
                    // only reach here when the frame clock has stopped.
                    let edge = timing.map_or(now, |tick| tick.edge);
                    let should_draw = app.current_view.is_some()
                        && compositor.has_idle_readback_slot()
                        && should_render_linux_gtk_frame(
                            edge,
                            from_vsync,
                            effective_vsync,
                            target_interval,
                            last_render,
                            &mut next_present_at,
                        );

                    if should_draw {
                        // This submission is eligible for Cairo at the NEXT tick. Sample
                        // the confirmed trajectory there, including the final settled pose.
                        let sample = timing.map_or(now, |tick| tick.edge + tick.refresh);
                        let sample_s = sample
                            .saturating_duration_since(app.start_instant)
                            .as_secs_f64();
                        let sample_ms = sample_s * 1000.0;
                        let sample_ds = app.current_time_ds(sample_ms, sample_s);
                        let dt = edge
                            .saturating_duration_since(last_render)
                            .as_secs_f32()
                            .min(0.1);
                        last_render = edge;
                        let logical = app.camera.logical_view_size();
                        let stage_bounds = app.stage_rect.map(|sr| {
                            [
                                sr.phys_x.max(0) as u32,
                                sr.phys_y.max(0) as u32,
                                sr.phys_w.max(1),
                                sr.phys_h.max(1),
                            ]
                        });
                        let cfg = compositor.viewport_config();
                        let (target_w, target_h) = compute_optimal_output_dims(
                            stage_bounds,
                            [logical.x.get(), logical.y.get()],
                            &cfg,
                            app.config.render.resolution_scale,
                            app.config.render.preset,
                            memory_tier,
                        );
                        compositor.resize_output(&gpu.device, target_w, target_h);

                        let mut live_extras = app
                            .bench
                            .as_ref()
                            .and_then(|b| b.synthetic_extras.clone())
                            .map(|mut ex| {
                                ex.dt = dt;
                                ex
                            })
                            .unwrap_or(SceneExtras {
                                dt,
                                ..SceneExtras::default()
                            });
                        if let Some(ghost) = app
                            .stage_pointer
                            .drag_ghost
                            .as_ref()
                            .filter(|g| g.is_active())
                        {
                            let use_group = app.current_view.as_ref().map_or(true, |v| v.pipeline);
                            live_extras.extra_overlay_ops = ghost.build_draw_ops(use_group);
                        }

                        let mut encoder =
                            gpu.device
                                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                                    label: Some("dmrun_linux_gtk_frame"),
                                });
                        compositor.notify_view_revision(app.view_rev);
                        compositor.render_scene_with_extras(
                            &gpu.device,
                            &gpu.queue,
                            &mut encoder,
                            app.current_view.as_ref(),
                            &app.camera,
                            &app.assets,
                            &app.config.render,
                            DpiScale::new(scale as f32),
                            sample_ms,
                            sample_ds,
                            Some(&live_extras),
                        );

                        // Skip GPU copy, queue submit, and Cairo repaint entirely when the
                        // offscreen output was reused statically at the same size & stage rect.
                        let mut lens = app.stage_pointer.interaction_lens;
                        // GTK presents the already letterboxed map in its own widget.
                        if let (Some(stage), Some(map)) = (app.stage_rect, last_stage) {
                            lens.cursor_x = lens
                                .cursor_x
                                .wrapping_sub((map.phys_x - stage.phys_x.max(0)) as u32);
                            lens.cursor_y = lens
                                .cursor_y
                                .wrapping_sub((map.phys_y - stage.phys_y.max(0)) as u32);
                        }
                        let lens_changed = lens != compositor.interaction_lens
                            && (lens.active || compositor.interaction_lens.active);
                        compositor.interaction_lens = lens;
                        let need_present = lens_changed
                            || !compositor.telemetry.frame_cache_hit
                            || presented_size != Some((target_w, target_h))
                            || stage_changed_since_present;

                        if need_present {
                            let size = last_stage
                                .map(|s| [s.phys_w, s.phys_h])
                                .unwrap_or([target_w, target_h]);
                            compositor.present_gtk(
                                gpu,
                                &mut encoder,
                                &app.config.render,
                                size,
                                bgra,
                            );
                            let slot = compositor.encode_async_readback(&gpu.device, &mut encoder);
                            gpu.queue.submit(Some(encoder.finish()));
                            if let Some(slot_idx) = slot {
                                compositor.begin_async_readback_map(slot_idx);
                                presented_size = Some((target_w, target_h));
                                stage_changed_since_present = false;
                                // Never overwrite the surface queued at tick entry with a
                                // faster same-tick map. Poll once before the next submission.
                            }
                        } else if from_vsync && !presented_async {
                            // Static frame reused cleanly on VSync; keep FPS readout steady.
                            let sample_ms = (now - last_fps_sample).as_secs_f32() * 1000.0;
                            last_fps_sample = now;
                            if sample_ms > 0.25 {
                                app.record_frame_sample(sample_ms);
                            }
                        }
                    }
                }
                LinuxTickControl {
                    keep_running: true,
                    wants_high_rate_poll: false,
                }
            },
        );
        Ok(())
    }
}
