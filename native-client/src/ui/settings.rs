use crate::audio::{AcousticTelemetry, AudioMixerConfig, CLEAR_LOWPASS_HZ};
use crate::render::{GpuBackendInfo, GraphicsPreset, RenderSettings, RenderTelemetry};
use crate::ui::i18n::UiLocale;
use crate::ui::motion::SmoothCollapse;

use egui::{Color32, CornerRadius, Pos2, Stroke, Vec2};
use std::collections::VecDeque;

const MAX_SPARKLINE_SAMPLES: usize = 120;

/// Result returned by [`SettingsDrawerState::show`].
#[derive(Debug, Clone, Copy, Default)]
pub struct SettingsDrawerOutcome {
    pub changed: bool,
    pub animating: bool,
    pub register_protocol: bool,
}

/// Slide-over Glassmorphic Settings & Telemetry Drawer state.
pub struct SettingsDrawerState {
    pub drawer: SmoothCollapse,
    frame_times_ms: VecDeque<f32>,
    pub last_fps: f32,
    pub acoustic_telemetry: AcousticTelemetry,
}

impl Default for SettingsDrawerState {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsDrawerState {
    pub fn new() -> Self {
        Self {
            drawer: SmoothCollapse::new(false),
            frame_times_ms: VecDeque::with_capacity(MAX_SPARKLINE_SAMPLES),
            last_fps: 60.0,
            acoustic_telemetry: AcousticTelemetry::default(),
        }
    }

    pub fn set_acoustic_telemetry(&mut self, telemetry: AcousticTelemetry) {
        self.acoustic_telemetry = telemetry;
    }

    pub fn toggle(&mut self) {
        self.drawer.toggle();
    }

    pub fn is_open(&self) -> bool {
        self.drawer.open
    }

    pub fn record_frame_time(&mut self, dt_ms: f32) {
        let clamped = dt_ms.clamp(0.5, 100.0);
        if self.frame_times_ms.len() >= MAX_SPARKLINE_SAMPLES {
            self.frame_times_ms.pop_front();
        }
        self.frame_times_ms.push_back(clamped);
        let avg = self.average_frame_ms();
        if avg > 0.01 {
            self.last_fps = 1000.0 / avg;
        }
    }

    pub fn average_frame_ms(&self) -> f32 {
        if self.frame_times_ms.is_empty() {
            return 16.6;
        }
        let sum: f32 = self.frame_times_ms.iter().sum();
        sum / (self.frame_times_ms.len() as f32)
    }

    pub fn p99_frame_ms(&self) -> f32 {
        if self.frame_times_ms.is_empty() {
            return 16.6;
        }
        let mut sorted: Vec<f32> = self.frame_times_ms.iter().copied().collect();
        sorted.sort_by(f32::total_cmp);
        let idx = ((sorted.len() as f32) * 0.99).floor() as usize;
        sorted[idx.min(sorted.len() - 1)]
    }

    /// Render the slide-over glassmorphic Settings Drawer on the right edge.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        dt: f32,
        locale: &mut UiLocale,
        render_settings: &mut RenderSettings,
        audio_mixer: &mut AudioMixerConfig,
        prefer_binary_view: &mut bool,
        movement_prediction: &mut bool,
        developer_mode: &mut bool,
        theme_mode: &mut crate::config::ThemeMode,
        ui_scale: &mut f32,
        gpu_info: &GpuBackendInfo,
        telemetry: &RenderTelemetry,
        audio_backend: &str,
        webview_backend: &str,
    ) -> SettingsDrawerOutcome {
        let colors = crate::ui::theme::ThemeColors::launcher(ctx.style().visuals.dark_mode);
        let (t, animating) = self.drawer.step(dt);
        if t <= 0.01 {
            return SettingsDrawerOutcome {
                changed: false,
                animating,
                register_protocol: false,
            };
        }

        let mut changed = false;
        let mut register_protocol = false;
        let cur_locale = *locale;
        let drawer_w = ctx.screen_rect().width().min(396.0);
        let screen = ctx.screen_rect();
        let x = screen.right() - drawer_w * t;
        // Logical height shrinks with UI scaling. Keep room for scrolling
        // instead of forcing the bottom of the drawer past a small window.
        let top = screen.top() + if screen.height() < 280.0 { 4.0 } else { 56.0 };
        let height = (screen.bottom() - top - 8.0).max(32.0);

        egui::Area::new(egui::Id::new("dmrun_settings_drawer"))
            .fixed_pos(Pos2::new(x, top))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                super::theme::apply_launcher_visuals(ui);
                let bg = colors.bg_elevated;
                egui::Frame::NONE
                    .fill(bg)
                    .stroke(colors.border_accent_stroke((t * 90.0) as u8))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(drawer_w - 30.0);
                        ui.set_min_height(height - 30.0);
                        ui.set_max_height(height - 30.0);

                        ui.horizontal(|ui| {
                            let title = if *developer_mode {
                                cur_locale.tr("设置与硬件遥测", "Settings & Telemetry")
                            } else {
                                cur_locale.tr("游戏设置", "Game Settings")
                            };
                            ui.label(
                                egui::RichText::new(title)
                                    .font(super::workspace::heading_font(ui, 16.))
                                    .color(colors.text_primary),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button(cur_locale.tr("关闭", "Close")).clicked() {
                                        self.drawer.set_open(false);
                                    }
                                },
                            );
                        });
                        ui.add_space(10.0);

