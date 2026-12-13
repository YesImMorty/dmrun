use crate::ui::theme::{Palette, ThemeColors};
use egui::Color32;

/// Maximum dt per simulation tick (`50ms`) so alt-tab / frame stalls never explode springs.
pub const MAX_SPRING_DT: f32 = 0.05;

/// Physical harmonic spring parameters (`stiffness`, `damping`).
#[derive(Debug, Clone, Copy)]
pub struct SpringConfig {
    pub stiffness: f32,
    pub damping: f32,
}

impl SpringConfig {
    /// Critically damped spring (`zeta = 1.0`) for crisp, overshoot-free panel glides.
    pub fn critically_damped(angular_freq: f32) -> Self {
        let w = angular_freq.max(1.0);
        Self {
            stiffness: w * w,
            damping: 2.0 * w,
        }
    }

    /// Snappy micro-interaction spring (tab pills, hover lifts).
    pub fn snappy() -> Self {
        Self::critically_damped(22.0)
    }

    /// Slight playful overshoot for toast entrances and modal reveals.
    pub fn bouncy() -> Self {
        Self {
            stiffness: 340.0,
            damping: 22.0,
        }
    }

    /// Gentle glide for dock collapse and drawer slides.
    pub fn gentle() -> Self {
        Self::critically_damped(14.0)
    }
}

/// Physically simulated 1D spring with dt-clamped sub-stepping for deterministic stability.
#[derive(Debug, Clone, Copy)]
pub struct SpringF32 {
    pub value: f32,
    pub target: f32,
    pub velocity: f32,
    pub config: SpringConfig,
}

impl SpringF32 {
    pub fn new(initial: f32, config: SpringConfig) -> Self {
        Self {
            value: initial,
            target: initial,
            velocity: 0.0,
            config,
        }
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    /// Advance spring physics by `dt` seconds. Returns `true` if still animating.
    pub fn step(&mut self, dt: f32) -> bool {
        let clamped_dt = dt.clamp(0.0, MAX_SPRING_DT);
        if clamped_dt <= 0.0 {
            return !self.is_settled();
        }
        // Sub-step into <= 8ms slices for unconditional stability at low framerates.
        let steps = (clamped_dt / 0.008).ceil().max(1.0) as u32;
        let h = clamped_dt / (steps as f32);
        for _ in 0..steps {
            let force = -self.config.stiffness * (self.value - self.target)
                - self.config.damping * self.velocity;
            self.velocity += force * h;
            self.value += self.velocity * h;
        }
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }

    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() < 0.002 && self.velocity.abs() < 0.01
    }
}

/// Spring-gliding segmented tab pill indicator (used in Chat / Status / Verbs header).
#[derive(Debug, Clone)]
pub struct AnimatedTabPill {
    pub x: SpringF32,
    pub width: SpringF32,
    initialized: bool,
}

impl Default for AnimatedTabPill {
    fn default() -> Self {
        Self::new()
    }
}

impl AnimatedTabPill {
    pub fn new() -> Self {
        Self {
            x: SpringF32::new(0.0, SpringConfig::snappy()),
            width: SpringF32::new(72.0, SpringConfig::snappy()),
            initialized: false,
        }
    }

    pub fn move_to(&mut self, x: f32, width: f32, dt: f32) -> (f32, f32, bool) {
        if !self.initialized {
            self.x.snap(x);
            self.width.snap(width);
            self.initialized = true;
            return (x, width, false);
        }
        self.x.set_target(x);
        self.width.set_target(width);
        let a = self.x.step(dt);
        let b = self.width.step(dt);
        (self.x.value, self.width.value, a || b)
    }
}

/// Smoothly collapsing dockable panel width (`0.0 ..= expanded_width`).
#[derive(Debug, Clone)]
pub struct SmoothCollapse {
    pub open: bool,
    pub progress: SpringF32,
}

impl SmoothCollapse {
    pub fn new(initially_open: bool) -> Self {
        let v = if initially_open { 1.0 } else { 0.0 };
        Self {
            open: initially_open,
            progress: SpringF32::new(v, SpringConfig::gentle()),
        }
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.progress.set_target(if self.open { 1.0 } else { 0.0 });
    }

    pub fn set_open(&mut self, open: bool) {
        self.open = open;
        self.progress.set_target(if open { 1.0 } else { 0.0 });
    }

    pub fn step(&mut self, dt: f32) -> (f32, bool) {
        self.progress.set_target(if self.open { 1.0 } else { 0.0 });
        let active = self.progress.step(dt);
        (self.progress.value.clamp(0.0, 1.0), active)
    }
}

/// Subtle spring hover lift & accent border alpha for cards.
#[derive(Debug, Clone)]
pub struct CardHoverLift {
    pub lift: SpringF32,
}

