use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Style, Visuals};
use std::path::Path;

/// DMRun Obsidian-Violet design system tokens.
pub struct Palette;

impl Palette {
    /// `#0B0912` — Deep space obsidian canvas.
    pub const BG_CANVAS: Color32 = Color32::from_rgb(0x0B, 0x09, 0x12);
    /// `#13101E` — Elevated panel / rail / topbar surface.
    pub const BG_ELEVATED: Color32 = Color32::from_rgb(0x13, 0x10, 0x1E);
    /// `#1B1728` — Glass card & input surface.
    pub const BG_CARD: Color32 = Color32::from_rgb(0x1B, 0x17, 0x28);
    /// `#262138` — Interactive hover surface.
    pub const BG_HOVER: Color32 = Color32::from_rgb(0x26, 0x21, 0x38);
    /// `#B9A6FF` — DMRun signature lavender accent.
    pub const ACCENT_LAVENDER: Color32 = Color32::from_rgb(0xB9, 0xA6, 0xFF);
    /// `#8E75F5` — Saturated lavender for active CTA fills.
    pub const ACCENT_VIOLET: Color32 = Color32::from_rgb(0x8E, 0x75, 0xF5);
    /// `#5CE1E6` — Icy cyan telemetry highlight.
    pub const ACCENT_CYAN: Color32 = Color32::from_rgb(0x5C, 0xE1, 0xE6);
    /// `#4ADE80` — Online emerald status indicator.
    pub const STATUS_ONLINE: Color32 = Color32::from_rgb(0x4A, 0xDE, 0x80);
    /// `#F59E0B` — Warning amber.
    pub const STATUS_AMBER: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);
    /// `#F43F5E` — Error / danger coral.
    pub const STATUS_CORAL: Color32 = Color32::from_rgb(0xF4, 0x3F, 0x5E);
    /// Primary off-white text (`#F2EEFF`).
    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xF2, 0xEE, 0xFF);
    /// Secondary muted lavender-gray text (`#A9A1C2`).
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0xA9, 0xA1, 0xC2);
    /// Subtle tertiary metadata text (`#746C8E`).
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x74, 0x6C, 0x8E);
    /// Crisp 1px border `rgba(255, 255, 255, 0.08)`.
    pub const BORDER_SUBTLE: Color32 = Color32::from_rgba_premultiplied(20, 20, 20, 20);
    /// Highlighted border `rgba(185, 166, 255, 0.35)`.
    pub const BORDER_ACCENT: Color32 = Color32::from_rgba_premultiplied(65, 58, 89, 89);

    pub fn border_subtle_stroke() -> Stroke {
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 20))
    }

    pub fn border_accent_stroke(alpha: u8) -> Stroke {
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(0xB9, 0xA6, 0xFF, alpha),
        )
    }
}

#[derive(Clone, Copy)]
pub struct ThemeColors {
    pub bg_canvas: Color32,
    pub bg_elevated: Color32,
    pub bg_card: Color32,
    pub bg_hover: Color32,
    pub accent_lavender: Color32,
    pub accent_violet: Color32,
    pub accent_hover: Color32,
    pub accent_cyan: Color32,
    pub status_online: Color32,
    pub status_amber: Color32,
    pub status_coral: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub border_subtle: Color32,
}

impl ThemeColors {
    pub fn for_mode(is_dark: bool) -> Self {
        let color = |dark: u32, light: u32| {
            let [_, r, g, b] = (if is_dark { dark } else { light }).to_be_bytes();
            Color32::from_rgb(r, g, b)
        };
        Self {
            bg_canvas: color(0x0E1016, 0xF5F6FA),
            bg_elevated: color(0x151821, 0xECEFF6),
            bg_card: color(0x1A1E29, 0xFFFFFF),
            bg_hover: color(0x232838, 0xECEFFA),
            accent_lavender: color(0xC2BBFF, 0x5144BA),
            accent_violet: color(0x6D5EF8, 0x5A4AE3),
            accent_hover: color(0x7E70FF, 0x4D3DD4),
            accent_cyan: color(0x79DCE8, 0x096872),
            status_online: color(0x68DBA3, 0x12683F),
            status_amber: color(0xFFCC80, 0x855000),
            status_coral: color(0xFF92A0, 0xA22540),
            text_primary: color(0xF5F6FA, 0x141824),
            text_secondary: color(0xC5CCDC, 0x4A5368),
            text_muted: color(0xA2ACC1, 0x606B82),
            border_subtle: if is_dark {
                Color32::from_white_alpha(20)
            } else {
                color(0, 0xE2E6F0)
            },
        }
    }
    pub(crate) fn launcher(is_dark: bool) -> Self {
        let color = |dark: u32, light: u32| {
            let [_, r, g, b] = (if is_dark { dark } else { light }).to_be_bytes();
            Color32::from_rgb(r, g, b)
        };
        Self {
            bg_canvas: color(0x101219, 0xF7F5EE),
            bg_elevated: color(0x1C2029, 0xEDEAE1),
            bg_card: color(0x222630, 0xFFFFFF),
            bg_hover: color(0x313440, 0xE5E1D5),
            accent_lavender: color(0xFFC58A, 0x87440D),
            accent_violet: color(0x965021, 0x8A4219),
            accent_hover: color(0xA95B25, 0x733813),
            accent_cyan: color(0xFFB578, 0x82400E),
            text_primary: color(0xF5F6FA, 0x272820),
            text_secondary: color(0xC5CCDC, 0x46473F),
            text_muted: color(0xA2ACC1, 0x595B52),
            border_subtle: if is_dark {
                Color32::from_white_alpha(20)
            } else {
                color(0, 0xD5D2C6)
            },
            ..Self::for_mode(is_dark)
        }
    }
    pub fn border_subtle_stroke(self) -> Stroke {
        Stroke::new(1.0_f32, self.border_subtle)
    }
    pub fn border_accent_stroke(self, alpha: u8) -> Stroke {
        Stroke::new(
            1.0_f32,
            self.accent_lavender.gamma_multiply(alpha as f32 / 255.0),
        )
    }
}

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