                        egui::ScrollArea::vertical()
                            .id_salt("dmrun_settings_scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                use crate::config::ThemeMode;
                                // ── Section 1: Appearance ──
                                section_card(ui, cur_locale.tr("外观与语言", "Appearance"), |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        for (mode, label, tip_zh, tip_en) in [
                                            (
                                                ThemeMode::System,
                                                cur_locale.tr("跟随系统", "System"),
                                                "自动跟随操作系统的深色或浅色外观。",
                                                "Automatically follow your OS light or dark appearance.",
                                            ),
                                            (
                                                ThemeMode::Light,
                                                cur_locale.tr("浅色", "Light"),
                                                "使用明亮温和的浅色界面主题。",
                                                "Use the warm parchment light theme.",
                                            ),
                                            (
                                                ThemeMode::Dark,
                                                cur_locale.tr("深色", "Dark"),
                                                "使用低眩光的深色界面主题。",
                                                "Use the low-glare dark slate theme.",
                                            ),
                                        ] {
                                            changed |= ui
                                                .selectable_value(theme_mode, mode, label)
                                                .on_hover_text(cur_locale.tr(tip_zh, tip_en))
                                                .changed();
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(cur_locale.tr("界面缩放", "UI Scale")).on_hover_text(
                                            cur_locale.tr(
                                                "调整界面文字与控件的整体缩放比例（90%–140%）。",
                                                "Adjust overall text and control scaling (90%–140%).",
                                            ),
                                        );
                                        changed |= super::theme::scale_selector(ui, ui_scale);
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(cur_locale.tr("语言", "Language")).on_hover_text(
                                            cur_locale.tr(
                                                "选择客户端界面显示语言（支持 7 种语言）。",
                                                "Choose the client display language (7 languages supported).",
                                            ),
                                        );
                                        egui::ComboBox::from_id_salt("dmrun_settings_locale")
                                            .selected_text(locale.full_label())
                                            .show_ui(ui, |ui| {
                                                for candidate in UiLocale::ALL {
                                                    if ui
                                                        .selectable_value(
                                                            locale,
                                                            candidate,
                                                            candidate.full_label(),
                                                        )
                                                        .changed()
                                                    {
                                                        changed = true;
                                                    }
                                                }
                                            });
                                    });
                                });

                                // ── Section 2: System & General ──
                                section_card(
                                    ui,
                                    locale.tr("系统与常规", "System & General"),
                                    |ui| {
                                        if ui
                                            .button(locale.tr(
                                                "注册 dmrun:// 协议",
                                                "Register dmrun:// Protocol",
                                            ))
                                            .on_hover_text(locale.tr(
                                                "在操作系统中注册 dmrun:// 与 dmruns:// 深度链接，点击网页服务器链接可直接唤起桌面客户端。",
                                                "Register dmrun:// and dmruns:// OS URL handlers so browser links launch the desktop client directly.",
                                            ))
                                            .clicked()
                                        {
                                            register_protocol = true;
                                        }
                                        changed |= settings_checkbox(
                                            ui,
                                            developer_mode,
                                            locale.tr("开发者模式", "Developer Mode"),
                                            locale.tr(
                                                "开启后显示空间声学遥测、音频与 TGUI 后端信息、显卡与 Mega-Atlas 性能诊断面板。",
                                                "Show internal diagnostics including spatial acoustics telemetry, audio/TGUI backend info, and GPU & Mega-Atlas metrics.",
                                            ),
                                        );
                                    },
                                );

                                // ── Section 3: Renderer & Network ──
                                section_card(
                                    ui,
                                    locale.tr("渲染与网络", "Renderer & Network"),
                                    |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            for (preset, zh, en, tip_zh, tip_en) in [
                                                (
                                                    GraphicsPreset::Performance,
                                                    "极速 / 低配",
                                                    "Performance",
                                                    "关闭抗锯齿、射线光影、全局光照并简化特效滤镜，大幅降低核显与低配显卡占用。",
                                                    "Disables anti-aliasing, soft ray shadows, and GI while simplifying plane filters for low-VRAM or integrated GPUs.",
                                                ),
                                                (
                                                    GraphicsPreset::Original,
                                                    "像素锐利",
                                                    "Original",
                                                    "关闭抗锯齿与全局光照，保留原汁原味的锐利像素画面与最低 GPU 占用。",
                                                    "Nearest-neighbor crisp pixels with AA and GI off for classic SS13 clarity.",
                                                ),
                                                (
                                                    GraphicsPreset::High,
                                                    "高画质",
                                                    "High",
                                                    "启用平滑光照、锐利双线性缩放与轻微辉光。",
                                                    "Smooth lighting, sharp bilinear scaling and subtle bloom.",
                                                ),
                                                (
                                                    GraphicsPreset::Ultra,
                                                    "极致光影",
                                                    "Ultra",
                                                    "启用抗锯齿与 2D Radiance Cascades 实时全局光照，呈现柔和光线漫反射。",
                                                    "Enables anti-aliasing and real-time 2D Radiance Cascades Global Illumination.",
                                                ),
                                                (GraphicsPreset::Custom, "自定义", "Custom", "保留当前画质设置。", "Keep current graphics settings."),
                                            ] {
                                                let selected = render_settings.preset == preset;
                                                let btn = egui::Button::new(
                                                    egui::RichText::new(locale.tr(zh, en))
                                                        .size(12.0)
                                                        .color(if selected {
                                                            colors.bg_canvas
                                                        } else {
                                                            colors.text_primary
                                                        }),
                                                )
                                                .fill(if selected {
                                                    colors.accent_lavender
                                                } else {
                                                    colors.bg_card
                                                });
                                                if ui
                                                    .add(btn)
                                                    .on_hover_text(locale.tr(tip_zh, tip_en))
                                                    .clicked()
                                                {
                                                    render_settings.apply_preset(preset);
                                                    changed = true;
                                                }
                                            }
                                        });
                                        ui.add_space(8.0);

                                        if ui
                                            .add(
                                                egui::Slider::new(
                                                    &mut render_settings.resolution_scale,
                                                    0.5..=2.0,
                                                )
                                                .step_by(0.25)
                                                .text(locale.tr("分辨率缩放", "Resolution Scale")),
                                            )
                                            .on_hover_text(locale.tr(
                                                "调整游戏视口内部渲染分辨率倍率（50%–200%），降低可提升帧率，提高可增强精细度。",
                                                "Scale internal viewport rendering resolution (50%–200%). Lower boosts FPS; higher sharpens details.",
                                            ))
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                        ui.add_space(6.0);
                                        let mut vsync_active =
                                            render_settings.vsync && render_settings.max_fps == 0;
                                        if settings_checkbox(
                                            ui,
                                            &mut vsync_active,
                                            locale.tr("垂直同步", "Vertical Sync"),
                                            locale.tr(
                                                "与帧率上限互斥：开启后自动跟随显示器原生刷新率并消除撕裂；关闭后按下方帧率上限控制渲染帧率。",
                                                "Mutually exclusive with FPS Limit: locks presentation to your monitor refresh rate without tearing; disable to pick a fixed FPS cap or Unlimited.",
                                            ),
                                        ) {
                                            if vsync_active {
                                                render_settings.vsync = true;
                                                render_settings.max_fps = 0;
                                            } else {
                                                render_settings.vsync = false;
                                                if render_settings.max_fps == 0 {
                                                    render_settings.max_fps = 60;
                                                }
                                            }
                                            changed = true;
                                        }
                                        ui.horizontal(|ui| {
                                            ui.label(locale.tr("帧率上限", "FPS Limit"));
                                            let vsync_mode = render_settings.vsync
                                                && render_settings.max_fps == 0;
                                            let cur_fps = render_settings.max_fps;
                                            let cur_label = if vsync_mode {
                                                locale
                                                    .tr("跟随显示器刷新率", "Match Display Refresh")
                                                    .to_string()
                                            } else if cur_fps == 0 {
                                                locale.tr("无限制", "Unlimited").to_string()
                                            } else {
                                                format!("{cur_fps} FPS")
                                            };
                                            egui::ComboBox::from_id_salt("settings_max_fps_combo")
                                                .selected_text(cur_label)
                                                .show_ui(ui, |ui| {
                                                    if ui
                                                        .selectable_label(
                                                            vsync_mode,
                                                            locale.tr(
                                                                "跟随显示器刷新率",
                                                                "Match Display Refresh",
                                                            ),
                                                        )
                                                        .clicked()
                                                    {
                                                        render_settings.vsync = true;
                                                        render_settings.max_fps = 0;
                                                        changed = true;
                                                    }
                                                    for &fps_opt in
                                                        &[30u32, 60, 90, 120, 144, 165, 240, 0]
                                                    {
                                                        let lbl = if fps_opt == 0 {
                                                            locale
                                                                .tr("无限制", "Unlimited")
                                                                .to_string()
                                                        } else {
                                                            format!("{fps_opt} FPS")
                                                        };
                                                        let selected =
                                                            !vsync_mode && cur_fps == fps_opt;
                                                        if ui.selectable_label(selected, lbl).clicked()
                                                        {
                                                            render_settings.vsync = false;
                                                            render_settings.max_fps = fps_opt;
                                                            changed = true;
                                                        }
                                                    }
                                                })
                                                .response
                                                .on_hover_text(locale.tr(
                                                    "与垂直同步互斥：选择「跟随显示器刷新率」将自动开启垂直同步，选择固定帧率上限或无限制将自动关闭垂直同步。",
                                                    "Mutually exclusive with Vertical Sync: selecting Match Display Refresh enables VSync, while choosing a fixed FPS cap or Unlimited disables VSync.",
                                                ));
                                        });
                                        ui.add_space(4.0);
                                        changed |= settings_checkbox(
                                            ui,
                                            &mut render_settings.radiance_cascades,
                                            locale.tr("全局光照", "Global Illumination"),
                                            locale.tr(
                                                "开启 2D Radiance Cascades 实时全局光照与柔和光线漫反射（游戏内可按 Ctrl+Alt+F8 快速切换；关闭保持经典光照）。",
                                                "Enable real-time 2D Radiance Cascades Global Illumination (press Ctrl+Alt+F8 in-game to toggle; off preserves classic lighting).",
                                            ),
                                        );
                                        changed |= visual_controls(ui,*locale,render_settings);
                                        changed |= settings_checkbox(
                                            ui,
                                            &mut render_settings.smooth_camera,
                                            locale.tr("平滑移动插值", "Smooth Movement"),
                                            locale.tr(
                                                "对角色移动与镜头跟随进行逐帧平滑线性插值，消除按格步进的顿挫感。",
                                                "Smoothly interpolate camera and movement transitions between tile steps for fluid high-FPS motion.",
                                            ),
                                        );
                                        changed |= settings_checkbox(
                                            ui,
                                            &mut render_settings.fog_of_war,
                                            locale.tr("柔和射线光影", "Soft Ray Shadows"),
                                            locale.tr(
                                                "基于 GPU 2D DDA 射线步进计算墙体与障碍物后的柔和视野遮挡与战争迷雾效果。",
                                                "Compute soft line-of-sight shadows and fog of war behind walls using GPU 2D DDA raymarching.",
                                            ),
                                        );
                                        changed |= settings_checkbox(
                                            ui,
                                            &mut render_settings.reduce_plane_filters,
                                            locale.tr("简化特效滤镜", "Reduce Plane Filters"),
                                            locale.tr(
                                                "跳过高开销的泛光、阴影与高斯模糊平面滤镜（保留照明遮罩与色彩滤镜），显著减轻核显和低配显卡负担。",
                                                "Skip expensive cosmetic plane bloom, drop-shadow, blur, and outline filters (keeping gameplay lighting masks and color matrices intact).",
                                            ),
                                        );
                                        ui.horizontal(|ui| {
                                            ui.label(locale.tr("显卡偏好", "GPU Preference"));
                                            use dmrun_client_core::GpuPreference;
                                            let cur_pref = render_settings.gpu_preference;
                                            let pref_label = |p| match p {
                                                GpuPreference::LowPower => locale.tr("核显省电", "Low Power (iGPU)"),
                                                GpuPreference::HighPerformance => {
                                                    locale.tr("独显性能", "High Performance (dGPU)")
                                                }
                                                _ => locale.tr("自动", "Auto"),
                                            };
                                            egui::ComboBox::from_id_salt("settings_gpu_pref_combo")
                                                .selected_text(pref_label(cur_pref))
                                                .show_ui(ui, |ui| {
                                                    for opt in
                                                        [GpuPreference::Auto, GpuPreference::LowPower, GpuPreference::HighPerformance]
                                                    {
                                                        if ui
                                                            .selectable_label(
                                                                cur_pref == opt,
                                                                pref_label(opt),
                                                            )
                                                            .clicked()
                                                        {
                                                            render_settings.gpu_preference =
                                                                opt;
                                                            changed = true;
                                                        }
                                                    }
                                                })
                                                .response
                                                .on_hover_text(locale.tr(
                                                    "双显卡笔记本同时运行后台 3D 游戏时建议选择「核显省电」以避免抢占独显；重启客户端后生效。",
                                                    "Select Low Power (iGPU) on hybrid laptops to avoid dGPU contention with background 3D games; takes effect after restart.",
                                                ));
                                        });
                                        changed |= settings_checkbox(
                                            ui,
                                            prefer_binary_view,
                                            locale.tr("二进制视野协议", "Binary View Protocol"),
                                            locale.tr(
                                                "使用紧凑的 DMRB v1 二进制协议（?view=bin）传输视野数据，降低带宽与解析开销；不支持时自动回退至 JSON 增量视野。",
                                                "Use the compact DMRB v1 binary view protocol (?view=bin) for lower bandwidth and faster decoding, with automatic JSON delta fallback.",
                                            ),
                                        );
                                        changed |= settings_checkbox(
                                            ui,
                                            movement_prediction,
                                            locale.tr("移动预测", "Movement Prediction"),
                                            locale.tr(
                                                "在本地先行预测角色移动并与服务器权威状态平滑校正，降低高延迟下的操作滞后感。",
                                                "Predict player movement locally with walkability checks and smoothly reconcile with server updates.",
                                            ),
                                        );
                                    },
                                );
                                // ── Section 4: Spatial Audio Mixer ──
                                section_card(
                                    ui,
                                    locale.tr("空间音频", "Spatial Audio"),
                                    |ui| {
                                        changed |= settings_checkbox(
                                            ui,
                                            &mut audio_mixer.muted,
                                            locale.tr("全部静音", "Mute All"),
                                            locale.tr(
                                                "一键静音游戏内所有音频总线与内置网页窗口声音。",
                                                "Mute all in-game audio buses and embedded browser audio.",
                                            ),
                                        );
                                        changed |= mixer_slider(
                                            ui,
                                            locale.tr("主音量", "Master"),
                                            &mut audio_mixer.master,
                                            colors.accent_lavender,
                                            locale.tr(
                                                "控制游戏整体输出音量（作用于音乐、音效与环境音）。",
                                                "Overall master output volume applied across music, SFX, and ambience.",
                                            ),
                                        );
                                        changed |= mixer_slider(
                                            ui,
                                            locale.tr("音乐", "Music"),
                                            &mut audio_mixer.music,
                                            colors.accent_cyan,
                                            locale.tr(
                                                "调节背景音乐、大厅配乐与点唱机音轨音量。",
                                                "Adjust volume for background music, lobby tracks, and jukeboxes.",
                                            ),
                                        );
                                        changed |= mixer_slider(
                                            ui,
                                            locale.tr("音效", "SFX"),
                                            &mut audio_mixer.sfx,
                                            colors.status_online,
                                            locale.tr(
                                                "调节武器、门禁、警报与交互等空间音效音量。",
                                                "Adjust volume for weapons, airlocks, alarms, and world sound effects.",
                                            ),
                                        );
                                        changed |= mixer_slider(
                                            ui,
                                            locale.tr("环境音", "Ambience"),
                                            &mut audio_mixer.ambience,
                                            colors.status_amber,
                                            locale.tr(
                                                "调节空间站通风、机械轰鸣与区域背景环境声音量。",
                                                "Adjust volume for station ventilation, machinery hum, and area ambience.",
                                            ),
                                        );
                                        ui.add_space(6.0);
                                        changed |= settings_checkbox(
                                            ui,
                                            &mut audio_mixer.spatial_acoustics,
                                            locale.tr("空间声学", "Spatial Acoustics"),
                                            locale.tr(
                                                "模拟真实空间站声学传播：隔墙低通滤波衰减、走廊空间混响与失压真空环境的音频衰落。",
                                                "Simulate station acoustics including wall occlusion low-pass filtering, hallway reverb, and vacuum attenuation.",
                                            ),
                                        );
                                        if audio_mixer.spatial_acoustics {
                                            changed |= mixer_slider(
                                                ui,
                                                locale.tr("隔墙衰减", "Wall Occlusion"),
                                                &mut audio_mixer.occlusion_strength,
                                                colors.accent_violet,
                                                locale.tr(
                                                    "调节声音穿过墙体或关闭舱门时的低通闷音与音量衰减强度。",
                                                    "Control how strongly walls and closed doors muffle distant sounds.",
                                                ),
                                            );
                                            changed |= mixer_slider(
                                                ui,
                                                locale.tr("走廊混响", "Hallway Reverb"),
                                                &mut audio_mixer.reverb_amount,
                                                colors.accent_cyan,
                                                locale.tr(
                                                    "调节狭长走廊与金属舱室内的回声混响比例。",
                                                    "Control echo and reverb intensity inside metal corridors and station rooms.",
                                                ),
                                            );
                                            if *developer_mode {
                                                self.draw_acoustic_indicator(ui, *locale);
                                            }
                                        }
                                        if *developer_mode {
                                            ui.add_space(4.0);
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{}: {audio_backend}",
                                                    locale.tr("音频后端", "Audio Host")
                                                ))
                                                .size(11.0)
                                                .color(colors.text_muted),
                                            );
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{}: {webview_backend}",
                                                    locale.tr("TGUI 后端", "TGUI Host")
                                                ))
                                                .size(11.0)
                                                .color(colors.text_muted),
                                            );
                                        }
                                    },
                                );
                                // ── Section 5 (Developer Mode): Live GPU & Frame-Time Sparkline ──
                                if *developer_mode {
                                    section_card(
                                        ui,
                                        locale.tr("显卡与 Mega-Atlas", "GPU & Mega-Atlas"),
                                        |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    egui::RichText::new(&gpu_info.backend)
                                                        .font(super::workspace::heading_font(ui, 12.))
                                                        .color(colors.accent_cyan),
                                                );
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "· {}",
                                                        gpu_info.device_type
                                                    ))
                                                    .size(11.5)
                                                    .color(colors.text_secondary),
                                                );
                                            });
                                            ui.label(
                                                egui::RichText::new(&gpu_info.adapter_name)
                                                    .size(12.0)
                                                    .color(colors.text_primary),
                                            );
                                            ui.add_space(6.0);
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "{:.0} FPS  ·  {} {:.1}ms  ·  p99 {:.1}ms",
                                                        self.last_fps,
                                                        locale.tr("均值", "avg"),
                                                        self.average_frame_ms(),
                                                        self.p99_frame_ms()
                                                    ))
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(colors.status_online),
                                                );
                                            });
                                            ui.add_space(4.0);
                                            self.draw_sparkline(
                                                ui,
                                                Vec2::new(ui.available_width(), 62.0),
                                            );
                                            ui.add_space(6.0);
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{}   {} / {} / {} / {}",
                                                    locale.tr(
                                                        "绘制 / 精灵 / 贴图 / 图层",
                                                        "Draws / Sprites / Textures / Planes"
                                                    ),
                                                    telemetry.draw_calls,
                                                    telemetry.sprite_instances,
                                                    telemetry.uploaded_textures,
                                                    telemetry.active_planes
                                                ))
                                                .monospace()
                                                .size(10.5)
                                                .color(colors.text_muted),
                                            );
                                            let atlas = &telemetry.mega_atlas;
                                            ui.separator();
                                            ui.label(format!(
                                                "Mega-Atlas   {} / {} {}  ·  {} {}",
                                                atlas.active_layers,
                                                atlas.max_layers,
                                                locale.tr("层", "layers"),
                                                atlas.entries,
                                                locale.tr("条目", "entries")
                                            ));
                                            ui.add(
                                                egui::ProgressBar::new(
                                                    atlas.utilization.clamp(0., 1.),
                                                )
                                                .show_percentage()
                                                .fill(colors.accent_violet),
                                            );
                                            let status = if atlas.evictions == 0 {
                                                colors.status_online
                                            } else {
                                                colors.status_amber
                                            };
                                            egui::Frame::NONE
                                                .fill(status.gamma_multiply(0.14))
                                                .corner_radius(8)
                                                .inner_margin(egui::Margin::symmetric(8, 3))
                                                .show(ui, |ui| {
                                                    ui.colored_label(
                                                        status,
                                                        format!(
                                                            "{} {}",
                                                            atlas.evictions,
                                                            locale.tr("次逐出", "evictions")
                                                        ),
                                                    );
                                                });
                                            if telemetry.gpu_particles_active > 0 {
                                                ui.label(format!(
                                                    "{}   {}",
                                                    locale.tr("GPU 粒子", "GPU particles"),
                                                    telemetry.gpu_particles_active
                                                ));
                                            }
                                            if telemetry.radiance_cascades_enabled {
                                                ui.label(format!(
                                                    "{}   {:.2} ms",
                                                    locale.tr("全局光照", "Radiance Cascades"),
                                                    telemetry.radiance_cascades_ms
                                                ));
                                            }
                                        },
                                    );
                                }
                                ui.add_space(16.0);
                            });
                    });
            });

        SettingsDrawerOutcome {
            changed,
            animating,
            register_protocol,
        }
    }

    fn draw_sparkline(&self, ui: &mut egui::Ui, size: Vec2) {
        let colors = crate::ui::theme::ThemeColors::launcher(ui.visuals().dark_mode);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 6.0, colors.bg_canvas);
        painter.rect_stroke(
            rect,
            6.0,
            colors.border_subtle_stroke(),
            egui::StrokeKind::Inside,
        );

        let max_ms = 33.3f32;
        // 16.6ms (60 FPS) guide line
        let y_60 = rect.bottom() - (16.6 / max_ms).clamp(0.0, 1.0) * rect.height();
        painter.line_segment(
            [
                Pos2::new(rect.left() + 2.0, y_60),
                Pos2::new(rect.right() - 2.0, y_60),
            ],
            Stroke::new(1.0_f32, colors.border_subtle),
        );

        if self.frame_times_ms.len() < 2 {
            return;
        }
        let n = self.frame_times_ms.len();
        let step_x = rect.width() / ((MAX_SPARKLINE_SAMPLES - 1) as f32);
        let mut pts = Vec::with_capacity(n);
        for (i, &ms) in self.frame_times_ms.iter().enumerate() {
            let x = rect.right() - ((n - 1 - i) as f32) * step_x;
            let norm = (ms / max_ms).clamp(0.0, 1.0);
            let y = rect.bottom() - norm * (rect.height() - 4.0) - 2.0;
            pts.push(Pos2::new(x, y));
        }
        painter.add(egui::Shape::line(
            pts,
            Stroke::new(1.6_f32, colors.accent_lavender),
        ));
    }

    fn draw_acoustic_indicator(&self, ui: &mut egui::Ui, locale: UiLocale) {
        let colors = crate::ui::theme::ThemeColors::launcher(ui.visuals().dark_mode);
        let p = self.acoustic_telemetry.last_params;
        let (status_text, accent) = if p.in_vacuum || self.acoustic_telemetry.listener_in_vacuum {
            (
                format!(
                    "{} · {:.0} Hz · {:.0}% {}",
                    locale.tr("真空", "VACUUM"),
                    p.lowpass_cutoff_hz,
                    p.vacuum_attenuation * 100.0,
                    locale.tr("空气", "air")
                ),
                colors.status_coral,
            )
        } else if p.walls_occluded > 0 {
            (
                format!(
                    "{} · {} {} · {:.0} Hz",
                    locale.tr("隔墙", "OCCLUDED"),
                    p.walls_occluded,
                    locale.tr(
                        "堵墙",
                        if p.walls_occluded == 1 {
                            "Wall"
                        } else {
                            "Walls"
                        }
                    ),
                    p.lowpass_cutoff_hz
                ),
                colors.status_amber,
            )
        } else {
            (
                format!(
                    "{} · {} {:.0}% · {:.1} kHz",
                    locale.tr("开阔", "CLEAR"),
                    locale.tr("混响", "Reverb"),
                    p.reverb_mix * 100.0,
                    p.lowpass_cutoff_hz / 1000.0
                ),
                colors.status_online,
            )
        };

        egui::Frame::NONE
            .fill(colors.bg_card)
            .stroke(colors.border_subtle_stroke())
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (dot, _) =
                        ui.allocate_exact_size(Vec2::new(8.0, 8.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 3.6, accent);
                    ui.label(
                        egui::RichText::new(status_text)
                            .monospace()
                            .size(11.0)
                            .color(accent),
                    );
                });
                // Log-scaled low-pass cutoff meter (250 Hz .. 22 kHz)
                let norm = ((p.lowpass_cutoff_hz.clamp(250.0, CLEAR_LOWPASS_HZ).ln()
                    - 250.0_f32.ln())
                    / (CLEAR_LOWPASS_HZ.ln() - 250.0_f32.ln()))
                .clamp(0.0, 1.0);
                let (bar_rect, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), 5.0),
                    egui::Sense::hover(),
                );
                ui.painter()
                    .rect_filled(bar_rect, CornerRadius::same(3), colors.bg_canvas);
                let fill_rect = egui::Rect::from_min_size(
                    bar_rect.min,
                    Vec2::new(bar_rect.width() * norm, bar_rect.height()),
                );
                ui.painter()
                    .rect_filled(fill_rect, CornerRadius::same(3), accent);
                ui.label(
                    egui::RichText::new(format!(
                        "{} {:.0}% · {} {:+.2} · {} {} / {}",
                        locale.tr("混响", "Reverb"),
                        p.reverb_mix * 100.0,
                        locale.tr("声像", "Pan"),
                        p.pan,
                        locale.tr("遮挡", "Occluded"),
                        self.acoustic_telemetry.occluded_cues_total,
                        self.acoustic_telemetry.spatial_cues_total,
                    ))
                    .monospace()
                    .size(10.0)
                    .color(colors.text_muted),
                );
            });
    }
}

