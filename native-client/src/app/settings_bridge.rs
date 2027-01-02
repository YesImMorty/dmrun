use super::*;
use crate::render::RenderSettings;
impl DmrunApp {
    pub(super) fn current_display_refresh_hz(&self) -> Option<u32> {
        let state = self.gpu_state.as_ref()?;
        let monitor = state
            .window
            .current_monitor()
            .or_else(|| state.window.primary_monitor())?;
        let mhz = monitor.refresh_rate_millihertz()?;
        let hz = (mhz + 500) / 1000;
        (24..=1000).contains(&hz).then_some(hz)
    }

    pub(super) fn push_settings_state(&self) {
        let Some(bridge) = self.ui_bridge.as_ref() else {
            return;
        };
        let gpu_adapter = if self.cached_gpu_info.adapter_name.is_empty() {
            "Unknown GPU".to_string()
        } else {
            self.cached_gpu_info.adapter_name.clone()
        };
        let gpu_backend = if self.cached_gpu_info.backend.is_empty() {
            "wgpu".to_string()
        } else {
            self.cached_gpu_info.backend.clone()
        };
        let gpu_device_type = if self.cached_gpu_info.device_type.is_empty() {
            "Unknown".to_string()
        } else {
            self.cached_gpu_info.device_type.clone()
        };
        let system_theme = match self
            .last_os_theme
            .or_else(|| self.gpu_state.as_ref().and_then(|s| s.window.theme()))
        {
            Some(winit::window::Theme::Light) => "light",
            _ => "dark",
        };
        let display_refresh_hz = self.current_display_refresh_hz();
        let locale_for_cache = UiLocale::from_code(&self.config.locale);
        let cache_fallback_reason = self
            .server_cache
            .fallback_error
            .as_ref()
            .map(|e| e.localized(locale_for_cache))
            .or_else(|| self.server_cache.fallback_reason.clone());
        let payload = serde_json::json!({
            "t": "native_settings_state",
            "themeMode": self.config.theme_mode.as_str(),
            "systemTheme": system_theme,
            "uiScale": self.config.ui_scale,
            "locale": self.config.locale,
            "playerName": self.config.player_name,
            "preferBinaryView": self.config.prefer_binary_view,
            "autoSaveReplayOnExit": self.config.auto_save_replay_on_exit,
            "standaloneGameWindows": self.config.standalone_game_windows,
            "developerMode": self.config.developer_mode,
            "cache": {
                "configuredDir": self.config.cache_dir,
                "effectiveDir": self.server_cache.open_dir.display().to_string(),
                "defaultDir": self.server_cache.default_dir.display().to_string(),
                "isCustom": self.server_cache.is_custom,
                "envOverride": self.server_cache.env_override,
                "diskCacheDisabled": self.server_cache.disk_cache_disabled,
                "fallbackActive": self.server_cache.fallback_reason.is_some(),
                "fallbackReason": cache_fallback_reason,
                "sizeBytes": self.cache_size_bytes,
                "sizeScanning": self.cache_size_scanning,
            },
            "render": {
                "preset": self.config.render.preset,
                "resolutionScale": self.config.render.resolution_scale,
                "smoothCamera": self.config.render.smooth_camera,
                "dragGhost": self.config.render.drag_ghost,
                "antiAliasing": self.config.render.anti_aliasing,
                "bloom": self.config.render.bloom, "tonemap":self.config.render.tonemap,
                "scalingMode":self.config.render.scaling_mode,
                "smoothLighting":self.config.render.smooth_lighting,
                "hidpiMaptext": self.config.render.hidpi_maptext,
                "atmosphere": self.config.render.atmosphere,
                "volumetricBeams": self.config.render.volumetric_beams,
                "dustDensity": self.config.render.dust_density,
                "sharpening":self.config.render.sharpening,
                "fogOfWar": self.config.render.fog_of_war,
                "radianceCascades": self.config.render.radiance_cascades,
                "giIntensity": self.config.render.gi_intensity,
                "vsync": self.config.render.vsync,
                "maxFps": self.config.render.max_fps,
                "mapScaling": self.config.render.scaling_mode,
                "displayRefreshHz": display_refresh_hz,
                "reducePlaneFilters": self.config.render.reduce_plane_filters,
                "gpuPreference": self.config.render.gpu_preference,
            },
            "audio": {
                "acousticHud": self.config.audio.acoustic_hud,
                "muted": self.config.audio.muted,
                "master": self.config.audio.master,
                "music": self.config.audio.music,
                "sfx": self.config.audio.sfx,
                "ambience": self.config.audio.ambience,
                "backgroundAudio": self.config.audio.background_audio.as_str(),
                "spatialAcoustics": self.config.audio.spatial_acoustics,
                "occlusionStrength": self.config.audio.occlusion_strength,
                "reverbAmount": self.config.audio.reverb_amount,
            },
            "directoryMirrors": self.config.directory_mirrors,
            "directoryMirrorLocked": self.config.lock_directory_mirror,
            "ssoProviders": self.config.sso_providers,
            "backends": {
                "audio": self.audio.backend_name(),
                "webview": self.cached_webview_backend,
                "gpu": gpu_adapter,
                "gpuAdapter": gpu_adapter,
                "gpuBackend": gpu_backend,
                "gpuDeviceType": gpu_device_type,
            },
        });
        bridge.set_acoustic_hud(self.config.audio.acoustic_hud);
        bridge.send_settings_state(&payload);
    }