pub fn semibold_font_id(size: f32) -> egui::FontId {
    egui::FontId::new(size, semibold())
}

fn system_face(medium: bool) -> Option<(std::path::PathBuf, u32)> {
    #[cfg(target_os = "linux")]
    {
        let patterns: &[&str] = if medium {
            &[
                "Source Han Sans SC:style=Medium:lang=zh-cn",
                "Noto Sans CJK SC:style=Medium:lang=zh-cn",
                "sans-serif:style=Bold:lang=zh-cn",
            ]
        } else {
            &[
                "Source Han Sans SC:style=Regular:lang=zh-cn",
                "Noto Sans CJK SC:style=Regular:lang=zh-cn",
                "WenQuanYi Micro Hei:lang=zh-cn",
                "sans-serif:style=Regular:lang=zh-cn",
            ]
        };
        for pattern in patterns {
            let Ok(output) = std::process::Command::new("fc-match")
                .args(["-f", "%{file}\t%{index}\n", pattern])
                .output()
            else {
                continue;
            };
            let line = String::from_utf8_lossy(&output.stdout);
            if let Some((path, index)) = line.trim().rsplit_once('\t') {
                if let Ok(index @ 0..65536) = index.parse() {
                    let file = Path::new(path);
                    if file
                        .file_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case("SourceHanSans.ttc"))
                        && index != if medium { 27 } else { 17 }
                    {
                        continue;
                    }
                    if file.is_file() {
                        return Some((path.into(), index));
                    }
                }
            }
        }
    }
    let candidates = if medium {
        [
            (r"C:\Windows\Fonts\msyhbd.ttc", 0),
            ("/System/Library/Fonts/PingFang.ttc", 4),
            ("/usr/share/fonts/opentype/noto/NotoSansCJK-Medium.ttc", 2),
        ]
    } else {
        [
            (r"C:\Windows\Fonts\msyh.ttc", 0),
            ("/System/Library/Fonts/PingFang.ttc", 2),
            ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 2),
        ]
    };
    candidates
        .into_iter()
        .find(|(p, _)| Path::new(p).is_file())
        .map(|(p, i)| (p.into(), i))
}

pub fn discover_system_cjk_font() -> Option<(std::path::PathBuf, u32)> {
    system_face(false)
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    // egui bundles Hack Regular even on systems without installed outline fonts.
    fonts
        .families
        .get_mut(&FontFamily::Proportional)
        .unwrap()
        .insert(0, "Hack".into());
    let mut headings = fonts.families[&FontFamily::Proportional].clone();
    for (medium, name) in [(false, "Station Regular"), (true, "Station Medium")] {
        if let Some((path, index)) = system_face(medium) {
            if let Ok(bytes) = std::fs::read(path) {
                let mut fd = FontData::from_owned(bytes);
                fd.index = index;
                fonts.font_data.insert(name.into(), fd.into());
                headings.insert(0, name.into());
                if !medium {
                    fonts
                        .families
                        .get_mut(&FontFamily::Proportional)
                        .unwrap()
                        .insert(0, name.into());
                    fonts
                        .families
                        .get_mut(&FontFamily::Monospace)
                        .unwrap()
                        .push(name.into());
                }
            }
        }
    }
    fonts.families.insert(semibold(), headings);
    ctx.set_fonts(fonts);
}

pub fn apply_obsidian_violet_theme(ctx: &egui::Context) {
    install_fonts(ctx);
    apply_theme(ctx, true);
}