fn settings_checkbox(ui: &mut egui::Ui, checked: &mut bool, label: &str, tooltip: &str) -> bool {
    ui.scope(|ui| {
        let dark = ui.visuals().dark_mode;
        let colors = super::theme::ThemeColors::launcher(dark);
        let border = if dark {
            Color32::from_white_alpha(95)
        } else {
            Color32::from_rgb(0x56, 0x78, 0x8A)
        };
        let widgets = &mut ui.visuals_mut().widgets;
        for state in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
        ] {
            state.corner_radius = CornerRadius::same(4);
            state.bg_stroke = Stroke::new(1.0_f32, border);
            if *checked {
                state.bg_fill = colors.accent_violet;
                state.fg_stroke = Stroke::new(1.8_f32, Color32::WHITE);
            }
        }
        ui.checkbox(
            checked,
            egui::RichText::new(label).color(colors.text_primary),
        )
        .on_hover_text(tooltip)
        .changed()
    })
    .inner
}

fn section_card(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    let colors = super::theme::ThemeColors::launcher(ui.visuals().dark_mode);
    egui::Frame::NONE
        .fill(colors.bg_card)
        .stroke(colors.border_subtle_stroke())
        .corner_radius(10)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new(title)
                    .font(super::workspace::heading_font(ui, 14.))
                    .color(colors.accent_lavender),
            );
            body(ui);
        });
}