    pub(super) fn apply_settings_patch(
        &mut self,
        payload: &serde_json::Value,
        ws_actions: &mut Vec<WorkspaceAction>,
    ) {
        let mut launcher_dirty = false;
        let prev_vsync = self.config.render.vsync;
        let prev_max_fps = self.config.render.max_fps;
        let prev_fog_of_war = self.config.render.fog_of_war;
        let prev_effective_vsync =
            effective_swapchain_vsync(self.config.render.vsync, self.config.render.max_fps);
        let prev_prefer_binary = self.config.prefer_binary_view;
        let prev_locale = self.config.locale.clone();
        let prev_dev_mode = self.config.developer_mode;
        let local_window_size = self.config.window_size;
        let local_side_pane_width = self.config.side_pane_width;

        // Reload fresh on-disk config BEFORE applying patch fields so concurrent Launcher
        // and `--game-window` processes never clobber each other's render/audio/favorites/SSO edits.
        if !self.is_automated_run() {
            self.config.refresh_all_from_default();
        }
        let patched_cache_dir = payload
            .get("cacheDir")
            .or_else(|| payload.get("cache_dir"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_string);
        if patched_cache_dir.is_none() {
            self.sync_cache_dir_from_config_if_changed();
        }

        if let Some(theme_str) = payload
            .get("themeMode")
            .or_else(|| payload.get("theme_mode"))
            .and_then(serde_json::Value::as_str)
        {
            if let Some(mode) = ThemeMode::parse_str(theme_str) {
                self.config.theme_mode = mode;
            }
        }
        if let Some(scale) = payload
            .get("uiScale")
            .or_else(|| payload.get("ui_scale"))
            .and_then(serde_json::Value::as_f64)
        {
            self.config.ui_scale = (scale as f32).clamp(0.85, 1.60);
        }
        if let Some(loc) = payload.get("locale").and_then(serde_json::Value::as_str) {
            let trimmed = loc.trim();
            if !trimmed.is_empty() {
                let parsed = UiLocale::from_code(trimmed);
                let canonical = parsed.as_code();
                if canonical != self.config.locale || canonical != prev_locale {
                    self.config.locale = canonical.to_string();
                    self.workspace.locale = parsed;
                    ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::Locale {
                        locale: canonical.to_string(),
                    }));
                    launcher_dirty = true;
                }
            }
        }
        if let Some(name) = payload
            .get("playerName")
            .or_else(|| payload.get("player_name"))
            .and_then(serde_json::Value::as_str)
        {
            self.config.player_name = name.trim().to_string();
        }
        let mut binary_view_toggled = false;
        if let Some(bin) = payload
            .get("preferBinaryView")
            .or_else(|| payload.get("prefer_binary_view"))
            .and_then(serde_json::Value::as_bool)
        {
            self.config.prefer_binary_view = bin;
            if bin {
                crate::protocol::clear_all_dmrb_fallbacks();
            }
            if bin != prev_prefer_binary {
                binary_view_toggled = true;
            }
        }
        if let Some(auto_save) = payload
            .get("autoSaveReplayOnExit")
            .or_else(|| payload.get("auto_save_replay_on_exit"))
            .and_then(serde_json::Value::as_bool)
        {
            self.config.auto_save_replay_on_exit = auto_save;
            if auto_save && self.ws.is_some() && self.replay.playback.is_none() {
                self.replay.record_with_mode(true, true);
                self.replay_reply(serde_json::json!({}));
            } else if !auto_save && self.replay.recording() && self.replay.is_full_session() {
                self.replay.record_with_mode(true, false);
            }
        }
        if let Some(standalone) = payload
            .get("standaloneGameWindows")
            .or_else(|| payload.get("standalone_game_windows"))
            .and_then(serde_json::Value::as_bool)
        {
            self.config.standalone_game_windows = standalone;
        }
        if let Some(dev) = payload
            .get("developerMode")
            .or_else(|| payload.get("developer_mode"))
            .and_then(serde_json::Value::as_bool)
        {
            if (prev_dev_mode || self.config.developer_mode) && !dev {
                self.workspace.show_perf_hud = false;
            }
            self.config.developer_mode = dev;
            self.workspace.developer_mode = dev;
        }
        if let Some(ws_dir) = payload
            .get("studioWorkspace")
            .or_else(|| payload.get("studio_workspace"))
            .and_then(serde_json::Value::as_str)
        {
            self.config.studio_workspace = ws_dir.trim().to_string();
            launcher_dirty = true;
        }
        if let Some(url) = payload
            .get("studioRemoteUrl")
            .or_else(|| payload.get("studio_remote_url"))
            .and_then(serde_json::Value::as_str)
        {
            self.config.studio_remote_url = url.trim().to_string();
            launcher_dirty = true;
        }
        if let Some(tok) = payload
            .get("studioRemoteToken")
            .or_else(|| payload.get("studio_remote_token"))
            .and_then(serde_json::Value::as_str)
        {
            self.config.studio_remote_token = tok.trim().to_string();
            launcher_dirty = true;
        }