impl Default for CardHoverLift {
    fn default() -> Self {
        Self::new()
    }
}

impl CardHoverLift {
    pub fn new() -> Self {
        Self {
            lift: SpringF32::new(0.0, SpringConfig::snappy()),
        }
    }

    /// Returns `(lift_px, border_alpha, is_animating)`.
    pub fn update(&mut self, hovered: bool, dt: f32) -> (f32, u8, bool) {
        self.lift.set_target(if hovered { 1.0 } else { 0.0 });
        let animating = self.lift.step(dt);
        let t = self.lift.value.clamp(0.0, 1.0);
        let lift_px = t * 3.0;
        let alpha = (20.0 + t * 110.0) as u8;
        (lift_px, alpha, animating)
    }
}

/// Smooth breathing ambient pulse (`0.0 ..= 1.0`) for online pills & hero sheen.
#[derive(Debug, Clone, Default)]
pub struct PulseGlow {
    phase: f32,
}

impl PulseGlow {
    pub fn step(&mut self, dt: f32, speed_hz: f32) -> f32 {
        self.phase = (self.phase + dt.clamp(0.0, MAX_SPRING_DT) * speed_hz) % 1.0;
        0.5 + 0.5 * (self.phase * std::f32::consts::TAU).sin()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastSeverity {
    Info,
    Success,
    Warning,
    Error,
}

impl ToastSeverity {
    pub fn accent(self) -> Color32 {
        match self {
            Self::Info => Palette::ACCENT_CYAN,
            Self::Success => Palette::STATUS_ONLINE,
            Self::Warning => Palette::STATUS_AMBER,
            Self::Error => Palette::STATUS_CORAL,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub id: u64,
    pub message: String,
    pub severity: ToastSeverity,
    pub remaining_s: f32,
    pub slide: SpringF32,
}

/// Spring-animated stack of non-blocking toast notifications.
#[derive(Debug, Default)]
pub struct ToastStack {
    toasts: Vec<Toast>,
    next_id: u64,
}

impl ToastStack {
    pub fn push(&mut self, message: impl Into<String>, severity: ToastSeverity, duration_s: f32) {
        self.next_id += 1;
        let mut slide = SpringF32::new(0.0, SpringConfig::bouncy());
        slide.set_target(1.0);
        self.toasts.push(Toast {
            id: self.next_id,
            message: message.into(),
            severity,
            remaining_s: duration_s.max(1.0),
            slide,
        });
        if self.toasts.len() > 5 {
            self.toasts.remove(0);
        }
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let clamped = dt.clamp(0.0, MAX_SPRING_DT);
        let mut animating = false;
        for t in &mut self.toasts {
            t.remaining_s -= clamped;
            if t.remaining_s <= 0.25 {
                t.slide.set_target(0.0);
            }
            if t.slide.step(clamped) {
                animating = true;
            }
        }
        self.toasts
            .retain(|t| t.remaining_s > 0.0 || t.slide.value > 0.02);
        animating || !self.toasts.is_empty()
    }

    pub fn items(&self) -> &[Toast] {
        &self.toasts
    }

    pub fn render_overlay(&self, ctx: &egui::Context) {
        if self.toasts.is_empty() {
            return;
        }
        let screen = ctx.screen_rect();
        let colors = ThemeColors::launcher(ctx.style().visuals.dark_mode);
        egui::Area::new(egui::Id::new("dmrun_toast_stack"))
            .fixed_pos(egui::pos2(screen.center().x, screen.top() + 56.0))
            .pivot(egui::Align2::CENTER_TOP)
            .interactable(false)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_max_width(320.0);
                for toast in self.toasts.iter().rev() {
                    let t = toast.slide.value.clamp(0.0, 1.0);
                    ui.scope(|ui| {
                        ui.set_opacity(t);
                        let accent = match toast.severity {
                            ToastSeverity::Info => colors.accent_cyan,
                            ToastSeverity::Success => colors.status_online,
                            ToastSeverity::Warning => colors.status_amber,
                            ToastSeverity::Error => colors.status_coral,
                        };
                        egui::Frame::NONE
                            .fill(colors.bg_card)
                            .stroke(egui::Stroke::new(1.0_f32, accent.gamma_multiply(0.65)))
                            .corner_radius(egui::CornerRadius::same(10))
                            .inner_margin(egui::Margin::symmetric(12, 9))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::vec2(4.0, 16.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(rect, 2.0, accent);
                                    ui.label(
                                        egui::RichText::new(&toast.message)
                                            .color(colors.text_primary)
                                            .size(13.0),
                                    );
                                });
                            });
                    });
                    ui.add_space(6.0);
                }
            });
    }
}