fn mixer_slider(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    color: Color32,
    tooltip: &str,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let (dot, _) = ui.allocate_exact_size(Vec2::new(6.0, 6.0), egui::Sense::hover());
        ui.painter().circle_filled(dot.center(), 3.0, color);
        if ui
            .add(
                egui::Slider::new(value, 0.0..=1.0)
                    .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                    .text(label),
            )
            .on_hover_text(tooltip)
            .changed()
        {
            changed = true;
        }
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn any_text(frame: &egui::FullOutput, needle: &str) -> bool {
        frame.shapes.iter().any(|s| match &s.shape {
            egui::Shape::Text(t) => t.galley.text().contains(needle),
            _ => false,
        })
    }

    fn visible_text(frame: &egui::FullOutput, needle: &str) -> bool {
        frame.shapes.iter().any(|s| match &s.shape {
            egui::Shape::Text(t) => {
                t.galley.text().contains(needle)
                    && s.clip_rect.contains(t.pos + t.galley.size() / 2.)
            }
            _ => false,
        })
    }

    #[test]
    fn developer_mode_off_hides_diagnostics_and_uses_concise_labels() {
        let ctx = egui::Context::default();
        super::super::theme::apply_theme(&ctx, true);
        let mut drawer = SettingsDrawerState::new();
        drawer.drawer = SmoothCollapse::new(true);
        let mut graphics = RenderSettings::default();
        let mut audio = AudioMixerConfig::default();
        let mut binary = true;
        let mut prediction = true;
        let mut dev_mode = false;
        let mut theme = crate::config::ThemeMode::Dark;
        let mut scale = 1.0;
        let mut locale = UiLocale::ZhHans;

        let mut frame = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        egui::vec2(1600., 1200.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    drawer.show(
                        ctx,
                        0.016,
                        &mut locale,
                        &mut graphics,
                        &mut audio,
                        &mut binary,
                        &mut prediction,
                        &mut dev_mode,
                        &mut theme,
                        &mut scale,
                        &Default::default(),
                        &Default::default(),
                        "Rodio + Symphonia",
                        "windows-directcomposition-webview",
                    );
                },
            )
        };
        for _ in 0..4 {
            frame(vec![]);
        }
        let out = frame(vec![]);
        assert!(any_text(&out, "系统与常规"));
        assert!(any_text(&out, "注册 dmrun:// 协议"));
        assert!(any_text(&out, "开发者模式"));
        assert!(any_text(&out, "全局光照"));
        assert!(any_text(&out, "像素抗锯齿"));
        assert!(any_text(&out, "平滑移动插值"));
        assert!(any_text(&out, "二进制视野协议"));
        assert!(any_text(&out, "空间音频"));
        // Technical/developer-only readouts must be hidden when developer_mode is false.
        assert!(!any_text(&out, "音频后端"));
        assert!(!any_text(&out, "TGUI 后端"));
        assert!(!any_text(&out, "显卡与 Mega-Atlas"));
        assert!(!any_text(&out, "开阔 ·"));
        assert!(!any_text(&out, "2D Radiance Cascades"));
        assert!(!any_text(&out, "?view=bin"));
    }

    #[test]
    fn scrolling_the_light_drawer_reaches_gpu_telemetry_at_960p() {
        let ctx = egui::Context::default();
        super::super::theme::apply_theme(&ctx, false);
        let mut drawer = SettingsDrawerState::new();
        drawer.drawer = SmoothCollapse::new(true);
        let mut graphics = RenderSettings::default();
        let mut audio = AudioMixerConfig::default();
        let mut binary = true;
        let mut prediction = true;
        let mut dev_mode = true;
        let mut theme = crate::config::ThemeMode::Light;
        let mut scale = 1.;
        let mut locale = UiLocale::ZhHans;
        let mut frame = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        egui::vec2(1600., 960.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    drawer.show(
                        ctx,
                        0.016,
                        &mut locale,
                        &mut graphics,
                        &mut audio,
                        &mut binary,
                        &mut prediction,
                        &mut dev_mode,
                        &mut theme,
                        &mut scale,
                        &Default::default(),
                        &Default::default(),
                        "audio",
                        "webview",
                    );
                },
            )
        };
        for _ in 0..4 {
            frame(vec![]);
        }
        assert!(visible_text(&frame(vec![]), "系统与常规"));
        frame(vec![
            egui::Event::PointerMoved(egui::pos2(1450., 800.)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0., -1800.),
                modifiers: Default::default(),
            },
        ]);
        for _ in 0..8 {
            frame(vec![]);
        }
        let output = frame(vec![]);
        assert!(visible_text(&output, "显卡与 Mega-Atlas"));
        assert!(visible_text(&output, "绘制 / 精灵 / 贴图 / 图层"));
        assert!(visible_text(&output, "次逐出"));
        assert!(any_text(&output, "音频后端"));
        assert!(any_text(&output, "TGUI 后端"));
    }
}

