use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Style, Visuals};
use std::path::Path;

/// Dark defaults for standalone widgets. Preserve the existing public names
/// so embedders can adopt the same palette without a source change.
pub struct Palette;

impl Palette {
    pub const BG_CANVAS: Color32 = Color32::from_rgb(0x08, 0x14, 0x21);
    pub const BG_ELEVATED: Color32 = Color32::from_rgb(0x0D, 0x1E, 0x30);
    pub const BG_CARD: Color32 = Color32::from_rgb(0x10, 0x24, 0x37);
    pub const BG_HOVER: Color32 = Color32::from_rgb(0x1B, 0x39, 0x4F);
    pub const ACCENT_LAVENDER: Color32 = Color32::from_rgb(0x66, 0xE6, 0xDC);
    pub const ACCENT_VIOLET: Color32 = Color32::from_rgb(0x00, 0x6E, 0x70);
    pub const ACCENT_CYAN: Color32 = Color32::from_rgb(0x66, 0xE6, 0xDC);
    pub const STATUS_ONLINE: Color32 = Color32::from_rgb(0x68, 0xDB, 0xA3);
    pub const STATUS_AMBER: Color32 = Color32::from_rgb(0xFF, 0xC4, 0x85);
    pub const STATUS_CORAL: Color32 = Color32::from_rgb(0xFF, 0x92, 0xA0);
    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xED, 0xF7, 0xFC);
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0xCF, 0xE0, 0xEC);
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(0xAC, 0xC2, 0xD2);
    pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x26, 0x42, 0x57);
    pub const BORDER_ACCENT: Color32 = Color32::from_rgb(0x38, 0x59, 0x70);

    pub fn border_subtle_stroke() -> Stroke {
        Stroke::new(1.0_f32, Self::BORDER_SUBTLE)
    }

    pub fn border_accent_stroke(alpha: u8) -> Stroke {
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(0x66, 0xE6, 0xDC, alpha),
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
            bg_canvas: color(0x081421, 0xEEF5F8),
            bg_elevated: color(0x0D1E30, 0xF8FCFF),
            bg_card: color(0x102437, 0xFFFFFF),
            bg_hover: color(0x1B394F, 0xD9EAF0),
            accent_lavender: color(0x66E6DC, 0x006C70),
            // The egui shell draws white text over filled controls in both modes.
            accent_violet: color(0x006E70, 0x00666B),
            accent_hover: color(0x007674, 0x005C66),
            accent_cyan: color(0x78DBFA, 0x075F88),
            status_online: color(0x68DBA3, 0x12683F),
            status_amber: color(0xFFC485, 0x855000),
            status_coral: color(0xFF92A0, 0xA22540),
            text_primary: color(0xEDF7FC, 0x10283B),
            text_secondary: color(0xCFE0EC, 0x29465D),
            text_muted: color(0xACC2D2, 0x436276),
            border_subtle: color(0x264257, 0xC5D7E1),
        }
    }

    pub(crate) fn launcher(is_dark: bool) -> Self {
        Self::for_mode(is_dark)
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
    static FACES: [std::sync::OnceLock<Option<(std::path::PathBuf, u32)>>; 2] =
        [const { std::sync::OnceLock::new() }; 2];
    FACES[medium as usize]
        .get_or_init(|| probe_face(medium))
        .clone()
}

pub(crate) fn system_font_data(path: &Path, index: u32) -> Option<std::sync::Arc<FontData>> {
    use std::collections::HashMap;
    use std::sync::{Arc, LazyLock};
    type Cache = HashMap<(std::path::PathBuf, u32), Arc<FontData>>;
    static CACHE: LazyLock<parking_lot::Mutex<Cache>> = LazyLock::new(Default::default);
    let key = (path.to_owned(), index);
    let mut cache = CACHE.lock();
    if let Some(fd) = cache.get(&key) {
        return Some(fd.clone());
    }
    // A TTC may contain both requested weights at different indices. Share the
    // immutable file across faces and egui contexts, without leaking arbitrary paths.
    static FILES: [std::sync::OnceLock<Option<Vec<u8>>>; 2] =
        [const { std::sync::OnceLock::new() }; 2];
    let mut data = if let Some(i) = [false, true]
        .into_iter()
        .position(|medium| system_face(medium).is_some_and(|(p, _)| p == path))
    {
        let bytes = FILES[i]
            .get_or_init(|| std::fs::read(path).ok())
            .as_deref()?;
        FontData::from_static(bytes)
    } else {
        FontData::from_owned(std::fs::read(path).ok()?)
    };

    data.index = index;
    let fd = Arc::new(data);
    cache.insert(key, fd.clone());
    Some(fd)
}