        if !self.config.lock_directory_mirror
            && let Some(mirrors_val) = payload
                .get("directoryMirrors")
                .or_else(|| payload.get("directory_mirrors"))
                .and_then(serde_json::Value::as_array)
        {
            let mut normalized = Vec::new();
            for item in mirrors_val {
                if let Some(raw) = item.as_str() {
                    if let Ok(url) = normalize_directory_mirror_url(raw) {
                        if !normalized.contains(&url) {
                            normalized.push(url);
                        }
                    }
                }
            }
            self.config.directory_mirrors = if normalized.is_empty() {
                default_directory_mirrors()
            } else {
                normalized
            };
            launcher_dirty = true;
        }

        if let Some(sso_val) = payload
            .get("ssoProviders")
            .or_else(|| payload.get("sso_providers"))
        {
            if let Ok(providers) = serde_json::from_value::<Vec<SsoProviderConfig>>(sso_val.clone())
            {
                self.config.sso_providers = providers;
                launcher_dirty = true;
            }
        }

        if let Some(render) = payload.get("render").and_then(serde_json::Value::as_object) {
            if let Some(p) = render.get("preset").and_then(serde_json::Value::as_str) {
                let key = p.trim().to_ascii_lowercase().replace([' ', '-'], "_");
                let name = match key.as_str() {
                    "fast" | "low_end" => "performance",
                    "crisp" | "crisppixel" => "original",
                    "medium" => "high",
                    "ultragi" => "ultra",
                    other => other,
                };
                if let Ok(preset) = serde_json::from_value(name.into()) {
                    self.config.render.apply_preset(preset);
                }
            }
            if let Some(v) = render
                .get("resolutionScale")
                .or_else(|| render.get("resolution_scale"))
            {
                if let Ok(parsed) = serde_json::from_value::<RenderSettings>(
                    serde_json::json!({"resolutionScale": v}),
                ) {
                    self.config.render.resolution_scale = parsed.resolution_scale;
                }
            }
            if let Some(v) = render
                .get("smoothCamera")
                .or_else(|| render.get("smooth_camera"))
                .and_then(serde_json::Value::as_bool)
            {
                self.config.render.smooth_camera = v;
                self.camera.smooth_camera = v;
            }
            if let Some(v) = render
                .get("dragGhost")
                .or_else(|| render.get("drag_ghost"))
                .and_then(serde_json::Value::as_bool)
            {
                self.config.render.drag_ghost = v;
                self.workspace.set_drag_ghost_enabled(v);
                if !v && self.stage_pointer.drag_ghost.take().is_some() {
                    self.swapchain_dirty = true;
                }
            }
            if let Some(v) = render
                .get("antiAliasing")
                .or_else(|| render.get("anti_aliasing"))
                .and_then(crate::render::settings::parse_aa)
            {
                self.config.render.anti_aliasing = v;
            }
            if let Some(v) = render
                .get("bloom")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
            {
                self.config.render.bloom = v;
            }
            if let Some(v) = render
                .get("tonemap")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
            {
                self.config.render.tonemap = v;
            }
            if let Some(v) = render.get("sharpening").and_then(|v| v.as_f64()) {
                self.config.render.sharpening = v as f32;
            }
            if let Some(v) = render
                .get("smoothLighting")
                .or_else(|| render.get("smooth_lighting"))
                .and_then(|v| v.as_bool())
            {
                self.config.render.smooth_lighting = v;
            }
            if let Some(v) = render
                .get("hidpiMaptext")
                .or_else(|| render.get("hidpi_maptext"))
                .and_then(|v| v.as_bool())
            {
                self.config.render.hidpi_maptext = v;
            }
            if let Some(v) = render.get("atmosphere").and_then(|v| v.as_bool()) {
                self.config.render.atmosphere = v;
                self.config.render.volumetric_beams = v;
            }
            if let Some(v) = render
                .get("volumetricBeams")
                .or_else(|| render.get("volumetric_beams"))
                .and_then(|v| v.as_bool())
            {
                self.config.render.volumetric_beams = v;
            }
            if let Some(v) = render
                .get("dustDensity")
                .or_else(|| render.get("dust_density"))
                .and_then(|v| v.as_f64())
            {
                self.config.render.dust_density = v as f32;
            }
            if let Some(v) = render
                .get("fogOfWar")
                .or_else(|| render.get("fog_of_war"))
                .and_then(serde_json::Value::as_bool)
            {
                self.config.render.fog_of_war = v;
            }
            if let Some(v) = render
                .get("radianceCascades")
                .or_else(|| render.get("radiance_cascades"))
                .or_else(|| render.get("gi2d"))
                .and_then(serde_json::Value::as_bool)
            {
                self.config.render.radiance_cascades = v;
            }
            if let Some(v) = render
                .get("reducePlaneFilters")
                .or_else(|| render.get("reduce_plane_filters"))
                .and_then(serde_json::Value::as_bool)
            {
                self.config.render.reduce_plane_filters = v;
            }
            if let Some(v) = render
                .get("gpuPreference")
                .or_else(|| render.get("gpu_preference"))
                .and_then(serde_json::Value::as_str)
            {
                self.config.render.gpu_preference =
                    serde_json::from_value(sanitize_gpu_preference(v).into()).unwrap_or_default();
            }
            if let Some(v) = render
                .get("giIntensity")
                .or_else(|| render.get("gi_intensity"))
                .and_then(serde_json::Value::as_f64)
            {
                self.config.render.gi_intensity = v as f32;
            }
            if let Some(v) = render
                .get("scalingMode")
                .or_else(|| render.get("scaling_mode"))
                .or_else(|| render.get("mapScaling"))
                .or_else(|| render.get("map_scaling"))
                .and_then(serde_json::Value::as_str)
            {
                if let Ok(mode) = serde_json::from_value(v.trim().to_ascii_lowercase().into()) {
                    self.config.render.scaling_mode = mode;
                    self.pending_viewport_config = Some(self.effective_viewport_config());
                }
            }
            self.config.render.sanitize_clamped();
            let patched_vsync = render.get("vsync").and_then(serde_json::Value::as_bool);
            let patched_max_fps = render
                .get("maxFps")
                .or_else(|| render.get("max_fps"))
                .and_then(serde_json::Value::as_u64)
                .map(|v| sanitize_max_fps(v.min(u64::from(u32::MAX)) as u32));
            if let Some(v) = patched_vsync {
                self.config.render.vsync = v;
                if v && patched_max_fps.is_none() {
                    self.config.render.max_fps = 0;
                }
            }
            if let Some(fps) = patched_max_fps {
                self.config.render.max_fps = fps;
                if fps > 0 {
                    self.config.render.vsync = false;
                }
                self.last_rendered_at = None;
                self.frame_deadline = None;
            }
            self.swapchain_dirty = true;
            self.static_present_count = 0;
            self.next_redraw_at = None;
            self.frame_deadline = None;
            self.scene_pace.bump_inputs();
        }
        if self.config.render.fog_of_war != prev_fog_of_war {
            ws_actions.push(WorkspaceAction::SendPacket(ClientPacket::Sight {
                shade: self.config.render.fog_of_war,
            }));
        }