fn visual_controls(ui: &mut egui::Ui, locale: UiLocale, render: &mut RenderSettings) -> bool {
    use crate::render::{AntiAliasing, Bloom, MapScalingMode, Tonemap};
    fn choices<T: PartialEq>(
        ui: &mut egui::Ui,
        name: &str,
        value: &mut T,
        options: impl IntoIterator<Item = (T, &'static str)>,
    ) -> bool {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(name);
            for (variant, label) in options {
                changed |= ui.selectable_value(value, variant, label).changed();
            }
        });
        changed
    }
    let off = locale.tr("关闭", "Off");
    let mut changed = choices(
        ui,
        locale.tr("像素抗锯齿", "Anti-Aliasing"),
        &mut render.anti_aliasing,
        [
            (AntiAliasing::Off, off),
            (AntiAliasing::SharpBilinear, "Sharp bilinear"),
            (AntiAliasing::XbrLite, "xBR-lite"),
            (AntiAliasing::Smaa, "SMAA-lite"),
        ],
    );
    ui.collapsing(locale.tr("高级图像设置", "Advanced graphics"), |ui| {
        changed |= choices(
            ui,
            locale.tr("地图缩放", "Map scaling"),
            &mut render.scaling_mode,
            [
                (MapScalingMode::Fit, locale.tr("适应", "Fit")),
                (MapScalingMode::Integer, locale.tr("整数", "Integer")),
                (MapScalingMode::Pixel, locale.tr("像素", "Pixel")),
                (MapScalingMode::Stretch, locale.tr("拉伸", "Stretch")),
            ],
        );
        changed |= choices(
            ui,
            locale.tr("辉光", "Bloom"),
            &mut render.bloom,
            [
                (Bloom::Off, off),
                (Bloom::Subtle, locale.tr("轻微", "Subtle")),
                (Bloom::Medium, locale.tr("中等", "Medium")),
            ],
        );
        changed |= choices(
            ui,
            locale.tr("色调映射", "Tone mapping"),
            &mut render.tonemap,
            [(Tonemap::Off, off), (Tonemap::Aces, "ACES")],
        );
        changed |= ui
            .checkbox(
                &mut render.smooth_lighting,
                locale.tr("平滑光照", "Smooth lighting"),
            )
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut render.sharpening, 0.0..=1.0).text("CAS"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut render.gi_intensity, 0.0..=1.5).text("GI"))
            .changed();
    });
    if changed {
        render.preset = GraphicsPreset::Custom;
    }
    changed
}