fn probe_face(medium: bool) -> Option<(std::path::PathBuf, u32)> {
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
    #[cfg(target_os = "windows")]
    for (root, suffix) in [
        ("WINDIR", "Fonts"),
        ("LOCALAPPDATA", r"Microsoft\Windows\Fonts"),
    ] {
        if let Some(path) = std::env::var_os(root) {
            let dir = std::path::PathBuf::from(path).join(suffix);
            for file in [
                if medium { "msyhbd.ttc" } else { "msyh.ttc" },
                "NotoSansSC-Regular.ttf",
                "simhei.ttf",
                "simsun.ttc",
            ] {
                let p = dir.join(file);
                if p.is_file() {
                    return Some((p, 0));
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

/// Return all candidate local system CJK font files `(path, ttc_face_index)` in preference order
/// for maptext fallback (including compact Linux fonts like WenQuanYi / Noto / system `:lang=zh`
/// before giant 100+ MiB Super-OTCs).
pub fn discover_system_cjk_fonts() -> Vec<(std::path::PathBuf, u32)> {
    system_face(false).into_iter().collect()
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
            if let Some(fd) = system_font_data(&path, index) {
                fonts.font_data.insert(name.into(), fd);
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
    visuals.override_text_color = None;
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
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);

    visuals.widgets.noninteractive.bg_fill = colors.bg_card;
    visuals.widgets.noninteractive.weak_bg_fill = colors.bg_elevated;
    visuals.widgets.noninteractive.bg_stroke = colors.border_subtle_stroke();
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, colors.text_primary);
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
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.widgets.open.bg_fill = colors.bg_hover;
    visuals.widgets.open.bg_stroke = colors.border_accent_stroke(140);
    visuals.widgets.open.corner_radius = CornerRadius::same(8);

    // Give slider tracks and unchecked controls a visible boundary on cards.
    if !is_dark {
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(0xCC, 0xDE, 0xE9);
        visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(0xE4, 0xEF, 0xF5);
        visuals.widgets.inactive.bg_stroke =
            Stroke::new(1.0_f32, Color32::from_rgb(0x7A, 0x94, 0xA7));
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
    fn text_and_control_contrast_in_both_modes() {
        fn luminance(color: Color32) -> f32 {
            let channel = |value: u8| {
                let s = f32::from(value) / 255.0;
                if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
        }
        let check = |fg: Color32, bg: Color32| {
            let (a, b) = (luminance(fg), luminance(bg));
            assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5, "{fg:?} on {bg:?}");
        };
        for dark in [true, false] {
            let c = ThemeColors::for_mode(dark);
            for bg in [c.bg_canvas, c.bg_elevated, c.bg_card] {
                for fg in [c.text_primary, c.text_secondary, c.text_muted, c.accent_lavender,
                           c.accent_cyan, c.status_amber, c.status_coral, c.status_online] {
                    check(fg, bg);
                }
            }
            let v = themed_visuals(dark, c);
            check(v.selection.stroke.color, v.selection.bg_fill);
            check(v.widgets.active.fg_stroke.color, v.widgets.active.bg_fill);
            check(Color32::WHITE, c.accent_hover);
        }
    }

    #[test]
    fn light_slider_tokens_survive_launcher_styling() {
        fn check(v: &Visuals) {
            assert!(v.slider_trailing_fill);
            assert_eq!(
                v.widgets.inactive.bg_fill,
                Color32::from_rgb(0xCC, 0xDE, 0xE9)
            );
            assert_eq!(
                v.widgets.inactive.weak_bg_fill,
                Color32::from_rgb(0xE4, 0xEF, 0xF5)
            );
            assert_eq!(
                v.widgets.inactive.bg_stroke,
                Stroke::new(1.0_f32, Color32::from_rgb(0x7A, 0x94, 0xA7))
            );
            assert_eq!(v.selection.bg_fill, Color32::from_rgb(0x00, 0x66, 0x6B));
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