        if let Some(audio) = payload.get("audio").and_then(serde_json::Value::as_object) {
            if let Some(mode) = audio
                .get("acousticHud")
                .or_else(|| audio.get("acoustic_hud"))
                .and_then(|v| serde_json::from_value(v.clone()).ok())
            {
                self.config.audio.acoustic_hud = mode;
            }
            if let Some(v) = audio.get("muted").and_then(serde_json::Value::as_bool) {
                self.config.audio.muted = v;
            }
            if let Some(v) = audio.get("master").and_then(serde_json::Value::as_f64) {
                self.config.audio.master = (v as f32).clamp(0.0, 1.0);
            }
            if let Some(v) = audio.get("music").and_then(serde_json::Value::as_f64) {
                self.config.audio.music = (v as f32).clamp(0.0, 1.0);
            }
            if let Some(v) = audio.get("sfx").and_then(serde_json::Value::as_f64) {
                self.config.audio.sfx = (v as f32).clamp(0.0, 1.0);
            }
            if let Some(v) = audio.get("ambience").and_then(serde_json::Value::as_f64) {
                self.config.audio.ambience = (v as f32).clamp(0.0, 1.0);
            }
            if let Some(v) = audio
                .get("backgroundAudio")
                .or_else(|| audio.get("background_audio"))
                .or_else(|| audio.get("background"))
                .and_then(serde_json::Value::as_str)
            {
                if let Some(policy) = BackgroundAudio::parse_str(v) {
                    self.config.audio.background_audio = policy;
                }
            }
            if let Some(v) = audio
                .get("spatialAcoustics")
                .or_else(|| audio.get("spatial_acoustics"))
                .and_then(serde_json::Value::as_bool)
            {
                self.config.audio.spatial_acoustics = v;
            }
            if let Some(v) = audio
                .get("occlusionStrength")
                .or_else(|| audio.get("occlusion_strength"))
                .and_then(serde_json::Value::as_f64)
            {
                self.config.audio.occlusion_strength = (v as f32).clamp(0.0, 1.0);
            }
            if let Some(v) = audio
                .get("reverbAmount")
                .or_else(|| audio.get("reverb_amount"))
                .and_then(serde_json::Value::as_f64)
            {
                self.config.audio.reverb_amount = (v as f32).clamp(0.0, 1.0);
            }
            self.audio.update_mixer(&self.config.audio);
        }