pub fn apply_theme(ctx: &egui::Context, is_dark: bool) {
    ctx.set_theme(if is_dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    let mut style = Style::default();
    style.visuals = themed_visuals(is_dark, ThemeColors::for_mode(is_dark));
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.window_margin = egui::Margin::same(14);
    ctx.set_style(style);
}

pub(crate) fn apply_launcher_visuals(ui: &mut egui::Ui) {
    let dark = ui.visuals().dark_mode;
    let colors = ThemeColors::launcher(dark);
    *ui.visuals_mut() = themed_visuals(dark, colors);
}

fn themed_visuals(is_dark: bool, colors: ThemeColors) -> Visuals {
    let mut visuals = if is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    visuals.override_text_color = Some(colors.text_primary);
    visuals.panel_fill = colors.bg_canvas;
    visuals.window_fill = colors.bg_elevated;
    visuals.faint_bg_color = colors.bg_elevated;
    visuals.extreme_bg_color = colors.bg_canvas;
    visuals.code_bg_color = colors.bg_card;
    visuals.hyperlink_color = colors.accent_cyan;
    visuals.warn_fg_color = colors.status_amber;
    visuals.error_fg_color = colors.status_coral;
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.window_stroke = colors.border_subtle_stroke();

    visuals.slider_trailing_fill = true;
    visuals.selection.bg_fill = colors.accent_violet;
    visuals.selection.stroke = Stroke::new(1.0_f32, colors.accent_lavender);

    visuals.widgets.noninteractive.bg_fill = colors.bg_card;
    visuals.widgets.noninteractive.weak_bg_fill = colors.bg_elevated;
    visuals.widgets.noninteractive.bg_stroke = colors.border_subtle_stroke();
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, colors.text_secondary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = colors.bg_card;
    visuals.widgets.inactive.weak_bg_fill = colors.bg_card;
    visuals.widgets.inactive.bg_stroke = colors.border_subtle_stroke();
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, colors.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = colors.bg_hover;
    visuals.widgets.hovered.weak_bg_fill = colors.bg_hover;
    visuals.widgets.hovered.bg_stroke = colors.border_accent_stroke(110);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, colors.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = colors.accent_violet;
    visuals.widgets.active.weak_bg_fill = colors.accent_violet;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, colors.accent_lavender);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, colors.bg_canvas);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.widgets.open.bg_fill = colors.bg_hover;
    visuals.widgets.open.bg_stroke = colors.border_accent_stroke(140);
    visuals.widgets.open.corner_radius = CornerRadius::same(8);

    if !is_dark {
        // Let selectable widgets use the selection foreground when painting their labels.
        visuals.override_text_color = None;
        visuals.widgets.noninteractive.fg_stroke.color = colors.text_primary;
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(0xdd, 0xd6, 0xc8);
        visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(0xee, 0xe9, 0xdf);
        visuals.widgets.inactive.bg_stroke =
            Stroke::new(1.0_f32, Color32::from_rgb(0xae, 0xa4, 0x94));
        visuals.selection.bg_fill = Color32::from_rgb(0xc2, 0x64, 0x0a);
        visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    }
    visuals
}

pub fn scale_selector(ui: &mut egui::Ui, scale: &mut f32) -> bool {
    let mut changed = false;
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 34.0;
        egui::ComboBox::from_id_salt("ui_scale")
            .width(80.0)
            .selected_text(format!("{:.0}%", *scale * 100.0))
            .show_ui(ui, |ui| {
                for percent in [90, 100, 115, 125, 140] {
                    changed |= ui
                        .selectable_value(scale, percent as f32 / 100.0, format!("{percent}%"))
                        .changed();
                }
            });
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_slider_tokens_survive_launcher_styling() {
        fn check(v: &Visuals) {
            assert!(v.slider_trailing_fill);
            assert_eq!(
                v.widgets.inactive.bg_fill,
                Color32::from_rgb(0xdd, 0xd6, 0xc8)
            );
            assert_eq!(
                v.widgets.inactive.weak_bg_fill,
                Color32::from_rgb(0xee, 0xe9, 0xdf)
            );
            assert_eq!(
                v.widgets.inactive.bg_stroke,
                Stroke::new(1.0_f32, Color32::from_rgb(0xae, 0xa4, 0x94))
            );
            assert_eq!(v.selection.bg_fill, Color32::from_rgb(0xc2, 0x64, 0x0a));
            assert_eq!(v.selection.stroke, Stroke::new(1.0_f32, Color32::WHITE));
        }
        let ctx = egui::Context::default();
        apply_theme(&ctx, false);
        check(&ctx.style().visuals);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                apply_launcher_visuals(ui);
                check(ui.visuals());
            });
        });
    }
}