        self.workspace.locale = UiLocale::from_code(&self.config.locale);
        self.workspace.developer_mode = self.config.developer_mode;
        self.camera.smooth_camera = self.config.render.smooth_camera;
        self.workspace
            .set_drag_ghost_enabled(self.config.render.drag_ghost);
        if !self.config.render.drag_ghost && self.stage_pointer.drag_ghost.take().is_some() {
            self.swapchain_dirty = true;
        }
        if self.config.render.vsync != prev_vsync
            || self.config.render.max_fps != prev_max_fps
            || effective_swapchain_vsync(self.config.render.vsync, self.config.render.max_fps)
                != prev_effective_vsync
        {
            self.reset_frame_telemetry();
        }
        if self.config.render.vsync != prev_vsync
            || effective_swapchain_vsync(self.config.render.vsync, self.config.render.max_fps)
                != prev_effective_vsync
        {
            self.pending_vsync_reconfigure = true;
        }
        if !self.is_automated_run() {
            let _ = self.config.save_default();
            self.config.window_size = local_window_size;
            self.config.side_pane_width = local_side_pane_width;
        }
        if let Some(mut state) = self.gpu_state.take() {
            self.sync_native_host_preferences(&mut state);
            self.gpu_state = Some(state);
        }
        if let Some(raw_cache_dir) = patched_cache_dir {
            let _ = self.apply_cache_dir_change(&raw_cache_dir, true);
        } else {
            self.push_settings_state();
        }
        if binary_view_toggled && matches!(self.screen, AppScreen::Workspace) && self.ws.is_some() {
            let loc = UiLocale::from_code(&self.config.locale);
            let (msg, action_lbl) = match loc {
                UiLocale::ZhHans => ("已切换二进制视野协议，重连后生效。", "重连"),
                UiLocale::ZhHant => ("已切換二進位視野協定，重連後生效。", "重連"),
                UiLocale::En => (
                    "Binary view protocol updated. Reconnect to apply.",
                    "Reconnect",
                ),
                UiLocale::Ja => (
                    "バイナリ視野プロトコルを変更しました。再接続後に反映されます。",
                    "再接続",
                ),
                UiLocale::Ko => (
                    "바이너리 시야 프로토콜이 변경되었습니다. 재연결 후 적용됩니다.",
                    "재연결",
                ),
                UiLocale::Ru => (
                    "Бинарный протокол обзора изменён. Переподключитесь для применения.",
                    "Переподключиться",
                ),
                UiLocale::Es => (
                    "Protocolo de vista binario actualizado. Reconecta para aplicarlo.",
                    "Reconectar",
                ),
            };
            if let Some(bridge) = self.ui_bridge.as_ref() {
                bridge.send_launcher_toast_with_action(
                    msg,
                    "info",
                    Some("reconnect"),
                    Some(action_lbl),
                    Some(8000),
                );
            } else {
                self.emit_toast(msg, ToastSeverity::Info, 5.0);
            }
        }
        if launcher_dirty {
            self.web_launcher.dirty = true;
        }
    }
}
